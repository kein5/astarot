//! The VR overlays through the protocol (#282): turning the subtitle logs on and off with and
//! without SteamVR, settings reaching the running overlay, moving a log with a controller,
//! failures and shut-down. SteamVR is a stand-in; no VR runtime runs.

mod common;

use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use astarot_core::vr_overlay::runtime::fake::FakeVr;
use astarot_core::vr_overlay::runtime::{ControllerState, GRIP_MASK, Session, Vr, VrError};
use astarot_core::vr_overlay::{math, pose};

/// SteamVR whose OpenVR library starts missing and can become available for a retry.
struct SwitchableLibrary {
    missing: Arc<std::sync::atomic::AtomicBool>,
    inner: FakeVr,
}

impl Vr for SwitchableLibrary {
    fn runtime_running(&self) -> bool {
        self.inner.runtime_running()
    }
    fn connect(&self) -> Result<Box<dyn Session>, VrError> {
        if self.missing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(VrError("openvr_api_not_found".into()));
        }
        self.inner.connect()
    }
}

fn with_vr(vr: Arc<dyn Vr>, saved: Option<Value>) -> Ui {
    common::warm_system_fonts();
    let base = Setup::default();
    let services = base.services.with(|s| s.vr.runtime = vr);
    Ui::with(Setup { services, saved, ..Setup::default() })
}

fn wait(what: &str, ok: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_overlay_starts_with_the_saved_switches_and_stops_with_the_shut_down() {
    let fake = FakeVr::running();
    let ui = with_vr(Arc::new(fake.clone()), Some(json!({ "OVERLAY_SMALL_LOG": true })));
    ui.ready();
    // The engine opens the session, then makes the two logs one by one (#861: on a slow runner,
    // not all of the overlays were made when the session was seen open).
    wait("connected to SteamVR", || fake.with(|s| s.sessions_open) == 1 && fake.built());
    let keys: Vec<String> = fake.with(|s| s.created.iter().map(|(k, _)| k.clone()).collect());
    assert_eq!(&keys[..2], ["ASTAROT0", "ASTAROT1"]);
    ui.ok("/run/shutdown", None);
    assert_eq!(fake.with(|s| s.sessions_open), 0, "the shut-down closes SteamVR");
    let calls = fake.with(|s| s.calls.len());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.with(|s| s.calls.len()), calls, "nothing after the shut-down");
    ui.stop();
}

#[test]
fn a_log_turns_on_without_steamvr_and_connects_once_it_runs() {
    let fake = FakeVr::default();
    let ui = with_vr(Arc::new(fake.clone()), Some(json!({ "VR_LAUNCHER": false })));
    ui.ready();
    assert_eq!(ui.ok("/set/enable/overlay_large_log", None), true);
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(fake.with(|s| s.connects), 0, "waits for SteamVR");
    assert_eq!(ui.ok("/run/send_text_overlay", Some(json!("sample"))), "sample", "nothing to show yet");
    fake.with(|s| {
        s.running = true;
        s.hands_connected = true;
    });
    wait("connected", || fake.with(|s| s.sessions_open) == 1 && fake.handle("ASTAROT1").is_some());
    wait("overlays made", || fake.calls_on(fake.handle("ASTAROT1").unwrap(), "width").len() == 1);
    let large = fake.handle("ASTAROT1").unwrap();
    assert_eq!(fake.calls_on(large, "width"), [format!("width {large} 0.2500")], "the large log is a quarter of its stored width");

    assert_eq!(ui.ok("/run/send_text_overlay", Some(json!("サンプル"))), "サンプル");
    let (width, height) = fake.with(|s| s.raw[&large]);
    assert_eq!(width, 1010, "960 px and the margins");
    assert!(height > 200, "five sample messages");

    // The last log off stops the overlay.
    assert_eq!(ui.ok("/set/disable/overlay_large_log", None), false);
    assert_eq!(fake.with(|s| s.raw[&large]), (1, 1), "cleared first");
    assert_eq!(fake.with(|s| s.sessions_open), 0);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["OVERLAY_LARGE_LOG"], false);
    ui.stop();
}

