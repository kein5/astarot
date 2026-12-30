//! Realtime recognition on speech.cpp (#278, #288): its settings, endpoints and models, the
//! main switches that run it (Linux, and Windows with the local engine), the start and stop
//! endpoints, captions and finals, what a switch says is missing, a failing server, and
//! shutdown.
//!
//! The behaviours are those of `tests/voice/test_realtime_*.py` (settings, session, delivery,
//! events, toggles), `test_speechcpp_asr.py` and `test_asr_vocabulary.py` for what reaches the
//! server. The server is `common::fake_asr` (the model list and the Realtime WebSocket on
//! 127.0.0.1), the devices `common::fake_capture`.

mod common;

use common::fake_asr::{FakeAsr, RealtimeFault, recognition_model};
use common::fake_audio::{FakeAudio, windows};
use common::fake_capture::{FakeCapture, Sound, speech};
use common::net::{eventually, eventually_or};
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::net::UdpSocket;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use astarot_adapters::osc::{OscArg, decode_packet};
use astarot_core::config::Platform;
use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::node_values::{NodeValue, Saved};
use astarot_core::controller::{RealtimeLimits, Services};
use astarot_core::vr_overlay::runtime::fake::FakeVr;
use astarot_translation::fake::FakeProviders;
use astarot_transcription::capture::{CaptureError, Code as CaptureCode, Source};

const TRANSLATE: &str = "/deepl-free/v2/translate";

struct Run {
    ui: Ui,
    capture: FakeCapture,
    asr: FakeAsr,
    chatbox: UdpSocket,
}

fn settings(asr: &FakeAsr) -> Value {
    json!({
        "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
        "mic": { "language": "ja", "endpoint": null, "follow_default": true },
        "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        "vocabulary": { "builtin": true, "terms": ["猫=ねこ"] },
    })
}

fn start(platform: Platform, saved: Value, configure: bool) -> Run {
    start_with_vr(platform, saved, configure, None)
}

/// [`start`] with a SteamVR that runs (`FakeVr::running`), for the VR logs.
fn start_with_vr(platform: Platform, saved: Value, configure: bool, vr: Option<FakeVr>) -> Run {
    start_with(platform, saved, configure, vr, None, RealtimeLimits::default())
}

/// Linux, where the main switch runs realtime recognition, with translation on through DeepL on
/// `providers`.
fn start_translating(providers: &FakeProviders) -> Run {
    let key = format!("{}:fx", "d".repeat(36));
    providers.key("/deepl-free", &key);
    let run =
        start_with(Platform::Linux, json!({ "AUTH_KEYS": { "DeepL_API": key } }), true, None, Some(providers), RealtimeLimits::default());
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    run
}

fn start_with(
    platform: Platform,
    saved: Value,
    configure: bool,
    vr: Option<FakeVr>,
    providers: Option<&FakeProviders>,
    limits: RealtimeLimits,
) -> Run {
    start_changed(platform, saved, configure, vr, providers, limits, |_| {})
}

/// [`start_with`], with `change` made to the services.
fn start_changed(
    platform: Platform,
    saved: Value,
    configure: bool,
    vr: Option<FakeVr>,
    providers: Option<&FakeProviders>,
    limits: RealtimeLimits,
    change: impl FnOnce(&mut Services),
) -> Run {
    let asr = FakeAsr::start();
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let chatbox = UdpSocket::bind(("127.0.0.2", 0)).unwrap();
    let mut saved = saved;
    saved["OSC_IP_ADDRESS"] = json!("127.0.0.2");
    saved["OSC_PORT"] = json!(chatbox.local_addr().unwrap().port());
    // The user has turned "Send message to VRChat" on, unless the test says otherwise: these tests
    // are about what the chatbox gets then.
    if saved.get("SEND_MESSAGE_TO_VRC").is_none() {
        saved["SEND_MESSAGE_TO_VRC"] = json!(true);
    }
    if configure {
        saved["REALTIME_ASR_SETTINGS"] = settings(&asr);
    }
    let mut services = Setup::default().services.with(|s| { s.transcription.capture = capture.factory(); s.transcription.realtime_limits = limits; });
    if let Some(vr) = vr {
        common::warm_system_fonts();
        services.vr.runtime = Arc::new(vr);
    }
    if let Some(providers) = providers {
        services.translation.endpoints = astarot_translation::providers::Endpoints::all_at(&providers.url());
    }
    change(&mut services);
    let ui = Ui::with(Setup { saved: Some(saved), services, platform, ..Setup::default() });
    ui.ready();
    Run { ui, capture, asr, chatbox }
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

    /// Waits for a caption row in `state`.
    fn caption(&self, from: usize, state: &str) -> Value {
        self.ui.wait_from(from, state, |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == state)["result"].clone()
    }

    /// Waits for the row in `state` of the caption `item`.
    fn caption_of(&self, from: usize, item: &str, state: &str) -> Value {
        self.ui.wait_from(from, state, |l| {
            l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == state && l["result"]["item_id"] == item
        })["result"]
            .clone()
    }

    /// Reads the chatbox until a text that contains `part` arrives.
    fn chatbox_until(&self, part: &str) -> Option<String> {
        loop {
            let text = self.chatbox_text(Duration::from_secs(5))?;
            if text.contains(part) {
                return Some(text);
            }
        }
    }

    fn process_log(&self) -> String {
        self.ui.flush_log();
        std::fs::read_to_string(self.ui.dir.join("logs").join("process.log")).unwrap_or_default()
    }
}

#[test]
fn settings_are_normalized_saved_and_refused_with_a_code() {
    let run = start(Platform::Windows, json!({}), false);
    let defaults = run.ui.ok("/get/data/realtime_asr_settings", None);
    // The run saves the chatbox's address and no recognition server: a saved file that never chose
    // one keeps the external server (#1266; a new install takes the bundled one, config_versions.rs).
    assert_eq!((defaults["server"].clone(), defaults["mic"]["language"].clone(), defaults["speaker"]["language"].clone()), (json!("external"), json!("ja"), json!("auto")));

    let answer = run.ui.request("/set/data/realtime_asr_settings", Some(json!({ "server": "cloud" })));
    assert_eq!((answer["status"].clone(), answer["result"].clone()), (json!(400), json!({ "error_code": "realtime_settings_invalid" })));
    let answer = run.ui.request("/set/data/realtime_asr_settings", Some(json!({ "base_url": "http://example.invalid:8080" })));
    assert_eq!(answer["result"]["error_code"], "realtime_settings_invalid", "plain HTTP outside LAN refused");
    let answer = run.ui.request("/set/data/realtime_asr_settings", Some(json!({ "base_url": "http://100.64.0.1:8080" })));
    assert_eq!(answer["result"]["error_code"], "realtime_settings_invalid", "CGNAT/Tailscale plain HTTP refused");
    let lan = run.ui.ok("/set/data/realtime_asr_settings", Some(json!({ "base_url": "http://192.168.0.2:8080/asr/" })));
    assert_eq!(lan["base_url"], "http://192.168.0.2:8080/asr");

    let mut wanted = settings(&run.asr);
    wanted["mic"]["endpoint"] = json!({ "cookie": "7", "serial": "100", "name": "alsa.mic", "media_class": "Audio/Source" });
    let stored = run.ui.ok("/set/data/realtime_asr_settings", Some(wanted.clone()));
    assert_eq!(stored["mic"]["endpoint"]["serial"], "100");
    assert_eq!(stored["vocabulary"]["terms"], json!(["猫=ねこ"]));
    assert_eq!(run.ui.ok("/get/data/realtime_asr_settings", None), stored);
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["REALTIME_ASR_SETTINGS"], stored);
    run.ui.stop();
}

#[test]
fn endpoints_and_models_come_from_the_devices_and_the_server() {
    let run = start(Platform::Windows, json!({}), true);
    let endpoints = run.ui.ok("/get/data/realtime_asr_endpoints", Some(json!({ "source": "mic" })));
    assert_eq!(
        endpoints,
        json!({ "source": "mic", "endpoints": [{ "endpoint": { "cookie": "7", "serial": "100", "name": "alsa.mic", "media_class": "Audio/Source" }, "label": "USB Mic" }], "error_code": null })
    );
    let answer = run.ui.request("/get/data/realtime_asr_endpoints", Some(json!({ "source": "both" })));
    assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "realtime_source_invalid"));

    // A list the system cannot give says why beside no endpoints (#1796): a system without capture
    // says so, and any other failure is a graph that could not be read, the route's own included.
    let listed = |error: CaptureError| {
        run.capture.fail_listing(Source::Mic, Some(error));
        run.ui.ok("/get/data/realtime_asr_endpoints", Some(json!({ "source": "mic" })))
    };
    let unlisted = |code: &str| json!({ "source": "mic", "endpoints": [], "error_code": code });
    assert_eq!(listed(CaptureCode::RealtimePlatformUnsupported.into()), unlisted("realtime_platform_unsupported"));
    assert_eq!(listed(CaptureCode::RealtimeGraphUnavailable.into()), unlisted("realtime_graph_unavailable"));
    let route = astarot_audio_routing::Error::new(astarot_audio_routing::Code::WasapiUnavailable);
    assert_eq!(listed(route.into()), unlisted("realtime_graph_unavailable"));
    run.capture.fail_listing(Source::Mic, None);
    assert_eq!(run.ui.ok("/get/data/realtime_asr_endpoints", Some(json!({ "source": "mic" }))), endpoints);

    let models = run.ui.ok("/get/data/realtime_asr_models", None);
    assert_eq!(models["error_code"], Value::Null);
    assert_eq!(models["models"][0]["id"], "haas-ja");
    assert_eq!(models["models"][0]["options"], json!(["keywords", "language"]));
    assert_eq!(models["models"][0]["detects_language"], false);

    // The bundled server is not running: nothing to ask.
    let mut bundled = settings(&run.asr);
    bundled["server"] = json!("bundled");
    run.ui.ok("/set/data/realtime_asr_settings", Some(bundled));
    let models = run.ui.ok("/get/data/realtime_asr_models", None);
    assert_eq!((models["error_code"].clone(), models["base_url"].clone()), (json!("speech_server_not_ready"), Value::Null));
    assert!(models["server_generation"].is_u64());

    // A server that does not answer.
    let mut gone = settings(&run.asr);
    gone["base_url"] = json!(format!("http://127.0.0.1:{}", common::net::free_port()));
    run.ui.ok("/set/data/realtime_asr_settings", Some(gone));
    assert_eq!(run.ui.ok("/get/data/realtime_asr_models", None)["error_code"], "realtime_models_unavailable");
    run.ui.stop();
}

#[test]
fn the_main_switch_streams_the_microphone_and_its_final_goes_out() {
    let run = start(Platform::Linux, json!({ "LOGGER_FEATURE": true }), true);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    // The session opens the default it resolved at start, once the server took it.
    eventually("the capture opened", || run.capture.opened() == vec![(Source::Mic, "alsa.mic".to_string())]);
    run.capture.hear(Source::Mic, &[speech(2000)]);
    let partial = run.caption(mark, "partial");
    assert_eq!((partial["text"].clone(), partial["source"].clone(), partial["revision"].clone()), (json!("こん"), json!("mic"), json!(1)));
    assert!(partial["generation"].is_u64() && partial["expires_ns"].is_u64());
    let final_ = run.caption(mark, "final");
    assert_eq!(final_["text"], "こんにちは");
    let translated = run.caption(mark, "translated");
    assert_eq!((translated["original"]["message"].clone(), translated["revision"].clone()), (json!("こんにちは"), json!(3)));
    let outcome = run.caption(mark, "outcome");
    assert_eq!((outcome["outcome"].clone(), outcome["reason"].clone(), outcome["revision"].clone()), (json!("delivered"), Value::Null, json!(4)));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    // Decision 24 (`_beginIoTrace`): the flow panel times the final from when it arrived, with
    // its wait before the message pipeline took it.
    let trace = run.ui.wait_from(mark, "the flow panel's trace", |l| l["endpoint"] == "/run/io_trace" && l["result"]["input"] == "voice")["result"].clone();
    assert_eq!(trace["origin"], "final", "{trace}");
    let wait = trace["stages"]["wait"].as_f64().expect("a wait stage");
    assert!((0.0..5000.0).contains(&wait), "{wait}");
    assert!(trace["stages"].get("recognition").is_none(), "{trace}");
    // The session asked for its model and sent the vocabulary as keywords; audio was 24 kHz.
    assert!(run.asr.requested("GET /v1/realtime?model=haas-ja") >= 1);
    // The switch listed the models once; the session took that list (decision 81).
    assert_eq!(run.asr.requested("GET /v1/models"), 1);
    assert!(run.asr.appends.load(Ordering::SeqCst) >= 25);

    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!((state["mic"]["state"].clone(), state["mic"]["requested"].clone()), (json!("ready"), json!(true)));
    assert_eq!(state["speaker"]["state"], "idle");
    // The device the captions record, by the name the device list shows it with (#1314, M-6).
    assert_eq!((state["mic"]["device"].clone(), state["speaker"]["device"].clone()), (json!("USB Mic"), Value::Null));

    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!(state["mic"]["requested"], false);
    assert!(run.ui.on(mark, "/set/enable/transcription_send").is_empty(), "no failure was told");
    assert!(!run.process_log().contains("こんにちは"), "recognised text reached process.log");
    assert!(!run.process_log().contains("realtime_caption"), "captions are not logged");
    // Decision 15 (`utterance_diagnostics`): the finals' waits are summed up when the session
    // stops, without the text or the item's id.
    eventually("the summary", || run.process_log().contains("[utterance-summary][mic] reason=stop"));
    let log = run.process_log();
    let summary = log.lines().find(|line| line.contains("[utterance-summary][mic] reason=stop")).unwrap();
    for part in ["realtime_final=", "realtime_delivery=", "realtime_processed=", "message=", "realtime_pending_ms(n=", "realtime_queue_ms(n=", "realtime_total_ms(n=", "realtime_translate_ms(n="] {
        assert!(summary.contains(part), "{part} in {summary}");
    }
    // Realtime recognition's own time is not known, so a final has no total of the message.
    assert!(!summary.contains(" total_ms(n="), "{summary}");
    run.ui.stop();
}

#[test]
fn a_final_that_reached_the_chatbox_is_delivered_though_it_expires_after() {
    // Decision 15 (`output_progress`): once the chatbox has it, a final is delivered, even when
    // its 2 seconds run out while the outputs after the chatbox (here the clipboard) still run.
    let run = start_changed(Platform::Linux, json!({ "ENABLE_CLIPBOARD": true }), true, None, None, RealtimeLimits::default(), |services| {
        services.messages.clipboard = Arc::new(|_: &str| {
            std::thread::sleep(Duration::from_millis(2300));
            true
        });
    });
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    run.capture.hear(Source::Mic, &[speech(2000)]);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    let outcome = run.caption(mark, "outcome");
    assert_eq!((outcome["outcome"].clone(), outcome["reason"].clone()), (json!("delivered"), Value::Null), "{outcome}");
    run.ui.stop();
}

#[test]
fn captions_are_drawn_on_the_large_vr_log_and_one_it_cannot_show_is_told() {
    // `test_realtime_overlay*.py` and the realtime cases of [`test_overlay_lifecycle_publication.py`]
    // through the core: each caption state draws the large log; a picture SteamVR refuses is
    // told as the caption's `overlay_large` output failure, and the final still goes out.
    //
    // [`test_overlay_lifecycle_publication.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_overlay_lifecycle_publication.py
    let fake = FakeVr::running();
    let run = start_with_vr(Platform::Linux, json!({ "OVERLAY_LARGE_LOG": true }), true, Some(fake.clone()));
    // Built, not only made: the large log's first, empty picture is not a caption's (#861).
    eventually("the overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    let drawn = || fake.calls_on(large, "raw");
    let before = drawn().len();
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    run.capture.hear(Source::Mic, &[speech(600)]);
    for state in ["partial", "final", "translated"] {
        run.caption(mark, state);
    }
    // Each caption row was queued for the large log before it reached the UI (#861); the server
    // goes on speaking, so later captions may still wait.
    let core = run.ui.backend.core().clone();
    let queued = core.overlay_captions_queued();
    eventually("the captions drawn", || core.overlay_captions_drawn(queued));
    assert!(drawn().len() >= before + 3, "each state drew the log");
    let last = drawn().last().cloned().unwrap();
    assert!(!last.ends_with(" 1x1"), "the log shows the caption: {last}");
    assert!(run.ui.on(mark, "/run/message_output_error").is_empty());
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));

    // SteamVR refuses the pictures from now on.
    fake.with(|s| s.fail_pictures = true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(600)]);
    let partial = run.caption(mark, "partial");
    let failure = run.ui.wait_from(mark, "the caption's output failure", |l| l["endpoint"] == "/run/message_output_error");
    assert_eq!(failure["status"], 400);
    let data = failure["result"]["data"].clone();
    assert_eq!((data["source"].clone(), data["output"].clone(), data["error_code"].clone()), (json!("mic"), json!("overlay_large"), json!("MESSAGE_OUTPUT_FAILED")));
    // The id is the caption's (`namespace:item`); the fake server keeps speaking, so it may be a
    // later state of an earlier utterance.
    let namespace = partial["namespace"].as_str().unwrap();
    let item = data["id"].as_str().unwrap().strip_prefix(&format!("{namespace}:")).expect("the session's namespace").to_string();
    assert!(run.ui.lines().iter().any(|l| l["endpoint"] == "/run/realtime_caption" && l["result"]["item_id"] == item.as_str()), "{item}");
    // The caption rows still reach the UI, the final still goes out, and recognition goes on.
    run.caption(mark, "translated");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!((state["mic"]["state"].clone(), state["mic"]["requested"].clone()), (json!("ready"), json!(true)));
    assert!(run.ui.on(mark, "/set/disable/transcription_send").is_empty());
    run.ui.stop();
}

#[test]
fn a_queued_speaker_final_skipped_while_off_can_show_its_translation_later() {
    check_queued_speaker_final(false);
}

#[test]
fn a_queued_speaker_final_cannot_appear_after_stop_when_the_route_returns() {
    check_queued_speaker_final(true);
}

fn hold_caption_worker(run: &Run) -> Sender<()> {
    let core = run.ui.backend.core();
    // A small log update holds the same worker that draws the large captions.
    let (entered, waiting) = channel();
    let (resume, held) = channel();
    let held = Mutex::new(Some(held));
    core.set_message_hooks(Some(Arc::new(move |_| {
        if let Some(wait) = held.lock().unwrap().take() {
            entered.send(()).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(10));
        }
        Ok(())
    })), None);
    core.process_message(&astarot_core::controller::messages::REALTIME_SPEAKER, "block", None, None, None, None).unwrap();
    waiting.recv_timeout(Duration::from_secs(5)).unwrap();
    resume
}

#[test]
fn a_delivered_small_log_final_can_draw_after_its_delivery_deadline() {
    let run = start(Platform::Linux, json!({"OVERLAY_SMALL_LOG": true}), true);
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let core = run.ui.backend.core();
    run.ui.ok("/set/enable/transcription_receive", None);
    eventually("speaker open", || run.capture.running(Source::Speaker) == 1);
    let resume = hold_caption_worker(&run);
    let (draw, drawn) = channel();
    core.set_message_hooks(Some(Arc::new(move |event| {
        draw.send(event.message.clone()).unwrap();
        Ok(())
    })), None);
    let mark = run.ui.lines().len();
    run.asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    run.capture.hear(Source::Speaker, &[speech(2000)]);
    let expires = run.caption(mark, "final")["expires_ns"].as_u64().unwrap();
    assert_eq!(run.caption(mark, "outcome")["outcome"], "delivered");
    eventually("delivery deadline passed", || astarot_transcription::realtime::delivery::monotonic_ns(Instant::now()) >= expires);
    resume.send(()).unwrap();
    assert_eq!(drawn.recv_timeout(Duration::from_secs(5)).unwrap().as_deref(), Some("こんにちは"));
    run.ui.stop();
}

