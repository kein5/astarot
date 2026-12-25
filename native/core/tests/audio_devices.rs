//! The audio devices over the connection the UI uses (Issue #285; `native/audio-routing`): the
//! lists and their options, choosing by name, by ID and by host with the values to roll back to,
//! Auto Select following the OS default, the lists following plugged and unplugged devices, the
//! order of the notifications, what is saved, choices saved by the Python backend, the start-up
//! snapshot, and the virtual microphone guide. The devices are in memory (`common::fake_audio`).

mod common;

use common::fake_audio::{CableSetup, FakeAudio, wasapi_id, windows};
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};
use astarot_audio_routing::manager::Topology;
use astarot_audio_routing::snapshot::RawLists;
use std::sync::{Arc, Mutex};
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::selection::Saved;
use astarot_core::controller::audio_devices::{CaptureOwner, Reopened, Source};
use astarot_core::controller::messages::plan::node_values::NodeValue;

const A: &str = "mic:Windows WASAPI:{a}";
const H: &str = "mic:Windows WASAPI:{h}";
const S: &str = "speaker:2:{s}";
const P: &str = "speaker:2:{p}";

/// Two microphones (the headset is the default) and two speakers (the speakers are the default).
fn pc() -> RawLists {
    windows(&[("Mic A", "{a}"), ("Headset Mic", "{h}")], Some("{h}"), &[("Speakers", "{s}"), ("Headphones", "{p}")], Some("{s}"))
}

fn start_in(fake: &FakeAudio, saved: Option<Value>, dir: Option<&Path>) -> Ui {
    let services = Setup::default().services.with(|s| s.audio = fake.platform());
    Ui::with(Setup { saved, services, dir: dir.map(Path::to_path_buf), ..Setup::default() })
}

fn start(fake: &FakeAudio, saved: Value) -> Ui {
    start_in(fake, Some(saved), None)
}

fn manual() -> Value {
    json!({ "AUTO_MIC_SELECT": false, "AUTO_SPEAKER_SELECT": false })
}

fn names(lines: &[Value]) -> Vec<String> {
    lines.iter().map(|l| l["endpoint"].as_str().unwrap_or_default().to_string()).collect()
}

