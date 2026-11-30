//! What the main window's switches need before they can be turned on
//! (`/get/data/feature_readiness`, #1333), over the connection the UI uses: the start-up settings
//! carry it, a request reads it, and the core sends it again when a change of the settings changes
//! it, without a request.

mod common;

use common::Ui;
use serde_json::{Value, json};

const ENDPOINT: &str = "/get/data/feature_readiness";
const SWITCHES: [&str; 6] = ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"];

/// The first answer on the endpoint after `from` whose result matches.
fn readiness_after(ui: &Ui, from: usize, what: &str, matches: impl Fn(&Value) -> bool) -> Value {
    ui.wait_from(from, what, |line| line["endpoint"] == ENDPOINT && line["status"] == 200 && matches(&line["result"]))["result"].clone()
}

#[test]
fn the_start_up_carries_every_switch_and_a_request_reads_the_same() {
    let ui = Ui::start();
    let readiness = ui.ready()[ENDPOINT].clone();
    let switches = readiness.as_object().expect("an object by switch");
    assert_eq!(switches.keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(), SWITCHES.into_iter().collect());
    for id in SWITCHES {
        let switch = &readiness[id];
        match switch["ready"].as_bool() {
            Some(true) => assert_eq!(*switch, json!({ "ready": true }), "{id}"),
            Some(false) => {
                assert!(switch["reason"].is_string(), "{id}: {switch}");
                assert!(switch["action"].is_string() || switch["action"].is_null(), "{id}: {switch}");
            }
            None => panic!("{id}: {switch}"),
        }
    }
    assert_eq!(ui.ok(ENDPOINT, None), readiness);
}

#[test]
fn a_setting_that_changes_what_a_switch_needs_sends_it_again() {
    let ui = Ui::start();
    // A new install reads nothing aloud, so text to speech is held off for that first.
    assert_eq!(ui.ready()[ENDPOINT]["tts"]["reason"], "tts_source");
    // Something to read, with the output it needs: the reason goes as the setting is saved,
    // without a request for it.
    let mark = ui.send("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": "Speakers" })));
    let reading = readiness_after(&ui, mark, "text to speech with something to read", |result| result["tts"]["reason"] != "tts_source");
    assert_eq!(ui.ok(ENDPOINT, None), reading);
    // Nothing to read again: held off, said first, leading to its page.
    let mark = ui.send("/set/data/voice_settings", Some(json!({ "mode": "off" })));
    let held = readiness_after(&ui, mark, "text to speech held off", |result| result["tts"]["reason"] == "tts_source");
    assert_eq!((held["tts"]["ready"].clone(), held["tts"]["action"].clone()), (json!(false), json!("tts")));
}

#[test]
fn the_voice_changer_needs_its_saved_model() {
    let ui = Ui::start();
    let readiness = ui.ready()[ENDPOINT].clone();
    // A new install has no voice changer model chosen.
    assert_eq!(readiness["rvc"], json!({ "ready": false, "reason": "rvc_model", "action": "rvc" }));
}