fn check_queued_speaker_final(stop: bool) {
    let fake = FakeVr::running();
    let providers = FakeProviders::start();
    let key = format!("{}:fx", "d".repeat(36));
    providers.key("/deepl-free", &key);
    let run = start_with(Platform::Linux, json!({
        "OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true, "AUTH_KEYS": {"DeepL_API": key}
    }), true, Some(fake.clone()), Some(&providers), RealtimeLimits::default());
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    eventually("overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    let visible = || fake.calls_on(large, "raw").iter().any(|call| !call.ends_with(" 1x1"));
    let core = run.ui.backend.core();
    let drain = || {
        let queued = core.overlay_captions_queued();
        eventually("caption queue drained", || core.overlay_captions_drawn(queued));
    };
    let route = |on: bool| {
        run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"on": on}})));
    };
    run.ui.ok("/set/enable/transcription_receive", None);
    eventually("speaker open", || run.capture.running(Source::Speaker) == 1);

    let resume = hold_caption_worker(&run);

    let release = hold(&providers, "こんにちは");
    if stop {
        route(false);
    } else {
        let mut targets = run.ui.ok("/get/data/selected_target_languages", None);
        targets["1"]["1"]["language"] = json!("German");
        targets["1"]["1"]["country"] = json!("Germany");
        run.ui.ok("/set/data/selected_target_languages", Some(targets));
        let mut your = run.ui.ok("/get/data/selected_your_languages", None);
        your["1"]["1"]["language"] = json!("English");
        your["1"]["1"]["country"] = json!("United States");
        run.ui.ok("/set/data/selected_your_languages", Some(your));
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("DeepL_API");
        run.ui.ok("/set/data/selected_translation_engines", Some(engines));
        run.ui.ok("/set/enable/translation", None);
    }
    let mark = run.ui.lines().len();
    run.asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    run.capture.hear(Source::Speaker, &[speech(2000)]);
    let item = run.caption(mark, "final");
    if stop {
        run.ui.ok("/set/disable/transcription_receive", None);
        route(true);
    } else {
        eventually("translation held", || !providers.seen_under(TRANSLATE).is_empty());
        route(false);
    }
    resume.send(()).unwrap();
    drain();
    assert!(!visible(), "a stopped or disabled caption was drawn");
    if !stop {
        route(true);
        release.send(()).unwrap();
        assert_eq!(run.caption(mark, "translated")["item_id"], item["item_id"]);
        drain();
        assert!(visible(), "the translation should still be drawable");
    }
    run.ui.stop();
}

/// Holds the translations of `text` until the returned sender sends; drop it then, so that
/// later ones go through at once. Other texts are translated at once.
fn hold(providers: &FakeProviders, text: &'static str) -> Sender<()> {
    let (release, held) = channel::<()>();
    let held = Mutex::new(held);
    providers.reply(move |_, _, source| {
        if source == text {
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(5));
        }
        None
    });
    release
}

/// Turns the microphone on, holds the next translation of a final, and waits for a final that
/// arrives while it is held: that one waits for translation. Returns its item id, the mark
/// before it, and the sender that lets the held translation finish.
fn a_final_waiting_for_translation(run: &Run, providers: &FakeProviders) -> (String, usize, Sender<()>) {
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    let release = hold(providers, "こんにちは");
    let before = providers.seen_under(TRANSLATE).len();
    run.capture.hear(Source::Mic, &[speech(2000)]);
    eventually("a final is being translated", || providers.seen_under(TRANSLATE).len() > before);
    let mark = run.ui.lines().len();
    let item = run.caption(mark, "final")["item_id"].as_str().unwrap().to_string();
    (item, mark, release)
}

#[test]
fn a_final_keeps_the_languages_it_arrived_with_while_it_waits_to_be_translated() {
    // Decision 80 (`MessageSnapshot.capture` in Python's `admit`): a final takes the settings as
    // it arrives. One that waits behind another final's translation while the user picks
    // another language is still translated to the language it arrived with, and its caption
    // row says so. A final that arrives after the change takes the new language.
    let providers = FakeProviders::start();
    let run = start_translating(&providers);
    let (item, mark, release) = a_final_waiting_for_translation(&run, &providers);
    let mut targets = run.ui.ok("/get/data/selected_target_languages", None);
    targets["1"]["1"]["language"] = json!("German");
    targets["1"]["1"]["country"] = json!("Germany");
    assert_eq!(run.ui.ok("/set/data/selected_target_languages", Some(targets))["1"]["1"]["language"], "German");
    let changed = run.ui.lines().len();
    release.send(()).unwrap();
    drop(release);

    let waited = run.caption_of(mark, &item, "translated");
    assert_eq!(waited["translations"], json!([{ "message": "deepl-free:EN-US:こんにちは", "transliteration": [] }]));
    run.ui.wait_from(changed, "a later final in German", |l| {
        l["endpoint"] == "/run/realtime_caption"
            && l["result"]["state"] == "translated"
            && l["result"]["translations"][0]["message"] == "deepl-free:DE:こんにちは"
    });
    run.ui.stop();
}

#[test]
fn a_chat_typed_while_a_final_waits_is_not_replaced_by_that_final_in_the_chatbox() {
    // Decision 80: a final takes its place in the chatbox order as it arrives
    // (`chatbox_order.admit()` in Python's `admit`), not when its translation starts. A chat
    // typed while the final waits goes out, and the older final does not replace it.
    let providers = FakeProviders::start();
    let run = start_translating(&providers);
    let (item, mark, release) = a_final_waiting_for_translation(&run, &providers);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "c-1", "message": "打った文" })));
    assert!(run.chatbox_until("打った文").is_some(), "the typed chat was not sent");
    release.send(()).unwrap();
    drop(release);

    let outcome = run.caption_of(mark, &item, "outcome");
    assert_eq!((outcome["outcome"].clone(), outcome["reason"].clone()), (json!("not_delivered"), json!("superseded")), "{outcome}");
    // The skip is in process.log too, without the text (RR-10, #1999). Every final that waited
    // behind the held one is skipped as well, so there can be more than one line.
    let log = run.process_log();
    let skipped: Vec<&str> =
        log.lines().filter(|line| line.contains("Chatbox: not sent because a later message went out first")).collect();
    assert!(!skipped.is_empty(), "{log}");
    assert!(skipped.iter().all(|line| line.contains(r#""source":"mic""#)), "{skipped:#?}");
    assert!(!log.contains("こんにちは"), "the text reached process.log");
    run.ui.stop();
}

#[test]
fn the_vocabulary_puts_right_what_the_model_wrote() {
    // #446: a reading the model wrote becomes its written form, in the captions and what goes out.
    let run = start(Platform::Linux, json!({}), true);
    let mut wanted = settings(&run.asr);
    wanted["vocabulary"] = json!({ "builtin": false, "terms": ["今日は=こんにちは"] });
    run.ui.ok("/set/data/realtime_asr_settings", Some(wanted));
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || !run.capture.opened().is_empty());
    run.capture.hear(Source::Mic, &[speech(2000)]);
    assert_eq!(run.caption(mark, "final")["text"], "今日は");
    assert_eq!(run.caption(mark, "translated")["original"]["message"], "今日は");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("今日は"));
    assert!(!run.process_log().contains("今日は"), "a term reached process.log");
    run.ui.stop();
}

#[test]
fn a_final_that_writes_the_vocabulary_hint_back_is_discarded() {
    // #1508: with nothing to hear, a model given the vocabulary as its prompt can write the hint
    // back ("VRChat用語: VRChat、VRC、…"). It is not shown as a caption, and nothing goes out.
    let run = start(Platform::Linux, json!({}), true);
    *run.asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("qwen3-asr", &["ja", "en"], true, &["prompt"])] });
    run.asr.behaviour.realtime_reads_prompt.store(true, Ordering::SeqCst);
    let mut wanted = settings(&run.asr);
    wanted["model"] = json!("qwen3-asr");
    run.ui.ok("/set/data/realtime_asr_settings", Some(wanted));
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || !run.capture.opened().is_empty());
    run.capture.hear(Source::Mic, &[speech(2000)]);
    let discarded = run.caption(mark, "discarded");
    assert_eq!(discarded["text"], "", "{discarded}");
    assert_eq!(run.chatbox_text(Duration::from_secs(1)), None, "the hint reached the chatbox");
    let captions = run.ui.on(mark, "/run/realtime_caption");
    assert!(captions.iter().all(|line| !line.to_string().contains("VRChat用語")), "the hint was shown: {captions:?}");
    assert!(captions.iter().all(|line| line["result"]["state"] != "final"), "{captions:?}");
    run.ui.stop();
}

#[test]
fn a_quiet_room_goes_to_the_server_as_silence_and_opens_no_utterance() {
    // #1508: audio under the floor is sent as silence, so a detection that opens an utterance on
    // any sound opens none on a quiet room, and the model is given nothing to write for it.
    let run = start(Platform::Linux, json!({}), true);
    // The fake's tone is at half the device's rate: at 16 kHz the rate conversions keep about a
    // quarter of it, enough to be heard and still under the floor (at 48 kHz they keep none).
    run.capture.set_format(Source::Mic, 16000, 1);
    run.asr.behaviour.realtime_hears_sound.store(true, Ordering::SeqCst);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || !run.capture.opened().is_empty());
    let before = run.asr.appends.load(Ordering::SeqCst);
    run.capture.hear(Source::Mic, &[Sound { level: 20, duration: Duration::from_millis(2000) }]);
    eventually("the quiet room was sent", || run.asr.appends.load(Ordering::SeqCst) >= before + 110);
    assert_eq!(run.chatbox_text(Duration::from_millis(500)), None, "an utterance opened on the quiet room");
    assert!(run.ui.on(mark, "/run/realtime_caption").is_empty());
    run.capture.hear(Source::Mic, &[speech(2000)]);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"), "speech still goes out");
    run.ui.stop();
}

#[test]
fn a_microphone_final_too_quiet_to_be_speech_is_shown_and_not_sent() {
    // #1516: a hum louder than silence but never 0.3 s as loud as the microphone threshold (300)
    // is recognised as words now and then. Its final is shown as not sent, with the reason, as the
    // energy listener drops such a phrase; speech after it goes out. The state reports the level.
    let run = start(Platform::Linux, json!({}), true);
    // The fake's tone is at half the device's rate: at 16 kHz the rate conversions keep about a
    // quarter of it (a hum of 600 arrives at about 150, speech of 3000 at about 780).
    run.capture.set_format(Source::Mic, 16000, 1);
    run.asr.behaviour.realtime_places.store(true, Ordering::SeqCst);
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["level"], Value::Null, "no level before a session");
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || !run.capture.opened().is_empty());
    run.capture.hear(Source::Mic, &[Sound { level: 600, duration: Duration::from_millis(1500) }]);
    eventually("the hum's level", || {
        run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["level"].as_u64().is_some_and(|level| (100..300).contains(&level))
    });
    let outcome = run.caption(mark, "outcome");
    assert_eq!((outcome["outcome"].clone(), outcome["reason"].clone()), (json!("not_delivered"), json!("quiet")), "{outcome}");
    assert_eq!(run.caption(mark, "final")["text"], "こんにちは", "the final is shown");
    assert_eq!(run.chatbox_text(Duration::from_millis(300)), None, "the hum's final reached the chatbox");
    run.capture.hear(Source::Mic, &[speech(2000)]);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"), "speech still goes out");
    run.ui.stop();
}

#[test]
fn faster_local_translation_is_opt_in_and_changing_it_never_starts_capture() {
    for (saved, expected) in [(json!({}), false), (json!({"MIC_FAST_TRANSLATION": true}), true)] {
        let run = start(Platform::Linux, saved, true);
        let read = || run.ui.ok("/get/data/mic_fast_translation", None);
        assert_eq!(read(), expected);
        assert_eq!(run.ui.ok("/set/enable/mic_fast_translation", None), true);
        assert_eq!(read(), true);
        assert_eq!(run.ui.ok("/set/disable/mic_fast_translation", None), false);
        assert_eq!(read(), false);
        assert!(run.capture.opened().is_empty());
        run.ui.stop();
    }
}

#[test]
fn a_microphone_final_waits_for_the_message_box_while_lines_are_checked_before_they_are_sent() {
    // #1622: while the user checks each line before it is sent, a microphone's final is shown and
    // settled as not delivered with the reason "held"; the screen puts it in the message box, and
    // nothing reaches the chatbox. A line the word filter takes is filtered as before. With the
    // setting off again, speech goes out.
    let run = start(Platform::Linux, json!({ "MIC_CONFIRM_BEFORE_SEND": true }), true);
    assert_eq!(run.ui.ok("/get/data/mic_confirm_before_send", None), true);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || !run.capture.opened().is_empty());
    run.capture.hear(Source::Mic, &[speech(2000)]);
    let outcome = run.caption(mark, "outcome");
    assert_eq!((outcome["outcome"].clone(), outcome["reason"].clone()), (json!("not_delivered"), json!("held")), "{outcome}");
    assert_eq!(run.caption(mark, "final")["text"], "こんにちは", "the final is shown");
    assert!(run.ui.on(mark, "/run/realtime_caption").iter().all(|l| l["result"]["state"] != "translated"), "a held final was processed");
    assert_eq!(run.chatbox_text(Duration::from_millis(300)), None, "a held final reached the chatbox");

    run.ui.ok("/set/data/mic_word_filter", Some(json!(["こんにちは"])));
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(2000)]);
    let outcome = run.caption(mark, "outcome");
    assert_eq!(outcome["reason"], "filtered", "{outcome}");

    run.ui.ok("/set/data/mic_word_filter", Some(json!([])));
    assert_eq!(run.ui.ok("/set/disable/mic_confirm_before_send", None), false);
    run.capture.hear(Source::Mic, &[speech(2000)]);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"), "speech goes out again");
    run.ui.stop();
}

#[test]
fn a_microphone_final_the_word_filter_took_as_it_arrived_stays_filtered_while_lines_are_checked() {
    // #1622: while lines are checked, whether a microphone's final waits in the message box or the
    // word filter takes it is decided once, as it arrives. One the filter took that waits behind
    // another final's translation stays filtered when the filter changes before its turn, and does
    // not go out unchecked.
    let providers = FakeProviders::start();
    let run = start_translating(&providers);
    let (_, _, release) = a_final_waiting_for_translation(&run, &providers);
    run.ui.ok("/set/data/mic_word_filter", Some(json!(["こんにちは"])));
    assert_eq!(run.ui.ok("/set/enable/mic_confirm_before_send", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(2000)]);
    let item = run.caption(mark, "final")["item_id"].as_str().unwrap().to_string();
    run.ui.ok("/set/data/mic_word_filter", Some(json!([])));
    release.send(()).unwrap();
    drop(release);

    let outcome = run.caption_of(mark, &item, "outcome");
    assert_eq!((outcome["outcome"].clone(), outcome["reason"].clone()), (json!("not_delivered"), json!("filtered")), "{outcome}");
    let told = run.ui.on(mark, "/run/word_filter");
    let told = &told.first().expect("the log was not told that the filter took it")["result"];
    let line = format!("{}:{item}", outcome["namespace"].as_str().unwrap());
    assert_eq!((told["source"].clone(), told["id"].clone(), told["text"].clone()), (json!("mic"), json!(line), json!("こんにちは")));
    run.ui.stop();
}

#[test]
fn the_chosen_silence_ends_utterances_with_at_most_half_of_it_as_padding() {
    // #556: a shorter silence gives the result sooner; left out, it is the default of 350 ms,
    // and a chosen one is kept, the former defaults of 400 ms and 500 ms too. The padding is at
    // most half the silence, so the server gives the utterance once the silence has lasted.
    for chosen in [None, Some(300), Some(400), Some(500)] {
        let run = start(Platform::Linux, json!({}), true);
        if let Some(ms) = chosen {
            let mut settings = run.ui.ok("/get/data/realtime_asr_settings", None);
            settings["silence_duration_ms"] = json!(ms);
            assert_eq!(run.ui.ok("/set/data/realtime_asr_settings", Some(settings))["silence_duration_ms"], ms);
        }
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        eventually("the session is configured", || !run.asr.turn_detection.lock().unwrap().is_empty());
        let sent = run.asr.turn_detection.lock().unwrap()[0].clone();
        let (silence, padding) = match chosen {
            Some(ms) => (ms, ms / 2),
            None => (350, 175),
        };
        assert_eq!(sent, json!({ "type": "server_vad", "silence_duration_ms": silence, "prefix_padding_ms": padding }));
        // Only a chosen silence is written; the default stays out of the file.
        run.ui.ok("/run/shutdown", None);
        assert_eq!(run.ui.saved()["REALTIME_ASR_SETTINGS"].get("silence_duration_ms"), chosen.map(|ms| json!(ms)).as_ref());
        run.ui.stop();
    }
}

#[test]
fn saved_silence_is_preserved_after_default_changes_to_350_ms() {
    // #556: moving the default from 400 ms to 350 ms leaves existing saved values untouched, and
    // clearing the field with null returns to the 350 ms default without writing it to disk.
    let start_with_saved_silence = |saved_ms: u64| {
        let asr = FakeAsr::start();
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
        capture.set_default(Source::Mic, Some("alsa.mic"));
        let mut realtime = settings(&asr);
        realtime["silence_duration_ms"] = json!(saved_ms);
        let saved = json!({ "REALTIME_ASR_SETTINGS": realtime });
        let services = Setup::default().services.with(|s| {
            s.transcription.capture = capture.factory();
        });
        let ui = Ui::with(Setup { saved: Some(saved), services, platform: Platform::Linux, ..Setup::default() });
        ui.ready();
        (ui, asr)
    };
    for saved_ms in [400u64, 500u64] {
        let (ui, asr) = start_with_saved_silence(saved_ms);
        assert_eq!(ui.ok("/get/data/realtime_asr_settings", None)["silence_duration_ms"], saved_ms);
        assert_eq!(ui.ok("/set/enable/transcription_send", None), true);
        eventually("the session uses the saved silence", || !asr.turn_detection.lock().unwrap().is_empty());
        assert_eq!(
            asr.turn_detection.lock().unwrap()[0],
            json!({ "type": "server_vad", "silence_duration_ms": saved_ms, "prefix_padding_ms": saved_ms / 2 })
        );
        ui.ok("/run/shutdown", None);
        assert_eq!(ui.saved()["REALTIME_ASR_SETTINGS"]["silence_duration_ms"], saved_ms);
        ui.stop();
    }
    // Clearing a saved 400 ms with null falls back to the 350 ms default and drops the field.
    let (ui, asr) = start_with_saved_silence(400);
    let mut current = ui.ok("/get/data/realtime_asr_settings", None);
    current["silence_duration_ms"] = Value::Null;
    assert!(ui.ok("/set/data/realtime_asr_settings", Some(current)).get("silence_duration_ms").is_none());
    assert_eq!(ui.ok("/set/enable/transcription_send", None), true);
    eventually("the session uses the new default after clearing", || !asr.turn_detection.lock().unwrap().is_empty());
    assert_eq!(
        asr.turn_detection.lock().unwrap()[0],
        json!({ "type": "server_vad", "silence_duration_ms": 350, "prefix_padding_ms": 175 })
    );
    ui.ok("/run/shutdown", None);
    assert!(ui.saved()["REALTIME_ASR_SETTINGS"].get("silence_duration_ms").is_none());
    ui.stop();
}