fn refused(ui: &Ui, endpoint: &str, data: Value) -> Value {
    let answer = ui.request(endpoint, Some(data));
    assert_eq!(answer["status"], 400, "{endpoint}: {answer}");
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    answer["result"]["data"].clone()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + common::TIMEOUT;
    while !check() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn start_up_lists_the_devices_and_auto_select_takes_the_defaults() {
    let fake = FakeAudio::with(pc());
    let dir = tempfile::tempdir().unwrap();
    let ui = start_in(&fake, Some(json!({})), Some(dir.path()));
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selectable_mic_host_list"], json!(["Windows WASAPI"]));
    assert_eq!(snapshot["/get/data/selectable_mic_device_list"], json!(["Mic A", "Headset Mic"]));
    assert_eq!(snapshot["/get/data/selectable_speaker_device_list"], json!(["Speakers [Loopback]", "Headphones [Loopback]"]));
    assert_eq!(snapshot["/get/data/selectable_mic_device_options"], json!([{ "id": A, "label": "Mic A" }, { "id": H, "label": "Headset Mic" }]));
    assert_eq!(
        snapshot["/get/data/selectable_speaker_device_options"],
        json!([{ "id": S, "label": "Speakers [Loopback]" }, { "id": P, "label": "Headphones [Loopback]" }])
    );
    assert_eq!(snapshot["/get/data/auto_mic_select"], true);
    assert_eq!(snapshot["/get/data/selected_mic_host"], "Windows WASAPI");
    assert_eq!(snapshot["/get/data/selected_mic_device"], "Headset Mic");
    assert_eq!(snapshot["/get/data/selected_mic_device_id"], H);
    assert_eq!(snapshot["/get/data/selected_speaker_device"], "Speakers [Loopback]");
    assert_eq!(snapshot["/get/data/selected_speaker_device_id"], S);
    assert_eq!(
        snapshot["/get/data/virtual_mic_status"],
        json!({ "supported": false, "cables": [], "error": null, "tts_output": null, "tts_output_is_cable": false })
    );

    // Python's order (`applyAutoMicSelect`, then the speaker), all before the snapshot.
    let lines = ui.lines();
    let all = names(&lines);
    let complete = all.iter().position(|n| n == "/run/initialization_complete").unwrap();
    let devices: Vec<&str> = all[..complete].iter().map(String::as_str).filter(|n| n.contains("_device") || n.contains("mic_host")).collect();
    assert_eq!(
        devices,
        [
            "/run/selectable_mic_host_list",
            "/run/selected_mic_host",
            "/run/selectable_mic_device_options",
            "/run/selected_mic_device",
            "/run/selected_mic_device_id",
            "/run/selectable_mic_device_list",
            "/run/selectable_speaker_device_options",
            "/run/selected_speaker_device",
            "/run/selected_speaker_device_id",
            "/run/selectable_speaker_device_list",
        ]
    );
    fake.wait_watching();

    assert_eq!(ui.ok("/run/shutdown", None), true);
    let saved = ui.saved();
    assert_eq!((saved["SELECTED_MIC_HOST"].clone(), saved["SELECTED_MIC_DEVICE"].clone()), (json!("Windows WASAPI"), json!("Headset Mic")));
    assert_eq!((saved["SELECTED_MIC_DEVICE_ID"].clone(), saved["SELECTED_SPEAKER_DEVICE_ID"].clone()), (json!(H), json!(S)));
    eventually("the device monitor lets go at shutdown", || !fake.watching());
    ui.stop();
}

#[test]
fn choosing_by_name_id_and_host_rolls_back_what_is_not_listed() {
    let fake = FakeAudio::with(pc());
    let dir = tempfile::tempdir().unwrap();
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows WASAPI");
    saved["SELECTED_MIC_DEVICE"] = json!("Mic A");
    saved["SELECTED_MIC_DEVICE_ID"] = json!(A);
    let ui = start_in(&fake, Some(saved), Some(dir.path()));
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selected_mic_device_id"], A, "without Auto Select the saved choice stays");
    assert_eq!(snapshot["/get/data/selected_speaker_device"], "NoDevice");

    let mark = ui.send("/set/data/selected_mic_device", Some(json!("Headset Mic")));
    let answer = ui.wait_endpoint(mark, "/set/data/selected_mic_device");
    assert_eq!((answer["status"].clone(), answer["result"].clone()), (json!(200), json!("Headset Mic")));
    let after = ui.lines()[mark..].to_vec();
    let order: Vec<String> = names(&after).into_iter().filter(|n| n.starts_with("/run/")).collect();
    assert_eq!(
        order,
        ["/run/selectable_mic_host_list", "/run/selected_mic_host", "/run/selectable_mic_device_options", "/run/selected_mic_device", "/run/selected_mic_device_id"]
    );
    assert_eq!(ui.on(mark, "/run/selected_mic_device_id")[0]["result"], H);
    assert!(ui.on(mark, "/run/audio_device_switched").is_empty(), "a choice is not a switch");

    assert_eq!(refused(&ui, "/set/data/selected_mic_device", json!("Missing")), "Headset Mic");
    assert_eq!(refused(&ui, "/set/data/selected_mic_device", json!(3)), "Headset Mic");
    assert_eq!(ui.ok("/set/data/selected_mic_device_id", Some(json!(A))), A);
    assert_eq!(ui.ok("/get/data/selected_mic_device", None), "Mic A");
    assert_eq!(refused(&ui, "/set/data/selected_mic_device_id", json!("")), A);
    assert_eq!(refused(&ui, "/set/data/selected_mic_device_id", json!("mic:Windows WASAPI:{gone}")), A);
    assert_eq!(refused(&ui, "/set/data/selected_mic_device_id", json!(5)), A);

    assert_eq!(refused(&ui, "/set/data/selected_mic_host", json!("MME")), "Windows WASAPI");
    assert_eq!(ui.request("/set/data/selected_mic_host", Some(json!(["Windows WASAPI"])))["status"], 500, "Python raised on an unhashable host");
    let mark = ui.send("/set/data/selected_mic_host", Some(json!("Windows WASAPI")));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/selected_mic_host")["result"], "Windows WASAPI");
    assert_eq!(ui.on(mark, "/run/selected_mic_device")[0]["result"], "Mic A", "the saved name is kept under the host");
    assert_eq!(ui.on(mark, "/run/selectable_mic_device_list")[0]["result"], json!(["Mic A", "Headset Mic"]));

    assert_eq!(ui.ok("/set/data/selected_speaker_device", Some(json!("Headphones [Loopback]"))), "Headphones [Loopback]");
    assert_eq!(ui.ok("/get/data/selected_speaker_device_id", None), P);
    assert_eq!(ui.ok("/set/data/selected_speaker_device_id", Some(json!(S))), S);
    assert_eq!(refused(&ui, "/set/data/selected_speaker_device", json!("Headphones")), "Speakers [Loopback]");
    assert_eq!(refused(&ui, "/set/data/selected_speaker_device_id", json!(P.replace("{p}", "{x}"))), S);

    // Kept for the next start.
    assert_eq!(ui.ok("/run/shutdown", None), true);
    ui.stop();
    let ui = start_in(&fake, None, Some(dir.path()));
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selected_mic_device_id"], A);
    assert_eq!(snapshot["/get/data/selected_speaker_device_id"], S);
    assert_eq!(snapshot["/get/data/auto_speaker_select"], false);
    ui.stop();
}

#[test]
fn an_old_name_that_two_devices_share_is_not_guessed() {
    let fake = FakeAudio::with(windows(&[("Twin Mic", "{t1}"), ("Twin Mic", "{t2}")], Some("{t1}"), &[], None));
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows WASAPI");
    let ui = start(&fake, saved);
    ui.ready();
    refused(&ui, "/set/data/selected_mic_device", json!("Twin Mic"));
    assert_eq!(ui.ok("/set/data/selected_mic_device_id", Some(json!("mic:Windows WASAPI:{t2}"))), "mic:Windows WASAPI:{t2}");
    assert_eq!(ui.ok("/get/data/selected_mic_device", None), "Twin Mic");
    let options = ui.ok("/get/data/selectable_mic_device_options", None);
    assert_eq!(options, json!([{ "id": "mic:Windows WASAPI:{t1}", "label": "Twin Mic" }, { "id": "mic:Windows WASAPI:{t2}", "label": "Twin Mic" }]));
    ui.stop();
}

#[test]
fn auto_select_follows_the_os_default_until_it_is_turned_off() {
    let fake = FakeAudio::with(pc());
    let ui = start(&fake, json!({}));
    ui.ready();
    // The monitor's first pass reports every list once; let it pass before the change.
    fake.settle();

    let mark = ui.lines().len();
    fake.set(windows(&[("Mic A", "{a}"), ("Headset Mic", "{h}")], Some("{a}"), &[("Speakers", "{s}"), ("Headphones", "{p}")], Some("{p}")));
    fake.event(Topology::DefaultChanged);
    ui.wait_from(mark, "the new default microphone", |l| l["endpoint"] == "/run/selected_mic_device" && l["result"] == "Mic A");
    ui.wait_from(mark, "the new default speaker", |l| l["endpoint"] == "/run/selected_speaker_device" && l["result"] == "Headphones [Loopback]");
    fake.settle();
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), A);
    assert_eq!(ui.ok("/get/data/selected_speaker_device_id", None), P);

    // Off: the choice stays where it is when the default moves.
    assert_eq!(ui.ok("/set/disable/auto_mic_select", None), false);
    let mark = ui.lines().len();
    fake.set(windows(&[("Mic A", "{a}"), ("Headset Mic", "{h}")], Some("{h}"), &[("Speakers", "{s}"), ("Headphones", "{p}")], Some("{p}")));
    fake.event(Topology::DefaultChanged);
    // Every callback of that change has run: none may move the choice.
    fake.settle();
    let core = ui.backend.core().clone();
    assert_eq!(core.audio_devices().snapshot().default_mic_device.device.endpoint_id.as_deref(), Some("{h}"), "the monitor saw the new default");
    assert!(ui.on(mark, "/run/selected_mic_device").is_empty());
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), A);

    // On again: the default is taken at once, before the answer.
    let mark = ui.send("/set/enable/auto_mic_select", None);
    let answer = ui.wait_endpoint(mark, "/set/enable/auto_mic_select");
    assert_eq!(answer["result"], true);
    let lines = ui.lines();
    let position = |what: &dyn Fn(&Value) -> bool| lines.iter().skip(mark).position(what).unwrap();
    assert!(position(&|l| l["endpoint"] == "/run/selected_mic_device" && l["result"] == "Headset Mic") < position(&|l| l["endpoint"] == "/set/enable/auto_mic_select"));
    assert!(lines.iter().skip(mark).any(|l| l["endpoint"] == "/run/selectable_mic_device_list"));
    ui.stop();
}

