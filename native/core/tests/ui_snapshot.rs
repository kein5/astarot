//! The windows' snapshot of the core and its numbered changes (#1352).

mod common;

use astarot_core::protocol::request_line;
use astarot_core::ui_snapshot::{Changed, UiChange};
use common::{Setup, Ui};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A run whose changes are kept, in the order the observer heard them.
fn watched(first_generation: u64) -> (Ui, Arc<Mutex<Vec<UiChange>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&heard);
    let ui = Ui::with(Setup {
        ui_observer: Some(Arc::new(move |change: &UiChange| keep.lock().unwrap().push(change.clone()))),
        first_generation,
        ..Setup::default()
    });
    (ui, heard)
}

fn wait_for(heard: &Mutex<Vec<UiChange>>, what: &str, found: impl Fn(&UiChange) -> bool) -> UiChange {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(change) = heard.lock().unwrap().iter().find(|change| found(change)) {
            return change.clone();
        }
        assert!(Instant::now() < deadline, "{what} was not heard");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn every_line_is_numbered_in_the_order_it_is_sent_and_the_start_ups_end_follows_its_line() {
    let (ui, heard) = watched(41);
    ui.ready();
    let ready = wait_for(&heard, "the start-up's end", |change| change.line.is_none() && change.slices.status.ready);
    assert!(ready.changed.contains(Changed::STATUS));
    let changes = heard.lock().unwrap().clone();
    // From the generation given, one by one.
    let generations: Vec<u64> = changes.iter().map(|change| change.generation).collect();
    assert_eq!(generations, (42..42 + changes.len() as u64).collect::<Vec<_>>());
    // Each line as the sink got it, in the same order.
    let lines: Vec<Value> = changes.iter().filter_map(|change| change.line.as_ref()).map(|line| serde_json::from_str(&line.text).unwrap()).collect();
    assert_eq!(lines, ui.lines()[..lines.len()]);
    let complete = changes.iter().position(|change| change.line.as_ref().is_some_and(|line| line.endpoint.as_deref() == Some("/run/initialization_complete")));
    let opened = changes.iter().position(|change| change.line.is_none()).unwrap();
    assert!(complete.unwrap() < opened, "the windows hear the start-up's settings before they hear it is ready");
    // A line of 200 may change the reads; one of another status does not.
    for change in changes[..opened].iter() {
        let line = change.line.as_ref().unwrap();
        assert_eq!(change.changed.contains(Changed::SETTINGS), line.status == 200, "{:?}", line.endpoint);
        assert!(!change.slices.status.ready, "not ready before the start-up ended");
    }
    let code = ui.stop();
    assert!(code.is_some());
    // The run's end is a change of its own, heard before the end itself.
    let last = heard.lock().unwrap().last().cloned().unwrap();
    assert!(
        last.line.is_none() && !last.slices.status.ready && last.changed.contains(Changed::STATUS),
        "the last change heard is not the run's end: line {}, ready {}, changed {:?}",
        last.line.as_ref().map_or("none", |line| line.text.as_str()), last.slices.status.ready, last.changed
    );
}

// The settings window reads, when it opens, the same reads the start-up sent, as they are now
// (#1236, #1352).
#[test]
fn a_snapshot_holds_the_start_ups_reads_as_they_are_now_at_the_generation_heard_last() {
    let (ui, heard) = watched(0);
    let start = ui.ready();
    wait_for(&heard, "the start-up's end", |change| change.line.is_none());
    assert_eq!(ui.ok("/set/data/ui_language", Some(json!("ja"))), json!("ja"));
    let snapshot = ui.backend.ui_snapshot(true);
    let last = heard.lock().unwrap().last().unwrap().generation;
    assert_eq!(snapshot.generation, last);
    let settings = snapshot.settings.expect("ready, so the reads are there");
    let keys = |value: &serde_json::Map<String, Value>| value.keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&settings), keys(start.as_object().unwrap()), "the same reads as the start-up's");
    assert_eq!(settings["/get/data/ui_language"], "ja", "read when asked, not at the start-up");
    assert!(settings.get("/get/data/available_releases").is_none());
    assert_eq!(snapshot.slices.appearance.language, "ja");
    assert!(snapshot.slices.status.ready);
    // Without the reads, only the typed slices.
    assert_eq!(ui.backend.ui_snapshot(false).settings, None);
    ui.stop();
}