#[test]
fn the_launcher_runs_the_overlay_by_itself_and_leaves_the_logs_alone() {
    let fake = FakeVr::running();
    let ui = with_vr(Arc::new(fake.clone()), None);
    ui.ready();
    assert_eq!(ui.ok("/get/data/vr_launcher", None), true, "on until the user turns it off");
    wait("connected", || fake.handle("ASTAROT_launcher").is_some() && fake.handle("ASTAROT_panel").is_some());

    // With a log on too, turning the launcher off keeps the log's connection.
    assert_eq!(ui.ok("/set/enable/overlay_large_log", None), true);
    assert_eq!(ui.ok("/set/disable/vr_launcher", None), false);
    let launcher = fake.handle("ASTAROT_launcher").unwrap();
    assert!(fake.with(|s| s.destroyed.contains(&launcher)));
    assert_eq!(fake.with(|s| (s.connects, s.sessions_open)), (1, 1));
    // The other way round, the last log off keeps the launcher's.
    assert_eq!(ui.ok("/set/enable/vr_launcher", None), true);
    assert_eq!(ui.ok("/set/disable/overlay_large_log", None), false);
    assert_eq!(fake.with(|s| (s.connects, s.sessions_open)), (1, 1));
    assert_eq!(ui.ok("/set/disable/vr_launcher", None), false);
    assert_eq!(fake.with(|s| s.sessions_open), 0, "the last one off stops the overlay");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["VR_LAUNCHER"], false);
    ui.stop();
}

#[test]
fn settings_reach_the_running_overlay() {
    let fake = FakeVr::running();
    let ui = with_vr(Arc::new(fake.clone()), None);
    ui.ready();
    assert_eq!(ui.ok("/set/enable/overlay_small_log", None), true);
    wait("connected", || fake.handle("ASTAROT0").is_some() && !fake.calls_on(fake.handle("ASTAROT0").unwrap(), "relative").is_empty());
    let small = fake.handle("ASTAROT0").unwrap();
    let mut settings = ui.ok("/get/data/overlay_small_log_settings", None);
    settings["x_pos"] = json!(0.25);
    settings["ui_scaling"] = json!(1.5);
    settings["tracker"] = json!("LeftHand");
    assert_eq!(ui.ok("/set/data/overlay_small_log_settings", Some(settings.clone())), settings);
    assert!(fake.calls_on(small, "relative").last().unwrap().starts_with(&format!("relative {small} 1 ")), "follows the left hand");
    assert_eq!(fake.calls_on(small, "width").last().unwrap(), &format!("width {small} 1.5000"));
    ui.stop();
}

#[test]
fn a_missing_library_stops_the_overlay_but_keeps_the_requested_switch() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let fake = FakeVr::running();
    let missing = Arc::new(AtomicBool::new(true));
    let vr = Arc::new(SwitchableLibrary { missing: Arc::clone(&missing), inner: fake.clone() });
    let ui = with_vr(vr, Some(json!({ "VR_LAUNCHER": false })));
    ui.ready();
    let mark = ui.send("/set/enable/overlay_small_log", None);
    let failure = ui.wait_endpoint(mark, "/run/message_output_error");
    assert_eq!(failure["status"], 400);
    assert_eq!(failure["result"]["error_code"], "OVERLAY_RUNTIME_FAILED");
    assert_eq!(failure["result"]["data"], json!({ "reason": "runtime" }));
    assert_eq!(ui.ok("/get/data/overlay_small_log", None), true);

    missing.store(false, Ordering::SeqCst);
    assert_eq!(ui.ok("/set/enable/overlay_small_log", None), true);
    wait("reconnected after library became available", || fake.with(|s| s.sessions_open) == 1 && fake.built());
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["OVERLAY_SMALL_LOG"], true);
    assert_eq!(ui.saved()["VR_LAUNCHER"], false);
    ui.stop();
}