#[test]
fn the_lists_follow_unplugged_devices_and_keep_a_manual_choice() {
    let fake = FakeAudio::with(pc());
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows WASAPI");
    saved["SELECTED_MIC_DEVICE"] = json!("Mic A");
    saved["SELECTED_MIC_DEVICE_ID"] = json!(A);
    let ui = start(&fake, saved);
    ui.ready();

    let mark = ui.lines().len();
    fake.set(windows(&[("Headset Mic", "{h}")], Some("{h}"), &[("Speakers", "{s}")], Some("{s}")));
    fake.event(Topology::DeviceChanged);
    let list = ui.wait_from(mark, "the new microphone list", |l| l["endpoint"] == "/run/selectable_mic_device_list");
    assert_eq!(list["result"], json!(["Headset Mic"]));
    ui.wait_from(mark, "the new speaker list", |l| l["endpoint"] == "/run/selectable_speaker_device_list" && l["result"] == json!(["Speakers [Loopback]"]));
    let order = names(&ui.lines()[mark..]);
    let at = |name: &str| order.iter().position(|n| n == name).unwrap_or_else(|| panic!("{name} was sent"));
    assert!(at("/run/selectable_mic_host_list") < at("/run/selected_mic_device"));
    assert!(at("/run/selected_mic_device") < at("/run/selectable_mic_device_list"));
    assert_eq!(ui.on(mark, "/run/selected_mic_device")[0]["result"], "Mic A", "a manual choice stays disconnected");
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), A);
    assert_eq!(ui.ok("/get/data/selectable_mic_device_options", None), json!([{ "id": H, "label": "Headset Mic" }]));

    // Plugged in again: listed again, the saved identity stays chosen.
    let mark = ui.lines().len();
    fake.set(pc());
    fake.event(Topology::DeviceChanged);
    ui.wait_from(mark, "the microphone list again", |l| l["endpoint"] == "/run/selectable_mic_device_list" && l["result"] == json!(["Mic A", "Headset Mic"]));
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), A);
    ui.stop();
}

#[test]
fn choices_saved_by_the_python_backend_keep_resolving() {
    // The Python backend listed every microphone under each PortAudio host; MME cuts names at
    // 31 characters. The same device under WASAPI is chosen instead.
    let long = "Microphone (USB Audio Device Pro)";
    let cut: String = long.chars().take(31).collect();
    // Each run has devices of its own: a run's stop goes on after `Ui::stop` returns, and the next
    // run's change must reach the next run's device monitor.
    let devices = || FakeAudio::with(windows(&[("Mic A", "{a}"), (long, "{u}")], Some("{a}"), &[("Speakers", "{s}"), ("Headphones", "{p}")], Some("{s}")));
    let usb = "mic:Windows WASAPI:{u}";

    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("MME");
    saved["SELECTED_MIC_DEVICE"] = json!(cut);
    saved["SELECTED_MIC_DEVICE_ID"] = json!("");
    let ui = start(&devices(), saved);
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selected_mic_host"], "Windows WASAPI");
    assert_eq!(snapshot["/get/data/selected_mic_device"], long);
    assert_eq!(snapshot["/get/data/selected_mic_device_id"], usb);
    assert_eq!(snapshot["/get/data/selectable_mic_device_list"], json!(["Mic A", long]));
    ui.stop();

    // An identity Python gave a row under another host carries the endpoint ID.
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows DirectSound");
    saved["SELECTED_MIC_DEVICE"] = json!(long);
    saved["SELECTED_MIC_DEVICE_ID"] = json!("mic:Windows DirectSound:{u}");
    saved["SELECTED_SPEAKER_DEVICE"] = json!("Headphones [Loopback]");
    saved["SELECTED_SPEAKER_DEVICE_ID"] = json!("speaker:11:{p}");
    let ui = start(&devices(), saved);
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selected_mic_device_id"], usb);
    assert_eq!(snapshot["/get/data/selected_speaker_device_id"], P, "the endpoint ID decides");
    ui.stop();

    // WASAPI choices are Python's identities already: kept as they are.
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows WASAPI");
    saved["SELECTED_MIC_DEVICE"] = json!(long);
    saved["SELECTED_MIC_DEVICE_ID"] = json!(usb);
    saved["SELECTED_SPEAKER_DEVICE"] = json!("Headphones [Loopback]");
    saved["SELECTED_SPEAKER_DEVICE_ID"] = json!(P);
    let ui = start(&devices(), saved);
    let snapshot = ui.ready();
    assert_eq!((snapshot["/get/data/selected_mic_device_id"].clone(), snapshot["/get/data/selected_speaker_device_id"].clone()), (json!(usb), json!(P)));
    ui.stop();

    // A device that is gone is not guessed: the old host and identity survive monitoring too.
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("MME");
    saved["SELECTED_MIC_DEVICE"] = json!("Old Mic");
    saved["SELECTED_MIC_DEVICE_ID"] = json!("mic:MME:{old}");
    let fake = devices();
    let ui = start(&fake, saved);
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selected_mic_host"], "MME");
    assert_eq!(snapshot["/get/data/selectable_mic_device_list"], json!(["NoDevice"]));
    let mark = ui.lines().len();
    fake.event(Topology::DeviceChanged);
    ui.wait_from(mark, "the saved host", |l| l["endpoint"] == "/run/selected_mic_host" && l["result"] == "MME");
    // The host is told before the device is saved; read the choice once the change is over.
    fake.settle();
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), "mic:MME:{old}");
    ui.stop();
}

#[test]
fn with_no_device_the_placeholders_are_listed() {
    let fake = FakeAudio::new();
    let ui = start(&fake, json!({}));
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selectable_mic_host_list"], json!(["NoHost"]));
    assert_eq!(snapshot["/get/data/selectable_mic_device_list"], json!(["NoDevice"]));
    assert_eq!(snapshot["/get/data/selectable_speaker_device_list"], json!(["NoDevice"]));
    assert_eq!(snapshot["/get/data/selectable_mic_device_options"], json!([{ "id": "", "label": "NoDevice" }]));
    assert_eq!(snapshot["/get/data/selected_mic_host"], "NoHost");
    assert_eq!(snapshot["/get/data/selected_mic_device"], "NoDevice");
    assert_eq!(snapshot["/get/data/selected_mic_device_id"], "");

    // The speech recognition reports a missing device through this area.
    let mark = ui.lines().len();
    ui.backend.core().audio_devices().notify_device_missing(Source::Speaker);
    let line = ui.wait_endpoint(mark, "/run/error_device");
    assert_eq!((line["status"].clone(), line["result"]["error_code"].clone()), (json!(400), json!("DEVICE_NO_SPEAKER")));
    ui.stop();
}

