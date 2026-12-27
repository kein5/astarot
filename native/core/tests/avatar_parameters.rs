//! The avatar link (#382) through the IPC surface: the setting, what reaches the avatar's
//! parameters over OSC, and what the avatar's toggles ask the main window to do.
//!
//! Packets go to a UDP socket the test binds on 127.0.0.2, as in `adapters_osc.rs`; what VRChat
//! sends is played by `common::fake_osc`.

mod common;

use common::fake_osc::{Opened, factory};
use common::net::eventually;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::net::UdpSocket;
use std::sync::atomic::Ordering;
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
    assert_eq!((saved["state"].clone(), saved["names"]["speaking"].clone()), (json!(true), json!("ASTAROT/Speaking")));
    // The proxy conversation's badge (#1566): its own switch, on by default (PR #1649, ★2 (a)).
    assert_eq!((saved["proxy"].clone(), saved["names"]["proxy"].clone()), (json!(true), json!("ASTAROT/Proxy")));
    assert!(saved.get("speech").is_none() && saved["names"].get("emotion").is_none(), "no emotion is sent");
    assert!(saved.get("enabled").is_none(), "the link is switched by its experimental feature");
    let mark = ui.send("/get/data/avatar_parameters", None);
    run.opened.last().vrchat_sends("/avatar/change", vec![OscArg::String("avtr".into())]);
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)), Vec::new(), "nothing is sent while it is off");
    assert_eq!(ui.on(mark, "/run/avatar_parameter_control"), Vec::<Value>::new(), "nor is an avatar change told to the main window");
    for bad in [
        json!({ "state": "yes" }),
        json!({ "proxy": 1 }),
        json!({ "speech": true }),
        json!({ "names": { "emotion": "ASTAROT/Emotion" } }),
        json!({ "enabled": true }),
        json!({ "names": { "speaking": "with space" } }),
        json!({ "names": { "speaking": "/ASTAROT/Speaking" } }),
        json!({ "names": { "speaking": "ASTAROT/*" } }),
        json!({ "names": { "unknown": "X" } }),
        json!({ "other": true }),
        json!({ "names": { "speaking": "x".repeat(65) } }),
        // Two parts under one name, even when only one of them changes.
        json!({ "names": { "proxy": "ASTAROT/Speaking" } }),
        json!({ "names": { "rvc": "Badge/X", "translating": "Badge/X" } }),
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
        bool_of("ASTAROT/Translating", false),
        bool_of("ASTAROT/RVC", false),
        bool_of("ASTAROT/Proxy", false),
    ], "the proxy's badge is off while no proxy conversation answers");
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(400)), Vec::new(), "nothing changed: nothing is sent again");

    // A renamed part: the old name is reset, the new one gets the value.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "rvc": "Badge/RVC" } })));
    let renamed = arrived(&run.vrchat, Duration::from_millis(500));
    assert_eq!(renamed, vec![bool_of("Badge/RVC", false), bool_of("ASTAROT/RVC", false)]);

    // A new avatar starts at its defaults: everything again.
    run.opened.last().vrchat_sends("/avatar/change", vec![OscArg::String("avtr".into())]);
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)).len(), 4);

    // The state part off: its values are reset once; the badge has its own switch.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "state": false })));
    let all_off = vec![bool_of("ASTAROT/Speaking", false), bool_of("ASTAROT/Translating", false), bool_of("Badge/RVC", false)];
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)), all_off);
    // On again, then the experimental feature off: what was sent is reset, and then nothing goes.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "state": true })));
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)), all_off, "sent again");
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": false })));
    let reset = [vec![bool_of("ASTAROT/Proxy", false)], all_off].concat();
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(900)), reset, "reset");
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(600)), Vec::new());
    run.ui.stop();
}