#[test]
fn the_chosen_speech_detection_threshold_is_sent_and_none_otherwise() {
    // #392: left out, no threshold is sent and the server's own applies; a chosen one is sent
    // and written. A change starts the sessions again, as the silence does.
    for chosen in [None, Some(0.3)] {
        let run = start(Platform::Linux, json!({}), true);
        if let Some(threshold) = chosen {
            let mut settings = run.ui.ok("/get/data/realtime_asr_settings", None);
            settings["vad_threshold"] = json!(threshold);
            assert_eq!(run.ui.ok("/set/data/realtime_asr_settings", Some(settings))["vad_threshold"], threshold);
        }
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        eventually("the session is configured", || !run.asr.turn_detection.lock().unwrap().is_empty());
        let sent = run.asr.turn_detection.lock().unwrap()[0].clone();
        assert_eq!(sent.get("threshold").and_then(Value::as_f64), chosen);
        run.ui.ok("/run/shutdown", None);
        assert_eq!(run.ui.saved()["REALTIME_ASR_SETTINGS"].get("vad_threshold").and_then(Value::as_f64), chosen);
        run.ui.stop();
    }
    let run = start(Platform::Linux, json!({}), true);
    let mut settings = run.ui.ok("/get/data/realtime_asr_settings", None);
    settings["vad_threshold"] = json!(1.5);
    assert_eq!(error_code(&run.ui.request("/set/data/realtime_asr_settings", Some(settings))), "realtime_settings_invalid");
    run.ui.stop();
}

/// The objects realtime recognition's requests take (#1476): its settings, the source a request
/// names and the main switches' requests. What each is answered, refused with and saved as; the
/// answers and the saved value are compared as text, so the order of the fields counts too.
#[test]
fn the_realtime_requests_are_answered_and_saved_field_by_field() {
    // Linux, where the main switches run realtime recognition.
    let run = start(Platform::Linux, json!({}), true);
    let send = |endpoint: &str, data: Option<Value>| {
        let answer = run.ui.request(endpoint, data);
        (answer["status"].as_u64().unwrap_or_default(), answer["result"].to_string())
    };
    let taken = |result: &str| (200, result.to_string());
    let base = run.asr.base();

    // The settings take a change (AR-07): a field it leaves out keeps the saved value, a row's
    // field too, and the fields take the settings' order. `start_server`, which the versions
    // before #1396 saved, is read for its shape and left out; a null silence, threshold or
    // vocabulary takes its default. An unknown or misplaced field, or one of the wrong type or out
    // of its range, refuses the object.
    let settings_endpoint = "/set/data/realtime_asr_settings";
    let every = json!({
        "speaker": {
            "follow_devices": true, "endpoint": { "serial": "101", "name": "alsa.out", "media_class": "Audio/Sink", "cookie": "7" },
            "language": "en", "follow_default": false,
        },
        "vad_threshold": 0.3, "silence_duration_ms": 600,
        "vocabulary": { "terms": ["猫=ねこ", "猫=ねこ"], "builtin": false },
        "mic": { "language": "ja-JP" },
        "model": "haas-ja", "base_url": base, "start_server": false, "server": "external", "version": 1,
    });
    let changed = format!(
        r#"{{"version":1,"server":"external","base_url":"{base}","model":"haas-ja","vocabulary":{{"builtin":false,"terms":["猫=ねこ"]}},"silence_duration_ms":600,"vad_threshold":0.3,"mic":{{"language":"ja-JP","endpoint":null,"follow_default":true}},"speaker":{{"language":"en","endpoint":{{"cookie":"7","serial":"101","name":"alsa.out","media_class":"Audio/Sink"}},"follow_default":false,"follow_devices":true}}}}"#
    );
    assert_eq!(send(settings_endpoint, Some(every)), taken(&changed));
    let cleared = format!(
        r#"{{"version":1,"server":"external","base_url":"{base}","model":"haas-ja","vocabulary":{{"builtin":true,"terms":[]}},"mic":{{"language":"ja-JP","endpoint":null,"follow_default":true}},"speaker":{{"language":"en","endpoint":{{"cookie":"7","serial":"101","name":"alsa.out","media_class":"Audio/Sink"}},"follow_default":false,"follow_devices":true}}}}"#
    );
    let nulls = json!({ "base_url": base, "silence_duration_ms": null, "vad_threshold": null, "vocabulary": null });
    assert_eq!(send(settings_endpoint, Some(nulls)), taken(&cleared));
    let settings_refused = (400, r#"{"error_code":"realtime_settings_invalid"}"#.to_string());
    let with = |name: &str, value: Value| json!({ "base_url": base, name: value });
    for bad in [
        None,
        Some(json!("external")),
        Some(json!([])),
        Some(json!({ "running": true })),
        Some(json!({ "version": 2 })),
        Some(json!({ "version": 1.0 })),
        Some(json!({ "version": "1" })),
        Some(json!({ "server": "cloud" })),
        Some(json!({ "server": null })),
        Some(json!({ "start_server": "yes" })),
        Some(json!({ "base_url": 8080 })),
        Some(json!({ "base_url": "http://example.invalid:8080" })),
        Some(json!({ "base_url": "http://100.64.0.1:8080" })),
        Some(with("model", json!(5))),
        Some(with("model", json!("a\nb"))),
        Some(with("vocabulary", json!([]))),
        Some(with("vocabulary", json!({ "builtin": "yes" }))),
        Some(with("silence_duration_ms", json!(99))),
        Some(with("silence_duration_ms", json!(600.0))),
        Some(with("vad_threshold", json!(1.5))),
        Some(with("vad_threshold", json!("0.3"))),
        Some(with("listening", json!({}))),
        Some(with("mic", json!(null))),
        Some(with("mic", json!({ "device": "USB Mic" }))),
        Some(with("mic", json!({ "follow_default": "yes" }))),
        Some(with("mic", json!({ "follow_devices": 1 }))),
        Some(with("mic", json!({ "language": "Japanese" }))),
        Some(with("mic", json!({ "endpoint": { "cookie": "7" } }))),
        Some(with("speaker", json!({ "endpoint": { "cookie": "7", "serial": "101", "name": "alsa.out", "media_class": "Audio/Source" } }))),
    ] {
        assert_eq!(send(settings_endpoint, bad.clone()), settings_refused, "{bad:?}");
    }
    assert_eq!(send("/get/data/realtime_asr_settings", None), taken(&cleared), "a refused object changes nothing");
    let saved = format!(
        r#"{{"version":1,"server":"external","base_url":"{base}","model":"haas-ja","vocabulary":{{"builtin":true,"terms":["猫=ねこ"]}},"mic":{{"language":"ja","endpoint":null,"follow_default":true}},"speaker":{{"language":"ja","endpoint":null,"follow_default":true}}}}"#
    );
    assert_eq!(send(settings_endpoint, Some(settings(&run.asr))), taken(&saved));

    // The source a request names: `{"source": "mic"}` or `{"source": "speaker"}`, whose other
    // fields are not read. Anything else is refused, except by the models' list, which answers
    // with Mic input's server for a request that names no source.
    let source_refused = (400, r#"{"error_code":"realtime_source_invalid"}"#.to_string());
    let start_refused = (400, r#"{"error_code":"realtime_start_invalid"}"#.to_string());
    let mic = json!({ "source": "mic" });
    let speaker = json!({ "source": "speaker", "other": 1 });
    let mic_endpoints = r#"{"source":"mic","endpoints":[{"endpoint":{"cookie":"7","serial":"100","name":"alsa.mic","media_class":"Audio/Source"},"label":"USB Mic"}],"error_code":null}"#;
    let speaker_endpoints = r#"{"source":"speaker","endpoints":[{"endpoint":{"cookie":"7","serial":"101","name":"alsa.out","media_class":"Audio/Sink"},"label":"Speakers"}],"error_code":null}"#;
    assert_eq!(send("/get/data/realtime_asr_endpoints", Some(mic.clone())), taken(mic_endpoints));
    assert_eq!(send("/get/data/realtime_asr_endpoints", Some(speaker.clone())), taken(speaker_endpoints));
    let models = format!(
        r#"{{"server":"external","configured_url":"{base}","base_url":"{base}","server_generation":null,"models":[{{"id":"haas-ja","languages":["ja"],"accepts_language":true,"detects_language":false,"options":["keywords","language"]}}],"error_code":null}}"#
    );
    let unnamed = [None, Some(json!("speaker")), Some(json!([])), Some(json!({})), Some(json!({ "source": null }))];
    for asked in [Some(mic.clone()), Some(speaker.clone())].iter().chain(&unnamed) {
        assert_eq!(send("/get/data/realtime_asr_models", asked.clone()), taken(&models), "{asked:?}");
    }
    let misnamed = [
        Some(json!({ "source": "Mic" })),
        Some(json!({ "source": "both" })),
        Some(json!({ "source": "" })),
        Some(json!({ "source": 1 })),
        Some(json!({ "source": ["mic"] })),
    ];
    for bad in unnamed.iter().chain(&misnamed) {
        assert_eq!(send("/get/data/realtime_asr_endpoints", bad.clone()), source_refused, "{bad:?}");
        assert_eq!(send("/run/stop_realtime_asr", bad.clone()), source_refused, "{bad:?}");
        assert_eq!(send("/run/start_realtime_asr", bad.clone()), start_refused, "{bad:?}");
    }
    for bad in &misnamed {
        assert_eq!(send("/get/data/realtime_asr_models", bad.clone()), source_refused, "{bad:?}");
    }
    // A start's generation is the one the queue stamps (`_realtime_generation`), whatever the
    // request held.
    let requested = |endpoint: &str, data: Value, source: &str| {
        let answer = run.ui.request(endpoint, Some(data));
        (answer["status"].as_u64().unwrap_or_default(), answer["result"][source]["requested"].clone())
    };
    assert_eq!(requested("/run/start_realtime_asr", json!({ "source": "mic", "_realtime_generation": "x" }), "mic"), (200, json!(true)));
    assert_eq!(requested("/run/stop_realtime_asr", json!({ "source": "mic", "other": 1 }), "mic"), (200, json!(false)));
    assert_eq!(requested("/run/start_realtime_asr", json!({ "source": "speaker", "_realtime_generation": 999 }), "speaker"), (200, json!(true)));
    assert_eq!(requested("/run/stop_realtime_asr", json!({ "source": "speaker" }), "speaker"), (200, json!(false)));

    // The main switches: whatever else a request holds, an ON starts its source and an OFF stops
    // it, and an ON's generation is the queue's. What Settings' pause and resume do is in
    // `realtime_servers.rs`.
    for data in [
        None,
        Some(json!("settings_resume")),
        Some(json!([])),
        Some(json!({ "reason": "settings_resume" })),
        Some(json!({ "reason": 1 })),
        Some(json!({ "_realtime_generation": "x" })),
        Some(json!({ "_realtime_generation": 999, "other": 1 })),
    ] {
        assert_eq!(send("/set/enable/transcription_send", data.clone()), taken("true"), "{data:?}");
        assert_eq!(send("/set/disable/transcription_send", data.clone()), taken("false"), "{data:?}");
    }
    assert_eq!(send("/set/disable/transcription_receive", Some(json!({ "reason": "settings_pause" }))), taken("false"));
    assert_eq!(send("/set/enable/transcription_receive", Some(json!({ "reason": "settings_resume" }))), taken("true"));
    assert_eq!(send("/set/disable/transcription_receive", None), taken("false"));

    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["REALTIME_ASR_SETTINGS"].to_string(), saved);
    run.ui.stop();
}

#[test]
fn a_saved_google_engine_leaves_realtime_recognition_as_it_was() {
    // Linux with a config.json that chose the retired Google engine alongside working external
    // realtime ASR settings: the retired engine is dropped and Option A backfills SpeechCpp at
    // load time so the main switch keeps streaming.
    let run = start(Platform::Linux, json!({ "SELECTED_TRANSCRIPTION_ENGINE": "Google", "LOCAL_ASR_MIGRATION": 2 }), true);
    assert_eq!(run.ui.ok("/get/data/selected_transcription_engine", None), json!("SpeechCpp"));
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.opened() == vec![(Source::Mic, "alsa.mic".to_string())]);
    run.capture.hear(Source::Mic, &[speech(2000)]);
    let own = run.caption(mark, "final");
    assert_eq!((&own["text"], &own["desktop_caption"]), (&json!("こんにちは"), &json!(false)));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    run.ui.ok("/set/disable/transcription_send", None);
    run.ui.stop();
}

#[test]
fn the_settings_page_starts_and_stops_a_session_beside_the_recorder() {
    // Windows with a cloud engine: the main switches run the recorder.
    let run = start(Platform::Windows, json!({ "SELECTED_TRANSCRIPTION_ENGINE": "Groq_Whisper" }), true);
    assert_eq!(run.ui.ok("/get/data/selected_transcription_engine", None), "Groq_Whisper");
    let answer = run.ui.request("/run/start_realtime_asr", Some(json!({ "source": "both" })));
    assert_eq!((answer["status"].clone(), answer["result"].clone()), (json!(400), json!({ "error_code": "realtime_start_invalid" })));

    let mark = run.ui.lines().len();
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    assert_eq!(state["speaker"]["requested"], true);
    // The recorder of that source stops, and its switches show it.
    assert_eq!(run.ui.on(mark, "/set/disable/check_speaker_threshold")[0]["result"], false);
    assert_eq!(run.ui.on(mark, "/set/disable/transcription_receive")[0]["result"], false);
    let answer = run.ui.request("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    assert_eq!((answer["status"].clone(), answer["result"]["error_code"].clone()), (json!(409), json!("realtime_already_started")));

    run.capture.hear(Source::Speaker, &[speech(2000)]);
    let heard = run.caption(mark, "final");
    // The built-in workflow leads what is heard to the captions, and not the microphone.
    assert_eq!((&heard["source"], &heard["desktop_caption"]), (&json!("speaker"), &json!(true)));
    assert_eq!(run.caption(mark, "outcome")["outcome"], "delivered");
    // Its times are told before its outcome, from when it arrived.
    let traces = run.ui.on(mark, "/run/io_trace");
    let trace = &traces.last().expect("the final's times")["result"];
    let final_ = run.caption(mark, "final");
    assert_eq!(trace["id"], format!("{}:{}", final_["namespace"].as_str().unwrap(), final_["item_id"].as_str().unwrap()));
    assert_eq!((trace["input"].as_str(), trace["origin"].as_str()), (Some("speaker"), Some("final")));
    assert!(trace["stages"]["wait"].is_u64() && trace["stages"].get("recognition").is_none(), "{trace}");
    // The other party's speech never goes to the chatbox.
    assert_eq!(trace["outputs"], json!({}), "{trace}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());

    let state = run.ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    assert_eq!(state["speaker"]["requested"], false);
    eventually("the capture stopped", || run.capture.running(Source::Speaker) == 0);
    // A new start after a stop is a new generation.
    let generation = run.ui.ok("/get/data/realtime_asr_state", None)["speaker"]["generation"].as_u64().unwrap();
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    assert!(state["speaker"]["generation"].as_u64().unwrap() > generation);
    run.ui.stop();
}

#[test]
fn the_settings_page_start_answers_what_the_server_lacks_before_any_session_starts() {
    // Decision 81: the start lists the server's models before it places a session, so what
    // the session's own list request found (and failed it with after the start) is the start's
    // answer now.
    let run = start(Platform::Windows, json!({ "SELECTED_TRANSCRIPTION_ENGINE": "Groq_Whisper" }), true);
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut value = settings(&run.asr);
        change(&mut value);
        run.ui.ok("/set/data/realtime_asr_settings", Some(value));
        let before = run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["generation"].clone();
        let answer = run.ui.request("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
        let state = run.ui.ok("/get/data/realtime_asr_state", None);
        assert_eq!((state["mic"]["generation"].clone(), state["mic"]["requested"].clone()), (before, json!(false)), "{answer}");
        (answer["status"].as_u64().unwrap_or(0), answer["result"]["error_code"].as_str().unwrap_or("").to_string())
    };
    assert_eq!(refused(&|s| s["model"] = json!("other-model")), (409, "realtime_model_unavailable".into()));
    assert_eq!(refused(&|s| s["mic"]["language"] = json!("en")), (409, "realtime_language_unsupported".into()));
    assert_eq!(refused(&|s| s["model"] = json!("")), (400, "realtime_model_invalid".into()));
    let gone = format!("http://127.0.0.1:{}", common::net::free_port());
    assert_eq!(refused(&|s| s["base_url"] = json!(gone)), (409, "realtime_models_unavailable".into()));
    assert!(run.capture.opened().is_empty(), "no device was opened");
    assert_eq!(run.asr.requested("GET /v1/realtime"), 0, "no session connected");

    // With what the server lists, the session starts on that list alone.
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings(&run.asr)));
    let listed = run.asr.requested("GET /v1/models");
    assert_eq!(run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })))["mic"]["requested"], true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.asr.requested("GET /v1/models"), listed + 1);
    run.ui.stop();
}

// #1302: changing the captions' server stops them. A stopping session is no longer reported as
// asked to run, and the core sends no word of its end: the UI polls while one is stopping, and
// this is what it waits for, the session closed.
#[test]
fn a_settings_change_that_stops_the_captions_ends_with_them_closed() {
    let run = start(Platform::Linux, json!({}), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    let mut value = settings(&run.asr);
    value["server"] = json!("bundled");
    run.ui.ok("/set/data/realtime_asr_settings", Some(value));
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], false);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    eventually("the session closed", || run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["state"] == "closed");
    run.ui.stop();
}

#[test]
fn leaving_the_local_engine_stops_its_realtime_session() {
    // #394: on Windows the local engine listens through realtime recognition; choosing a cloud
    // engine stopped nothing, and the switch then turned off the recorder instead.
    let run = start(Platform::Windows, json!({ "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp" }), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/data/selected_transcription_engine", Some(json!("Groq_Whisper"))), "Groq_Whisper");
    assert_eq!(run.ui.wait_endpoint(mark, "/set/disable/transcription_send")["result"], false);
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], false);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    // The session's own end comes after the capture stops and may still tell the UI about the
    // captions it drops (#861): only what the microphone says after the session closed counts.
    eventually("the session closed", || {
        let state = run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["state"].clone();
        state == "closed" || state == "idle"
    });
    let heard = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(2000)]);
    std::thread::sleep(Duration::from_millis(500));
    assert!(run.ui.on(heard, "/run/realtime_caption").is_empty(), "no caption after the engine changed");
    run.ui.stop();
}

// #1298: Listening turned on with "auto" on a model that cannot tell the language is refused with
// the model's languages, as Mic input is, so the switch's dialog can offer them and a model that
// tells the language (#1225, #1242). The dialog's buttons are covered in
// `RecognitionFixController.test.ts`.
#[test]
fn listening_on_auto_is_refused_with_the_models_languages() {
    let run = start(Platform::Linux, json!({}), true);
    let mut value = settings(&run.asr);
    value["speaker"]["language"] = json!("auto");
    value["speaker"]["follow_preset"] = json!(false);
    run.ui.ok("/set/data/realtime_asr_settings", Some(value));
    let endpoint = "/set/enable/transcription_receive";
    let mark = run.ui.send(endpoint, None);
    let answer = run.ui.wait_from(mark, "the answer", |l| l["endpoint"] == endpoint);
    assert_eq!(error_code(&answer), "TRANSCRIPTION_RECEIVE_NOT_READY", "{answer}");
    assert_eq!(answer["result"]["details"], json!({ "reason": "realtime_language_auto_unsupported", "languages": ["ja"] }));
}