fn cables() -> CableSetup {
    CableSetup {
        outputs: vec![wasapi_id("Speakers (Realtek Audio)"), wasapi_id("CABLE Input (VB-Audio Virtual Cable)"), wasapi_id("Speakers (Steam Streaming Speakers)")],
        inputs: vec![wasapi_id("Microphone (Realtek Audio)"), wasapi_id("CABLE Output (VB-Audio Virtual Cable)"), wasapi_id("Microphone (Steam Streaming Microphone)")],
        // -12 dBFS, the tone's own level.
        amplitude: 8192,
        ..CableSetup::default()
    }
}

#[test]
fn the_virtual_microphone_check_plays_the_tone_through_the_cable() {
    let fake = FakeAudio::with(pc());
    fake.set_cables(Some(cables()));
    let playback = wasapi_id("CABLE Input (VB-Audio Virtual Cable)");
    let recording = wasapi_id("CABLE Output (VB-Audio Virtual Cable)");
    let mut saved = json!({});
    saved["VOICE_SETTINGS"] = json!({ "output_device": playback });
    let ui = start(&fake, saved);
    let snapshot = ui.ready();
    let cable = json!({
        "playback": playback, "recording": recording,
        "playback_label": "CABLE Input (VB-Audio Virtual Cable)", "recording_label": "CABLE Output (VB-Audio Virtual Cable)",
    });
    assert_eq!(
        snapshot["/get/data/virtual_mic_status"],
        json!({ "supported": true, "cables": [cable], "error": null, "tts_output": playback, "tts_output_is_cable": true }),
        "Steam's loop is not offered"
    );

    let mark = ui.send("/run/virtual_mic_test", Some(json!({ "playback": playback })));
    let answer = ui.wait_endpoint(mark, "/run/virtual_mic_test");
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["result"], json!({ "heard": true, "peak_dbfs": -12.0, "stopped": false, "playback": playback, "recording": recording }));
    let levels: Vec<Value> = ui.on(mark, "/run/virtual_mic_level").iter().map(|l| l["result"].clone()).collect();
    assert_eq!(levels.len(), 25, "24 blocks of 50 ms, then zero");
    assert_eq!(levels[0], json!({ "playback": playback, "level": 0.799 }));
    assert_eq!(levels[24], json!({ "playback": playback, "level": 0.0 }));
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), H, "the check changes no choice");

    let conflict = |data: Option<Value>| {
        let answer = ui.request("/run/virtual_mic_test", data);
        assert_eq!(answer["status"], 409, "{answer}");
        error_code(&answer).to_string()
    };
    assert_eq!(conflict(Some(json!({ "playback": wasapi_id("Speakers (Realtek Audio)") }))), "virtual_mic_missing");
    assert_eq!(conflict(None), "virtual_mic_missing");

    fake.set_cables(Some(CableSetup { amplitude: 0, ..cables() }));
    assert_eq!(ui.ok("/run/virtual_mic_test", Some(json!({ "playback": playback })))["heard"], false, "a muted cable passes nothing");
    assert_eq!(ui.ok("/run/virtual_mic_test", Some(json!({ "playback": playback })))["peak_dbfs"], Value::Null);
    fake.set_cables(Some(CableSetup { close_fails: true, ..cables() }));
    assert_eq!(conflict(Some(json!({ "playback": playback }))), "virtual_mic_playback_unavailable");
    fake.set_cables(Some(CableSetup { output_fails: true, ..cables() }));
    assert_eq!(conflict(Some(json!({ "playback": playback }))), "virtual_mic_playback_unavailable");
    fake.set_cables(Some(CableSetup { input_fails: true, ..cables() }));
    assert_eq!(conflict(Some(json!({ "playback": playback }))), "virtual_mic_recording_unavailable");
    fake.set_cables(Some(CableSetup { unreadable: true, ..cables() }));
    assert_eq!(conflict(Some(json!({ "playback": playback }))), "audio_devices_unavailable");
    assert_eq!(ui.ok("/get/data/virtual_mic_status", None)["error"], "audio_devices_unavailable");

    // A stop or mute request ends it at once.
    fake.set_cables(Some(CableSetup { read_delay: Duration::from_millis(50), ..cables() }));
    let mark = ui.send("/run/virtual_mic_test", Some(json!({ "playback": playback })));
    ui.wait_endpoint(mark, "/run/virtual_mic_level");
    ui.backend.core().audio_devices().stop_virtual_mic_check();
    let answer = ui.wait_endpoint(mark, "/run/virtual_mic_test");
    assert_eq!((answer["result"]["stopped"].clone(), answer["result"]["heard"].clone()), (json!(true), json!(false)));

    fake.set_cables(None);
    assert_eq!(conflict(Some(json!({ "playback": playback }))), "virtual_mic_unsupported");
    assert_eq!(ui.ok("/get/data/virtual_mic_status", None)["supported"], false);
    ui.stop();
}

#[test]
fn the_check_is_refused_while_the_voice_is_muted() {
    let fake = FakeAudio::new();
    fake.set_cables(Some(cables()));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("voice_mute_state.json"), r#"{"version": 1, "muted": true}"#).unwrap();
    let ui = start_in(&fake, Some(json!({})), Some(dir.path()));
    ui.ready();
    let answer = ui.request("/run/virtual_mic_test", Some(json!({ "playback": wasapi_id("CABLE Input (VB-Audio Virtual Cable)") })));
    assert_eq!((answer["status"].clone(), error_code(&answer).to_string()), (json!(409), "virtual_mic_voice_muted".to_string()));
    assert!(ui.on(0, "/run/virtual_mic_level").is_empty(), "no tone");
    ui.stop();
}

/// The speech recognition's capture, as it plugs into this area.
#[derive(Default)]
struct Capture {
    moved: Mutex<Vec<String>>,
    lost: Mutex<Vec<Source>>,
    active: Mutex<Option<Device>>,
}