#[test]
fn a_failed_upload_keeps_the_saved_switches_and_allows_a_retry() {
    // An upload that keeps failing after the reconnect.
    let fake = FakeVr::running();
    let ui = with_vr(Arc::new(fake.clone()), None);
    ui.ready();
    ui.ok("/set/enable/overlay_small_log", None);
    ui.ok("/set/enable/overlay_large_log", None);
    wait("connected", || fake.with(|s| s.sessions_open) == 1 && fake.built());
    fake.with(|s| s.fail_raw = true);
    let mark = ui.send("/run/send_text_overlay", Some(json!("x")));
    assert_eq!(ui.wait_endpoint(mark, "/run/send_text_overlay")["status"], 200);
    let failure = ui.wait_endpoint(mark, "/run/message_output_error");
    assert_eq!(failure["result"]["data"], json!({ "reason": "runtime" }));
    assert_eq!(failure["result"]["error_code"], "OVERLAY_RUNTIME_FAILED");
    wait("failed session closed", || fake.with(|s| s.sessions_open) == 0);
    for switch in ["overlay_small_log", "overlay_large_log", "vr_launcher"] {
        assert_eq!(ui.ok(&format!("/get/data/{switch}"), None), true, "{switch}");
    }

    fake.with(|s| s.fail_raw = false);
    assert_eq!(ui.ok("/set/enable/overlay_large_log", None), true);
    wait("reconnected", || fake.with(|s| s.sessions_open) == 1 && fake.built());
    ui.ok("/run/shutdown", None);
    let saved = ui.saved();
    for key in ["OVERLAY_SMALL_LOG", "OVERLAY_LARGE_LOG", "VR_LAUNCHER"] {
        assert_eq!(saved[key], true, "{key}");
    }
    ui.stop();
}

#[test]
fn a_message_the_vr_log_cannot_show_is_reported_for_that_output() {
    // #394: the pipeline said nothing when the overlay could not show a message.
    let fake = FakeVr::running();
    let ui = with_vr(Arc::new(fake.clone()), Some(json!({ "OVERLAY_LARGE_LOG": true })));
    ui.ready();
    wait("the overlays built", || fake.built());
    // SteamVR takes the reconnect but refuses the picture again.
    fake.with(|s| s.fail_pictures = true);
    let mark = ui.lines().len();
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "hello" })));
    assert_eq!(answer["id"], "m1", "{answer}");
    assert_eq!(answer["output_failures"], json!([{ "output": "overlay_large", "error_code": "MESSAGE_OUTPUT_FAILED" }]));
    let failure = ui.wait_from(mark, "the output failure", |l| {
        l["endpoint"] == "/run/message_output_error" && l["result"]["error_code"] == "MESSAGE_OUTPUT_FAILED"
    });
    assert_eq!(failure["status"], 400);
    assert_eq!(
        failure["result"]["data"],
        json!({ "id": "m1", "source": "chat", "output": "overlay_large", "error_code": "MESSAGE_OUTPUT_FAILED" })
    );
    ui.stop();
}