#[test]
fn the_captions_listen_to_the_device_pages_microphone_unless_overridden() {
    // #1510: one microphone choice. The Device page chose the headset (Auto Select off), so the
    // captions open the headset's endpoint, found under its name, as the recorder would open it.
    let fake = FakeAudio::with(windows(&[("USB Mic", "{u}"), ("Headset Mic", "{h}"), ("Desk Mic", "{d}")], Some("{u}"), &[], None));
    let saved = json!({ "AUTO_MIC_SELECT": false, "SELECTED_MIC_HOST": "Windows WASAPI", "SELECTED_MIC_DEVICE": "Headset Mic",
        "SELECTED_MIC_DEVICE_ID": "mic:Windows WASAPI:{h}" });
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    run.capture.add_endpoint(Source::Mic, "alsa.headset", "Headset Mic");
    let switch = |on: bool| {
        let endpoint = if on { "/set/enable/transcription_send" } else { "/set/disable/transcription_send" };
        let mark = run.ui.send(endpoint, None);
        run.ui.wait_from(mark, "the answer", |l| l["endpoint"] == endpoint)
    };
    let first = switch(true);
    assert_eq!(first["result"], true, "{first}");
    eventually("the headset opened", || run.capture.opened() == vec![(Source::Mic, "alsa.headset".to_string())]);
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["device"], "Headset Mic");

    // ★2 (b) of PR #1671: choosing another microphone while the captions run starts them again on
    // it, and the switch stays on meanwhile.
    let mark = run.ui.lines().len();
    run.ui.ok("/set/data/selected_mic_device", Some(json!("USB Mic")));
    eventually("the captions moved to the USB microphone", || {
        run.capture.opened().last() == Some(&(Source::Mic, "alsa.mic".to_string())) && run.capture.running(Source::Mic) == 1
    });
    eventually("the state names it", || run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["device"] == "USB Mic");
    assert!(run.ui.on(mark, "/set/disable/transcription_send").is_empty(), "the switch stayed on");
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], true);
    // One it cannot find among its inputs stops the captions and says why on the switch.
    let mark = run.ui.lines().len();
    run.ui.ok("/set/data/selected_mic_device", Some(json!("Desk Mic")));
    let told = run.ui.wait_from(mark, "the switch told why it stopped", |l| {
        l["endpoint"] == "/set/enable/transcription_send" && l["result"]["details"]["reason"] == "realtime_device_missing"
    });
    assert_eq!(error_code(&told), "TRANSCRIPTION_SEND_NOT_READY", "{told}");
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);

    // Started again on it, the row is still refused, not guessed.
    let answer = switch(true);
    assert_eq!(error_code(&answer), "TRANSCRIPTION_SEND_NOT_READY", "{answer}");
    assert_eq!(answer["result"]["details"]["reason"], "realtime_device_missing");

    // An override in "Realtime captions" wins: the system default here.
    let mut value = run.ui.ok("/get/data/realtime_asr_settings", None);
    value["mic"]["follow_devices"] = json!(false);
    value["mic"]["follow_default"] = json!(true);
    let written = run.ui.ok("/set/data/realtime_asr_settings", Some(value));
    assert_eq!(written["mic"]["follow_devices"], false, "{written}");
    let overridden = switch(true);
    assert_eq!(overridden["result"], true, "{overridden}");
    eventually("the default opened", || run.capture.opened().last() == Some(&(Source::Mic, "alsa.mic".to_string())));
    switch(false);
    run.ui.stop();
}

#[test]
fn a_switch_turned_off_during_a_restart_goes_off_without_a_reason() {
    // ★1 (a) of PR #1702: the captions start again on another microphone (#1510), and the user
    // turns the switch off while that start waits for the model list. The stop made the start
    // stale, which is no failure: the switch goes off as asked, with no `realtime_stale_start`
    // error after it.
    let fake = FakeAudio::with(windows(&[("USB Mic", "{u}"), ("Headset Mic", "{h}")], Some("{u}"), &[], None));
    let saved = json!({ "AUTO_MIC_SELECT": false, "SELECTED_MIC_HOST": "Windows WASAPI", "SELECTED_MIC_DEVICE": "Headset Mic",
        "SELECTED_MIC_DEVICE_ID": "mic:Windows WASAPI:{h}" });
    // The held list ends with the stop, not with its own wait.
    let limits = RealtimeLimits { models: Duration::from_secs(10), ..RealtimeLimits::default() };
    let run = start_changed(Platform::Linux, saved, true, None, None, limits, |s| s.audio = fake.platform());
    run.capture.add_endpoint(Source::Mic, "alsa.headset", "Headset Mic");
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the headset opened", || run.capture.opened() == vec![(Source::Mic, "alsa.headset".to_string())]);

    run.asr.behaviour.models_silent.store(true, Ordering::SeqCst);
    let listed = run.asr.requested("GET /v1/models");
    run.ui.ok("/set/data/selected_mic_device", Some(json!("USB Mic")));
    eventually("the restart asks for the models", || run.asr.requested("GET /v1/models") == listed + 1);
    let off = run.ui.send("/set/disable/transcription_send", None);
    // The answer to the request, and the restart's own word once its start has ended, in either
    // order.
    let told = |run: &Run| {
        let lines = run.ui.lines();
        let switch = |l: &&Value| matches!(l["endpoint"].as_str(), Some("/set/enable/transcription_send" | "/set/disable/transcription_send"));
        lines.iter().skip(off).filter(switch).cloned().collect::<Vec<_>>()
    };
    eventually_or("the switch was told twice", || told(&run).len() >= 2, || format!("{:#?}", told(&run)));
    let off = json!({ "endpoint": "/set/disable/transcription_send", "status": 200, "result": false });
    let told: Vec<Value> = told(&run)
        .into_iter()
        .map(|l| json!({ "endpoint": l["endpoint"], "status": l["status"], "result": l["result"] }))
        .collect();
    assert_eq!(told, vec![off.clone(), off], "the switch went off with no reason");
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], false);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.capture.opened().len(), 1, "the stale start opened no device");
    run.ui.stop();
}

#[test]
fn a_switch_says_what_is_missing() {
    let run = start(Platform::Linux, json!({}), true);
    let details = |run: &Run| {
        let mark = run.ui.send("/set/enable/transcription_send", None);
        let answer = run.ui.wait_from(mark, "the answer", |l| l["endpoint"] == "/set/enable/transcription_send");
        assert_eq!(error_code(&answer), "TRANSCRIPTION_SEND_NOT_READY", "{answer}");
        assert_eq!(answer["result"]["data"], false);
        answer["result"]["details"].clone()
    };
    let not_ready = |run: &Run| {
        let details = details(run);
        // Only a language the model does not take comes with the model's languages (#1225).
        assert!(details.get("languages").is_none(), "{details}");
        details["reason"].as_str().unwrap_or_default().to_string()
    };
    let set = |run: &Run, change: &dyn Fn(&mut Value)| {
        let mut value = settings(&run.asr);
        change(&mut value);
        run.ui.ok("/set/data/realtime_asr_settings", Some(value));
    };
    set(&run, &|s| s["model"] = json!(""));
    assert_eq!(not_ready(&run), "realtime_model_required");
    set(&run, &|s| s["model"] = json!("other-model"));
    assert_eq!(not_ready(&run), "realtime_model_unavailable");
    // A language the model does not take: the answer lists the ones it does, so the switch can
    // offer them (#1225).
    set(&run, &|s| s["mic"]["language"] = json!("en"));
    assert_eq!(details(&run), json!({ "reason": "realtime_language_unsupported", "languages": ["ja"] }));
    set(&run, &|s| s["mic"]["language"] = json!("auto"));
    assert_eq!(details(&run), json!({ "reason": "realtime_language_auto_unsupported", "languages": ["ja"] }));
    // An override that chose no input (#1510): without follow_devices off, a source with no device
    // pinned follows the Device page instead.
    set(&run, &|s| {
        s["mic"]["follow_default"] = json!(false);
        s["mic"]["follow_devices"] = json!(false);
    });
    assert_eq!(not_ready(&run), "realtime_endpoint_required");
    set(&run, &|s| s["server"] = json!("bundled"));
    // Stopped, and the server needs its model files first.
    assert_eq!(not_ready(&run), "realtime_asr_model_missing");
    // A choice not to start the server, saved by an earlier version, is left out (#1396): the
    // switch starts it all the same, and needs its model files first.
    set(&run, &|s| {
        s["server"] = json!("bundled");
        s["start_server"] = json!(false);
    });
    assert_eq!(not_ready(&run), "realtime_asr_model_missing");
    assert!(run.ui.ok("/get/data/realtime_asr_settings", None).get("start_server").is_none());
    run.capture.set_default(Source::Mic, None);
    set(&run, &|_| {});
    assert_eq!(not_ready(&run), "realtime_default_endpoint_missing");
    assert!(run.capture.opened().is_empty(), "no device was opened for a switch that was not ready");

    // A model that detects languages takes "auto".
    *run.asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("qwen3-asr", &["ja", "en"], true, &["prompt"])] });
    run.capture.set_default(Source::Mic, Some("alsa.mic"));
    set(&run, &|s| {
        s["model"] = json!("qwen3-asr");
        s["mic"]["language"] = json!("auto");
    });
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.ui.stop();
}

#[test]
fn a_session_the_server_refuses_ends_and_the_switch_says_so() {
    let run = start(Platform::Linux, json!({}), true);
    run.asr.behaviour.realtime_refuse.store(503, Ordering::SeqCst);
    let mark = run.ui.send("/set/enable/transcription_receive", None);
    let failed = run.ui.wait_from(mark, "the failure", |l| l["endpoint"] == "/set/enable/transcription_receive" && l["status"] == 400);
    assert_eq!(error_code(&failed), "TRANSCRIPTION_RECEIVE_NOT_READY");
    assert_eq!(failed["result"]["details"]["reason"], "realtime_session_failed");
    eventually("the state shows the failure", || {
        let state = run.ui.ok("/get/data/realtime_asr_state", None);
        state["speaker"]["error_code"] == "realtime_session_failed" && state["speaker"]["requested"] == false
    });
    assert_eq!(run.capture.running(Source::Speaker), 0);
    run.ui.stop();
}

/// Turns the microphone on and waits for the failure the switch tells; gives its reason.
fn switch_failure(run: &Run, mark: usize) -> String {
    let failed = run.ui.wait_from(mark, "the failure", |l| l["endpoint"] == "/set/enable/transcription_send" && l["status"] == 400);
    assert_eq!(error_code(&failed), "TRANSCRIPTION_SEND_NOT_READY", "{failed}");
    failed["result"]["details"]["reason"].as_str().unwrap_or_default().to_string()
}

#[test]
fn a_session_the_server_sets_up_otherwise_ends_before_it_opens_the_device() {
    // Decision 81 (`_check_config`): a `session.updated` that is not what was asked for
    // (another model here) ends the session as `configuration_rejected`, before the capture.
    let run = start(Platform::Linux, json!({}), true);
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::OtherModel;
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(switch_failure(&run, mark), "realtime_session_failed");
    assert_eq!(run.asr.turn_detection.lock().unwrap().len(), 1, "the session asked for its settings");
    assert!(run.capture.opened().is_empty(), "the device was opened for a session set up otherwise");
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], false);
    run.ui.stop();
}

#[test]
fn an_utterance_the_server_never_finishes_ends_the_session_after_its_limit() {
    // Decision 81: the first result may take 120 s (a GPU builds its kernels) and each later one
    // 15 s; shortened here. The limit is counted from the utterance's start.
    let limits = |first: u64, later: u64| RealtimeLimits {
        session: astarot_transcription::realtime::Limits {
            first_result: Duration::from_millis(first),
            pending: Duration::from_millis(later),
            ..Default::default()
        },
        ..RealtimeLimits::default()
    };
    // The first utterance never finishes: the first limit, not the later one.
    let run = start_with(Platform::Linux, json!({}), true, None, None, limits(1000, 30_000));
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(0);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.caption(mark, "partial");
    let began = Instant::now();
    assert_eq!(switch_failure(&run, mark), "realtime_asr_timeout");
    let waited = began.elapsed();
    assert!(waited >= Duration::from_millis(800) && waited < Duration::from_secs(5), "{waited:?}");
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    run.ui.stop();

    // After a first result, an utterance that never finishes gets the later limit.
    let run = start_with(Platform::Linux, json!({}), true, None, None, limits(30_000, 1000));
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(1);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let first = run.caption(mark, "final")["item_id"].clone();
    let second = run.ui.wait_from(mark, "the second utterance", |l| {
        l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "partial" && l["result"]["item_id"] != first
    });
    let began = Instant::now();
    assert_eq!(switch_failure(&run, mark), "realtime_asr_timeout", "{second}");
    let waited = began.elapsed();
    assert!(waited >= Duration::from_millis(800) && waited < Duration::from_secs(5), "{waited:?}");
    run.ui.stop();
}

#[test]
fn a_connection_that_breaks_or_an_event_too_large_ends_the_session() {
    // Decision 81: a server that goes away without closing the WebSocket, or sends an event over
    // 1 MiB, ends the session, and the switch says so.
    for fault in [RealtimeFault::Drop, RealtimeFault::Oversized] {
        let run = start(Platform::Linux, json!({}), true);
        *run.asr.behaviour.realtime_fault.lock().unwrap() = fault;
        let mark = run.ui.send("/set/enable/transcription_send", None);
        assert_eq!(switch_failure(&run, mark), "realtime_session_failed", "{fault:?}");
        eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
        assert!(run.asr.appends.load(Ordering::SeqCst) >= 1, "{fault:?}: no audio reached the server");
        let state = run.ui.ok("/get/data/realtime_asr_state", None);
        assert_eq!((state["mic"]["requested"].clone(), state["mic"]["error_code"].clone()), (json!(false), json!("realtime_session_failed")));
        run.ui.stop();
    }
}

#[test]
fn audio_that_reaches_recognition_too_late_ends_the_session_as_this_pcs_delay() {
    // Audio older than 250 ms ends the session, as before. The switch used to say to check the
    // server, which had nothing to do with it.
    let run = start(Platform::Linux, json!({}), true);
    run.capture.set_captured_ago(Source::Mic, Some(Duration::from_millis(400)));
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(switch_failure(&run, mark), "realtime_audio_late");
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!((state["mic"]["requested"].clone(), state["mic"]["error_code"].clone()), (json!(false), json!("realtime_audio_late")));
    run.ui.stop();
}

#[test]
fn a_microphone_that_stops_delivering_ends_its_session_and_the_switch_says_so() {
    // [`capture_windows.py`]: no audio 2 s after the last, or 5 s after the open, is a stopped
    // microphone; the user is told instead of seeing no captions.
    //
    // [`capture_windows.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py
    let run = start(Platform::Linux, json!({}), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    // Audio has reached the server: what follows is the 2 s rule, not the 5 s one of a
    // microphone that never delivered (a busy test run may open it late).
    eventually("audio reached the server", || run.asr.appends.load(Ordering::SeqCst) > 0);
    let mark = run.ui.lines().len();
    run.capture.stall(Source::Mic, true);
    let stopped = std::time::Instant::now();
    let failed = run.ui.wait_from(mark, "the failure", |l| l["endpoint"] == "/set/enable/transcription_send" && l["status"] == 400);
    assert_eq!((error_code(&failed), failed["result"]["details"]["reason"].clone()), ("TRANSCRIPTION_SEND_NOT_READY", json!("realtime_capture_failed")));
    let waited = stopped.elapsed();
    assert!(waited >= Duration::from_millis(1900) && waited < Duration::from_secs(5), "{waited:?}");
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);

    // One that never delivers is given 5 s from the open. It never started, which is told apart
    // from a device that went away (#1300).
    let mark = run.ui.lines().len();
    let opened = std::time::Instant::now();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let failed = run.ui.wait_from(mark, "the failure", |l| l["endpoint"] == "/set/enable/transcription_send" && l["status"] == 400);
    assert_eq!(failed["result"]["details"]["reason"], "asr_capture_start_timeout");
    assert!(opened.elapsed() >= Duration::from_millis(4900), "{:?}", opened.elapsed());

    // The speaker's loopback delivers nothing while nothing plays: that is not a failure.
    run.capture.stall(Source::Speaker, true);
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["speaker"]["requested"], true);
    run.ui.stop();
}

// #1300: Windows holds a microphone's open until its permission question is answered, and refuses
// the microphone when the question was left unanswered. The switch says so by the capture's own
// codes, whose words name the question and the privacy setting, not as a device that went away.
// #1300 (decided on 2026-11-28): while Windows holds a microphone's open for its permission question
// on the desktop, the captions' state says so once the open has run 3 s, so the screens can tell a
// user in VR to look at the desktop. It goes once the open returns.
#[test]
fn a_microphone_whose_open_waits_is_reported_as_waiting() {
    let run = start(Platform::Linux, json!({}), true);
    run.capture.hold("alsa.mic");
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mic = || run.ui.ok("/get/data/realtime_asr_state", None)["mic"].clone();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!((mic()["state"].clone(), mic()["capture_waiting"].clone()), (json!("starting"), json!(false)), "not before 3 s");
    eventually("the open is reported as waiting", || mic()["capture_waiting"] == true);
    run.capture.let_go("alsa.mic");
    eventually("the captions run", || mic()["state"] == "ready");
    assert_eq!(mic()["capture_waiting"], false);
    run.ui.stop();
}

#[test]
fn a_microphone_windows_holds_or_refuses_is_told_as_such() {
    // The reason Mic input's switch gives when its microphone's open fails with `code`, as
    // WASAPI fails it: a code of the audio route's table.
    let reason = |code: astarot_audio_routing::Code| {
        let run = start(Platform::Linux, json!({}), true);
        run.capture.refuse_with("alsa.mic", astarot_audio_routing::Error::new(code));
        let mark = run.ui.lines().len();
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        let failed = run.ui.wait_from(mark, "the failure", |l| l["endpoint"] == "/set/enable/transcription_send" && l["status"] == 400);
        assert_eq!(error_code(&failed), "TRANSCRIPTION_SEND_NOT_READY", "{failed}");
        run.ui.stop();
        failed["result"]["details"]["reason"].as_str().unwrap_or_default().to_string()
    };
    use astarot_audio_routing::Code as Route;
    assert_eq!(reason(Route::AsrCaptureStartTimeout), "asr_capture_start_timeout");
    assert_eq!(reason(Route::AsrCaptureStreamCreateFailed), "asr_capture_stream_create_failed");
    // Another failure to open is still a capture that stopped.
    assert_eq!(reason(Route::AsrCaptureEndpointMissing), "realtime_capture_failed");
}

#[test]
fn a_switch_turned_off_and_on_while_the_server_does_not_answer_starts_again() {
    // Decision 81 (speech.cpp#224): the session's thread waited for the server's answer to the
    // WebSocket without looking at the stop, so turning the switch on again right after turning
    // it off waited for that thread and failed with `realtime_previous_owner_busy`. The setup
    // may wait 10 s here and the next start waits 0.5 s for the previous session, so only a stop
    // that ends the wait lets the switch turn on again (the answer is 200, not that failure).
    let limits = RealtimeLimits {
        drain: Duration::from_millis(500),
        session: astarot_transcription::realtime::Limits { setup: Duration::from_secs(10), ..Default::default() },
        ..RealtimeLimits::default()
    };
    let run = start_with(Platform::Linux, json!({}), true, None, None, limits);
    run.asr.behaviour.realtime_silent.store(true, Ordering::SeqCst);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the session waits for the server", || run.asr.requested("GET /v1/realtime") == 1);
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);

    run.asr.behaviour.realtime_silent.store(false, Ordering::SeqCst);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the new session opened the capture", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.capture.opened().len(), 1, "the first session never reached the device");
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!((state["mic"]["state"].clone(), state["mic"]["error_code"].clone()), (json!("ready"), Value::Null));
    assert!(run.ui.on(mark, "/set/enable/transcription_send").iter().all(|l| l["status"] == 200), "no failure was told");
    run.ui.stop();
}