impl CaptureOwner for Capture {
    fn reconfigure(&self, _: Source, target: &Device, _: Option<&Device>) -> Reopened {
        self.moved.lock().unwrap().push(target.id.clone().unwrap_or_default());
        *self.active.lock().unwrap() = Some(target.clone());
        Reopened::On(Box::new(target.clone()))
    }
    fn device_lost(&self, source: Source) {
        self.lost.lock().unwrap().push(source);
        *self.active.lock().unwrap() = None;
    }
    fn active_device(&self, _: Source) -> Option<Device> {
        self.active.lock().unwrap().clone()
    }
}

#[test]
fn a_running_capture_is_moved_and_its_own_switch_is_reported() {
    let fake = FakeAudio::with(pc());
    let ui = start(&fake, json!({}));
    ui.ready();
    // The monitor's first pass reports every list once, and each report moves the capture
    // again. Let it pass before the capture is plugged in, so that a change moves it once.
    fake.settle();
    let core = ui.backend.core().clone();
    let capture = Arc::new(Capture::default());
    core.audio_devices().set_capture_owner(capture.clone());
    // What the recognition sets when the user turns transcription on.
    core.config().put("ENABLE_TRANSCRIPTION_SEND", json!(true));

    let mark = ui.lines().len();
    fake.set(windows(&[("Mic A", "{a}"), ("Headset Mic", "{h}")], Some("{a}"), &[("Speakers", "{s}")], Some("{s}")));
    fake.event(Topology::DefaultChanged);
    ui.wait_from(mark, "the capture's device", |l| l["endpoint"] == "/run/selected_mic_device_id" && l["result"] == A);
    // Nothing of that change may come after this point.
    fake.settle();
    assert_eq!(*capture.moved.lock().unwrap(), [A.to_string()], "the capture moved to the new default, once");
    assert!(capture.lost.lock().unwrap().is_empty());

    // A device the capture still holds stays in the options until it stops.
    let gone = Device { name: "USB Mic".into(), id: Some("mic:Windows WASAPI:{usb}".into()), ..Device::default() };
    *capture.active.lock().unwrap() = Some(gone.clone());
    let options = ui.ok("/get/data/selectable_mic_device_options", None);
    assert_eq!(options.as_array().unwrap().last().unwrap(), &json!({ "id": "mic:Windows WASAPI:{usb}", "label": "USB Mic" }));

    // The capture moved by itself (its device vanished): the switch is reported.
    let mark = ui.lines().len();
    let headset = core.audio_devices().snapshot().mics("Windows WASAPI").unwrap()[1].clone();
    core.audio_devices().publish_device(Source::Mic, Some(&headset), Some(&gone));
    let switched = ui.wait_endpoint(mark, "/run/audio_device_switched");
    assert_eq!(
        switched["result"],
        json!({ "source": "mic", "old_device": { "id": "mic:Windows WASAPI:{usb}", "name": "USB Mic" }, "new_device": { "id": H, "name": "Headset Mic" } })
    );
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), H);

    // Every microphone unplugged: the features end and no device is chosen.
    let mark = ui.lines().len();
    fake.set(windows(&[], None, &[("Speakers", "{s}")], Some("{s}")));
    fake.event(Topology::DeviceChanged);
    ui.wait_from(mark, "no microphone", |l| l["endpoint"] == "/run/selected_mic_device" && l["result"] == "NoDevice");
    // The capture hears that its device is gone. The list and the default are reconciled
    // separately, so it may hear it once per update; only the microphone is ever told.
    fake.settle();
    let lost = capture.lost.lock().unwrap().clone();
    assert!(!lost.is_empty() && lost.iter().all(|s| *s == Source::Mic), "{lost:?}");
    ui.stop();
}
#[test]
fn missing_manual_mic_survives_startup_refresh_and_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAudio::with(windows(&[("Mic A", "{other}")], Some("{other}"), &[], None));
    let saved = json!({"AUTO_MIC_SELECT":false, "SELECTED_MIC_HOST":"Windows WASAPI",
        "SELECTED_MIC_DEVICE":"Mic A", "SELECTED_MIC_DEVICE_ID":A});
    let ui = start_in(&fake, Some(saved.clone()), Some(dir.path()));
    ui.ready();
    fake.settle();
    let devices = ui.backend.core().audio_devices();
    devices.reconcile(Source::Mic, None, true);
    assert_eq!(ui.ok("/set/data/selected_mic_host", Some(json!("Windows WASAPI"))), "Windows WASAPI");
    assert_eq!(devices.target(Source::Mic, true), None);
    assert_eq!(devices.selected(Source::Mic), None);
    assert_eq!(ui.ok("/run/shutdown", None), true);
    let written = ui.saved();
    for (key, value) in saved.as_object().unwrap() {
        assert_eq!(&written[key], value, "{key}");
    }
    ui.stop();
}