#[test]
fn a_log_is_moved_with_a_controller_and_its_place_is_saved() {
    let fake = FakeVr::running();
    fake.set_controller(2, Some(ControllerState::default()));
    fake.set_pose(2, None);
    // The large log 1 m in front of the headset (at the origin, looking down -Z), 0.4 m wide: a
    // quarter of its stored scale. A place on the head is measured from 40 cm below the eyes.
    let place = json!({
        "x_pos": 0.0, "y_pos": 0.4, "z_pos": 0.0, "x_rotation": 0.0, "y_rotation": 0.0, "z_rotation": 0.0,
        "display_duration": 60, "fadeout_duration": 0, "opacity": 1.0, "ui_scaling": 1.6, "tracker": "HMD",
    });
    let ui = with_vr(Arc::new(fake.clone()), Some(json!({ "OVERLAY_LARGE_LOG": true, "OVERLAY_LARGE_LOG_SETTINGS": place })));
    ui.ready();
    wait("the overlays built", || fake.built());
    assert_eq!(ui.ok("/run/send_text_overlay", Some(json!("sample"))), "sample");
    let large = fake.handle("ASTAROT1").unwrap();
    wait("the sample shown", || fake.with(|s| s.raw[&large].0 > 1 && s.visible.contains(&large)));

    // The right controller 60 cm in front of the log, its laser (12 degrees up) on it.
    let aim = |x: f64, y: f64| {
        let mut ray = math::IDENTITY;
        (ray[0][3], ray[1][3], ray[2][3]) = (x, y, -0.4);
        let untilt = math::inverse(&pose::laser_tilt(pose::LASER_PITCH_UP_DEG)).unwrap();
        fake.set_pose(2, Some(math::mul(&ray, &untilt)));
    };
    let press = |buttons: u64| fake.set_controller(2, Some(ControllerState { pressed: buttons, axis: (0.0, 0.0) }));
    let held = || fake.with(|s| s.colors.get(&large).is_some_and(|colour| *colour != [1.0, 1.0, 1.0]));
    aim(0.0, 0.0);
    wait("the laser points at the log", || fake.handle("ASTAROT_pointer_dot").is_some_and(|dot| fake.with(|s| s.visible.contains(&dot))));

    // The grip holds the log; moved up and let go, its place is saved and the UI hears it.
    let mark = ui.lines().len();
    press(GRIP_MASK);
    wait("held", held);
    aim(0.0, 0.2);
    wait("the log follows", || fake.with(|s| s.world(large)).is_some_and(|world| math::translation(&world)[1] > 0.1));
    press(0);
    let told = ui.wait_from(mark, "the place", |l| l["endpoint"] == "/run/overlay_large_log_settings")["result"].clone();
    assert!(told["y_pos"].as_f64().unwrap() > 0.5, "{told}");
    assert_eq!(told["ui_scaling"].as_f64().unwrap(), 1.6, "the stored scale stays: {told}");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["OVERLAY_LARGE_LOG_SETTINGS"], told);
    ui.stop();
}

/// A font file with only a `name` table naming its family (Windows platform, English).
fn name_only_font(family: &str) -> Vec<u8> {
    let records = [(1u16, family), (2u16, "Regular")];
    let mut strings = Vec::new();
    let mut table = Vec::new();
    for value in [0u16, records.len() as u16, (6 + 12 * records.len()) as u16] {
        table.extend_from_slice(&value.to_be_bytes());
    }
    for (id, text) in records {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for value in [3u16, 1, 0x409, id, bytes.len() as u16, strings.len() as u16] {
            table.extend_from_slice(&value.to_be_bytes());
        }
        strings.extend(bytes);
    }
    table.extend(strings);
    let mut file = Vec::new();
    file.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    file.extend_from_slice(&1u16.to_be_bytes());
    file.extend_from_slice(&[0; 6]);
    file.extend_from_slice(b"name");
    file.extend_from_slice(&0u32.to_be_bytes());
    file.extend_from_slice(&28u32.to_be_bytes());
    file.extend_from_slice(&(table.len() as u32).to_be_bytes());
    file.extend(table);
    file
}

#[test]
fn the_subtitle_font_is_chosen_from_the_system_and_checked() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("example.ttf"), name_only_font("Example Sans")).unwrap();
    let fonts_folder = folder.path().to_path_buf();
    let base = Setup::default();
    let services = base.services.with(|s| {
        s.vr.fonts = Arc::new(move |_| Arc::new(astarot_core::vr_overlay::fonts::FontLibrary::only(vec![fonts_folder.clone()])));
    });
    let ui = Ui::with(Setup { services, ..Setup::default() });
    let ready = ui.ready();
    assert_eq!(ready["/get/data/overlay_font_family"], "", "automatic by default");
    assert!(ready.get("/get/data/overlay_font_missing_languages").is_none(), "asked for by the settings, not at start-up");

    assert_eq!(ui.ok("/set/data/overlay_font_family", Some(json!(" Example Sans "))), "Example Sans");
    assert_eq!(ui.ok("/set/data/overlay_font_family", Some(json!("example sans"))), "example sans", "any case");
    // Not on this system: refused, the current family given back.
    let answer = ui.request("/set/data/overlay_font_family", Some(json!("Missing Sans")));
    assert_eq!(error_code(&answer), "OVERLAY_FONT_NOT_FOUND");
    assert_eq!(answer["result"]["data"], "example sans");
    for bad in [json!("a\nb"), json!(5), json!("x".repeat(257)), json!("   x\u{7}")] {
        let answer = ui.request("/set/data/overlay_font_family", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
        assert_eq!(answer["result"]["data"], "example sans");
    }
    // The stand-in font draws nothing: every checked language is reported missing.
    assert_eq!(
        ui.ok("/get/data/overlay_font_missing_languages", None),
        json!(["Japanese", "Korean", "Chinese Simplified", "Chinese Traditional"])
    );
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["OVERLAY_FONT_FAMILY"], "example sans");
    ui.stop();

    // A blank answer goes back to automatic.
    let ui = Ui::with(Setup { saved: Some(json!({ "OVERLAY_FONT_FAMILY": "Gone Sans" })), ..Setup::default() });
    assert_eq!(ui.ready()["/get/data/overlay_font_family"], "Gone Sans", "a saved family that is gone stays (drawn automatically)");
    assert_eq!(ui.ok("/set/data/overlay_font_family", Some(json!(""))), "");
    ui.stop();
}

