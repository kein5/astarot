//! The avatar link (#382) through the IPC surface: the setting, what reaches the avatar's
//! parameters over OSC, and what the avatar's buttons ask the main window to do.
//!
//! Packets go to a UDP socket the test binds on 127.0.0.2, as in `adapters_osc.rs`; what VRChat
//! sends is played by `common::fake_osc`.

mod common;

use common::fake_osc::{Opened, factory};
use common::net::eventually;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::net::UdpSocket;
use std::time::{Duration, Instant};
use astarot_adapters::osc::{OscArg, OscMessage, decode_packet};

const DESTINATION: &str = "127.0.0.2";

struct Run {
    ui: Ui,
    opened: Opened,
    vrchat: UdpSocket,
}

/// A backend whose OSC destination is the test's socket.
fn start(saved: Value) -> Run {
    let vrchat = UdpSocket::bind((DESTINATION, 0)).unwrap();
    let port = vrchat.local_addr().unwrap().port();
    let mut saved = saved;
    saved["OSC_IP_ADDRESS"] = json!(DESTINATION);
    saved["OSC_PORT"] = json!(port);
    let (osc, opened) = factory(false);
    let services = Setup::default().services.with(|s| s.adapters.osc = osc);
    let ui = Ui::with(Setup { saved: Some(saved), services, ..Setup::default() });
    ui.ready();
    // Receiving is set up on its own thread at start-up; it says so when it is done.
    ui.wait_endpoint(0, "/run/enable_osc_query");
    Run { ui, opened, vrchat }
}

/// The avatar parameters that arrive within `wait`, as `(name, value)`, in order.
fn arrived(socket: &UdpSocket, wait: Duration) -> Vec<(String, OscArg)> {
    let deadline = Instant::now() + wait;
    let mut values = Vec::new();
    let mut buffer = [0u8; 2048];
    while let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        socket.set_read_timeout(Some(left)).unwrap();
        let Ok((size, _)) = socket.recv_from(&mut buffer) else { break };
        for OscMessage { address, args } in decode_packet(&buffer[..size]).unwrap() {
            if let Some(name) = address.strip_prefix("/avatar/parameters/") {
                values.push((name.to_string(), args[0].clone()));
            }
        }
    }
    values
}

fn bool_of(name: &str, on: bool) -> (String, OscArg) {
    (name.to_string(), OscArg::Bool(on))
}

#[test]
fn the_link_is_off_by_default_and_its_setting_is_checked() {
    let run = start(json!({}));
    let ui = &run.ui;
    let saved = ui.ok("/get/data/avatar_parameters", None);
    assert_eq!(ui.ok("/get/data/experimental_features", None)["avatar_parameters"], false, "the experimental feature starts off");
    assert_eq!((saved["speech"].clone(), saved["names"]["speaking"].clone()), (json!(true), json!("ASTAROT/Speaking")));
    assert!(saved.get("enabled").is_none(), "the link is switched by its experimental feature");
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)), Vec::new(), "nothing is sent while it is off");
    for bad in [
        json!({ "speech": "yes" }),
        json!({ "enabled": true }),
        json!({ "names": { "speaking": "with space" } }),
        json!({ "names": { "speaking": "/ASTAROT/Speaking" } }),
        json!({ "names": { "speaking": "ASTAROT/*" } }),
        json!({ "names": { "unknown": "X" } }),
        json!({ "other": true }),
        json!({ "names": { "speaking": "x".repeat(65) } }),
    ] {
        let answer = ui.request("/set/data/avatar_parameters", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
    }
    let renamed = ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "rvc": "" } })));
    assert_eq!((renamed["names"]["rvc"].clone(), renamed["names"]["speaking"].clone()), (json!(""), json!("ASTAROT/Speaking")));
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["AVATAR_PARAMETERS"]["names"]["rvc"], "");
    run.ui.stop();
}

#[test]
fn the_avatar_gets_the_app_state_once_per_change_and_a_reset_when_a_part_goes() {
    let run = start(json!({}));
    let ui = &run.ui;
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": true })));
    let first = arrived(&run.vrchat, Duration::from_millis(700));
    assert_eq!(first, vec![
        bool_of("ASTAROT/Speaking", false),
        ("ASTAROT/Emotion".to_string(), OscArg::Int(0)),
        bool_of("ASTAROT/Translating", false),
        bool_of("ASTAROT/RVC", false),
    ]);
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(400)), Vec::new(), "nothing changed: nothing is sent again");

    // A renamed part: the old name is reset, the new one gets the value.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "rvc": "Badge/RVC" } })));
    let renamed = arrived(&run.vrchat, Duration::from_millis(500));
    assert_eq!(renamed, vec![bool_of("Badge/RVC", false), bool_of("ASTAROT/RVC", false)]);

    // A new avatar starts at its defaults: everything again.
    run.opened.last().vrchat_sends("/avatar/change", vec![OscArg::String("avtr".into())]);
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)).len(), 4);

    // The state part off: its values are reset once.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "state": false })));
    let off = arrived(&run.vrchat, Duration::from_millis(500));
    assert_eq!(off, vec![bool_of("ASTAROT/Translating", false), bool_of("Badge/RVC", false)]);
    // The experimental feature off: the rest is reset, and then nothing goes.
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": false })));
    let reset = arrived(&run.vrchat, Duration::from_millis(900));
    assert_eq!(reset, vec![("ASTAROT/Emotion".to_string(), OscArg::Int(0)), bool_of("ASTAROT/Speaking", false)]);
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(600)), Vec::new());
    run.ui.stop();
}

#[test]
fn a_button_of_the_avatar_asks_the_main_window_once_per_press() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    let osc = run.opened.last();
    let pressed = |from: usize| ui.on(from, "/run/avatar_parameter_control").into_iter().map(|line| line["result"].clone()).collect::<Vec<_>>();

    let mark = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(false)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Int(1)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Lang/Theirs/en-US", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Lang/Mine/ja-JP", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Speaking", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/MuteSelf", vec![OscArg::Bool(true)]);
    eventually("the presses", || pressed(mark).len() >= 4);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(pressed(mark), vec![
        json!({ "action": "toggle_tts" }),
        json!({ "action": "toggle_tts" }),
        json!({ "action": "target_language", "language": "en-US" }),
        json!({ "action": "your_language", "language": "ja-JP" }),
    ], "a held button presses once, a release and a new press once more; other parameters press nothing");

    // What a new avatar sends as it loads presses nothing.
    let loading = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/change", vec![OscArg::String("avtr".into())]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/Translation", vec![OscArg::Bool(true)]);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(pressed(loading), Vec::<Value>::new());

    // The controls off: the buttons press nothing.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "controls": false })));
    let off = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/Captions", vec![OscArg::Bool(true)]);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(pressed(off), Vec::<Value>::new());
    run.ui.stop();
}

#[test]
fn after_a_new_avatar_has_loaded_its_buttons_press_again() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    let osc = run.opened.last();
    osc.vrchat_sends("/avatar/change", vec![OscArg::String("avtr".into())]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/Captions", vec![OscArg::Bool(false)]);
    std::thread::sleep(Duration::from_millis(2_200));
    let mark = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/Captions", vec![OscArg::Bool(true)]);
    eventually("the press", || !ui.on(mark, "/run/avatar_parameter_control").is_empty());
    assert_eq!(ui.on(mark, "/run/avatar_parameter_control")[0]["result"], json!({ "action": "toggle_captions" }));
    run.ui.stop();
}