#[test]
fn pipewire_mic_and_speaker_survive_serial_cookie_refresh_and_keep_missing_disconnected() {
    use astarot_audio_routing::snapshot::{DefaultMic, Host, RawLists};

    let mic_node = "alsa_input.usb-Kingston_HyperX_SoloCast-00.analog-stereo";
    let other_mic_node = "alsa_input.pci-0000_00_1f.3.analog-stereo";
    let spk_node = "bluez_output.E4_DC_43_13_CA_B0.1";
    let other_spk_node = "alsa_output.pci-0000_00_1f.3.analog-stereo";

    let pw_lists = |cookie: u32, mic_serial: Option<u64>, spk_serial: Option<u64>| {
        let mut mics = vec![Device {
            index: 0,
            name: "Built-in Audio".into(),
            node_name: Some(other_mic_node.into()),
            object_serial: Some(10),
            endpoint_id: Some(format!("{cookie}:10:{other_mic_node}")),
            ..Device::default()
        }];
        if let Some(serial) = mic_serial {
            mics.push(Device {
                index: 1,
                name: "HyperX SoloCast Analog Stereo".into(),
                node_name: Some(mic_node.into()),
                object_serial: Some(serial),
                endpoint_id: Some(format!("{cookie}:{serial}:{mic_node}")),
                ..Device::default()
            });
        }
        let mut speakers = vec![Device {
            index: 0,
            name: "Built-in Speakers".into(),
            host_api: Some("PipeWire".into()),
            node_name: Some(other_spk_node.into()),
            object_serial: Some(20),
            endpoint_id: Some(format!("{cookie}:20:{other_spk_node}")),
            is_loopback: Some(true),
            ..Device::default()
        }];
        if let Some(serial) = spk_serial {
            speakers.push(Device {
                index: 1,
                name: "HUAWEI FreeBuds Neo".into(),
                host_api: Some("PipeWire".into()),
                node_name: Some(spk_node.into()),
                object_serial: Some(serial),
                endpoint_id: Some(format!("{cookie}:{serial}:{spk_node}")),
                is_loopback: Some(true),
                ..Device::default()
            });
        }
        RawLists {
            default_mic_device: DefaultMic { host: Host { index: 0, name: "PipeWire".into() }, device: mics[0].clone() },
            mic_devices: vec![("PipeWire".into(), mics)],
            default_speaker_device: speakers[0].clone(),
            speaker_devices: speakers,
        }
    };

    // 1. Existing 0.9.x stable mic ID + 0.10.0-beta.1 ephemeral speaker ID survive serial/cookie change and refresh.
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAudio::with(pw_lists(3648287801, Some(70), Some(447)));
    let saved = json!({
        "AUTO_MIC_SELECT": false,
        "SELECTED_MIC_HOST": "PipeWire",
        "SELECTED_MIC_DEVICE": "HyperX SoloCast Analog Stereo",
        "SELECTED_MIC_DEVICE_ID": format!("pipewire:{mic_node}"),
        "AUTO_SPEAKER_SELECT": false,
        "SELECTED_SPEAKER_DEVICE": "HUAWEI FreeBuds Neo",
        "SELECTED_SPEAKER_DEVICE_ID": format!("speaker:PipeWire:3648287801:447:{spk_node}"),
    });
    let ui = start_in(&fake, Some(saved), Some(dir.path()));
    ui.ready();
    fake.settle();
    let devices = ui.backend.core().audio_devices();
    assert_eq!(devices.selected(Source::Mic).unwrap().endpoint_id.as_deref(), Some(format!("3648287801:70:{mic_node}").as_str()));
    assert_eq!(devices.selected(Source::Speaker).unwrap().endpoint_id.as_deref(), Some(format!("3648287801:447:{spk_node}").as_str()));

    // Running capture pinned to serial=70 must NOT migrate when serial changes to 478.
    let capture = Arc::new(Capture::default());
    *capture.active.lock().unwrap() = devices.selected(Source::Mic);
    devices.set_capture_owner(capture.clone());
    ui.backend.core().config().put("ENABLE_TRANSCRIPTION_SEND", json!(true));
    fake.set(pw_lists(3648287801, Some(478), Some(512)));
    fake.event(Topology::DeviceChanged);
    fake.settle();
    assert_eq!(*capture.lost.lock().unwrap(), [Source::Mic], "running capture stops instead of migrating onto serial 478");
    assert!(capture.moved.lock().unwrap().is_empty(), "must not reconfigure onto replacement incarnation");

    // Idle after stop: serial and cookie changes + refresh still resolve to the real mic and speaker.
    ui.backend.core().config().put("ENABLE_TRANSCRIPTION_SEND", json!(false));
    fake.set(pw_lists(999999999, Some(478), Some(512)));
    devices.refresh();
    assert_eq!(devices.selected(Source::Mic).unwrap().id.as_deref(), Some(format!("pipewire:{mic_node}").as_str()));
    assert_eq!(devices.selected(Source::Mic).unwrap().endpoint_id.as_deref(), Some(format!("999999999:478:{mic_node}").as_str()));
    assert_eq!(devices.selected(Source::Speaker).unwrap().id.as_deref(), Some(format!("pipewire:{spk_node}").as_str()));
    assert_eq!(devices.selected(Source::Speaker).unwrap().endpoint_id.as_deref(), Some(format!("999999999:512:{spk_node}").as_str()));
    ui.stop();

    // 2. Truly missing manual PipeWire mic & speaker (including beta.1 ephemeral IDs) stay disconnected,
    //    never fall back to the default, and never overwrite config.json.
    for (mic_id, spk_id) in [
        (format!("pipewire:{mic_node}"), format!("pipewire:{spk_node}")),
        (format!("mic:PipeWire:3648287801:70:{mic_node}"), format!("speaker:PipeWire:3648287801:447:{spk_node}")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let fake = FakeAudio::with(pw_lists(3648287801, None, None));
        let saved = json!({
            "AUTO_MIC_SELECT": false,
            "SELECTED_MIC_HOST": "PipeWire",
            "SELECTED_MIC_DEVICE": "HyperX SoloCast Analog Stereo",
            "SELECTED_MIC_DEVICE_ID": mic_id,
            "AUTO_SPEAKER_SELECT": false,
            "SELECTED_SPEAKER_DEVICE": "HUAWEI FreeBuds Neo",
            "SELECTED_SPEAKER_DEVICE_ID": spk_id,
        });
        let ui = start_in(&fake, Some(saved.clone()), Some(dir.path()));
        ui.ready();
        fake.settle();
        let devices = ui.backend.core().audio_devices();
        devices.refresh();
        devices.reconcile(Source::Mic, None, true);
        devices.reconcile(Source::Speaker, None, true);
        assert_eq!(devices.selected(Source::Mic), None);
        assert_eq!(devices.target(Source::Mic, true), None);
        assert_eq!(devices.selected(Source::Speaker), None);
        assert_eq!(devices.target(Source::Speaker, true), None);
        assert_eq!(ui.ok("/run/shutdown", None), true);
        let written = ui.saved();
        for (key, value) in saved.as_object().unwrap() {
            assert_eq!(&written[key], value, "{key}");
        }
        ui.stop();
    }
}

/// A saved workflow whose microphone node holds `device`.
fn workflow(core: &astarot_core::controller::Core, name: &str, device: Option<Saved>) -> astarot_core::controller::messages::plan::Project {
    let mut plan = core.default_project().duplicate(name.into());
    let mic = plan.graph.nodes.iter_mut().find(|node| node.id == "in.mic").unwrap();
    if let Some(device) = device {
        assert!(mic.set_own(&NodeValue::Capture(device)));
    }
    core.save_project(plan).unwrap()
}

#[test]
fn a_workflows_microphone_goes_before_the_common_one_and_leaves_it_alone() {
    let fake = FakeAudio::with(pc());
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows WASAPI");
    saved["SELECTED_MIC_DEVICE"] = json!("Mic A");
    saved["SELECTED_MIC_DEVICE_ID"] = json!(A);
    let ui = start(&fake, saved);
    ui.ready();
    fake.settle();
    let core = ui.backend.core().clone();
    let devices = core.audio_devices();
    let headset = Saved { host: "Windows WASAPI".into(), name: "Headset Mic".into(), id: H.into(), auto: false };
    let own = workflow(&core, "Headset", Some(headset.clone()));
    let plain = workflow(&core, "Plain", None);
    let target = || devices.target(Source::Mic, true).and_then(|device| device.id);
    let common = || (ui.ok("/get/data/selected_mic_device", None), ui.ok("/get/data/selected_mic_device_id", None), ui.ok("/get/data/auto_mic_select", None));

    // Saved and not run yet: the common microphone.
    assert_eq!(target().as_deref(), Some(A));
    let revision = ui.lines().len();
    assert!(core.select_project(own.clone(), core.delivery_epoch()));
    assert_eq!((target().as_deref(), devices.saved(Source::Mic)), (Some(H), headset.clone()));
    assert_eq!(common(), (json!("Mic A"), json!(A), json!(false)), "the settings keep their own choice");
    assert!(ui.on(revision, "/run/selected_mic_device_id").iter().all(|line| line["result"] == A), "the pages show the settings' choice");
    assert_eq!(devices.node_choice(Source::Speaker), None);

    // The settings change behind it: saved, and not captured.
    let capture = Arc::new(Capture::default());
    devices.set_capture_owner(capture.clone());
    core.config().put("ENABLE_CHECK_ENERGY_SEND", json!(true));
    assert_eq!(ui.ok("/set/data/selected_mic_device_id", Some(json!(H))), H);
    assert_eq!(ui.ok("/set/data/selected_mic_device_id", Some(json!(A))), A);
    assert_eq!(ui.ok("/set/enable/auto_mic_select", None), true);
    assert_eq!(common(), (json!("Headset Mic"), json!(H), json!(true)), "Auto Select takes the default for the settings");
    assert_eq!(ui.ok("/set/disable/auto_mic_select", None), false);
    assert_eq!(ui.ok("/set/data/selected_mic_device_id", Some(json!(A))), A);
    assert_eq!(devices.saved(Source::Mic), headset);
    assert!(capture.moved.lock().unwrap().is_empty(), "{:?}", capture.moved.lock().unwrap());
    assert!(capture.lost.lock().unwrap().is_empty(), "{:?}", capture.lost.lock().unwrap());
    core.config().put("ENABLE_CHECK_ENERGY_SEND", json!(false));

    // Gone, it is not replaced; back, it is the same again.
    fake.set(windows(&[("Mic A", "{a}")], Some("{a}"), &[("Speakers", "{s}")], Some("{s}")));
    fake.event(Topology::DeviceChanged);
    eventually("the headset is gone", || target().is_none());
    assert_eq!(devices.saved(Source::Mic), headset);
    fake.set(pc());
    fake.event(Topology::DeviceChanged);
    eventually("the headset is back", || target().as_deref() == Some(H));

    // Another workflow without a device of its own, and the default one: the settings' choice.
    assert!(core.select_project(plain, core.delivery_epoch()));
    assert_eq!(target().as_deref(), Some(A));
    assert!(core.select_project(own, core.delivery_epoch()));
    assert_eq!(target().as_deref(), Some(H));
    assert!(core.select_project(core.default_project(), core.delivery_epoch()));
    assert_eq!((target().as_deref(), devices.node_choice(Source::Mic)), (Some(A), None));
    assert_eq!(common(), (json!("Mic A"), json!(A), json!(false)));
    ui.stop();
}

#[test]
fn a_workflows_microphone_can_follow_the_default_while_the_common_one_does_not() {
    let fake = FakeAudio::with(pc());
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows WASAPI");
    saved["SELECTED_MIC_DEVICE"] = json!("Mic A");
    saved["SELECTED_MIC_DEVICE_ID"] = json!(A);
    let ui = start(&fake, saved);
    ui.ready();
    fake.settle();
    let core = ui.backend.core().clone();
    let devices = core.audio_devices();
    let own = workflow(&core, "Default", Some(Saved { auto: true, ..Saved::default() }));
    assert!(core.select_project(own, core.delivery_epoch()));
    let saved = || devices.saved(Source::Mic);
    assert_eq!((saved().auto, saved().id.as_str()), (true, H), "the default is the headset");
    fake.set(windows(&[("Mic A", "{a}"), ("Headset Mic", "{h}"), ("USB Mic", "{u}")], Some("{u}"), &[("Speakers", "{s}")], Some("{s}")));
    fake.event(Topology::DefaultChanged);
    eventually("the node follows the new default", || saved().name == "USB Mic");
    fake.settle();
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), A);
    assert_eq!(ui.ok("/get/data/auto_mic_select", None), false);
    // Back to the settings, nothing follows the default any more.
    assert!(core.select_project(core.default_project(), core.delivery_epoch()));
    assert_eq!((saved().auto, saved().id.as_str()), (false, A));
    fake.set(pc());
    fake.event(Topology::DefaultChanged);
    fake.settle();
    assert_eq!((saved().auto, saved().id.as_str()), (false, A));
    ui.stop();
}