// A change the handler could not make, or one to the same address and port, keeps the destination,
// and what the link sent there stays sent: nothing goes again, and a reset still due would still go.
#[test]
fn a_destination_change_that_failed_or_kept_the_destination_sends_nothing_again() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)).len(), 4);
    // Receiving cannot start for VRChat on this PC: the handler goes back to the destination it had.
    run.opened.last().receive_fails.store(true, Ordering::SeqCst);
    assert_eq!(error_code(&ui.request("/set/data/osc_ip_address", Some(json!("127.0.0.1")))), "VALIDATION_CANNOT_SET_IP");
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)), Vec::new());
    // The same port again is the same destination: nothing goes again either.
    let port = run.vrchat.local_addr().unwrap().port();
    run.opened.last().receive_fails.store(false, Ordering::SeqCst);
    assert_eq!(ui.ok("/set/data/osc_port", Some(json!(port))), port);
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)), Vec::new(), "the same port again");
    run.ui.stop();
}

// A send waits while the OSC handler changes its destination, and that change waits for the
// receive thread: a toggle heard meanwhile must not wait for the send.
#[test]
fn a_toggle_is_heard_while_a_value_waits_to_be_sent() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    let osc = run.opened.last();
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)).len(), 4);
    osc.hold_sends(true);
    ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "rvc": "Badge/RVC" } })));
    eventually("the renamed part's send waits", || osc.sends_waiting.load(Ordering::SeqCst) > 0);
    let mark = ui.send("/get/data/avatar_parameters", None);
    let (done, heard) = std::sync::mpsc::channel();
    let ear = osc.clone();
    std::thread::spawn(move || {
        ear.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
        let _ = done.send(());
    });
    let heard = heard.recv_timeout(Duration::from_secs(1));
    osc.hold_sends(false);
    assert!(heard.is_ok(), "the toggle waited for the send");
    eventually("the toggle asks for its switch", || !ui.on(mark, "/run/avatar_parameter_control").is_empty());
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)), vec![bool_of("Badge/RVC", false), bool_of("ASTAROT/RVC", false)]);
    run.ui.stop();
}

#[test]
fn two_parts_never_share_a_name() {
    // A file saved before the proxy's badge (#1566) that already gave its default name to another
    // part keeps that part's name; the badge, later in the list, loses it and is off.
    let run = start(json!({ "AVATAR_PARAMETERS": { "names": { "rvc": "ASTAROT/Proxy", "translating": "" } } }));
    let ui = &run.ui;
    let saved = ui.ok("/get/data/avatar_parameters", None);
    assert_eq!((saved["names"]["rvc"].clone(), saved["names"]["proxy"].clone()), (json!("ASTAROT/Proxy"), json!("")));
    // Empty names may repeat; a swap in one request is fine.
    let swapped = ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "rvc": "ASTAROT/Speaking", "speaking": "ASTAROT/Proxy" } })));
    assert_eq!((swapped["names"]["speaking"].clone(), swapped["names"]["rvc"].clone()), (json!("ASTAROT/Proxy"), json!("ASTAROT/Speaking")));
    run.ui.stop();
}

// The end of the run resets what the link had sent, while OSC still sends, so that the avatar
// does not keep showing the app's state, the proxy's badge (#1566) among it, after the app quits.
#[test]
fn the_end_of_the_run_resets_what_was_sent() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)).len(), 4);
    run.ui.ok("/run/shutdown", None);
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)), vec![
        bool_of("ASTAROT/Proxy", false),
        bool_of("ASTAROT/RVC", false),
        bool_of("ASTAROT/Speaking", false),
        bool_of("ASTAROT/Translating", false),
    ], "each once, by name");
    run.ui.stop();
}

#[test]
fn a_new_osc_destination_gets_every_value_again() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    let all = vec![
        bool_of("ASTAROT/Speaking", false),
        bool_of("ASTAROT/Translating", false),
        bool_of("ASTAROT/RVC", false),
        bool_of("ASTAROT/Proxy", false),
    ];
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)), all);
    let other = UdpSocket::bind((DESTINATION, 0)).unwrap();
    let port = other.local_addr().unwrap().port();
    assert_eq!(ui.ok("/set/data/osc_port", Some(json!(port))), json!(port));
    assert_eq!(arrived(&other, Duration::from_millis(700)), all, "the new destination has none of them");
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(300)), Vec::new(), "the old one gets nothing more");
    run.ui.stop();
}