#[test]
fn a_stop_ends_a_start_that_waits_for_the_model_list() {
    // Decision 81: a switch's start asked for the model list with nothing that could end it. A
    // stop, a settings change or shutdown moves the source's generation on, which now ends that
    // request, and the start answers that it is stale. The list may wait 10 s here.
    let limits = RealtimeLimits { models: Duration::from_secs(10), ..RealtimeLimits::default() };
    let run = start_with(Platform::Linux, json!({}), true, None, None, limits);
    run.asr.behaviour.models_silent.store(true, Ordering::SeqCst);
    let mark = run.ui.send("/set/enable/transcription_send", None);
    eventually("the start asks for the models", || run.asr.requested("GET /v1/models") == 1);
    let stopped = Instant::now();
    run.ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "mic" })));
    let answer = run.ui.wait_from(mark, "the start's answer", |l| l["endpoint"] == "/set/enable/transcription_send");
    assert!(stopped.elapsed() < Duration::from_secs(1), "the start answered {:?} after the stop", stopped.elapsed());
    assert_eq!(answer["result"]["details"]["reason"], "realtime_stale_start", "{answer}");
    assert!(run.capture.opened().is_empty(), "a stopped start opened the device");
    run.ui.stop();
}

#[test]
fn both_switches_turned_on_together_share_one_bundled_server_start() {
    // #427: both switches read the server's generation before taking the start lock; the
    // second one's start was then stale and it failed with speech_server_start_failed.
    let models = tempfile::tempdir().unwrap();
    let gguf = |name: &str| {
        let path = models.path().join(format!("{name}.gguf"));
        std::fs::write(&path, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
        path.canonicalize().unwrap().to_str().unwrap().to_owned()
    };
    let row = |model: String, vad: String| json!({ "model": model, "vad_model": vad, "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    let empty = || row(String::new(), String::new());
    let speech_settings = json!({ "version": 1, "profiles": { "japanese": empty(), "multilingual": empty(), "asr": row(gguf("asr_gate"), gguf("vad")) } });
    let asr = FakeAsr::start();
    let mut realtime = settings(&asr);
    realtime["server"] = json!("bundled");
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let fake = env!("CARGO_BIN_EXE_fake-speech-core");
    let services = Setup::default().services.with(|s| {
        s.transcription.capture = capture.factory();
        s.speech_server_launch = std::sync::Arc::new(move |_| {
            let mut launch = astarot_speech_server::server::Launch::fixed(fake);
            launch.start_timeout = Duration::from_secs(10);
            launch
        });
    });
    let saved = json!({ "OSC_IP_ADDRESS": "127.0.0.2", "REALTIME_ASR_SETTINGS": realtime, "SPEECH_SERVER_SETTINGS": speech_settings });
    let ui = Ui::with(Setup { saved: Some(saved), services, platform: Platform::Linux, ..Setup::default() });
    ui.ready();

    let mark = ui.send("/set/enable/transcription_send", None);
    ui.send("/set/enable/transcription_receive", None);
    eventually("the server prepares", || ui.ok("/get/data/speech_server_state", None)["asr"]["state"] == "preparing");
    std::fs::write(models.path().join("asr_gate.gguf.go"), b"").unwrap();
    // The stand-in does not speak the Realtime API, so the sessions themselves may fail; what
    // matters is that neither switch failed to start the server.
    for endpoint in ["/set/enable/transcription_send", "/set/enable/transcription_receive"] {
        let answer = ui.wait_from(mark, endpoint, |l| l["endpoint"] == endpoint);
        let reason = answer["result"]["details"]["reason"].as_str().unwrap_or_default().to_string();
        assert!(!reason.starts_with("speech_server_"), "{endpoint}: {answer}");
    }
    ui.stop();
}

// #1314 (M-3): with the bundled speech.cpp missing or failing its check, the switch's refusal keeps
// that reason, whose fix is to install the app again, instead of the general start failure that
// points to the model and the device.
#[test]
fn a_switch_without_the_bundled_server_says_the_bundle_is_missing() {
    let models = tempfile::tempdir().unwrap();
    let gguf = |name: &str| {
        let path = models.path().join(format!("{name}.gguf"));
        std::fs::write(&path, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
        path.canonicalize().unwrap().to_str().unwrap().to_owned()
    };
    let row = |model: String, vad: String| json!({ "model": model, "vad_model": vad, "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    let empty = || row(String::new(), String::new());
    let speech_settings = json!({ "version": 1, "profiles": { "japanese": empty(), "multilingual": empty(), "asr": row(gguf("asr"), gguf("vad")) } });
    let asr = FakeAsr::start();
    let mut realtime = settings(&asr);
    realtime["server"] = json!("bundled");
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    // The app's own launch: the bundle is looked for beside the app, and the test's app folder has none.
    let services = Setup::default().services.with(|s| s.transcription.capture = capture.factory());
    let saved = json!({ "OSC_IP_ADDRESS": "127.0.0.2", "REALTIME_ASR_SETTINGS": realtime, "SPEECH_SERVER_SETTINGS": speech_settings });
    let ui = Ui::with(Setup { saved: Some(saved), services, platform: Platform::Linux, ..Setup::default() });
    ui.ready();
    let mark = ui.send("/set/enable/transcription_send", None);
    let answer = ui.wait_from(mark, "the answer", |l| l["endpoint"] == "/set/enable/transcription_send");
    assert_eq!(error_code(&answer), "TRANSCRIPTION_SEND_NOT_READY", "{answer}");
    assert_eq!(answer["result"]["details"]["reason"], "speech_bundle_missing_or_invalid", "{answer}");
    assert!(capture.opened().is_empty(), "no device was opened without a server");
    ui.stop();
}

#[test]
fn shutdown_closes_running_sessions() {
    let run = start(Platform::Linux, json!({}), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    eventually("both captures run", || run.capture.running(Source::Mic) == 1 && run.capture.running(Source::Speaker) == 1);
    run.ui.ok("/run/shutdown", None);
    eventually("every capture stopped", || run.capture.running(Source::Mic) + run.capture.running(Source::Speaker) == 0);
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!((state["mic"]["requested"].clone(), state["speaker"]["requested"].clone()), (json!(false), json!(false)));
    run.ui.stop();
}

#[test]
fn a_settings_change_moves_on_the_sources_whose_session_it_changes() {
    // What a session is started with (the server, its address, the model, the dictionary, the
    // silence and the threshold) moves both sources on: a session of either is stale. A change of
    // one source's input moves that source only, and the same settings move neither (#1477).
    let run = start(Platform::Windows, json!({}), false);
    let base = settings(&run.asr);
    run.ui.ok("/set/data/realtime_asr_settings", Some(base.clone()));
    let generations = || {
        let state = run.ui.ok("/get/data/realtime_asr_state", None);
        [state["mic"]["generation"].as_u64().unwrap(), state["speaker"]["generation"].as_u64().unwrap()]
    };
    let moved = |change: &dyn Fn(&mut Value)| {
        let mut sent = base.clone();
        change(&mut sent);
        let before = generations();
        run.ui.ok("/set/data/realtime_asr_settings", Some(sent));
        let after = generations();
        run.ui.ok("/set/data/realtime_asr_settings", Some(base.clone()));
        [after[0] > before[0], after[1] > before[1]]
    };
    assert_eq!(moved(&|_| {}), [false, false], "the same settings");
    let both: [(&str, Value); 6] = [
        ("server", json!("bundled")),
        ("base_url", json!(format!("http://127.0.0.1:{}", common::net::free_port()))),
        ("model", json!("haas-en")),
        ("vocabulary", json!({ "builtin": false, "terms": ["猫=ねこ"] })),
        ("silence_duration_ms", json!(600)),
        ("vad_threshold", json!(0.3)),
    ];
    for (field, value) in both {
        assert_eq!(moved(&|sent| sent[field] = value.clone()), [true, true], "{field}");
    }
    assert_eq!(moved(&|sent| sent["mic"]["language"] = json!("en")), [true, false], "the microphone's language");
    assert_eq!(moved(&|sent| sent["speaker"]["follow_default"] = json!(false)), [false, true], "the speaker's default");
    run.ui.stop();
}

fn mic_route(planned: bool) -> Run {
    start_changed(Platform::Linux, json!({}), true, None, None, RealtimeLimits::default(), |services| {
        services.transcription.caption_plan = planned;
    })
}

#[test]
fn planned_captions_share_recognition_with_the_chatbox_until_the_last_user_leaves() {
    fn exercise(planned: bool) -> Vec<Value> {
        let run = mic_route(planned);
        run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
        let mark = run.ui.lines().len();
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        let announce = |n| {
            *run.asr.behaviour.text.lock().unwrap() = format!("発話{n}");
            run.asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
        };
        announce(1);
        let seen = ["partial", "final"].map(|state| {
            let row = run.caption(mark, state);
            json!([row["source"], row["state"], row["text"], row["revision"]])
        });
        assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("発話1"));
        assert_eq!(run.ui.backend.core().stop_planned_mic_captions(), planned);
        assert!(!run.ui.backend.core().stop_planned_mic_captions());
        if planned {
            let mark = run.ui.lines().len();
            announce(2);
            assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("発話2"));
            assert_eq!(run.capture.running(Source::Mic), 1);
            assert!(run.ui.on(mark, "/run/realtime_caption").iter().all(|l| l["result"]["state"] == "outcome"));
        }
        assert_eq!(run.capture.opened().len(), 1);
        assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
        eventually("last lease released", || run.capture.running(Source::Mic) == 0);
        if planned {
            // A restart must drain the previous session and both delivery workers.
            let mark = run.ui.lines().len();
            assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
            announce(3);
            assert_eq!(run.caption(mark, "final")["text"], "発話3");
            assert_eq!(run.capture.opened().len(), 2);
        }
        run.ui.stop();
        seen.into()
    }
    assert_eq!(exercise(false), exercise(true));
}

#[test]
fn planned_mic_recovers_after_async_rejection_and_a_stop_during_preflight() {
    let run = start(Platform::Linux, json!({}), true);
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::OtherModel;
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(switch_failure(&run, mark), "realtime_session_failed");
    assert!(!run.ui.backend.core().stop_planned_mic_captions());
    assert!(run.capture.opened().is_empty());

    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::default();
    run.asr.behaviour.models_silent.store(true, Ordering::SeqCst);
    let mark = run.ui.send("/set/enable/transcription_send", None);
    eventually("model preflight", || run.asr.requested("GET /v1/models") == 2);
    run.ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(switch_failure(&run, mark), "realtime_stale_start");
    assert!(run.capture.opened().is_empty());

    run.asr.behaviour.models_silent.store(false, Ordering::SeqCst);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.capture.hear(Source::Mic, &[speech(2000)]);
    assert_eq!(run.caption(mark, "final")["text"], "こんにちは");
    assert!(run.ui.backend.core().stop_planned_mic_captions());
    run.ui.stop();
}

/// Run alone in a fresh process. RSS includes the test harness and both stand-ins.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "manual ASR to caption baseline, see docs/records/asr-caption-2026-12-14.md"]
fn realtime_caption_baseline() {
    measure_route(false, false);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "manual ASR to caption comparison"]
fn realtime_caption_planned() {
    measure_route(true, false);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "manual comparison with a live file branch"]
fn realtime_caption_with_files() {
    measure_route(true, true);
}

#[cfg(target_os = "linux")]
fn measure_route(planned: bool, saving: bool) {
    fn observe(what: &str, ready: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn rss_kib() -> u64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let rss = status.lines().find(|line| line.starts_with("VmRSS:")).unwrap();
        rss.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    let started = Instant::now();
    let run = mic_route(planned);
    let folder = tempfile::tempdir().unwrap();
    let core = run.ui.backend.core();
    if saving {
        let mut copy = core.default_project().duplicate("Timing".into());
        copy.files[0] = astarot_core::controller::messages::plan::files::TXT;
        let copy = core.save_project(copy).unwrap();
        assert!(core.select_project(copy.clone(), core.revoke_delivery()));
        core.start_files(&copy, folder.path(), core.delivery_epoch()).unwrap();
    }
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let ready = started.elapsed();
    let idle = rss_kib();
    let enabled = Instant::now();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    observe("audio at the provider", || run.asr.appends.load(Ordering::SeqCst) > 0);
    let streaming = enabled.elapsed();
    let active = rss_kib();

    let mut samples = Vec::new();
    for n in 0..=40 {
        let mark = run.ui.lines().len();
        let text = format!("発話{n}");
        *run.asr.behaviour.text.lock().unwrap() = text.clone();
        run.asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
        let row = run.caption(mark, "final");
        let received = Instant::now();
        assert_eq!(row["text"], text);
        samples.push(received.duration_since(run.asr.behaviour.realtime_announced.lock().unwrap()[n]).as_micros());
        // A final is visible before delivery. Stop would revoke the last item
        // before the transcript branch can accept it. Wait outside the measurement.
        if n == 40 {
            run.caption_of(mark, row["item_id"].as_str().unwrap(), "outcome");
        }
    }
    let stopping = Instant::now();
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    observe("capture released", || run.capture.running(Source::Mic) == 0);
    let stopped = stopping.elapsed();
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], false);
    if saving {
        core.stop_files();
        observe("closed transcript", || std::fs::read_dir(folder.path()).unwrap().flatten().any(|file| {
            file.path().extension().is_some_and(|ext| ext == "txt")
                && std::fs::read_to_string(file.path()).unwrap().lines().count() == 41
        }));
        assert!(core.incomplete_files().is_empty());
    }
    println!("ready_us={} stream_us={} idle_kib={idle} active_kib={active} stop_us={} caption_us={samples:?}",
        ready.as_micros(), streaming.as_micros(), stopped.as_micros());
}

#[test]
fn stopping_planned_captions_keeps_confirmation_and_only_sends_on_submit() {
    let run = start_changed(Platform::Linux, json!({"MIC_CONFIRM_BEFORE_SEND": true}), true, None, None,
        RealtimeLimits::default(), |s| s.transcription.caption_plan = true);
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("mic open", || run.capture.running(Source::Mic) == 1);
    assert!(run.ui.backend.core().stop_planned_mic_captions());
    let mark = run.ui.lines().len();
    run.asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    let line = run.ui.wait_from(mark, "held line for the message box", |l| l["endpoint"] == "/run/transcription_send_mic_message");
    let held = &line["result"];
    assert_eq!(held["delivery_reason"], "held");
    assert_eq!(held["original"]["message"], "こんにちは");
    assert_eq!(held["translations"], json!([]));
    assert!(run.ui.on(mark, "/run/realtime_caption").is_empty());
    assert_eq!(run.chatbox_text(Duration::from_millis(300)), None);
    run.ui.ok("/run/send_message_box", Some(json!({"id": "confirmed", "message": held["original"]["message"]})));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    run.ui.stop();
}

#[test]
fn stopping_planned_captions_clears_the_large_log_partial_while_capture_continues() {
    check_partial_cleanup(Source::Mic, false);
}

#[test]
fn stopping_planned_captions_during_upload_still_clears_the_partial() {
    check_partial_cleanup(Source::Mic, true);
}

#[test]
fn reopening_the_route_does_not_replay_a_partial_received_while_off() {
    let fake = FakeVr::running();
    let run = start_with(Platform::Linux, json!({"OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true}),
        true, Some(fake.clone()), None, RealtimeLimits::default());
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(0);
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    eventually("overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    run.ui.ok("/set/enable/transcription_receive", None);
    eventually("speaker open", || run.capture.running(Source::Speaker) == 1);
    let resume = hold_caption_worker(&run);
    run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"on": false}})));
    let mark = run.ui.lines().len();
    run.asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    run.caption(mark, "partial");
    run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"on": true}})));
    resume.send(()).unwrap();
    let core = run.ui.backend.core();
    let queued = core.overlay_captions_queued();
    eventually("caption queue drained", || core.overlay_captions_drawn(queued));
    assert!(fake.calls_on(large, "raw").iter().all(|call| call.ends_with(" 1x1")));
    run.ui.stop();
}

#[test]
fn changing_translation_during_a_large_final_upload_keeps_the_picture() {
    let fake = FakeVr::running();
    let run = start_with(Platform::Linux, json!({"OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true}),
        true, Some(fake.clone()), None, RealtimeLimits::default());
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    eventually("overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    run.ui.ok("/set/enable/transcription_receive", None);
    eventually("speaker open", || run.capture.running(Source::Speaker) == 1);
    let route = |translate| {
        run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"on": true, "translate": translate}})));
    };
    let resume = hold_caption_worker(&run);
    fake.with(|s| s.slow_pictures = Some(Duration::from_millis(200)));
    let mark = run.ui.lines().len();
    run.asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    run.capture.hear(Source::Speaker, &[speech(2000)]);
    run.caption(mark, "final");
    // Remove waiting partials so only the final can start the upload.
    run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"on": false}})));
    route(true);
    resume.send(()).unwrap();
    eventually("upload started", || fake.with(|s| s.captions.iter().any(|&(handle, _, h)| handle == large && h > 1)));
    route(false);
    let core = run.ui.backend.core();
    let queued = core.overlay_captions_queued();
    eventually("caption queue drained", || core.overlay_captions_drawn(queued));
    let calls = fake.calls_on(large, "raw");
    let first = calls.iter().position(|call| !call.ends_with(" 1x1")).expect("final uploaded");
    assert!(calls[first..].iter().all(|call| !call.ends_with(" 1x1")), "{calls:?}");
    run.ui.stop();
}

#[test]
fn disabling_the_speaker_route_during_upload_clears_the_partial() {
    check_partial_cleanup(Source::Speaker, true);
}

fn check_partial_cleanup(source: Source, during_upload: bool) {
    let fake = FakeVr::running();
    let run = start_changed(Platform::Linux, json!({"OVERLAY_LARGE_LOG": true}), true, Some(fake.clone()), None,
        RealtimeLimits::default(), |s| s.transcription.caption_plan = true);
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(0);
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    eventually("overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    if during_upload {
        fake.with(|s| s.slow_pictures = Some(Duration::from_millis(200)));
    }
    let empty = || fake.calls_on(large, "raw").last().map(|call| call.ends_with(" 1x1"));
    let mark = run.ui.lines().len();
    let enable = if source == Source::Mic { "/set/enable/transcription_send" } else { "/set/enable/transcription_receive" };
    assert_eq!(run.ui.ok(enable, None), true);
    eventually("capture open", || run.capture.running(source) == 1);
    run.asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    let partial = run.caption(mark, "partial");
    assert_eq!(partial["start_order"], 1);
    assert!(partial["connection_revision"].is_u64());
    if during_upload {
        // FakeVr records the caption before the slow upload, and the raw
        // picture after it. The discard must follow that picture.
        eventually("partial upload started", || fake.with(|s| s.captions.iter().any(|&(handle, _, h)| handle == large && h > 1)));
    } else {
        eventually("partial visible", || empty() == Some(false));
    }
    let core = run.ui.backend.core();
    if source == Source::Mic {
        assert!(core.stop_planned_mic_captions());
        let stopped = run.ui.wait_from(mark, "caption withdrawal", |line| {
            line["endpoint"] == "/get/data/realtime_asr_state" && line["result"]["mic"]["captions_active"] == false
        });
        for key in ["namespace", "generation", "connection_revision"] {
            assert_eq!(stopped["result"]["mic"][key], partial[key]);
        }
    } else {
        run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"on": false}})));
    }
    let queued = core.overlay_captions_queued();
    eventually("caption queue drained", || core.overlay_captions_drawn(queued));
    assert!(fake.calls_on(large, "raw").iter().any(|call| !call.ends_with(" 1x1")), "partial was never uploaded");
    assert_eq!(empty(), Some(true), "the partial remained on the large log");
    assert_eq!(run.capture.running(source), 1);
    run.ui.stop();
}