#[derive(Default)]
struct UnchangedCapture {
    moved: Mutex<Vec<String>>,
    lost: Mutex<Vec<Source>>,
}

impl CaptureOwner for UnchangedCapture {
    fn reconfigure(&self, _: Source, target: &Device, _: Option<&Device>) -> Reopened {
        self.moved.lock().unwrap().push(target.id.clone().unwrap_or_default());
        Reopened::Unchanged
    }
    fn device_lost(&self, source: Source) {
        self.lost.lock().unwrap().push(source);
    }
    fn active_device(&self, _: Source) -> Option<Device> {
        None
    }
}

#[test]
fn settings_auto_select_and_default_changes_do_not_disturb_a_pinned_workflow_node() {
    let three_each = |mic_default: &str, speaker_default: &str| {
        windows(
            &[("Mic A", "{a}"), ("Headset Mic", "{h}"), ("USB Mic", "{u}")],
            Some(mic_default),
            &[("Speakers", "{s}"), ("Headphones", "{p}"), ("Monitor", "{m}")],
            Some(speaker_default),
        )
    };
    let fake = FakeAudio::with(three_each("{h}", "{s}"));
    let mut saved = manual();
    saved["SELECTED_MIC_HOST"] = json!("Windows WASAPI");
    saved["SELECTED_MIC_DEVICE"] = json!("Mic A");
    saved["SELECTED_MIC_DEVICE_ID"] = json!(A);
    saved["SELECTED_SPEAKER_DEVICE"] = json!("Headphones [Loopback]");
    saved["SELECTED_SPEAKER_DEVICE_ID"] = json!(P);
    let ui = start(&fake, saved);
    ui.ready();
    fake.settle();
    let core = ui.backend.core().clone();
    let devices = core.audio_devices();
    let headset = Saved { host: "Windows WASAPI".into(), name: "Headset Mic".into(), id: H.into(), auto: false };
    let speakers = Saved { host: String::new(), name: "Speakers [Loopback]".into(), id: S.into(), auto: false };
    let mut plan = core.default_project().duplicate("Pinned".into());
    assert!(plan.graph.nodes.iter_mut().find(|node| node.id == "in.mic").unwrap().set_own(&NodeValue::Capture(headset.clone())));
    assert!(plan.graph.nodes.iter_mut().find(|node| node.id == "in.speaker").unwrap().set_own(&NodeValue::Capture(speakers.clone())));
    let own = core.save_project(plan).unwrap();
    assert!(core.select_project(own, core.delivery_epoch()));

    let capture = Arc::new(UnchangedCapture::default());
    devices.set_capture_owner(capture.clone());
    let observed = Arc::new(Mutex::new(Vec::new()));
    let observed_for_cb = Arc::clone(&observed);
    devices.on_choice(Arc::new(move |source| observed_for_cb.lock().unwrap().push(source)));
    core.config().put("ENABLE_CHECK_ENERGY_SEND", json!(true));
    core.config().put("ENABLE_CHECK_ENERGY_RECEIVE", json!(true));

    let usb = "mic:Windows WASAPI:{u}";
    let monitor = "speaker:2:{m}";
    fake.set(three_each("{u}", "{p}"));
    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/auto_mic_select", None), true);
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), usb);
    assert_eq!(ui.on(mark, "/run/selected_mic_device_id").len(), 1, "mic settings update is published once");
    assert_eq!(ui.on(mark, "/run/selectable_mic_device_list").len(), 1);
    assert_eq!(ui.ok("/set/enable/auto_speaker_select", None), true);
    assert_eq!(ui.ok("/get/data/selected_speaker_device_id", None), P);
    assert_eq!(ui.on(mark, "/run/selected_speaker_device_id").len(), 1, "speaker settings update is published once");
    assert_eq!(ui.on(mark, "/run/selectable_speaker_device_list").len(), 1);
    assert!(capture.moved.lock().unwrap().is_empty(), "enabling Auto Select in settings must not reconfigure the node capture");
    assert!(capture.lost.lock().unwrap().is_empty());
    assert!(observed.lock().unwrap().is_empty(), "enabling Auto Select in settings must not fire choice observers");

    fake.set(three_each("{a}", "{m}"));
    fake.event(Topology::DefaultChanged);
    eventually("common mic follows the new default", || ui.ok("/get/data/selected_mic_device_id", None) == A);
    eventually("common speaker follows the new default", || ui.ok("/get/data/selected_speaker_device_id", None) == monitor);
    fake.settle();
    assert_eq!(devices.saved(Source::Mic), headset);
    assert_eq!(devices.saved(Source::Speaker), speakers);
    assert!(capture.moved.lock().unwrap().is_empty(), "OS default change must not reconfigure a manual node capture");
    assert!(capture.lost.lock().unwrap().is_empty());
    assert!(observed.lock().unwrap().is_empty(), "OS default change must not fire choice observers for a manual node");

    fake.set(windows(&[("Headset Mic", "{h}"), ("USB Mic", "{u}")], Some("{u}"), &[("Speakers", "{s}"), ("Headphones", "{p}"), ("Monitor", "{m}")], Some("{m}")));
    fake.event(Topology::DeviceChanged);
    eventually("common setting refreshes after device list change", || ui.ok("/get/data/selected_mic_device_id", None) == usb);
    fake.settle();
    assert_eq!(capture.moved.lock().unwrap().as_slice(), [H, S]);

    assert_eq!(ui.ok("/set/disable/auto_mic_select", None), false);
    fake.set(windows(&[("Headset Mic", "{h}"), ("USB Mic", "{u}")], Some("{h}"), &[("Speakers", "{s}"), ("Headphones", "{p}"), ("Monitor", "{m}")], Some("{m}")));
    fake.event(Topology::DefaultChanged);
    fake.settle();
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), usb, "manual common setting no longer follows default changes");

    capture.moved.lock().unwrap().clear();
    capture.lost.lock().unwrap().clear();
    observed.lock().unwrap().clear();
    fake.set(windows(&[("Mic A", "{a}"), ("USB Mic", "{u}")], Some("{a}"), &[("Speakers", "{s}"), ("Headphones", "{p}"), ("Monitor", "{m}")], Some("{m}")));
    assert_eq!(ui.ok("/set/enable/auto_mic_select", None), true);
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), A);
    assert!(capture.moved.lock().unwrap().is_empty());
    assert!(capture.lost.lock().unwrap().is_empty(), "enabling Auto Select in settings must not trigger device_lost");
    assert!(observed.lock().unwrap().is_empty());

    let auto_capture = Arc::new(Capture::default());
    devices.set_capture_owner(auto_capture.clone());
    let auto_node = workflow(&core, "AutoNode", Some(Saved { auto: true, ..Saved::default() }));
    assert!(core.select_project(auto_node, core.delivery_epoch()));
    assert_eq!(ui.ok("/set/disable/auto_mic_select", None), false);
    fake.event(Topology::DeviceChanged);
    fake.settle();
    auto_capture.moved.lock().unwrap().clear();
    fake.set(windows(&[("Mic A", "{a}"), ("USB Mic", "{u}")], Some("{u}"), &[("Speakers", "{s}"), ("Headphones", "{p}"), ("Monitor", "{m}")], Some("{m}")));
    fake.event(Topology::DefaultChanged);
    eventually("auto workflow node still follows OS default after settings auto is turned off", || devices.saved(Source::Mic).id == usb);
    fake.settle();
    assert_eq!(auto_capture.moved.lock().unwrap().as_slice(), [usb]);
    assert_eq!(ui.ok("/get/data/selected_mic_device_id", None), A);

    core.config().put("ENABLE_CHECK_ENERGY_SEND", json!(false));
    core.config().put("ENABLE_CHECK_ENERGY_RECEIVE", json!(false));
    ui.stop();
}