#[test]
fn a_diarized_caption_names_its_speakers_and_the_large_log_draws_their_names() {
    // #447 end to end: a server with a diarization model on a GPU, the game audio's captions
    // with speakers, a name given to one voice, and the VR large log drawn again with it.
    use common::fake_asr::{FakeAsr, diarization_model, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use astarot_transcription::capture::Source;

    let asr = FakeAsr::start();
    // One utterance, when the test speaks (below).
    asr.behaviour.realtime_after.store(0, std::sync::atomic::Ordering::SeqCst);
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [
        recognition_model("haas-ja", &["ja"], false, &["keywords"]),
        diarization_model("nemotron-3-diarization", "Vulkan0"),
    ] });
    *asr.behaviour.speakers.lock().unwrap() = json!([
        { "speaker": "A", "start_ms": 0, "end_ms": 900 },
        { "speaker": "B", "start_ms": 1000, "end_ms": 1800 },
        // Too short to count while others spoke longer.
        { "speaker": "C", "start_ms": 1800, "end_ms": 1900 },
    ]);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let fake = FakeVr::running();
    common::warm_system_fonts();
    let base = Setup::default();
    let services = base.services.with(|s| { s.vr.runtime = Arc::new(fake.clone()); s.transcription.capture = capture.factory(); });
    let saved = json!({
        "OVERLAY_LARGE_LOG": true,
        "OSC_IP_ADDRESS": "127.0.0.2",
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    let ui = Ui::with(Setup { services, saved: Some(saved), platform: astarot_core::config::Platform::Linux, ..Setup::default() });
    ui.ready();
    wait("the overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the game audio is captured", || capture.opened() == vec![(Source::Speaker, "alsa.out".to_string())]);
    // The game audio's session asks the server to tell the voices apart.
    wait("the session is configured", || !asr.diarization.lock().unwrap().is_empty());
    assert_eq!(asr.diarization.lock().unwrap()[0], json!({}));
    let before = fake.calls_on(large, "raw").len();
    // The server tells one utterance and no more. One told near the stop is still drawn on the
    // large log after it (the captions shown stay): late on a slow runner, it counted as the
    // name's drawing, or as a drawing for another session's name (#861).
    asr.behaviour.realtime_announce.store(1, std::sync::atomic::Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(2000)]);
    let caption = |state: &str| {
        ui.wait_from(mark, state, |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == state)["result"].clone()
    };
    let final_ = caption("final");
    assert_eq!(final_["speakers"], json!(["A", "B"]), "the voices that spoke long enough, in order");
    assert_eq!(caption("partial")["speakers"], json!([]), "a partial caption names no one");
    assert_eq!(caption("translated")["speakers"], json!(["A", "B"]));
    // Each caption row was queued for the large log before it reached the UI (#861).
    let core = ui.backend.core().clone();
    let queued = core.overlay_captions_queued();
    wait("the captions drawn", || core.overlay_captions_drawn(queued));
    assert!(fake.calls_on(large, "raw").len() > before, "the caption drawn on the large log");

    // Listening stops, so that no newer caption draws the log; the captions shown stay.
    let namespace = final_["namespace"].as_str().unwrap().to_string();
    assert_eq!(ui.ok("/set/disable/transcription_receive", None), false);
    wait("the capture stopped", || capture.running(Source::Speaker) == 0);
    // The session closed: it reads no update after, and its end discards no pending caption
    // (#861; the end drew the log again before, even with nothing to discard).
    wait("the session closed", || ui.ok("/get/data/realtime_asr_state", None)["speaker"]["state"] == "closed");
    // A name for one voice of this session: answered as kept, and the large log drawn again.
    let drawn = fake.calls_on(large, "raw").len();
    let named = ui.ok("/set/data/speaker_names", Some(json!({ "namespace": namespace, "names": { "A": "ミカ" } })));
    assert_eq!(named, json!({ "namespace": namespace, "names": { "A": "ミカ" } }));
    wait("the large log drawn with the name", || fake.calls_on(large, "raw").len() > drawn);
    // Another session's names change nothing on screen.
    std::thread::sleep(Duration::from_millis(200));
    let drawn = fake.calls_on(large, "raw").len();
    ui.ok("/set/data/speaker_names", Some(json!({ "namespace": "another", "names": { "A": "別の人" } })));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(fake.calls_on(large, "raw").len(), drawn);

    ui.flush_log();
    let log = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default();
    assert!(!log.contains("ミカ") && !log.contains("別の人"), "a name reached process.log");
    ui.stop();
}