#[test]
fn a_failed_model_switch_leaves_both_routes_off_until_an_explicit_retry() {
    for planned in [false, true] {
        let run = mic_route(planned);
        let state = || run.ui.ok("/get/data/realtime_asr_state", None)["mic"].clone();
        let enable = "/set/enable/transcription_send";
        let save = "/set/data/realtime_asr_settings";
        let selected = || run.ui.ok("/get/data/realtime_asr_settings", None);
        let original = selected();
        assert_eq!(run.ui.ok(enable, None), true);
        eventually("first capture", || run.capture.running(Source::Mic) == 1);
        let mut unavailable = original.clone();
        unavailable["model"] = json!("other-model");
        run.ui.ok(save, Some(unavailable));
        eventually("previous capture released", || run.capture.running(Source::Mic) == 0);
        let mark = run.ui.send(enable, None);
        assert_eq!(switch_failure(&run, mark), "realtime_model_unavailable");
        assert_eq!(selected()["model"], "other-model");
        assert_eq!(state()["requested"], false);
        assert_eq!(run.capture.opened().len(), 1);
        run.ui.ok(save, Some(original.clone()));
        assert_eq!(selected(), original);
        assert_eq!(state()["requested"], false);
        assert_eq!(run.capture.opened().len(), 1);
        assert_eq!(run.ui.ok(enable, None), true);
        eventually("the restored model captures", || run.capture.running(Source::Mic) == 1);
        assert_eq!(run.capture.opened().len(), 2);
        run.ui.stop();
    }
}

#[test]
fn a_device_saved_during_caption_preflight_replaces_the_missing_input() {
    let fake = FakeAudio::with(windows(&[("USB Mic", "{u}"), ("Desk Mic", "{d}")], Some("{u}"), &[], None));
    let saved = json!({ "AUTO_MIC_SELECT": false, "SELECTED_MIC_HOST": "Windows WASAPI", "SELECTED_MIC_DEVICE": "Desk Mic",
        "SELECTED_MIC_DEVICE_ID": "mic:Windows WASAPI:{d}" });
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    let (listing, release) = run.capture.hold_next_listing();
    let mark = run.ui.send("/set/enable/transcription_send", None);
    listing.recv_timeout(Duration::from_secs(5)).expect("checking the desk microphone");
    run.ui.ok("/set/data/selected_mic_device", Some(json!("USB Mic")));
    release.send(()).unwrap();
    let answer = run.ui.wait_endpoint(mark, "/set/enable/transcription_send");
    assert_eq!(answer["result"], true, "{answer}");
    eventually("only the newly selected input opened", || run.capture.opened() == vec![(Source::Mic, "alsa.mic".into())]);
    run.ui.ok("/set/disable/transcription_send", None);
    run.ui.stop();
}

#[test]
fn a_stop_during_the_second_device_lookup_takes_precedence_over_a_missing_input() {
    check_second_device_lookup(true);
}

#[test]
fn another_device_save_can_finish_while_the_second_lookup_waits() {
    check_second_device_lookup(false);
}

fn check_second_device_lookup(stop: bool) {
    let fake = FakeAudio::with(windows(&[("USB Mic", "{u}"), ("Desk Mic", "{d}")], Some("{u}"), &[], None));
    let saved = json!({ "AUTO_MIC_SELECT": false, "SELECTED_MIC_HOST": "Windows WASAPI", "SELECTED_MIC_DEVICE": "USB Mic",
        "SELECTED_MIC_DEVICE_ID": "mic:Windows WASAPI:{u}" });
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    let (checking, resume) = run.capture.hold_next_listing();
    let mark = run.ui.send("/set/enable/transcription_send", None);
    checking.recv_timeout(Duration::from_secs(5)).expect("checking the USB microphone");
    run.ui.ok("/set/data/selected_mic_device", Some(json!("Desk Mic")));
    let (retrying, finish) = run.capture.hold_next_listing();
    resume.send(()).unwrap();
    retrying.recv_timeout(Duration::from_secs(5)).expect("checking the missing desk microphone");
    if stop {
        run.ui.ok("/run/stop_realtime_asr", Some(json!({"source":"mic"})));
    } else {
        let save = "/set/data/selected_mic_device";
        let saving = run.ui.send(save, Some(json!("USB Mic")));
        eventually("a save without waiting for the listing", || !run.ui.on(saving, save).is_empty());
        assert_eq!(run.ui.wait_endpoint(saving, save)["status"], 200);
    }
    finish.send(()).unwrap();
    let answer = run.ui.wait_endpoint(mark, "/set/enable/transcription_send");
    if stop {
        assert_eq!(answer["result"]["details"]["reason"], "realtime_stale_start", "{answer}");
        assert!(run.capture.opened().is_empty());
    } else {
        assert_eq!(answer["result"], true, "{answer}");
        eventually("the latest microphone opened", || run.capture.opened() == vec![(Source::Mic, "alsa.mic".into())]);
        run.ui.ok("/set/disable/transcription_send", None);
    }
    run.ui.stop();
}

fn caption_child_run() -> Run {
    caption_child_with(|| Ok(std::process::Command::new(env!("CARGO_BIN_EXE_fake-speech-core"))))
}

fn caption_child_with(worker: fn() -> std::io::Result<std::process::Command>) -> Run {
    let run = start_changed(Platform::Linux, json!({}), true, None, None, RealtimeLimits::default(), |services| {
        services.transcription.caption_worker = worker;
    });
    let core = run.ui.backend.core();
    let shown = core.caption_permission();
    assert!(shown.available && !shown.selected);
    assert!(core.set_caption_permission(&shown, true));
    assert!(!core.set_caption_permission(&shown, true));
    assert!(core.caption_permission().approved);
    assert!(run.capture.opened().is_empty());
    run
}

#[test]
fn caption_child_launch_does_not_consume_the_connection_budget() {
    let run = caption_child_with(|| {
        // Simulate a slow OS launch before the child has a socket to configure.
        std::thread::sleep(Duration::from_millis(2100));
        Ok(std::process::Command::new(env!("CARGO_BIN_EXE_fake-speech-core")))
    });
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("mic ready", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.asr.requested("GET /v1/realtime?model=haas-ja"), 1);
    run.ui.stop();
}

#[test]
fn caption_child_publishes_only_captions_and_revocation_stops_capture() {
    let run = caption_child_run();
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("mic ready", || run.capture.running(Source::Mic) == 1);
    run.capture.hear(Source::Mic, &[speech(2000)]);
    run.caption(mark, "partial");
    run.caption(mark, "final");
    assert_eq!(run.caption(mark, "outcome")["reason"], "captions_only");
    let core = run.ui.backend.core();
    assert!(core.set_caption_permission(&core.caption_permission(), false));
    eventually("revoked", || run.capture.running(Source::Mic) == 0);
    assert!(!core.caption_permission().selected);
    assert_eq!(run.asr.requested("GET /v1/realtime?model=haas-ja"), 1);
    assert!(run.chatbox_text(Duration::from_millis(50)).is_none());
    run.ui.stop();
}

#[test]
fn own_voice_keeps_the_caption_child_out_of_the_message_box() {
    let run = caption_child_run();
    run.ui.ok("/set/data/experimental_features", Some(json!({"own_voice":true})));
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("mic ready", || run.capture.running(Source::Mic) == 1);
    run.capture.hear(Source::Mic, &[speech(2000)]);
    run.caption(mark, "final");
    assert_eq!(run.caption(mark, "outcome")["reason"], "captions_only");
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty());
    assert!(run.chatbox_text(Duration::from_millis(50)).is_none());
    run.ui.stop();
}

#[test]
fn caption_child_reports_a_microphone_open_failure_separately() {
    let run = caption_child_run();
    run.capture.refuse_with("alsa.mic", astarot_audio_routing::Error::new(astarot_audio_routing::Code::AsrCaptureStreamCreateFailed));
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(switch_failure(&run, mark), "asr_capture_stream_create_failed");
    run.ui.stop();
}

#[test]
fn caption_child_failure_leaves_listening_on_and_requires_manual_restart() {
    let run = caption_child_run();
    run.ui.ok("/set/enable/transcription_receive", None);
    eventually("listening ready", || run.capture.running(Source::Speaker) == 1);
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::Drop;
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(switch_failure(&run, mark), "mic_caption_worker_failed");
    eventually("mic stopped", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", Some(json!({"reason":"settings_resume"}))), false);
    assert_eq!(run.asr.requested("GET /v1/realtime?model=haas-ja"), 2);
    assert_eq!(run.capture.running(Source::Speaker), 1);
    run.ui.stop();
}

#[test]
fn caption_child_changing_target_and_back_requires_a_fresh_decision() {
    let run = caption_child_run();
    let core = run.ui.backend.core();
    let old = core.caption_permission();
    for address in ["http://127.0.0.1:1", old.address.as_str()] {
        run.ui.ok("/set/data/realtime_asr_settings", Some(json!({"base_url":address})));
        assert!(!core.caption_permission().approved);
        assert!(!core.set_caption_permission(&old, true));
        let mark = run.ui.send("/set/enable/transcription_send", None);
        assert_eq!(switch_failure(&run, mark), "mic_caption_permission_required");
    }
    assert_eq!(run.asr.requested("GET /v1/models"), 0);
    assert!(run.capture.opened().is_empty());
    assert!(core.set_caption_permission(&core.caption_permission(), true));
    assert!(core.caption_permission().approved);
    run.ui.stop();
}

#[test]
fn caption_child_stopping_the_only_sink_is_a_normal_stop() {
    let run = caption_child_run();
    let mark = run.ui.lines().len();
    run.ui.ok("/set/enable/transcription_send", None);
    eventually("mic ready", || run.capture.running(Source::Mic) == 1);
    assert!(run.ui.backend.core().stop_planned_mic_captions());
    eventually("mic stopped", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], false);
    assert!(run.ui.on(mark, "/set/enable/transcription_send").iter().all(|line| line["status"] == 200));
    run.ui.stop();
}

#[test]
fn caption_child_rejects_invalid_setup_and_oversized_events_without_retry() {
    for fault in [RealtimeFault::OtherModel, RealtimeFault::Oversized] {
        let run = caption_child_run();
        *run.asr.behaviour.realtime_fault.lock().unwrap() = fault;
        let mark = run.ui.send("/set/enable/transcription_send", None);
        assert_eq!(switch_failure(&run, mark), "mic_caption_worker_failed");
        assert_eq!(run.asr.requested("GET /v1/realtime?model=haas-ja"), 1);
        assert!(run.ui.on(mark, "/run/realtime_caption").is_empty());
        run.ui.stop();
    }
}

#[test]
fn caption_child_stop_interrupts_handshake_and_a_manual_start_gets_a_new_worker() {
    let run = caption_child_run();
    run.asr.behaviour.realtime_silent.store(true, Ordering::SeqCst);
    run.ui.ok("/set/enable/transcription_send", None);
    let connections = || run.asr.requested("GET /v1/realtime?model=haas-ja");
    eventually("worker connected", || connections() == 1);
    run.ui.ok("/set/disable/transcription_send", None);
    assert!(run.capture.opened().is_empty());
    run.asr.behaviour.realtime_silent.store(false, Ordering::SeqCst);
    run.ui.ok("/set/enable/transcription_send", None);
    eventually("fresh mic ready", || run.capture.running(Source::Mic) == 1);
    assert_eq!(connections(), 2);
    run.ui.stop();
}