#[test]
fn a_setting_changed_names_the_slice_it_is_in() {
    let (ui, heard) = watched(0);
    ui.ready();
    wait_for(&heard, "the start-up's end", |change| change.line.is_none());
    let answered = |endpoint: &'static str| {
        move |change: &UiChange| change.line.as_ref().is_some_and(|line| line.endpoint.as_deref() == Some(endpoint))
    };
    // The phrases are shown only while their feature is on. An answer reaches the sink before its
    // change is read, so a setting sent before this change is heard would count as part of it.
    ui.ok("/set/data/experimental_features", Some(json!({ "saved_phrases": true })));
    wait_for(&heard, "the feature turned on", answered("/set/data/experimental_features"));
    for (endpoint, value, slice) in [
        ("/set/data/theme", json!({ "preset": "midnight", "custom": { "base": "#14203a", "accent": "#6ea8fe" } }), Changed::APPEARANCE),
        ("/set/data/saved_phrases", json!({ "saved_phrase_1": { "text": "hello" } }), Changed::COMPANION),
        ("/set/data/send_message_button_type", json!("show_and_disable_enter_key"), Changed::QUICK_CHAT),
    ] {
        assert_eq!(ui.request(endpoint, Some(value))["status"], 200, "{endpoint}");
        let change = wait_for(&heard, endpoint, answered(endpoint));
        assert!(change.changed.contains(slice | Changed::SETTINGS), "{endpoint}: {:?}", change.changed);
    }
    let slices = ui.backend.ui_snapshot(false).slices;
    // The settings endpoint accepts the old ID and publishes the current one.
    assert_eq!(slices.appearance.theme.map(|theme| theme.preset), Some("nocturnal".into()));
    assert_eq!(slices.companion.saved_phrases.iter().map(|phrase| phrase.label.as_str()).collect::<Vec<_>>(), ["hello"]);
    assert!(!slices.quick_chat.enter_to_send);
    // A read changes no slice.
    ui.ok("/get/data/ui_language", None);
    let read = wait_for(&heard, "the read", answered("/get/data/ui_language"));
    assert_eq!(read.changed, Changed::SETTINGS);
    ui.stop();
}

#[test]
fn the_settings_windows_answers_say_it_asked() {
    let (ui, heard) = watched(0);
    ui.ready();
    ui.send_raw(r#"{"endpoint": "/get/data/ui_language", "origin": "settings", "request_id": "r-1"}"#);
    let change = wait_for(&heard, "the settings window's answer", |change| {
        change.line.as_ref().is_some_and(|line| line.origin.as_deref() == Some("settings"))
    });
    let line: Value = serde_json::from_str(&change.line.unwrap().text).unwrap();
    assert_eq!((line["endpoint"].clone(), line["request_id"].clone()), (json!("/get/data/ui_language"), json!("r-1")));
    ui.stop();
}

// #1520: the UI language chosen in the settings window while the main window was in the tray did not
// stick. The steps, on the core: the settings window writes the language (its requests name it,
// origin "settings"); the change is one every window sees, the slice of the appearance, with the line
// that answers the settings window; a window that opens now (the main window shown from the tray)
// reads it in its snapshot; the app quits before the 2 s save, as it stops the run, and the next run
// on the same folder starts with it.
#[test]
fn a_ui_language_the_settings_window_chose_is_the_core_s_the_windows_and_the_next_runs() {
    let dir = tempfile::tempdir().unwrap();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&heard);
    let ui = Ui::with(Setup {
        dir: Some(dir.path().to_path_buf()),
        ui_observer: Some(Arc::new(move |change: &UiChange| keep.lock().unwrap().push(change.clone()))),
        ..Setup::default()
    });
    ui.ready();
    wait_for(&heard, "the start-up's end", |change| change.line.is_none());
    // The line the settings window writes: the request, named as its own.
    let mut request: Value = serde_json::from_str(&request_line("/set/data/ui_language", Some(&json!("ja")))).unwrap();
    request["origin"] = json!("settings");
    request["request_id"] = json!("s-1");
    ui.send_raw(&request.to_string());
    let change = wait_for(&heard, "the settings window's change", |change| {
        change.line.as_ref().is_some_and(|line| line.origin.as_deref() == Some("settings") && line.endpoint.as_deref() == Some("/set/data/ui_language"))
    });
    let line = change.line.as_ref().unwrap();
    assert_eq!(line.status, 200, "{}", line.text);
    assert!(change.changed.contains(Changed::APPEARANCE | Changed::SETTINGS), "{:?}", change.changed);
    assert_eq!(change.slices.appearance.language, "ja", "the tray, the panel and each window's first paint");
    // The main window shown from the tray reads the language the core holds now.
    let snapshot = ui.backend.ui_snapshot(true);
    assert_eq!(snapshot.settings.expect("ready")["/get/data/ui_language"], "ja");
    // Quit at once, as the app stops the run when it ends: the change is written then.
    ui.stop();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(dir.path().join("config.json")).unwrap()).unwrap();
    assert_eq!(saved["UI_LANGUAGE"], "ja", "written when the run stopped, without the 2 s delay");
    let again = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    assert_eq!(again.ready()["/get/data/ui_language"], "ja");
    again.stop();
}