#[test]
fn a_sent_message_is_drawn_on_the_running_large_log() {
    let fake = FakeVr::running();
    let ui = with_vr(Arc::new(fake.clone()), Some(json!({ "OVERLAY_LARGE_LOG": true })));
    ui.ready();
    // Built, not only made: the small log's first, empty picture came after the large log was
    // made on a slow runner, and counted as the message (#861).
    wait("the overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    let panel = fake.handle("ASTAROT_panel").unwrap();
    let order = |handle| fake.calls_on(handle, "sort").last()
        .map_or(0, |call| call.split_whitespace().last().unwrap().parse::<u32>().unwrap());
    assert!(order(panel) > 0);
    ui.ok("/run/send_text_overlay", Some(json!("sample")));
    assert!(order(large) > order(panel), "the settings sample covers the panel");
    let before = fake.calls_on(large, "raw").len();
    let small = fake.handle("ASTAROT0").unwrap();
    let small_before = fake.calls_on(small, "raw").len();
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "hello" })));
    assert_eq!(answer["id"], "m1", "{answer}");
    wait("the message drawn on the large log", || fake.calls_on(large, "raw").len() > before);
    assert_eq!(order(large), 0, "ordinary captions return to SteamVR's default order");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.calls_on(small, "raw").len(), small_before, "a sent message stays off the small log");
    ui.stop();
}

/// The game audio's realtime tests below take turns: each starts a speech server, a capture and
/// the fonts, and the small log's test waits on timing that another one running beside it upset
/// (#1077).
static GAME_AUDIO: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_game_audio_s_captions_stay_off_the_large_log_while_their_route_is_off() {
    // #1077: with the others' voice route to the subtitles off, a realtime utterance draws no
    // caption on the large log. Turning the route off clears earlier partials separately.
    let _turn = GAME_AUDIO.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    use common::fake_asr::{FakeAsr, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use astarot_transcription::capture::Source;

    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, std::sync::atomic::Ordering::SeqCst);
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("haas-ja", &["ja"], false, &["keywords"])] });
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let fake = FakeVr::running();
    common::warm_system_fonts();
    let base = Setup::default();
    let services = base.services.with(|s| { s.vr.runtime = Arc::new(fake.clone()); s.transcription.capture = capture.factory(); });
    let saved = json!({
        "OVERLAY_LARGE_LOG": true,
        "OSC_IP_ADDRESS": "127.0.0.2",
        "ROUTE_SWITCHES": { "speaker_caption": { "on": false, "translate": true } },
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    let ui = Ui::with(Setup { services, saved: Some(saved), platform: astarot_core::config::Platform::Linux, ..Setup::default() });
    ui.ready();
    wait("the overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    let heights = || -> Vec<u32> {
        fake.calls_on(large, "raw")
            .iter()
            .filter_map(|call| call.rsplit(' ').next()?.split_once('x').map(|(_, h)| h.parse().unwrap()))
            .filter(|&height| height > 1)
            .collect()
    };

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the game audio is captured", || capture.opened() == vec![(Source::Speaker, "alsa.out".to_string())]);
    asr.behaviour.realtime_announce.store(1, std::sync::atomic::Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(2000)]);
    // The main window's log still gets the captions.
    ui.wait_from(mark, "final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final");
    let core = ui.backend.core().clone();
    let queued = core.overlay_captions_queued();
    wait("the captions handled", || core.overlay_captions_drawn(queued));
    assert_eq!(heights(), Vec::<u32>::new(), "no caption drawn on the large log");
    ui.stop();
}