// The link keeps what each toggle said while the controls work, so that the same value asks
// nothing again; a look while they do not work forgets it, with no avatar change in between.
#[test]
fn the_toggles_values_are_kept_while_the_controls_work_and_forgotten_while_they_do_not() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    let osc = run.opened.last();
    let asked = |from: usize| ui.on(from, "/run/avatar_parameter_control").into_iter().map(|line| line["result"].clone()).collect::<Vec<_>>();
    let tts = json!({ "action": "toggle_tts", "on": true });
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(700)).len(), 4, "the link looks");

    let first = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    eventually("the toggle", || !asked(first).is_empty());
    // A renamed part shows that the link has looked since the toggle.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "speaking": "Badge/Talk" } })));
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)), vec![bool_of("Badge/Talk", false), bool_of("ASTAROT/Speaking", false)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(asked(first), vec![tts.clone()], "the same value asks nothing while the controls work");

    // The controls and the state off in one change: the state's resets show a look that saw both.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "controls": false, "state": false })));
    let resets = vec![bool_of("ASTAROT/RVC", false), bool_of("ASTAROT/Translating", false), bool_of("Badge/Talk", false)];
    assert_eq!(arrived(&run.vrchat, Duration::from_millis(500)), resets);
    ui.ok("/set/data/avatar_parameters", Some(json!({ "controls": true })));
    let again = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    eventually("the toggle after the controls came back", || !asked(again).is_empty());
    assert_eq!(asked(again), vec![tts], "the value said before the controls went off sets the switch");
    run.ui.stop();
}

#[test]
fn a_toggle_of_the_avatar_sets_its_switch_to_its_value() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    let osc = run.opened.last();
    let asked = |from: usize| ui.on(from, "/run/avatar_parameter_control").into_iter().map(|line| line["result"].clone()).collect::<Vec<_>>();
    let tts = |on: bool| json!({ "action": "toggle_tts", "on": on });

    let mark = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(false)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Int(1)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Float(0.7)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Lang/Theirs/en-US", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Lang/Theirs/en-US", vec![OscArg::Bool(false)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Lang/Mine/ja-JP", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Speaking", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/MuteSelf", vec![OscArg::Bool(true)]);
    eventually("the toggles", || asked(mark).len() >= 5);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(asked(mark), vec![
        tts(true),
        tts(false),
        tts(true),
        json!({ "action": "target_language", "language": "en-US" }),
        json!({ "action": "your_language", "language": "ja-JP" }),
    ], "a switch follows each change of its toggle; a value said again, a language turned off and other parameters ask nothing");

    // A new avatar: the main window is told first, so that it drops the old avatar's values that
    // wait for their switches, and then the toggles it loads with set their switches, the same
    // values as before included.
    let loading = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/change", vec![OscArg::String("avtr".into())]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/Translation", vec![OscArg::Bool(true)]);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    eventually("the loading avatar's toggles", || asked(loading).len() >= 3);
    assert_eq!(asked(loading), vec![json!({ "action": "avatar_changed" }), json!({ "action": "toggle_translation", "on": true }), tts(true)]);

    // The controls off: the toggles ask nothing, and an avatar change is not told, as nothing
    // waits. On again: a toggle's next value sets its switch, even one it said before they went off.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "controls": false })));
    let off = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(false)]);
    osc.vrchat_sends("/avatar/change", vec![OscArg::String("avtr".into())]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(asked(off), Vec::<Value>::new());
    ui.ok("/set/data/avatar_parameters", Some(json!({ "controls": true })));
    let again = ui.send("/get/data/avatar_parameters", None);
    osc.vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    eventually("the toggle after the controls came back", || !asked(again).is_empty());
    assert_eq!(asked(again), vec![tts(true)]);
    run.ui.stop();
}

#[test]
fn avatar_link_requires_consent_again_for_menu_phrases() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let core = run.ui.backend.core();
    let mut draft = core.default_project().duplicate("Old consent".into());
    let id = draft.graph.add_node("core.avatar_link", [40, 50]).unwrap();
    let node = draft.graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
    node.settings.insert("consentConfirmed".into(), json!(true));
    node.settings.insert("consentVersion".into(), json!(1));
    node.settings.insert("enabled".into(), json!(true));
    assert!(!node.consent_confirmed());
    let mut saved = core.save_project(draft).unwrap();
    assert!(!saved.graph.node_is_enabled_in_graph(&id));
    assert!(saved.graph.set_node_enabled(&id, true).is_err());
    let node = saved.graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
    node.confirm_consent();
    assert_eq!(node.settings["consentVersion"], 2);
    saved.graph.set_node_enabled(&id, true).unwrap();
    assert!(core.save_project(saved).unwrap().graph.node_is_enabled_in_graph(&id));
    run.ui.stop();
}