#[test]
fn pipewire_listening_and_volume_check_keep_the_selected_monitor_or_stop() {
    use astarot_audio_routing::{graph::Endpoint, identity::Device, manager::Topology, snapshot::RawLists};
    let lists = |usb_serial: Option<u64>| {
        let row = |name: &str, serial: u64| Device {
            name: name.into(), node_name: Some(name.into()), host_api: Some("PipeWire".into()),
            endpoint_id: Some(format!("7:{serial}:{name}")), object_serial: Some(serial), is_loopback: Some(true),
            ..Device::default()
        };
        let default = row("alsa.out", 101);
        let mut speakers = vec![default.clone()];
        if let Some(serial) = usb_serial {
            speakers.push(row("alsa.usb", serial));
        }
        RawLists { speaker_devices: speakers, default_speaker_device: default, ..RawLists::none() }
    };
    let fake = FakeAudio::with(lists(Some(102)));
    let run = start_changed(Platform::Linux, json!({}), true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    let usb = run.capture.add_endpoint(Source::Speaker, "alsa.usb", "Headphones");
    assert_eq!(usb.serial, 102);
    let selected = "pipewire:alsa.usb";
    let get = "/get/data/selected_speaker_device_id";
    assert_eq!(run.ui.ok(get, None), "pipewire:alsa.out");
    run.ui.ok("/set/disable/auto_speaker_select", None);
    assert_eq!(run.ui.request("/set/data/selected_speaker_device", Some(json!("alsa.usb")))["status"], 400);
    assert_eq!(run.ui.ok("/set/data/selected_speaker_device_id", Some(json!(selected))), selected);
    assert!(run.capture.opened().is_empty());
    run.capture.hear(Source::Speaker, &[speech(300)]);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/check_speaker_threshold", None), true);
    eventually("the selected monitor supplies levels", || run.ui.on(mark, "/run/check_speaker_volume").iter().any(|l| l["result"] == 3000));
    assert_eq!(run.capture.opened(), [(Source::Speaker, "7:102:alsa.usb".into())]);
    run.ui.ok("/set/disable/check_speaker_threshold", None);
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    eventually("listening opened the non-default sink", || run.capture.opened().last() == Some(&(Source::Speaker, "alsa.usb".into())));
    assert_eq!(run.capture.opened_endpoints().last().unwrap().1.serial, 102);

    // While listening runs, a replacement node under the same node.name (serial 103) must stop
    // capture rather than migrating onto serial 103.
    run.capture.replace_endpoint(
        Source::Speaker,
        Endpoint { cookie: 7, serial: 103, name: "alsa.usb".into(), media_class: "Audio/Sink".into() },
        "Headphones",
    );
    fake.set(lists(Some(103)));
    fake.event(Topology::DeviceChanged);
    eventually("the old monitor stopped", || run.capture.running(Source::Speaker) == 0);
    fake.settle();
    assert_eq!(run.ui.ok(get, None), selected);
    assert_eq!(run.capture.opened().len(), 2, "running capture must not migrate onto serial 103");

    // When the monitor truly disappears, it stays disconnected and never falls back to alsa.out.
    run.capture.clear_endpoints(Source::Speaker);
    fake.set(lists(None));
    fake.event(Topology::DeviceChanged);
    fake.settle();
    assert_eq!(run.ui.ok(get, None), selected);
    assert_eq!(run.ui.ok("/set/enable/check_speaker_threshold", None), false);
    let answer = run.ui.request("/set/enable/transcription_receive", None);
    assert_eq!(answer["result"]["details"]["reason"], "realtime_device_missing", "{answer}");
    assert_eq!(run.capture.opened().len(), 2, "never falls back to the default sink");

    // When the real sink is back with a new serial, an explicit new start pins serial 103.
    run.capture.replace_endpoint(
        Source::Speaker,
        Endpoint { cookie: 7, serial: 103, name: "alsa.usb".into(), media_class: "Audio/Sink".into() },
        "Headphones",
    );
    fake.set(lists(Some(103)));
    fake.event(Topology::DeviceChanged);
    fake.settle();
    assert_eq!(run.capture.running(Source::Speaker), 0, "returning must not auto-start capture");
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    eventually("explicit start binds the new serial", || run.capture.running(Source::Speaker) == 1);
    assert_eq!(run.capture.opened_endpoints().last().unwrap().1.serial, 103);
    run.ui.ok("/set/disable/transcription_receive", None);
    eventually("listening stopped", || run.capture.running(Source::Speaker) == 0);

    run.ui.ok("/set/enable/auto_speaker_select", None);
    run.capture.replace_endpoint(
        Source::Speaker,
        Endpoint { cookie: 7, serial: 101, name: "alsa.out".into(), media_class: "Audio/Sink".into() },
        "Speakers",
    );
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    eventually("Auto restores the default", || run.capture.opened().last() == Some(&(Source::Speaker, "alsa.out".into())));
    run.ui.stop();
}

#[test]
fn bluetooth_reconnection_stops_running_capture_and_rebinds_only_on_explicit_start() {
    use astarot_audio_routing::{graph::{self, Endpoint}, manager::Topology, snapshot::RawLists};
    let lists = |serial: u64| {
        let data = [
            json!({"type":graph::CORE,"info":{"cookie":7}}),
            json!({"id":12,"type":graph::NODE,"info":{"props":{
                "node.name":"bluez_output.test.1","node.description":"Bluetooth Headset","object.serial":serial,
                "media.class":"Audio/Sink","device.api":"bluez5","device.id":13,"factory.name":"api.bluez5.a2dp.sink",
                "api.bluez5.profile":"a2dp-sink","api.bluez5.address":"02:00:00:00:00:01"
            }}}),
            json!({"id":13,"type":graph::DEVICE,"info":{"props":{
                "media.class":"Audio/Device","device.api":"bluez5","device.bus":"bluetooth",
                "api.bluez5.connection":"connected","api.bluez5.address":"02:00:00:00:00:01"
            }}}),
            json!({"id":14,"type":"PipeWire:Interface:Port","info":{"props":{"node.id":12,"port.monitor":true,"port.direction":"out"}}}),
        ];
        RawLists { speaker_devices: graph::speaker_devices(&data).0, ..RawLists::none() }
    };
    let fake = FakeAudio::with(lists(102));
    let run = start_changed(Platform::Linux, json!({}), true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    let headset = run.capture.add_endpoint(Source::Speaker, "bluez_output.test.1", "Bluetooth Headset");
    assert_eq!(headset.serial, 102);
    let selected = "pipewire:bluez_output.test.1";
    let set = "/set/data/selected_speaker_device_id";
    let get = "/get/data/selected_speaker_device_id";
    run.ui.ok("/set/disable/auto_speaker_select", None);
    assert_eq!(run.ui.ok(set, Some(json!(selected))), selected);
    assert!(run.capture.opened().is_empty());
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    eventually("headset opened", || run.capture.running(Source::Speaker) == 1);
    fake.set(RawLists::none());
    fake.event(Topology::DeviceChanged);
    eventually("headset stopped", || run.capture.running(Source::Speaker) == 0);
    assert_eq!(run.ui.ok(get, None), selected);
    assert_eq!(run.ui.ok("/set/enable/check_speaker_threshold", None), false);

    // Reconnection with a new serial must NOT auto-restart capture.
    run.capture.replace_endpoint(
        Source::Speaker,
        Endpoint { cookie: 7, serial: 103, name: "bluez_output.test.1".into(), media_class: "Audio/Sink".into() },
        "Bluetooth Headset",
    );
    fake.set(lists(103));
    fake.event(Topology::DeviceChanged);
    fake.settle();
    assert_eq!(run.capture.running(Source::Speaker), 0);
    assert_eq!(run.capture.opened().len(), 1, "reconnection must not restart capture");
    assert_eq!(run.ui.ok(get, None), selected);

    // An explicit new start resolves the stable node.name and pins serial 103.
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Speaker, &[speech(300)]);
    assert_eq!(run.ui.ok("/set/enable/check_speaker_threshold", None), true);
    eventually("meter opened the new monitor", || run.capture.opened().last() == Some(&(Source::Speaker, "7:103:bluez_output.test.1".into())));
    eventually("new monitor supplies levels", || run.ui.on(mark, "/run/check_speaker_volume").iter().any(|l| l["result"] == 3000));
    assert_eq!(run.capture.opened().len(), 2);
    run.ui.ok("/set/disable/check_speaker_threshold", None);
    eventually("meter stopped", || run.capture.running(Source::Speaker) == 0);
    run.ui.stop();
}

#[test]
fn pipewire_mic_two_layer_pins_during_capture_and_rebinds_after_serial_or_cookie_change() {
    use astarot_audio_routing::{graph::{self, Endpoint}, manager::Topology, snapshot::{DefaultMic, Host, RawLists}};
    let solocast = "alsa_input.usb-Kingston_HyperX_SoloCast-00.analog-stereo";
    let other = "alsa_input.pci-0000_00_1f.3.analog-stereo";
    let lists_from_graph = |cookie: u32, solocast_nodes: &[(u64, u64, bool)]| {
        let mut data = vec![
            json!({"type": graph::CORE, "info": {"cookie": cookie}}),
            json!({"id": 10, "type": graph::NODE, "info": {"props": {
                "node.name": other, "node.description": "Built-in Mic", "media.class": "Audio/Source", "object.serial": 10
            }}}),
        ];
        for &(id, serial, is_virtual) in solocast_nodes {
            let mut props = json!({
                "node.name": solocast,
                "node.description": "HyperX SoloCast Analog Stereo",
                "media.class": "Audio/Source",
                "object.serial": serial,
                "device.api": "alsa",
                "factory.name": "api.alsa.pcm.source",
            });
            if is_virtual {
                props["node.virtual"] = json!(true);
            }
            data.push(json!({"id": id, "type": graph::NODE, "info": {"props": props}}));
        }
        let (mics, default) = graph::microphone_devices(&data);
        RawLists {
            mic_devices: vec![("PipeWire".into(), mics)],
            default_mic_device: DefaultMic {
                host: Host { index: 0, name: "PipeWire".into() },
                device: default.unwrap_or_else(astarot_audio_routing::identity::Device::no_device),
            },
            ..RawLists::none()
        }
    };

    // Start with existing 0.9.x config format `pipewire:<node.name>` (real SoloCast ID) and serial=70.
    let fake = FakeAudio::with(lists_from_graph(3648287801, &[(96, 70, false)]));
    let saved = json!({
        "AUTO_MIC_SELECT": false,
        "SELECTED_MIC_HOST": "PipeWire",
        "SELECTED_MIC_DEVICE": "HyperX SoloCast Analog Stereo",
        "SELECTED_MIC_DEVICE_ID": format!("pipewire:{solocast}"),
    });
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    run.capture.replace_endpoint(
        Source::Mic,
        Endpoint { cookie: 3648287801, serial: 70, name: solocast.into(), media_class: "Audio/Source".into() },
        "HyperX SoloCast Analog Stereo",
    );
    run.capture.set_default(Source::Mic, Some(other));

    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("mic capture started on serial 70", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.capture.opened_endpoints().last().unwrap().1.serial, 70);

    // While recording, serial changes 70 -> 478: capture MUST stop and MUST NOT migrate onto 478.
    run.capture.replace_endpoint(
        Source::Mic,
        Endpoint { cookie: 3648287801, serial: 478, name: solocast.into(), media_class: "Audio/Source".into() },
        "HyperX SoloCast Analog Stereo",
    );
    fake.set(lists_from_graph(3648287801, &[(96, 478, false)]));
    fake.event(Topology::DeviceChanged);
    eventually("running mic capture stopped instead of migrating", || run.capture.running(Source::Mic) == 0);
    fake.settle();
    assert_eq!(run.capture.opened_endpoints().len(), 1, "must not jump to serial 478 during capture");

    // On an explicit new start after PipeWire restart (new cookie + serial=478), Layer 2 rebinds cleanly.
    run.capture.replace_endpoint(
        Source::Mic,
        Endpoint { cookie: 999999999, serial: 478, name: solocast.into(), media_class: "Audio/Source".into() },
        "HyperX SoloCast Analog Stereo",
    );
    fake.set(lists_from_graph(999999999, &[(96, 478, false)]));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("explicit restart pinned new cookie and serial", || run.capture.running(Source::Mic) == 1);
    let opened = run.capture.opened_endpoints();
    let last = &opened.last().unwrap().1;
    assert_eq!((last.cookie, last.serial, last.name.as_str()), (999999999, 478, solocast));
    run.ui.ok("/set/disable/transcription_send", None);
    eventually("stopped", || run.capture.running(Source::Mic) == 0);

    // Virtual node or duplicate same-name nodes must be refused without falling back to default.
    for (case, nodes) in [
        ("virtual only", &[(96, 500, true)][..]),
        ("duplicate node.name", &[(96, 501, false), (97, 502, false)][..]),
        ("truly missing", &[][..]),
    ] {
        fake.set(lists_from_graph(999999999, nodes));
        let mark = run.ui.send("/set/enable/transcription_send", None);
        assert_eq!(switch_failure(&run, mark), "realtime_device_missing", "{case}");
        assert_eq!(run.capture.opened_endpoints().len(), 2, "{case}: never substitutes default mic");
        assert_eq!(run.ui.ok("/get/data/selected_mic_device_id", None), format!("pipewire:{solocast}"), "{case}: saved ID preserved");
    }
    run.ui.stop();
}

#[test]
fn captions_refuse_a_missing_manual_mic_even_with_a_working_default() {
    let fake = FakeAudio::with(windows(&[("USB Mic", "{other}")], Some("{other}"), &[], None));
    let saved = json!({"AUTO_MIC_SELECT":false, "SELECTED_MIC_HOST":"Windows WASAPI",
        "SELECTED_MIC_DEVICE":"USB Mic", "SELECTED_MIC_DEVICE_ID":"mic:Windows WASAPI:{gone}"});
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(switch_failure(&run, mark), "realtime_device_missing");
    assert!(run.capture.opened().is_empty());
}

/// A saved workflow whose microphone node holds `device`.
fn workflow_with_microphone(core: &astarot_core::controller::Core, device: Saved) -> Project {
    let mut plan = core.default_project().duplicate("Headset".into());
    assert!(plan.graph.nodes.iter_mut().find(|node| node.id == "in.mic").unwrap().set_own(&NodeValue::Capture(device)));
    core.save_project(plan).unwrap()
}

#[test]
fn a_missing_microphone_says_whether_a_workflows_node_or_the_device_page_chose_it() {
    let gone = "mic:Windows WASAPI:{gone}";
    let fake = FakeAudio::with(windows(&[("USB Mic", "{other}")], Some("{other}"), &[], None));
    let saved = json!({"AUTO_MIC_SELECT":false, "SELECTED_MIC_HOST":"Windows WASAPI",
        "SELECTED_MIC_DEVICE":"Desk Mic", "SELECTED_MIC_DEVICE_ID":gone});
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    let core = run.ui.backend.core();
    let own = workflow_with_microphone(core, Saved { host: "Windows WASAPI".into(), name: "Headset Mic".into(), id: gone.into(), auto: false });
    for (project, reason) in [(own, "realtime_node_device_missing"), (core.default_project(), "realtime_device_missing")] {
        assert!(core.select_project(project, core.delivery_epoch()));
        let mark = run.ui.send("/set/enable/transcription_send", None);
        assert_eq!(switch_failure(&run, mark), reason);
    }
    assert!(run.capture.opened().is_empty());
}

#[test]
fn a_nodes_microphone_replaced_while_it_runs_is_told_as_the_nodes() {
    use astarot_audio_routing::{graph::{self, Endpoint}, manager::Topology, snapshot::{DefaultMic, Host, RawLists}};
    let usb = "alsa_input.usb-Test_Mic-00.analog-stereo";
    let endpoint = |serial| Endpoint { cookie: 7, serial, name: usb.into(), media_class: "Audio/Source".into() };
    let lists = |serial: u64| {
        let (mics, default) = graph::microphone_devices(&[
            json!({"type": graph::CORE, "info": {"cookie": 7}}),
            json!({"id": 10, "type": graph::NODE, "info": {"props": {
                "node.name": usb, "node.description": "USB Mic", "media.class": "Audio/Source",
                "object.serial": serial, "device.api": "alsa", "factory.name": "api.alsa.pcm.source"
            }}}),
        ]);
        RawLists {
            mic_devices: vec![("PipeWire".into(), mics)],
            default_mic_device: DefaultMic {
                host: Host { index: 0, name: "PipeWire".into() },
                device: default.unwrap_or_else(astarot_audio_routing::identity::Device::no_device),
            },
            ..RawLists::none()
        }
    };
    let fake = FakeAudio::with(lists(70));
    let run = start_changed(Platform::Linux, json!({}), true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    run.capture.replace_endpoint(Source::Mic, endpoint(70), "USB Mic");
    let core = run.ui.backend.core();
    let own = workflow_with_microphone(core, Saved { host: "PipeWire".into(), name: "USB Mic".into(), id: format!("pipewire:{usb}"), auto: false });
    assert!(core.select_project(own, core.delivery_epoch()));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the node's microphone opened", || run.capture.running(Source::Mic) == 1);

    let mark = run.ui.lines().len();
    run.capture.replace_endpoint(Source::Mic, endpoint(478), "USB Mic");
    fake.set(lists(478));
    fake.event(Topology::DeviceChanged);
    assert_eq!(switch_failure(&run, mark), "realtime_node_device_missing");
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
}

#[test]
fn follow_device_choice_stops_on_resolution_error_and_distinguishes_other_device_and_auto() {
    use astarot_audio_routing::{graph::{self, Endpoint}, manager::Topology, snapshot::{DefaultMic, Host, RawLists}};

    let usb = "alsa_input.usb-Test_Mic-00.analog-stereo";
    let other = "alsa_input.pci-Other_Mic-00.analog-stereo";
    let lists_for = |usb_serial: u64, other_serial: u64| {
        let data = vec![
            json!({"type": graph::CORE, "info": {"cookie": 7}}),
            json!({"id": 10, "type": graph::NODE, "info": {"props": {
                "node.name": usb, "node.description": "USB Mic", "media.class": "Audio/Source",
                "object.serial": usb_serial, "device.api": "alsa", "factory.name": "api.alsa.pcm.source"
            }}}),
            json!({"id": 11, "type": graph::NODE, "info": {"props": {
                "node.name": other, "node.description": "Other Mic", "media.class": "Audio/Source",
                "object.serial": other_serial, "device.api": "alsa", "factory.name": "api.alsa.pcm.source"
            }}}),
        ];
        let (mics, default) = graph::microphone_devices(&data);
        RawLists {
            mic_devices: vec![("PipeWire".into(), mics)],
            default_mic_device: DefaultMic {
                host: Host { index: 0, name: "PipeWire".into() },
                device: default.unwrap_or_else(astarot_audio_routing::identity::Device::no_device),
            },
            ..RawLists::none()
        }
    };

    let fake = FakeAudio::with(lists_for(70, 80));
    let saved = json!({
        "AUTO_MIC_SELECT": false,
        "SELECTED_MIC_HOST": "PipeWire",
        "SELECTED_MIC_DEVICE": "USB Mic",
        "SELECTED_MIC_DEVICE_ID": format!("pipewire:{usb}"),
    });
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    run.capture.replace_endpoint(Source::Mic, Endpoint { cookie: 7, serial: 70, name: usb.into(), media_class: "Audio/Source".into() }, "USB Mic");
    run.capture.replace_endpoint(Source::Mic, Endpoint { cookie: 7, serial: 80, name: other.into(), media_class: "Audio/Source".into() }, "Other Mic");
    run.capture.set_default(Source::Mic, Some(other));

    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("started on serial 70", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.capture.opened_endpoints().last().unwrap().1.serial, 70);

    // Pause follow_device_choice after it read snapshot(serial 70), then replace the live graph
    // and FakeAudio with serial 478 so capture_endpoint_for returns Err("realtime_device_missing").
    // follow_device_choice MUST stop instead of entering restart_realtime/refresh and opening 478.
    let mark = run.ui.lines().len();
    let (entered, release) = run.capture.hold_next_listing();
    fake.event(Topology::DeviceChanged);
    entered.recv_timeout(common::TIMEOUT).expect("follow_device_choice entered endpoints()");
    run.capture.replace_endpoint(Source::Mic, Endpoint { cookie: 7, serial: 478, name: usb.into(), media_class: "Audio/Source".into() }, "USB Mic");
    fake.set(lists_for(478, 80));
    let _ = release.send(());

    eventually("stopped without migrating onto serial 478", || run.capture.running(Source::Mic) == 0);
    assert_eq!(switch_failure(&run, mark), "realtime_device_missing");
    fake.settle();
    assert_eq!(run.capture.opened_endpoints().len(), 1, "Err must not auto-restart onto replacement serial 478");

    // Explicit start opens serial 478; switching to a DIFFERENT PipeWire device restarts onto it.
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("explicit start opened serial 478", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.capture.opened_endpoints().last().unwrap().1.serial, 478);

    assert_eq!(
        run.ui.ok("/set/data/selected_mic_device_id", Some(json!(format!("pipewire:{other}")))),
        format!("pipewire:{other}")
    );
    eventually("explicit switch to different device restarted onto other", || {
        run.capture.running(Source::Mic) == 1
            && run.capture.opened_endpoints().last().is_some_and(|(_, ep)| ep.name == other && ep.serial == 80)
    });

    // Turning Auto select on follows a default change to a different device.
    run.capture.set_default(Source::Mic, Some(usb));
    run.ui.ok("/set/enable/auto_mic_select", None);
    eventually("Auto select followed default to usb", || {
        run.capture.running(Source::Mic) == 1
            && run.capture.opened_endpoints().last().is_some_and(|(_, ep)| ep.name == usb && ep.serial == 478)
    });
    run.ui.stop();
}

#[test]
fn stale_follow_device_choice_does_not_stop_new_owner_after_off_on() {
    use astarot_audio_routing::{graph::{self, Endpoint}, manager::Topology, snapshot::{DefaultMic, Host, RawLists}};

    let usb = "alsa_input.usb-Test_Mic-00.analog-stereo";
    let lists_for = |serial: u64| {
        let data = vec![
            json!({"type": graph::CORE, "info": {"cookie": 7}}),
            json!({"id": 10, "type": graph::NODE, "info": {"props": {
                "node.name": usb, "node.description": "USB Mic", "media.class": "Audio/Source",
                "object.serial": serial, "device.api": "alsa", "factory.name": "api.alsa.pcm.source"
            }}}),
        ];
        let (mics, default) = graph::microphone_devices(&data);
        RawLists {
            mic_devices: vec![("PipeWire".into(), mics)],
            default_mic_device: DefaultMic {
                host: Host { index: 0, name: "PipeWire".into() },
                device: default.unwrap_or_else(astarot_audio_routing::identity::Device::no_device),
            },
            ..RawLists::none()
        }
    };

    let fake = FakeAudio::with(lists_for(70));
    let saved = json!({
        "AUTO_MIC_SELECT": false,
        "SELECTED_MIC_HOST": "PipeWire",
        "SELECTED_MIC_DEVICE": "USB Mic",
        "SELECTED_MIC_DEVICE_ID": format!("pipewire:{usb}"),
    });
    let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
    run.capture.replace_endpoint(Source::Mic, Endpoint { cookie: 7, serial: 70, name: usb.into(), media_class: "Audio/Source".into() }, "USB Mic");

    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("started owner 1 on serial 70", || run.capture.running(Source::Mic) == 1);

    // Pause follow_device_choice after it observed owner 1 (serial 70) while graph moves to 478.
    run.capture.replace_endpoint(Source::Mic, Endpoint { cookie: 7, serial: 478, name: usb.into(), media_class: "Audio/Source".into() }, "USB Mic");
    fake.set(lists_for(478));
    let (entered1, release1) = run.capture.hold_next_listing();
    fake.event(Topology::DeviceChanged);
    entered1.recv_timeout(common::TIMEOUT).expect("stale follow_device_choice entered endpoints()");

    // User turns OFF -> ON while the stale follow_device_choice is paused; owner 2 starts on 478.
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    eventually("owner 1 stopped", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("owner 2 started on serial 478", || {
        run.capture.running(Source::Mic) == 1
            && run.capture.opened_endpoints().last().is_some_and(|(_, ep)| ep.serial == 478)
    });
    let mark = run.ui.lines().len();

    // Queue a second follow_device_choice behind following[i]; once it enters endpoints(),
    // the stale first follow_device_choice has completely finished and released following[i].
    let (entered2, release2) = run.capture.hold_next_listing();
    fake.event(Topology::DeviceChanged);
    let _ = release1.send(());
    entered2.recv_timeout(common::TIMEOUT).expect("second follow_device_choice ran after stale one finished");
    let _ = release2.send(());
    fake.settle();

    assert_eq!(run.capture.running(Source::Mic), 1, "stale follow_device_choice must not stop owner 2");
    assert!(run.ui.on(mark, "/set/disable/transcription_send").is_empty(), "switch must stay on");
    assert!(run.ui.on(mark, "/set/enable/transcription_send").is_empty(), "no spurious failure");
    run.ui.stop();
}

#[test]
fn the_first_mic_start_after_switching_models_uses_the_new_languages() {
    let run = start(Platform::Linux, json!({}), true);
    let select = |model: &str, languages: &[&str]| {
        *run.asr.behaviour.models.lock().unwrap() =
            json!({ "data": [recognition_model(model, languages, false, &[])] });
        let mut value = settings(&run.asr);
        value["model"] = json!(model);
        value["mic"]["language"] = json!("ja");
        run.ui.ok("/set/data/realtime_asr_settings", Some(value));
    };
    select("parakeet", &["en"]);
    let endpoint = "/set/enable/transcription_send";
    let answer = run.ui.request(endpoint, None);
    assert_eq!(answer["result"]["details"]["reason"], "realtime_language_unsupported");
    assert!(run.capture.opened().is_empty());

    select("qwen3-asr", &["ja", "en"]);
    assert_eq!(run.ui.ok(endpoint, None), true);
    eventually("the first start opens the microphone", || run.capture.running(Source::Mic) == 1);
    run.ui.stop();
}

/// A start on the settings that a version before wrote for inputs whose language nobody chose, on
/// a model that recognizes Japanese, English and Korean and `detects` which is spoken, or not.
fn start_following_the_preset(detects: bool) -> Run {
    let run = start(Platform::Linux, json!({ "REALTIME_ASR_SETTINGS": {
        "version": 1, "server": "external", "base_url": "http://127.0.0.1:8080", "model": "haas-ja", "vocabulary": { "builtin": true, "terms": [] },
        "mic": { "language": "ja", "endpoint": null, "follow_default": true },
        "speaker": { "language": "auto", "endpoint": null, "follow_default": true },
    } }), false);
    *run.asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("haas-ja", &["ja", "en", "ko"], detects, &[])] });
    run.ui.ok("/set/data/realtime_asr_settings", Some(json!({ "base_url": run.asr.base() })));
    run
}