#[test]
fn turning_the_game_audio_s_route_off_takes_its_partial_off_the_large_log() {
    // #1077: a partial of the others' voice drawn while their route to the subtitles was on goes
    // as soon as the route is turned off, though its utterance never ends.
    let _turn = GAME_AUDIO.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    use common::fake_asr::{FakeAsr, RealtimeFault, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use astarot_transcription::capture::Source;

    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, std::sync::atomic::Ordering::SeqCst);
    *asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(0);
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("haas-ja", &["ja"], false, &["keywords"])] });
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let fake = FakeVr::running();
    common::warm_system_fonts();
    let base = Setup::default();
    let services = base.services.with(|s| { s.vr.runtime = Arc::new(fake.clone()); s.transcription.capture = capture.factory(); });
    let saved = json!({
        "OVERLAY_LARGE_LOG": true,
        "OSC_IP_ADDRESS": "127.0.0.2",
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    let ui = Ui::with(Setup { services, saved: Some(saved), platform: astarot_core::config::Platform::Linux, ..Setup::default() });
    ui.ready();
    wait("the overlays built", || fake.built());
    let large = fake.handle("ASTAROT1").unwrap();
    let last_height = || -> Option<u32> {
        fake.calls_on(large, "raw").iter().rev().find_map(|call| call.rsplit(' ').next()?.split_once('x').map(|(_, h)| h.parse().unwrap()))
    };

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the game audio is captured", || capture.opened() == vec![(Source::Speaker, "alsa.out".to_string())]);
    asr.behaviour.realtime_announce.store(1, std::sync::atomic::Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(2000)]);
    ui.wait_from(mark, "a partial", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "partial");
    wait("the partial drawn", || last_height().is_some_and(|height| height > 1));

    ui.ok("/set/data/route_switches", Some(json!({ "speaker_caption": { "on": false } })));
    wait("the partial taken off", || last_height() == Some(1));
    ui.stop();
}