#[test]
fn an_applied_avatar_node_limits_both_directions_and_resumes_after_stop() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": { "avatar_parameters": true } }));
    let ui = &run.ui;
    let core = ui.backend.core();
    let mut draft = core.default_project().duplicate("Linked".into());
    let id = draft.graph.add_node("core.avatar_link", [40, 50]).unwrap();
    assert!(!draft.graph.node_is_enabled_in_graph(&id));
    assert!(draft.graph.set_node_enabled(&id, true).is_err());
    draft.graph.nodes.iter_mut().find(|n| n.id == id).unwrap().confirm_consent();
    draft.graph.set_node_enabled(&id, true).unwrap();
    draft.graph.set_avatar_phrase(32, "test phrase".into());
    draft.graph.set_avatar_phrase(33, "invalid".into());
    assert_eq!(draft.graph.avatar_phrases().len(), 32);
    let on = core.save_project(draft).unwrap();
    assert!(!core.shared_plan(&on).unwrap().contains("test phrase"));
    let off = core.save_project(on.duplicate("Unlinked".into())).unwrap();
    assert!(!off.graph.node_is_enabled_in_graph(&id));
    assert!(!core.shared_plan(&on).unwrap().contains("consentConfirmed"));

    // Editing and saving have not restricted the built-in workflow.
    let receive = || arrived(&run.vrchat, Duration::from_millis(800));
    let initial = receive();
    assert_eq!(initial.len(), 4);
    assert!(core.activate_workflow(off, core.delivery_epoch()));
    let resets = receive();
    assert_eq!(resets.len(), 4);
    assert!(resets.iter().all(|(_, v)| *v == OscArg::Bool(false)));
    let mark = ui.send("/get/data/avatar_parameters", None);
    let toggle = || run.opened.last().vrchat_sends("/avatar/parameters/ASTAROT/Toggle/TTS", vec![OscArg::Bool(true)]);
    toggle();
    assert!(receive().is_empty());
    assert!(ui.on(mark, "/run/avatar_parameter_control").is_empty());

    core.activate_workflow_if_idle(on.id, Some(on.revision)).unwrap();
    let mut linked = initial.clone();
    linked.push(("ASTAROT/Alive".into(), OscArg::Int(1)));
    linked.push(bool_of("ASTAROT/TTS", false));
    assert_eq!(receive(), linked);
    toggle();
    eventually("the node accepts controls", || !ui.on(mark, "/run/avatar_parameter_control").is_empty());
    let epoch = core.delivery_epoch();
    let mark = ui.send("/get/data/avatar_parameters", None);
    for slot in [32, 32, 0, 32, 33, -1] {
        run.opened.last().vrchat_sends("/avatar/parameters/ASTAROT/Phrase", vec![OscArg::Int(slot)]);
    }
    let controls = || ui.on(mark, "/run/avatar_parameter_control").into_iter().map(|line| line["result"].clone()).collect::<Vec<_>>();
    eventually("both selections arrive", || controls().len() >= 2);
    assert_eq!(controls(), vec![json!({"action":"phrase", "slot":32, "epoch":epoch}); 2]);
    let send = |slot| ui.ok("/run/send_message_box", Some(json!({"id":"avatar-test", "avatar_phrase":slot, "epoch":epoch})));
    assert_eq!(send(32)["original"]["message"], "test phrase");
    assert_eq!(send(1), Value::Null);
    core.stop_workflow_resources();
    assert_eq!(send(32), Value::Null);
    let resets = receive();
    assert_eq!(resets.len(), 5);
    assert!(resets.iter().all(|(_, v)| *v == OscArg::Bool(false)));
    assert!(run.opened.last().stopped.load(Ordering::SeqCst));
    assert!(core.activate_workflow(on, core.delivery_epoch()));
    assert_eq!(send(32), Value::Null);
    assert_eq!(receive(), linked);
    assert!(!run.opened.last().stopped.load(Ordering::SeqCst));
    run.ui.stop();
}