/// The user's choice of `language` in `slot` of a language setting of the first preset.
fn choose_language(run: &Run, setting: &str, slot: &str, (language, country): (&str, &str)) {
    let mut saved = run.ui.ok(&format!("/get/data/{setting}"), None);
    saved["1"][slot] = json!({ "language": language, "country": country, "enable": true });
    run.ui.ok(&format!("/set/data/{setting}"), Some(saved));
}

const ENGLISH: (&str, &str) = ("English", "United States");
const KOREAN: (&str, &str) = ("Korean", "South Korea");

#[test]
fn the_microphone_is_recognized_in_your_language_and_moves_with_it() {
    let run = start_following_the_preset(true);
    choose_language(&run, "selected_your_languages", "1", ENGLISH);
    let on = "/set/enable/transcription_send";
    assert_eq!(run.ui.ok(on, None), true);
    let asked = || run.asr.languages.lock().unwrap().clone();
    eventually("the session listens for English", || asked() == ["en"] && run.capture.running(Source::Mic) == 1);

    // Another language of yours while Mic input is on: it goes on in that one, and stays on.
    let mark = run.ui.lines().len();
    choose_language(&run, "selected_your_languages", "1", KOREAN);
    eventually("the session listens for Korean", || asked() == ["en", "ko"] && run.capture.running(Source::Mic) == 1);
    // What others speak is not what the microphone hears.
    choose_language(&run, "selected_target_languages", "1", ("French", "France"));
    // One that the model does not recognize turns it off, with the reason.
    choose_language(&run, "selected_your_languages", "1", ("Thai", "Thailand"));
    assert_eq!(switch_failure(&run, mark), "realtime_language_unsupported");
    assert!(run.ui.on(mark, "/set/disable/transcription_send").is_empty(), "the switch stayed on until then");
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    assert_eq!(asked(), ["en", "ko"]);
    assert_eq!(run.ui.request(on, None)["result"]["details"], json!({ "reason": "realtime_language_unsupported", "languages": ["ja", "en", "ko"] }));

    // A language chosen for the input is heard whatever the preset says: Japanese too, which the
    // settings are saved with while nothing is chosen.
    let chosen = run.ui.ok("/set/data/realtime_asr_settings", Some(json!({ "mic": { "language": "ja", "follow_preset": false } })));
    assert_eq!(chosen["mic"], json!({ "language": "ja", "endpoint": null, "follow_default": true, "follow_preset": false }));
    assert_eq!(run.ui.ok(on, None), true);
    eventually("the session listens for Japanese", || asked() == ["en", "ko", "ja"] && run.capture.running(Source::Mic) == 1);
    let mark = run.ui.lines().len();
    choose_language(&run, "selected_your_languages", "1", KOREAN);
    run.ui.ok("/set/disable/transcription_send", None);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    assert!(run.ui.on(mark, on).is_empty());
    assert_eq!(asked(), ["en", "ko", "ja"]);
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["REALTIME_ASR_SETTINGS"]["mic"], chosen["mic"]);
    run.ui.stop();
}

#[test]
fn a_line_heard_from_the_preset_has_the_presets_language_and_not_another_of_the_same_code() {
    let providers = FakeProviders::start();
    let run = start_translating(&providers);
    *run.asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("haas-ja", &["zh"], false, &[])] });
    run.ui.ok("/set/data/realtime_asr_settings", Some(json!({ "mic": { "follow_preset": true } })));
    // Both are `zh` to the model. A line that is taken for the target's is not translated.
    let (traditional, simplified) = (("Chinese Traditional", "Taiwan"), ("Chinese Simplified", "China"));
    for (your, target) in [(traditional, simplified), (simplified, traditional)] {
        // Not the same language on both sides on the way: that takes the translator away.
        choose_language(&run, "selected_target_languages", "1", ENGLISH);
        choose_language(&run, "selected_your_languages", "1", your);
        choose_language(&run, "selected_target_languages", "1", target);
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        eventually("the microphone opened", || run.capture.running(Source::Mic) == 1);
        assert_eq!(run.asr.languages.lock().unwrap().last().unwrap(), "zh");
        let before = providers.seen_under(TRANSLATE).len();
        run.capture.hear(Source::Mic, &[speech(2000)]);
        eventually("the line is translated", || providers.seen_under(TRANSLATE).len() > before);
        run.ui.ok("/set/disable/transcription_send", None);
        eventually("the microphone closed", || run.capture.running(Source::Mic) == 0);
    }
    run.ui.stop();
}

#[test]
fn listening_hears_the_languages_of_the_others_and_lets_the_model_tell_several_apart() {
    for (detects, both) in [(true, "auto"), (false, "en")] {
        let run = start_following_the_preset(detects);
        let on = "/set/enable/transcription_receive";
        assert_eq!(run.ui.ok(on, None), true);
        let asked = || run.asr.languages.lock().unwrap().clone();
        eventually("the session listens for English", || asked() == ["en"]);
        run.ui.ok("/set/disable/transcription_receive", None);
        choose_language(&run, "selected_target_languages", "2", KOREAN);
        assert_eq!(run.ui.ok(on, None), true);
        eventually("the session listens for both", || asked() == ["en", both]);
        run.ui.ok("/set/disable/transcription_receive", None);
        run.ui.stop();
    }
}

#[test]
fn the_applied_workflow_is_heard_in_its_own_languages_whatever_the_settings_have() {
    let run = start_following_the_preset(true);
    choose_language(&run, "selected_your_languages", "1", KOREAN);
    let core = run.ui.backend.core();
    let own = core.save_project(core.default_project().duplicate("Korean".into())).unwrap();
    choose_language(&run, "selected_your_languages", "1", ENGLISH);
    let on = "/set/enable/transcription_send";
    let asked = || run.asr.languages.lock().unwrap().clone();
    for (project, languages) in [(own, &["ko"][..]), (core.default_project(), &["ko", "en"])] {
        assert!(core.select_project(project, core.delivery_epoch()));
        assert_eq!(run.ui.ok(on, None), true);
        eventually("the session listens for the workflow's language", || asked() == languages && run.capture.running(Source::Mic) == 1);
        if languages.len() == 1 {
            choose_language(&run, "selected_your_languages", "1", ("Japanese", "Japan"));
            choose_language(&run, "selected_your_languages", "1", ENGLISH);
        }
        run.ui.ok("/set/disable/transcription_send", None);
        eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
        assert_eq!(asked(), languages);
    }
    run.ui.stop();
}

/// Another node came up under the name of the one recorded, and the app has not been told yet that
/// the devices changed. The language alone changes: the session does not go on with that node.
#[test]
fn a_change_of_language_does_not_record_another_device_under_the_same_name() {
    use astarot_audio_routing::{graph::{self, Endpoint}, snapshot::{DefaultMic, Host, RawLists}};
    let usb = "alsa_input.usb-Test_Mic-00.analog-stereo";
    let endpoint = |serial| Endpoint { cookie: 7, serial, name: usb.into(), media_class: "Audio/Source".into() };
    let lists = |serial: u64| {
        let (mics, default) = graph::microphone_devices(&[
            json!({"type": graph::CORE, "info": {"cookie": 7}}),
            json!({"id": 10, "type": graph::NODE, "info": {"props": {
                "node.name": usb, "node.description": "USB Mic", "media.class": "Audio/Source",
                "object.serial": serial, "device.api": "alsa", "factory.name": "api.alsa.pcm.source"
            }}}),
        ]);
        RawLists {
            mic_devices: vec![("PipeWire".into(), mics)],
            default_mic_device: DefaultMic {
                host: Host { index: 0, name: "PipeWire".into() },
                device: default.unwrap_or_else(astarot_audio_routing::identity::Device::no_device),
            },
            ..RawLists::none()
        }
    };
    for auto in [false, true] {
        let fake = FakeAudio::with(lists(70));
        let saved = json!({ "AUTO_MIC_SELECT": auto, "SELECTED_MIC_HOST": "PipeWire", "SELECTED_MIC_DEVICE": "USB Mic",
            "SELECTED_MIC_DEVICE_ID": format!("pipewire:{usb}") });
        let run = start_changed(Platform::Linux, saved, true, None, None, RealtimeLimits::default(), |s| s.audio = fake.platform());
        *run.asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("haas-ja", &["ja", "en", "ko"], true, &[])] });
        run.ui.ok("/set/data/realtime_asr_settings", Some(json!({ "mic": { "follow_preset": true } })));
        run.capture.replace_endpoint(Source::Mic, endpoint(70), "USB Mic");
        run.capture.set_default(Source::Mic, Some(usb));
        choose_language(&run, "selected_your_languages", "1", ENGLISH);
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        eventually("the microphone opened", || run.capture.running(Source::Mic) == 1);

        // The same node: it goes on in the other language.
        choose_language(&run, "selected_your_languages", "1", KOREAN);
        eventually("the session listens for Korean", || run.asr.languages.lock().unwrap().as_slice() == ["en", "ko"] && run.capture.running(Source::Mic) == 1);

        let mark = run.ui.lines().len();
        run.capture.replace_endpoint(Source::Mic, endpoint(478), "USB Mic");
        fake.set(lists(478));
        choose_language(&run, "selected_your_languages", "1", ENGLISH);
        assert_eq!(switch_failure(&run, mark), "realtime_device_missing");
        eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
        assert!(run.capture.opened_endpoints().iter().all(|(_, endpoint)| endpoint.serial == 70), "auto {auto}: {:?}", run.capture.opened_endpoints());

        // Turned on again, it records the node that is there now.
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        eventually("the new node opened", || run.capture.running(Source::Mic) == 1);
        assert_eq!(run.capture.opened_endpoints().last().unwrap().1.serial, 478);
        run.ui.stop();
    }
}

#[test]
fn a_language_chosen_while_the_microphone_starts_is_the_one_it_listens_for() {
    let run = start_following_the_preset(true);
    let (listing, resume) = run.capture.hold_next_listing();
    let mark = run.ui.send("/set/enable/transcription_send", None);
    listing.recv_timeout(Duration::from_secs(5)).expect("the start looks its microphone up");
    // The language was read with the model's list, and no session is placed yet.
    assert_eq!(run.asr.requested("GET /v1/models"), 1);
    choose_language(&run, "selected_your_languages", "1", KOREAN);
    resume.send(()).unwrap();
    assert_eq!(run.ui.wait_endpoint(mark, "/set/enable/transcription_send")["result"], true);
    eventually("the session listens for Korean", || {
        run.asr.languages.lock().unwrap().last().is_some_and(|language| language == "ko") && run.capture.running(Source::Mic) == 1
    });
    assert!(run.ui.on(mark, "/set/disable/transcription_send").is_empty());
    run.ui.ok("/set/disable/transcription_send", None);
    run.ui.stop();
}

#[test]
fn external_realtime_asr_optional_auth_key_and_url_reentry_guard() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let recorded = Arc::clone(&seen);
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let auth = req
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("authorization").then(|| v.trim().to_owned())
                });
            recorded.lock().unwrap().push(auth);
            let body = r#"{"data":[{"id":"haas-ja","speech":{"task":"recognition","languages":["ja"],"options":[{"name":"language","choices":["ja"],"default":"ja"}]}}]}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });

    let run = start(Platform::Linux, json!({}), false);
    let base = format!("http://127.0.0.1:{port}");
    let updated = run.ui.ok("/set/data/realtime_asr_settings", Some(json!({ "server": "external", "base_url": base })));
    assert_eq!(updated["base_url"], base);

    // Initially no key is configured.
    assert_eq!(run.ui.ok("/get/data/realtime_asr_auth_key", None), json!({ "configured": false, "stored": false }));

    // Save an optional Bearer key: metadata only is returned, never the raw secret, and config.json stays clean.
    assert_eq!(
        run.ui.ok("/set/data/realtime_asr_auth_key", Some(json!("asr-lan-secret"))),
        json!({ "configured": true, "stored": true })
    );
    assert_eq!(run.ui.ok("/get/data/realtime_asr_auth_key", None), json!({ "configured": true, "stored": true }));
    let saved_text = serde_json::to_string(&run.ui.saved()).unwrap();
    assert!(!saved_text.contains("asr-lan-secret"), "secret must never be written to config.json");

    // External model survey carries the Bearer header.
    let models = run.ui.ok("/get/data/realtime_asr_models", Some(json!({ "source": "mic" })));
    assert_eq!(models["error_code"], Value::Null, "{models}");
    assert_eq!(models["models"][0]["id"], "haas-ja");

    // Changing base_url while a key is saved is refused with CREDENTIAL_REENTRY_REQUIRED.
    let other_url = format!("http://127.0.0.1:{}", common::net::free_port());
    let refused = run.ui.request("/set/data/realtime_asr_settings", Some(json!({ "base_url": other_url })));
    assert_eq!(error_code(&refused), "CREDENTIAL_REENTRY_REQUIRED", "{refused}");
    assert_eq!(run.ui.ok("/get/data/realtime_asr_settings", None)["base_url"], base);

    // Paired update changes URL and key atomically (and can clear the key when switching to a keyless server).
    let paired = run.ui.ok(
        "/set/data/realtime_asr_auth_key",
        Some(json!({ "url": other_url, "auth_key": "second-key" })),
    );
    assert_eq!(paired, json!({ "url": other_url, "configured": true, "stored": true }));
    assert_eq!(run.ui.ok("/get/data/realtime_asr_settings", None)["base_url"], other_url);

    // Clear key and point back to the mock server: survey omits Authorization header.
    assert_eq!(run.ui.ok("/delete/data/realtime_asr_auth_key", None), json!({ "configured": false, "stored": false }));
    run.ui.ok("/set/data/realtime_asr_settings", Some(json!({ "base_url": base })));
    let models = run.ui.ok("/get/data/realtime_asr_models", Some(json!({ "source": "mic" })));
    assert_eq!(models["error_code"], Value::Null, "{models}");

    server.join().unwrap();
    assert_eq!(*seen.lock().unwrap(), [Some("Bearer asr-lan-secret".into()), None]);
    run.ui.stop();
}

#[test]
fn speaker_node_app_target_lists_apps_opens_app_capture_and_reports_waiting_state() {
    use astarot_audio_routing::app_capture::{RunningAudioApp, SpeakerApp};

    let run = start(Platform::Linux, json!({}), true);
    run.capture.set_audio_apps(vec![
        RunningAudioApp { executable: "firefox".into(), label: "Firefox".into(), active_streams: 2 },
        RunningAudioApp { executable: "VRChat.exe".into(), label: "VRChat".into(), active_streams: 1 },
    ]);

    // Endpoint lists discovered audio apps.
    let listed = run.ui.ok("/get/data/selectable_speaker_app_options", None);
    assert_eq!(
        listed,
        json!([
            { "executable": "firefox", "label": "Firefox", "active_streams": 2 },
            { "executable": "VRChat.exe", "label": "VRChat", "active_streams": 1 },
        ])
    );

    let core = run.ui.backend.core();
    let app = SpeakerApp::new("VRChat.exe", "VRChat").unwrap();
    let mut plan = core.default_project().duplicate("VRChat Only".into());
    assert!(
        plan.graph
            .nodes
            .iter_mut()
            .find(|node| node.id == "in.speaker")
            .unwrap()
            .set_own(&NodeValue::SpeakerApp(Some(app.clone())))
    );
    let saved = core.save_project(plan).unwrap();
    assert!(core.select_project(saved, core.delivery_epoch()));

    // Start listening while the target app is not running yet -> waiting_for_app is surfaced.
    run.capture.set_app_waiting(true);
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), json!(true));
    let deadline = Instant::now() + Duration::from_secs(2);
    while !run.capture.opened().iter().any(|(src, target)| *src == Source::Speaker && target == "app:VRChat.exe") {
        assert!(Instant::now() < deadline, "expected app:VRChat.exe capture, got {:?}", run.capture.opened());
        std::thread::sleep(Duration::from_millis(10));
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while core.speaker_app_waiting().is_none() {
        assert!(Instant::now() < deadline, "waiting_for_app did not surface");
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!(state["speaker"]["device"], "VRChat");
    assert_eq!(state["speaker"]["target_app"], "VRChat");
    assert_eq!(state["speaker"]["waiting_for_app"], true);
    assert_eq!(core.speaker_app_waiting(), Some(app));

    // Once the target app starts, waiting_for_app clears automatically.
    run.capture.set_app_waiting(false);
    let deadline = Instant::now() + Duration::from_secs(2);
    while core.speaker_app_waiting().is_some() {
        assert!(Instant::now() < deadline, "waiting_for_app did not clear after app appeared");
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!(state["speaker"]["waiting_for_app"], false);

    // Stop listening and switch back to the default workflow (device mode): existing device capture still works.
    run.ui.ok("/set/disable/transcription_receive", None);
    assert!(core.select_project(core.default_project(), core.delivery_epoch()));
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), json!(true));
    let deadline = Instant::now() + Duration::from_secs(2);
    while !run.capture.opened().iter().any(|(src, target)| *src == Source::Speaker && target == "alsa.out") {
        assert!(Instant::now() < deadline, "expected device loopback alsa.out after switching back, got {:?}", run.capture.opened());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(core.speaker_app_waiting(), None);
    run.ui.stop();
}

#[test]
fn own_voice_without_local_evidence_holds_the_final_before_translation() {
    check_own_voice_review(speech(2000));
}

#[test]
fn own_voice_holds_quiet_finals_instead_of_dropping_them() {
    check_own_voice_review(Sound { level: 600, duration: Duration::from_millis(1500) });
}

fn check_own_voice_review(sound: Sound) {
    let fake = FakeVr::running();
    let run = start_with_vr(Platform::Linux, json!({"EXPERIMENTAL_FEATURES":{"own_voice":true}, "OVERLAY_LARGE_LOG":true}), true, Some(fake.clone()));
    eventually("overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    run.capture.set_format(Source::Mic, 16000, 1);
    run.asr.behaviour.realtime_places.store(true, Ordering::SeqCst);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || !run.capture.opened().is_empty());
    run.capture.hear(Source::Mic, &[sound]);
    assert_eq!(run.caption(mark, "outcome")["reason"], "held");
    assert!(!run.caption(mark, "final")["text"].as_str().unwrap().is_empty());
    assert!(run.ui.on(mark, "/run/realtime_caption").iter().all(|l| l["result"]["state"] != "translated"));
    assert_eq!(run.chatbox_text(Duration::from_millis(300)), None);
    let core = run.ui.backend.core();
    let queued = core.overlay_captions_queued();
    eventually("captions drained", || core.overlay_captions_drawn(queued));
    assert!(fake.calls_on(large, "raw").iter().all(|call| call.ends_with(" 1x1")));
    run.ui.ok("/set/data/experimental_features", Some(json!({"own_voice":false,"retired_trial":null})));
    eventually("switch releases the microphone", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.ui.ok("/get/data/experimental_features", None)["own_voice"], false);
    run.ui.stop();
}

#[test]
fn realtime_mic_blocks_fire_the_workflow_level_trigger() {
    let run = start(Platform::Linux, json!({"SEND_MESSAGE_TO_VRC": true}), true);
    run.asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    common::fake_capture::apply_mic_level_workflow(&run.ui);
    assert!(run.capture.opened().is_empty());
    run.ui.ok("/set/enable/transcription_send", None);
    eventually("microphone open", || run.capture.running(Source::Mic) == 1);
    run.capture.hear(Source::Mic, &[speech(300)]);
    assert_eq!(run.chatbox_text(Duration::from_secs(4)).as_deref(), Some("level"));
    run.ui.stop();
}