#[test]
fn the_game_audio_s_realtime_finals_reach_the_small_log_under_who_spoke() {
    // #447: the small log shows a realtime final of the game audio as it shows a message, once
    // translated, with the voices the server told apart written above it.
    let _turn = GAME_AUDIO.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    use common::fake_asr::{FakeAsr, diarization_model, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use astarot_transcription::capture::Source;

    let asr = FakeAsr::start();
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [
        recognition_model("haas-ja", &["ja"], false, &["keywords"]),
        diarization_model("nemotron-3-diarization", "Vulkan0"),
    ] });
    *asr.behaviour.speakers.lock().unwrap() = json!([
        { "speaker": "A", "start_ms": 0, "end_ms": 900 },
        { "speaker": "B", "start_ms": 1000, "end_ms": 1800 },
    ]);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let fake = FakeVr::running();
    common::warm_system_fonts();
    let base = Setup::default();
    let services = base.services.with(|s| { s.vr.runtime = Arc::new(fake.clone()); s.transcription.capture = capture.factory(); });
    let saved = json!({
        "OVERLAY_SMALL_LOG": true,
        "OSC_IP_ADDRESS": "127.0.0.2",
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    let ui = Ui::with(Setup { services, saved: Some(saved), platform: astarot_core::config::Platform::Linux, ..Setup::default() });
    ui.ready();
    wait("the small log made", || fake.handle("ASTAROT0").is_some());
    let small = fake.handle("ASTAROT0").unwrap();
    // The heights of the pictures shown, leaving out the empty ones the overlays start with.
    let heights = || -> Vec<u32> {
        fake.calls_on(small, "raw")
            .iter()
            .filter_map(|call| call.rsplit(' ').next()?.split_once('x').map(|(_, h)| h.parse().unwrap()))
            .filter(|&height| height > 1)
            .collect()
    };

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the game audio is captured", || capture.opened() == vec![(Source::Speaker, "alsa.out".to_string())]);
    wait("the session is configured", || !asr.diarization.lock().unwrap().is_empty());
    assert!(heights().is_empty(), "nothing is drawn before a caption");
    capture.hear(Source::Speaker, &[speech(2000)]);
    let translated = ui.wait_from(mark, "translated", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "translated");
    assert_eq!(translated["result"]["speakers"], json!(["A", "B"]));
    wait("the final drawn on the small log", || !heights().is_empty());
    let told_apart = heights()[0];

    // Voices not told apart: the same message without the row of who spoke. The caption comes
    // first, so that a failure says whether the final or its picture did not come.
    let mark = ui.lines().len();
    *asr.behaviour.speakers.lock().unwrap() = Value::Null;
    capture.hear(Source::Speaker, &[speech(2000)]);
    ui.wait_from(mark, "a translated caption without speakers", |l| {
        l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "translated" && l["result"]["speakers"] == json!([])
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !heights().iter().any(|&height| height < told_apart) {
        if Instant::now() >= deadline {
            let captions: Vec<String> = ui.lines()[mark..]
                .iter()
                .filter(|l| l["endpoint"] == "/run/realtime_caption")
                .map(|l| format!("{} {}", l["result"]["state"], l["result"]["speakers"]))
                .collect();
            panic!("a final drawn without who spoke: told apart {told_apart}, heights {:?}, captions since {captions:?}", heights());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.stop();
}

#[test]
fn a_slow_small_log_picture_does_not_keep_the_final_past_its_expiry() {
    // #447: the single-line overlay's picture of a realtime final is drawn on the overlay's
    // caption thread. A picture that takes longer than the final's expiry (2 s after it came),
    // as the fonts read for the first time do on a cold PC, must not keep the final from being
    // delivered; the picture follows.
    use common::fake_asr::{FakeAsr, diarization_model, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use astarot_transcription::capture::Source;

    let asr = FakeAsr::start();
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [
        recognition_model("haas-ja", &["ja"], false, &["keywords"]),
        diarization_model("nemotron-3-diarization", "Vulkan0"),
    ] });
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let fake = FakeVr::running();
    common::warm_system_fonts();
    let base = Setup::default();
    let services = base.services.with(|s| { s.vr.runtime = Arc::new(fake.clone()); s.transcription.capture = capture.factory(); });
    let saved = json!({
        "OVERLAY_SMALL_LOG": true,
        "OSC_IP_ADDRESS": "127.0.0.2",
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    let ui = Ui::with(Setup { services, saved: Some(saved), platform: astarot_core::config::Platform::Linux, ..Setup::default() });
    ui.ready();
    wait("the overlays built", || fake.built());
    let small = fake.handle("ASTAROT0").unwrap();
    let drawn = || fake.calls_on(small, "raw").iter().any(|call| !call.ends_with(" 1x1"));
    fake.with(|s| s.slow_pictures = Some(Duration::from_millis(2500)));

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the game audio is captured", || capture.opened() == vec![(Source::Speaker, "alsa.out".to_string())]);
    wait("the session is configured", || !asr.diarization.lock().unwrap().is_empty());
    capture.hear(Source::Speaker, &[speech(2000)]);
    let outcome = ui.wait_from(mark, "an outcome", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "outcome");
    assert_eq!(outcome["result"]["outcome"], "delivered", "{outcome}");
    wait("the slow picture shown after the final was delivered", drawn);
    ui.stop();
}
