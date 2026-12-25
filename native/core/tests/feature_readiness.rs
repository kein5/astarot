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
fn ui_request_echoes_distinct_request_ids_for_direct_replies() {
    let ui = Ui::start();
    ui.ready();
    let first = ui.request(ENDPOINT, None);
    let second = ui.request(ENDPOINT, None);
    let write = ui.request("/set/data/voice_settings", Some(json!({ "mode": "off" })));
    assert_eq!(first["status"], 200);
    assert_eq!(second["status"], 200);
    assert_eq!(write["status"], 200);
    let first_id = first["request_id"].as_str().expect("Ui::request reply carries request_id");
    let second_id = second["request_id"].as_str().expect("Ui::request reply carries request_id");
    let write_id = write["request_id"].as_str().expect("Ui::request reply with data carries request_id");
    assert!(!first_id.is_empty());
    assert_ne!(first_id, second_id);
    assert_ne!(second_id, write_id);
    ui.stop();
}

#[test]
fn ui_wait_reply_skips_a_push_and_an_earlier_reply() {
    let ui = Ui::start();
    ui.ready();
    // Start the search before a real watch push so it is always ahead of both replies.
    let from = ui.send("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": "Speakers" })));
    readiness_after(&ui, from, "reading enabled", |r| r["tts"]["reason"] != "tts_source");
    let (_, earlier) = ui.send_request(ENDPOINT, None);
    let earlier_reply = ui.wait_reply(from, ENDPOINT, &earlier);
    assert_eq!(earlier_reply["status"], 200);
    assert_ne!(earlier_reply["result"]["tts"]["reason"], "tts_source");

    ui.ok("/set/data/voice_settings", Some(json!({ "mode": "off" })));
    let (_, current) = ui.send_request(ENDPOINT, None);
    let current_reply = ui.wait_reply(from, ENDPOINT, &current);
    assert_eq!(current_reply["status"], 200);
    assert_eq!(current_reply["result"]["tts"]["reason"], "tts_source");
    ui.stop();
}

#[test]
fn ui_wait_reply_skips_an_earlier_reply_even_without_a_leading_push() {
    let ui = Ui::start();
    ui.ready();
    let (from, earlier) = ui.send_request(ENDPOINT, None);
    let earlier_reply = ui.wait_reply(from, ENDPOINT, &earlier);
    assert_eq!(earlier_reply["status"], 200);
    assert_eq!(earlier_reply["result"]["tts"]["reason"], "tts_source");

    ui.ok("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": "Speakers" })));
    let (_, current) = ui.send_request(ENDPOINT, None);
    let current_reply = ui.wait_reply(from, ENDPOINT, &current);
    assert_eq!(current_reply["status"], 200);
    assert_ne!(current_reply["result"]["tts"]["reason"], "tts_source");
    ui.stop();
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
fn unselected_speech_recognition_engine_reports_not_ready_until_configured() {
    let ui = Ui::start();
    let readiness = ui.ready()[ENDPOINT].clone();
    let expected_engine = json!({ "ready": false, "reason": "asr_engine", "action": "transcription" });
    assert_eq!(readiness["transcription_send"], expected_engine);
    assert_eq!(readiness["transcription_receive"], expected_engine);

    // Selecting SpeechCpp with the bundled server and no models transitions to asr_models.
    let mark = ui.send("/set/data/selected_transcription_engine", Some(json!("SpeechCpp")));
    let models = readiness_after(&ui, mark, "speech.cpp without models reports asr_models", |result| {
        result["transcription_send"]["reason"] == "asr_models"
    });
    let expected_models = json!({ "ready": false, "reason": "asr_models", "action": "recognition_setup" });
    assert_eq!(models["transcription_send"], expected_models);
    assert_eq!(models["transcription_receive"], expected_models);

    // Selecting an external server without a model moves to asr_external_model; providing a valid
    // local URL and model name clears the block on both switches.
    let mark = ui.send("/set/data/realtime_asr_settings", Some(json!({ "server": "external" })));
    let external_missing = readiness_after(&ui, mark, "external server without model reports asr_external_model", |result| {
        result["transcription_send"]["reason"] == "asr_external_model"
    });
    assert_eq!(external_missing["transcription_receive"]["reason"], "asr_external_model");

    let mark = ui.send(
        "/set/data/realtime_asr_settings",
        Some(json!({ "server": "external", "base_url": "http://127.0.0.1:8080", "model": "qwen" })),
    );
    let ready = readiness_after(&ui, mark, "external server with URL and model is ready", |result| {
        result["transcription_send"]["ready"] == true
    });
    assert_eq!(ready["transcription_receive"], json!({ "ready": true }));
}

#[test]
fn the_voice_changer_needs_its_saved_model() {
    let ui = Ui::start();
    let readiness = ui.ready()[ENDPOINT].clone();
    // A new install has no voice changer model chosen.
    assert_eq!(readiness["rvc"], json!({ "ready": false, "reason": "rvc_model", "action": "rvc" }));
}

/// Safe mode (#1971): with sizes known, a switch whose model would pass the limit is held, with
/// the memory, the predicted total and the limit; turning safe mode off, or a smaller deduction,
/// lets it go without a request for the answer.
#[test]
fn safe_mode_holds_a_switch_over_the_limit_until_it_is_turned_off() {
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    // The app's own download folder, beside the settings: a model is known only there.
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("downloaded_models");
    let model = |id: &str, file: &str| {
        let path = models.join(id).join("rev").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"GGUFtest").unwrap();
        path.to_string_lossy().into_owned()
    };
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": { "server": "bundled" },
        "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
            "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } } },
    });
    // A 5 GiB GPU less the default 4 GiB: a 1 GiB limit, which speech recognition's 1,007 MiB fits.
    let services = common::Setup::default().services.with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
    });
    let ui = Ui::with(common::Setup { saved: Some(saved), services, dir: Some(dir.path().to_path_buf()), ..common::Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/get/data/resource_budget_deduction_gib", None), 4, "4 GiB by default");
    // The sizes are read off the start: the answer follows once they are there.
    let mark = ui.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    let held = readiness_after(&ui, mark, "speech recognition held by safe mode", |result| result["transcription_send"]["reason"] == "resource_budget");
    let expected = json!({ "ready": false, "reason": "resource_budget", "action": "advanced_settings",
        "budget": { "resource": "vram", "predicted_bytes": 1007u64 << 20, "limit_bytes": 0 } });
    assert_eq!((held["transcription_send"].clone(), held["transcription_receive"].clone()), (expected.clone(), expected));
    assert_eq!(ui.ok("/get/data/safe_mode", None), true, "on by default");
    // Safe mode off: nothing is held for the memory.
    let mark = ui.send("/set/disable/safe_mode", None);
    let free = readiness_after(&ui, mark, "safe mode off", |result| result["transcription_send"]["ready"] == true);
    assert_eq!(free["transcription_receive"], json!({ "ready": true }));
    // On again with the 1 GiB limit: the model fits.
    ui.ok("/set/data/resource_budget_deduction_gib", Some(json!(4)));
    let mark = ui.send("/set/enable/safe_mode", None);
    ui.wait_from(mark, "safe mode on", |line| line["endpoint"] == "/set/enable/safe_mode");
    assert_eq!(ui.ok(ENDPOINT, None)["transcription_send"], json!({ "ready": true }));
    // A deduction out of range is refused and the saved one stays.
    let refused = ui.request("/set/data/resource_budget_deduction_gib", Some(json!(65)));
    assert_eq!(refused["result"]["error_code"], "VALIDATION_CONFIG_VALUE_INVALID", "{refused}");
    assert_eq!(ui.ok("/get/data/resource_budget_deduction_gib", None), 4);
}

/// Safe mode knows a model also under the download folder as the OS resolves it (#1971): a
/// speech.cpp start keeps its model's resolved path (on Windows with the `\\?\` prefix). Here the
/// settings' folder is reached through a link, and the model is named as resolved.
#[cfg(unix)]
#[test]
fn safe_mode_knows_a_model_under_the_resolved_download_folder() {
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(state.join("downloaded_models")).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&state, &link).unwrap();
    let models = std::fs::canonicalize(link.join("downloaded_models")).unwrap();
    assert_ne!(models, link.join("downloaded_models"));
    let model = |id: &str, file: &str| {
        let path = models.join(id).join("rev").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"GGUFtest").unwrap();
        path.to_string_lossy().into_owned()
    };
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": { "server": "bundled" },
        "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
            "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } } },
    });
    let services = common::Setup::default().services.with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
    });
    let ui = Ui::with(common::Setup { saved: Some(saved), services, dir: Some(link.clone()), ..common::Setup::default() });
    ui.ready();
    let mark = ui.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    let held = readiness_after(&ui, mark, "speech recognition held by safe mode", |result| result["transcription_send"]["reason"] == "resource_budget");
    assert_eq!(held["transcription_send"]["budget"]["predicted_bytes"], 1007u64 << 20);
}

/// The forecast shown before a switch is turned on (#1925): what each switch would add beside what
/// is on, the memories' sizes and the lines, whether safe mode is on or not.
#[test]
fn the_forecast_says_what_each_switch_would_add_whether_safe_mode_is_on_or_not() {
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    // The app's own download folder, beside the settings: a model is known only there.
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("downloaded_models");
    let model = |id: &str, file: &str| {
        let path = models.join(id).join("rev").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"GGUFtest").unwrap();
        path.to_string_lossy().into_owned()
    };
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": { "server": "bundled" },
        "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
            "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } } },
    });
    let services = common::Setup::default().services.with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
    });
    let ui = Ui::with(common::Setup { saved: Some(saved), services, dir: Some(dir.path().to_path_buf()), ..common::Setup::default() });
    ui.ready();
    // A 5 GiB deduction holds speech recognition once the sizes are read: the answer that says so
    // comes after them.
    let mark = ui.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    readiness_after(&ui, mark, "the sizes read", |result| result["transcription_send"]["reason"] == "resource_budget");
    let forecast = ui.ok("/get/data/resource_forecast", None);
    assert_eq!(forecast["state"], "ready", "{forecast}");
    assert_eq!(forecast["vram"], json!({ "size": 5 * GIB, "line": 0 }));
    assert_eq!(forecast["ram"], json!({ "size": 16 * GIB, "line": 11 * GIB }));
    assert_eq!(forecast["in_use"], json!({ "vram": 0, "ram": 0, "measured": true }), "nothing is on");
    let recognition = json!({ "on": false, "adds": { "vram": 1007u64 << 20, "ram": 168u64 << 20 }, "measured": true,
        "cpu": "light", "with_chat_reading": false });
    assert_eq!((forecast["features"]["transcription_send"].clone(), forecast["features"]["transcription_receive"].clone()),
        (recognition.clone(), recognition));
    assert_eq!(forecast["features"]["ocr"]["adds"], json!({ "vram": 0, "ram": 56u64 << 20 }));
    // Safe mode off: the switches are free, and the forecast is the same.
    let mark = ui.send("/set/disable/safe_mode", None);
    readiness_after(&ui, mark, "safe mode off", |result| result["transcription_send"]["ready"] == true);
    assert_eq!(ui.ok("/get/data/resource_forecast", None), forecast);

    // Both ends of the settings menu apply with safe mode off, without restarting.
    for (reserve, gpu, ram) in [(0, 5, 16), (8, 0, 8)] {
        ui.ok("/set/data/resource_budget_deduction_gib", Some(json!(reserve)));
        let updated = ui.ok("/get/data/resource_forecast", None);
        assert_eq!(updated["vram"]["line"], gpu * GIB);
        assert_eq!(updated["ram"]["line"], ram * GIB);
        assert_eq!(updated["features"], forecast["features"]);
    }
}

/// Reproduces the upgraded Linux setup where bundled ASR and VAD models are downloaded and
/// applied, `SELECTED_TRANSCRIPTION_ENGINE` is `SpeechCpp`, translation has no downloaded model,
/// and `REALTIME_ASR_SETTINGS.server` stayed `"external"` with an empty `model` and no server on
/// `base_url`. `feature_readiness` must block both recognition switches before start rather than
/// reporting `ready: true` and failing with `TRANSCRIPTION_SEND_NOT_READY` on enable.
#[test]
fn external_server_without_model_blocks_before_start_even_when_bundled_models_exist() {
    use astarot_core::config::Platform;
    use astarot_transcription::capture::Source;
    use common::fake_asr::FakeAsr;
    use common::fake_capture::FakeCapture;
    use common::net::free_port;
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("downloaded_models");
    let asr_path = models.join("qwen3-asr-17b-q8").join("rev").join("Qwen3-ASR-1.7B-Q8_0.gguf");
    let vad_path = models.join("silero-vad-v62").join("rev").join("silero-vad-309K-v6.2-F32.gguf");
    for path in [&asr_path, &vad_path] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"GGUFtest").unwrap();
    }
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "bluez_input.test", "Bluetooth Mic");
    capture.set_default(Source::Mic, Some("bluez_input.test"));
    let gone = format!("http://127.0.0.1:{}", free_port());
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": {
            "version": 1,
            "server": "external",
            "base_url": gone,
            "model": "",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true }
        },
        "SPEECH_SERVER_SETTINGS": {
            "version": 1,
            "profiles": {
                "asr": {
                    "model": asr_path.to_string_lossy(),
                    "vad_model": vad_path.to_string_lossy()
                }
            }
        },
        "SELECTED_TRANSLATION_ENGINES": { "1": "CTranslate2", "2": "CTranslate2", "3": "CTranslate2" }
    });
    let services = common::Setup::default().services.with(|s| {
        s.transcription.capture = capture.factory();
    });
    let ui = Ui::with(common::Setup {
        saved: Some(saved),
        services,
        platform: Platform::Linux,
        dir: Some(dir.path().to_path_buf()),
        ..common::Setup::default()
    });
    let readiness = ui.ready()[ENDPOINT].clone();
    // Translation is missing its model, which must stay independent from mic recognition.
    assert_eq!(readiness["translation"]["ready"], false);
    // Recognition is blocked before start because external server has no model selected.
    assert_eq!(
        readiness["transcription_send"],
        json!({ "ready": false, "reason": "asr_external_model", "action": "transcription" })
    );
    assert_eq!(
        readiness["transcription_receive"],
        json!({ "ready": false, "reason": "asr_external_model", "action": "transcription" })
    );
    // Attempting to turn on Mic input still fails at runtime rather than silently succeeding.
    let refused = ui.request("/set/enable/transcription_send", None);
    assert_eq!(refused["status"], 400, "{refused}");
    assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_SEND_NOT_READY", "{refused}");

    // Configuring a reachable external server with a valid model unblocks and allows enabling,
    // even while translation still has no model.
    let server = FakeAsr::start();
    let mark = ui.send(
        "/set/data/realtime_asr_settings",
        Some(json!({ "server": "external", "base_url": server.base(), "model": "haas-ja" })),
    );
    let ready = readiness_after(&ui, mark, "recognition ready with external model", |r| {
        r["transcription_send"]["ready"] == true
    });
    assert_eq!(ready["transcription_receive"], json!({ "ready": true }));
    assert_eq!(ready["translation"]["ready"], false, "translation remains unready independently");
    let enabled = ui.request("/set/enable/transcription_send", None);
    assert_eq!(enabled["status"], 200, "{enabled}");
    assert_eq!(enabled["result"], true, "{enabled}");
    ui.ok("/set/disable/transcription_send", None);
    ui.stop();
}

#[test]
fn recognition_and_tts_and_translation_readiness_match_runtime_preconditions() {
    use astarot_core::config::Platform;
    // 1. Linux fresh install (engine null): blocked with asr_engine on both switches, and direct
    //    enable requests on both switches are refused with TRANSCRIPTION_ENGINE_NOT_SELECTED.
    let linux = Ui::with(common::Setup { platform: Platform::Linux, ..common::Setup::default() });
    let r = linux.ready()[ENDPOINT].clone();
    assert_eq!(r["transcription_send"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    assert_eq!(r["transcription_receive"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    for endpoint in ["/set/enable/transcription_send", "/set/enable/transcription_receive"] {
        let refused = linux.request(endpoint, None);
        assert_eq!(refused["status"], 400, "{endpoint}: {refused}");
        assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{endpoint}: {refused}");
        assert_eq!(refused["result"]["data"], json!(false), "{endpoint}: {refused}");
    }
    linux.stop();

    // 2. Windows fresh install (engine null): blocked with asr_engine and runtime refuses with TRANSCRIPTION_ENGINE_NOT_SELECTED.
    let windows = Ui::with(common::Setup { platform: Platform::Windows, ..common::Setup::default() });
    let r = windows.ready()[ENDPOINT].clone();
    assert_eq!(r["transcription_send"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    assert_eq!(r["transcription_receive"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    let refused = windows.request("/set/enable/transcription_send", None);
    assert_eq!(refused["status"], 400, "{refused}");
    assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused}");
    windows.stop();

    // 3. Bundled ASR with non-existent GGUF file on disk: blocked with asr_model_invalid.
    let missing_file = Ui::with(common::Setup {
        platform: Platform::Linux,
        saved: Some(json!({
            "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
            "REALTIME_ASR_SETTINGS": { "server": "bundled" },
            "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": { "model": "/no/such/asr.gguf", "vad_model": "/no/such/vad.gguf" } } }
        })),
        ..common::Setup::default()
    });
    let r = missing_file.ready()[ENDPOINT].clone();
    assert_eq!(r["transcription_send"], json!({ "ready": false, "reason": "asr_model_invalid", "action": "transcription" }));
    missing_file.stop();

    // 4. TTS with external VOICEVOX engine and no voice selected: blocked with tts_engine_voice.
    let tts_unset = Ui::with(common::Setup {
        platform: Platform::Linux,
        saved: Some(json!({
            "VOICE_SETTINGS": { "mode": "original", "routing": "external", "output_device": "Speakers", "japanese_engine": "voicevox", "engine_voice_id": "" }
        })),
        ..common::Setup::default()
    });
    let r = tts_unset.ready()[ENDPOINT].clone();
    assert_eq!(r["tts"], json!({ "ready": false, "reason": "tts_engine_voice", "action": "tts" }));
    tts_unset.stop();

    // 5. TTS reading only translated text while Translation is off: blocked with tts_translation.
    let tts_trans = Ui::with(common::Setup {
        platform: Platform::Linux,
        saved: Some(json!({
            "VOICE_SETTINGS": { "mode": "translated", "mic_mode": "off", "routing": "external", "output_device": "Speakers", "japanese_engine": "voicevox", "engine_voice_id": "3" }
        })),
        ..common::Setup::default()
    });
    let r = tts_trans.ready()[ENDPOINT].clone();
    assert_eq!(r["tts"], json!({ "ready": false, "reason": "tts_translation", "action": "tts" }));
    tts_trans.stop();
}

/// Path 1 (decision 421-1, Option A): `/run/apply_user_model` does not write
/// `SELECTED_TRANSCRIPTION_ENGINE` itself. On Linux, reloading a profile where both ASR and VAD
/// user models were applied backfills `"SpeechCpp"` and unblocks both switches; reloading a
/// profile with only one of the two leaves the engine unselected (`asr_engine`) and refuses direct
/// start with `TRANSCRIPTION_ENGINE_NOT_SELECTED`.
#[test]
fn apply_user_model_backfills_on_reload_only_when_both_asr_and_vad_are_applied() {
    use astarot_core::config::Platform;
    // Complete case: both ASR and VAD applied via /run/apply_user_model.
    let complete_dir = tempfile::tempdir().unwrap();
    let asr_file = complete_dir.path().join("my-asr.gguf");
    let vad_file = complete_dir.path().join("my-vad.gguf");
    std::fs::write(&asr_file, b"GGUFtest").unwrap();
    std::fs::write(&vad_file, b"GGUFtest").unwrap();
    {
        let ui = Ui::with(common::Setup {
            platform: Platform::Linux,
            dir: Some(complete_dir.path().to_path_buf()),
            ..common::Setup::default()
        });
        ui.ready();
        let reg_asr = ui.request(
            "/run/register_user_model",
            Some(json!({ "target": "asr", "name": "My ASR", "paths": { "model": asr_file.to_string_lossy() } })),
        );
        assert_eq!(reg_asr["status"], 200, "{reg_asr}");
        let asr_id = reg_asr["result"]["models"][0]["id"].as_str().unwrap().to_string();
        let reg_vad = ui.request(
            "/run/register_user_model",
            Some(json!({ "target": "vad", "name": "My VAD", "paths": { "model": vad_file.to_string_lossy() } })),
        );
        assert_eq!(reg_vad["status"], 200, "{reg_vad}");
        let vad_id = reg_vad["result"]["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == "My VAD")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(ui.request("/run/apply_user_model", Some(json!({ "id": asr_id, "expected": { "model": "" } })))["status"], 200);
        assert_eq!(ui.request("/run/apply_user_model", Some(json!({ "id": vad_id, "expected": { "model": "" } })))["status"], 200);
        // While running before reload, engine is still unselected, so readiness reports asr_engine
        // and direct enable is refused even though both models are present.
        assert_eq!(ui.ok("/get/data/selected_transcription_engine", None), Value::Null);
        let readiness = ui.ok(ENDPOINT, None);
        assert_eq!(readiness["transcription_send"]["reason"], "asr_engine");
        assert_eq!(readiness["transcription_receive"]["reason"], "asr_engine");
        let refused = ui.request("/set/enable/transcription_send", None);
        assert_eq!(refused["status"], 400, "{refused}");
        assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused}");
        ui.ok("/run/shutdown", None);
        ui.stop();
    }
    // Reloading the saved profile backfills SpeechCpp and reports both switches ready.
    {
        let reloaded = Ui::with(common::Setup {
            platform: Platform::Linux,
            dir: Some(complete_dir.path().to_path_buf()),
            ..common::Setup::default()
        });
        let readiness = reloaded.ready()[ENDPOINT].clone();
        assert_eq!(reloaded.ok("/get/data/selected_transcription_engine", None), json!("SpeechCpp"));
        assert_eq!(readiness["transcription_send"], json!({ "ready": true }));
        assert_eq!(readiness["transcription_receive"], json!({ "ready": true }));
        reloaded.stop();
    }

    // Incomplete case: only ASR applied via /run/apply_user_model (no VAD).
    let partial_dir = tempfile::tempdir().unwrap();
    let only_asr = partial_dir.path().join("only-asr.gguf");
    std::fs::write(&only_asr, b"GGUFtest").unwrap();
    {
        let ui = Ui::with(common::Setup {
            platform: Platform::Linux,
            dir: Some(partial_dir.path().to_path_buf()),
            ..common::Setup::default()
        });
        ui.ready();
        let reg = ui.request(
            "/run/register_user_model",
            Some(json!({ "target": "asr", "name": "Only ASR", "paths": { "model": only_asr.to_string_lossy() } })),
        );
        assert_eq!(reg["status"], 200, "{reg}");
        let id = reg["result"]["models"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(ui.request("/run/apply_user_model", Some(json!({ "id": id, "expected": { "model": "" } })))["status"], 200);
        ui.ok("/run/shutdown", None);
        ui.stop();
    }
    {
        let reloaded = Ui::with(common::Setup {
            platform: Platform::Linux,
            dir: Some(partial_dir.path().to_path_buf()),
            ..common::Setup::default()
        });
        let readiness = reloaded.ready()[ENDPOINT].clone();
        assert_eq!(reloaded.ok("/get/data/selected_transcription_engine", None), Value::Null);
        assert_eq!(readiness["transcription_send"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
        assert_eq!(readiness["transcription_receive"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
        let refused = reloaded.request("/set/enable/transcription_send", None);
        assert_eq!(refused["status"], 400, "{refused}");
        assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused}");
        reloaded.stop();
    }
}

/// Path 2 (decision 421-1, Option A): manual external server or manual bundled model paths
/// saved without selecting an engine backfill `"SpeechCpp"` on Linux reload only when complete;
/// incomplete external settings (empty model or non-local URL, even with bundled models present)
/// stay unselected (`asr_engine`) and refuse direct start.
#[test]
fn manual_external_server_and_model_paths_backfill_only_when_working_asr_is_configured() {
    use astarot_core::config::Platform;
    use astarot_transcription::capture::Source;
    use common::fake_asr::FakeAsr;
    use common::fake_capture::FakeCapture;

    // Complete external server configured via /set/data/realtime_asr_settings -> reload -> runs.
    let server = FakeAsr::start();
    let ext_dir = tempfile::tempdir().unwrap();
    {
        let ui = Ui::with(common::Setup {
            platform: Platform::Linux,
            dir: Some(ext_dir.path().to_path_buf()),
            ..common::Setup::default()
        });
        ui.ready();
        ui.ok(
            "/set/data/realtime_asr_settings",
            Some(json!({ "server": "external", "base_url": server.base(), "model": "haas-ja" })),
        );
        // Before reload, engine is still null -> blocked with asr_engine and refused on start.
        assert_eq!(ui.ok("/get/data/selected_transcription_engine", None), Value::Null);
        assert_eq!(ui.ok(ENDPOINT, None)["transcription_send"]["reason"], "asr_engine");
        let refused = ui.request("/set/enable/transcription_send", None);
        assert_eq!(refused["status"], 400, "{refused}");
        assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused}");
        ui.ok("/run/shutdown", None);
        ui.stop();
    }
    {
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, "alsa.mic", "Mic");
        capture.set_default(Source::Mic, Some("alsa.mic"));
        let services = common::Setup::default().services.with(|s| {
            s.transcription.capture = capture.factory();
        });
        let reloaded = Ui::with(common::Setup {
            platform: Platform::Linux,
            dir: Some(ext_dir.path().to_path_buf()),
            services,
            ..common::Setup::default()
        });
        let readiness = reloaded.ready()[ENDPOINT].clone();
        assert_eq!(reloaded.ok("/get/data/selected_transcription_engine", None), json!("SpeechCpp"));
        assert_eq!(readiness["transcription_send"], json!({ "ready": true }));
        assert_eq!(readiness["transcription_receive"], json!({ "ready": true }));
        assert_eq!(reloaded.ok("/set/enable/transcription_send", None), true);
        reloaded.ok("/set/disable/transcription_send", None);
        reloaded.stop();
    }

    // External server missing model name stays unselected even when bundled models exist on disk.
    let dir = tempfile::tempdir().unwrap();
    let asr_file = dir.path().join("asr.gguf");
    let vad_file = dir.path().join("vad.gguf");
    std::fs::write(&asr_file, b"GGUFtest").unwrap();
    std::fs::write(&vad_file, b"GGUFtest").unwrap();
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": null,
        "REALTIME_ASR_SETTINGS": { "server": "external", "base_url": server.base(), "model": "" },
        "SPEECH_SERVER_SETTINGS": {
            "version": 1,
            "profiles": { "asr": { "model": asr_file.to_string_lossy(), "vad_model": vad_file.to_string_lossy() } }
        }
    });
    let blocked = Ui::with(common::Setup {
        platform: Platform::Linux,
        saved: Some(saved),
        dir: Some(dir.path().to_path_buf()),
        ..common::Setup::default()
    });
    let readiness = blocked.ready()[ENDPOINT].clone();
    assert_eq!(blocked.ok("/get/data/selected_transcription_engine", None), Value::Null);
    assert_eq!(readiness["transcription_send"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    assert_eq!(readiness["transcription_receive"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    let refused = blocked.request("/set/enable/transcription_send", None);
    assert_eq!(refused["status"], 400, "{refused}");
    assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused}");
    blocked.stop();
}

/// Path 3 (decision 421-1, Option A): catalog apply that committed bundled paths while
/// `SELECTED_TRANSCRIPTION_ENGINE` failed to save (null, empty, or whitespace) backfills
/// `"SpeechCpp"` on reload when both ASR and VAD are committed, and stays unselected when partial.
#[test]
fn catalog_apply_with_failed_engine_selection_backfills_on_reload_only_when_complete() {
    use astarot_core::config::Platform;
    let dir = tempfile::tempdir().unwrap();
    let asr_file = dir.path().join("downloaded_models/asr/rev/asr.gguf");
    let vad_file = dir.path().join("downloaded_models/vad/rev/vad.gguf");
    for path in [&asr_file, &vad_file] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"GGUFtest").unwrap();
    }

    for unset in [Value::Null, json!(""), json!("   ")] {
        let saved = json!({
            "SELECTED_TRANSCRIPTION_ENGINE": unset,
            "REALTIME_ASR_SETTINGS": { "server": "bundled" },
            "SPEECH_SERVER_SETTINGS": {
                "version": 1,
                "profiles": { "asr": { "model": asr_file.to_string_lossy(), "vad_model": vad_file.to_string_lossy() } }
            }
        });
        let ui = Ui::with(common::Setup {
            platform: Platform::Linux,
            saved: Some(saved),
            ..common::Setup::default()
        });
        let readiness = ui.ready()[ENDPOINT].clone();
        assert_eq!(ui.ok("/get/data/selected_transcription_engine", None), json!("SpeechCpp"));
        assert_eq!(readiness["transcription_send"], json!({ "ready": true }));
        assert_eq!(readiness["transcription_receive"], json!({ "ready": true }));
        ui.stop();
    }

    // Only ASR committed (no VAD yet): stays unselected and refuses direct start.
    let partial = Ui::with(common::Setup {
        platform: Platform::Linux,
        saved: Some(json!({
            "SELECTED_TRANSCRIPTION_ENGINE": null,
            "REALTIME_ASR_SETTINGS": { "server": "bundled" },
            "SPEECH_SERVER_SETTINGS": {
                "version": 1,
                "profiles": { "asr": { "model": asr_file.to_string_lossy(), "vad_model": "" } }
            }
        })),
        ..common::Setup::default()
    });
    let readiness = partial.ready()[ENDPOINT].clone();
    assert_eq!(partial.ok("/get/data/selected_transcription_engine", None), Value::Null);
    assert_eq!(readiness["transcription_send"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    assert_eq!(readiness["transcription_receive"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    let refused = partial.request("/set/enable/transcription_send", None);
    assert_eq!(refused["status"], 400, "{refused}");
    assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused}");
    partial.stop();
}

/// Path 4 (decision 421-1, Option A): retired `"Google"` and `"Whisper"` engines on Linux are
/// backfilled to `"SpeechCpp"` ONLY when working ASR settings exist; retired-engine profiles
/// without model/server settings must NOT be rescued and stay unselected (`asr_engine`).
#[test]
fn retired_google_and_whisper_engines_backfill_only_when_working_asr_settings_exist() {
    use astarot_core::config::Platform;
    use astarot_transcription::capture::Source;
    use common::fake_asr::FakeAsr;
    use common::fake_capture::FakeCapture;

    let server = FakeAsr::start();
    let dir = tempfile::tempdir().unwrap();
    let asr_file = dir.path().join("asr.gguf");
    let vad_file = dir.path().join("vad.gguf");
    std::fs::write(&asr_file, b"GGUFtest").unwrap();
    std::fs::write(&vad_file, b"GGUFtest").unwrap();

    for retired in ["Google", "Whisper"] {
        // Working bundled settings -> backfilled to SpeechCpp, ready.
        let bundled = Ui::with(common::Setup {
            platform: Platform::Linux,
            saved: Some(json!({
                "SELECTED_TRANSCRIPTION_ENGINE": retired,
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": asr_file.to_string_lossy(), "vad_model": vad_file.to_string_lossy() } }
                }
            })),
            ..common::Setup::default()
        });
        let r = bundled.ready()[ENDPOINT].clone();
        assert_eq!(bundled.ok("/get/data/selected_transcription_engine", None), json!("SpeechCpp"), "{retired} bundled");
        assert_eq!(r["transcription_send"], json!({ "ready": true }), "{retired} bundled");
        assert_eq!(r["transcription_receive"], json!({ "ready": true }), "{retired} bundled");
        bundled.stop();

        // Working external settings -> backfilled to SpeechCpp and actually starts.
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, "alsa.mic", "Mic");
        capture.set_default(Source::Mic, Some("alsa.mic"));
        let services = common::Setup::default().services.with(|s| {
            s.transcription.capture = capture.factory();
        });
        let external = Ui::with(common::Setup {
            platform: Platform::Linux,
            saved: Some(json!({
                "SELECTED_TRANSCRIPTION_ENGINE": retired,
                "REALTIME_ASR_SETTINGS": { "server": "external", "base_url": server.base(), "model": "haas-ja" }
            })),
            services,
            ..common::Setup::default()
        });
        let r = external.ready()[ENDPOINT].clone();
        assert_eq!(external.ok("/get/data/selected_transcription_engine", None), json!("SpeechCpp"), "{retired} external");
        assert_eq!(r["transcription_send"], json!({ "ready": true }), "{retired} external");
        assert_eq!(external.ok("/set/enable/transcription_send", None), true, "{retired} external start");
        external.ok("/set/disable/transcription_send", None);
        external.stop();

        // Retired engine with NO working ASR settings -> must NOT be rescued!
        let empty = Ui::with(common::Setup {
            platform: Platform::Linux,
            saved: Some(json!({
                "SELECTED_TRANSCRIPTION_ENGINE": retired,
                "REALTIME_ASR_SETTINGS": { "server": "bundled" }
            })),
            ..common::Setup::default()
        });
        let r = empty.ready()[ENDPOINT].clone();
        assert_eq!(empty.ok("/get/data/selected_transcription_engine", None), Value::Null, "{retired} empty must stay null");
        assert_eq!(r["transcription_send"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }), "{retired} empty");
        assert_eq!(r["transcription_receive"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }), "{retired} empty");
        let refused = empty.request("/set/enable/transcription_send", None);
        assert_eq!(refused["status"], 400, "{retired} empty: {refused}");
        assert_eq!(refused["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{retired} empty: {refused}");
        empty.stop();
    }
}

/// Verifies step-by-step progression from unselected engine to the next prerequisite and ensures
/// runtime refusal order (stale/invalid generation, mute-sync resume decline) is preserved before
/// `TRANSCRIPTION_ENGINE_NOT_SELECTED`.
#[test]
fn linux_unselected_engine_progresses_to_next_prerequisite_and_preserves_refusal_order() {
    use astarot_core::config::Platform;
    let ui = Ui::with(common::Setup {
        platform: Platform::Linux,
        saved: Some(json!({
            "REALTIME_ASR_SETTINGS": {
                "server": "bundled",
                "mic": { "follow_devices": false, "follow_default": false, "endpoint": null }
            }
        })),
        ..common::Setup::default()
    });
    let initial = ui.ready()[ENDPOINT].clone();
    assert_eq!(initial["transcription_send"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));
    assert_eq!(initial["transcription_receive"], json!({ "ready": false, "reason": "asr_engine", "action": "transcription" }));

    // Direct start on both switches is refused with TRANSCRIPTION_ENGINE_NOT_SELECTED.
    let refused_mic = ui.request("/set/enable/transcription_send", None);
    assert_eq!(refused_mic["status"], 400, "{refused_mic}");
    assert_eq!(refused_mic["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused_mic}");
    let refused_spk = ui.request("/set/enable/transcription_receive", None);
    assert_eq!(refused_spk["status"], 400, "{refused_spk}");
    assert_eq!(refused_spk["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{refused_spk}");

    // Selecting SpeechCpp advances Mic input to its next missing prerequisite (asr_endpoint) and
    // Listening to its next missing prerequisite (asr_models).
    let mark = ui.send("/set/data/selected_transcription_engine", Some(json!("SpeechCpp")));
    let next = readiness_after(&ui, mark, "selecting engine reveals next missing prerequisites", |r| {
        r["transcription_send"]["reason"] == "asr_endpoint" && r["transcription_receive"]["reason"] == "asr_models"
    });
    // The Device page is where the captions' own input is given up for the microphone chosen there.
    assert_eq!(next["transcription_send"]["action"], "device");
    assert_eq!(next["transcription_receive"]["action"], "recognition_setup");
    ui.stop();
}

/// Regression test (#517): when a catalog-downloaded bundled ASR or TTS GGUF file becomes
/// corrupted on disk after stopping, `/get/data/feature_readiness` blocks the switch AND marks
/// that catalog entry `unreadable` so the Settings card still offers to re-download it. Valid
/// GGUF files must never be marked.
#[test]
fn readiness_marks_corrupted_catalog_asr_and_tts_downloads_unreadable_without_marking_valid_ones() {
    use astarot_core::config::Platform;
    use std::path::Path;

    let dir = tempfile::tempdir().unwrap();
    let ui = Ui::with(common::Setup {
        platform: Platform::Linux,
        dir: Some(dir.path().to_path_buf()),
        ..common::Setup::default()
    });
    ui.ready();
    let catalog = ui.ok("/get/data/model_download_catalog", None);
    let models = catalog["models"].as_array().unwrap();
    let write_catalog = |target: &str, content: &[u8]| -> (String, std::path::PathBuf) {
        let row = models.iter().find(|row| row["target"] == target).unwrap();
        let folder = Path::new(row["destination"].as_str().unwrap()).to_path_buf();
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(row["artifacts"][0]["filename"].as_str().unwrap());
        std::fs::write(&path, content).unwrap();
        (row["id"].as_str().unwrap().to_owned(), path)
    };
    let (asr_id, asr_path) = write_catalog("asr", b"GGUFvalid-asr");
    let (vad_id, vad_path) = write_catalog("vad", b"GGUFvalid-vad");
    let (ja_tts_id, ja_tts_path) = write_catalog("japanese", b"GGUFvalid-tts");

    ui.ok("/set/data/selected_transcription_engine", Some(json!("SpeechCpp")));
    ui.ok("/set/data/realtime_asr_settings", Some(json!({ "server": "bundled" })));
    ui.ok(
        "/set/data/voice_settings",
        Some(json!({ "mode": "original", "routing": "external", "output_device": "Speakers", "japanese_server": "bundled", "japanese_engine": "speechcpp" })),
    );
    ui.ok(
        "/set/data/speech_server_settings",
        Some(json!({
            "version": 1,
            "profiles": {
                "asr": { "model": asr_path.to_string_lossy(), "vad_model": vad_path.to_string_lossy() },
                "japanese": { "model": ja_tts_path.to_string_lossy() }
            }
        })),
    );

    // Valid GGUF files: ready and NOTHING marked unreadable.
    let ok_readiness = ui.ok(ENDPOINT, None);
    assert_eq!(ok_readiness["transcription_send"], json!({ "ready": true }));
    assert_eq!(ok_readiness["tts"], json!({ "ready": true }));
    assert_eq!(ui.ok("/get/data/model_download_state", None)["unreadable"], json!([]));

    // Corrupt both the catalog ASR and Japanese TTS GGUF headers -> readiness blocks AND marks
    // both downloads unreadable, while the still-valid VAD download is NOT marked.
    std::fs::write(&asr_path, b"NOTGcorrupted").unwrap();
    std::fs::write(&ja_tts_path, b"NOTGcorrupted").unwrap();
    let bad_readiness = ui.ok(ENDPOINT, None);
    assert_eq!(bad_readiness["transcription_send"]["reason"], "asr_model_invalid");
    assert_eq!(bad_readiness["tts"]["reason"], "tts_model");
    let unreadable = ui.ok("/get/data/model_download_state", None)["unreadable"].as_array().unwrap().clone();
    assert!(unreadable.contains(&json!(asr_id)), "corrupted ASR catalog model must be marked unreadable: {unreadable:?}");
    assert!(unreadable.contains(&json!(ja_tts_id)), "corrupted TTS catalog model must be marked unreadable: {unreadable:?}");
    assert!(!unreadable.contains(&json!(vad_id)), "valid VAD catalog model must not be marked unreadable: {unreadable:?}");
    ui.stop();
}

#[test]
fn linux_safe_mode_and_forecast_count_bundled_asr_even_with_cloud_engine_saved() {
    use astarot_core::config::Platform;
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    const MIB: u64 = 1 << 20;

    let setup_dir = || {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("downloaded_models");
        let model = |id: &str, file: &str| {
            let path = models.join(id).join("rev").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"GGUFtest").unwrap();
            path.to_string_lossy().into_owned()
        };
        let asr = model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf");
        let vad = model("silero-vad-v62", "v.gguf");
        (dir, asr, vad)
    };
    let make_ui = |platform: Platform, engine: Value, with_vad: bool| {
        let (dir, asr, vad) = setup_dir();
        let vad_path = if with_vad { vad } else { String::new() };
        let saved = json!({
            "SELECTED_TRANSCRIPTION_ENGINE": engine,
            "MIC_ENABLE_VAD": false,
            "SPEAKER_ENABLE_VAD": false,
            "REALTIME_ASR_SETTINGS": { "server": "bundled" },
            "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": { "model": asr, "vad_model": vad_path } } },
        });
        let services = common::Setup::default().services.with(|s| {
            s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
        });
        let ui = Ui::with(common::Setup {
            saved: Some(saved),
            services,
            platform,
            dir: Some(dir.path().to_path_buf()),
            ..common::Setup::default()
        });
        ui.ready();
        (dir, ui)
    };
    let wait_forecast_ready = |ui: &Ui| {
        let deadline = std::time::Instant::now() + common::TIMEOUT;
        loop {
            let forecast = ui.ok("/get/data/resource_forecast", None);
            if forecast["state"] == "ready" {
                return forecast;
            }
            assert!(std::time::Instant::now() < deadline, "resource_forecast never became ready: {forecast}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };

    let (_linux_dir, linux) = make_ui(Platform::Linux, json!("OpenAI_Whisper"), true);
    let mark = linux.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    let held = readiness_after(&linux, mark, "Linux holds bundled ASR under safe mode", |r| {
        r["transcription_send"]["reason"] == "resource_budget"
    });
    let expected_hold = json!({
        "ready": false,
        "reason": "resource_budget",
        "action": "advanced_settings",
        "budget": { "resource": "vram", "predicted_bytes": 1007 * MIB, "limit_bytes": 0 }
    });
    assert_eq!(held["transcription_send"], expected_hold);
    assert_eq!(held["transcription_receive"], expected_hold);
    let forecast = wait_forecast_ready(&linux);
    assert_eq!(forecast["features"]["transcription_send"]["adds"], json!({ "vram": 1007 * MIB, "ram": 168 * MIB }));
    assert_eq!(forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 1007 * MIB, "ram": 168 * MIB }));
    let outlook = linux.backend.core().resource_outlook().unwrap();
    assert!(!outlook.recognition_apart, "both switches share the bundled ASR server");
    assert_eq!(outlook.kinds[1..3], [Some("core.asr.speechcpp"), Some("core.asr.speechcpp")]);
    assert_eq!(
        linux.backend.core().configured_model_labels()[1..3],
        [Some("qwen3-asr-06b-q8".to_owned()), Some("qwen3-asr-06b-q8".to_owned())]
    );
    linux.stop();

    let (_unset_dir, unset) = make_ui(Platform::Linux, Value::Null, false);
    assert_eq!(unset.ok("/get/data/selected_transcription_engine", None), Value::Null);
    let unset_forecast = wait_forecast_ready(&unset);
    assert_eq!(unset_forecast["features"]["transcription_send"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert_eq!(unset_forecast["features"]["transcription_send"]["measured"], true);
    assert_eq!(unset_forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert_eq!(unset.backend.core().configured_model_labels()[1..3], [None, None]);
    unset.stop();

    let (_win_dir, windows) = make_ui(Platform::Windows, json!("OpenAI_Whisper"), true);
    windows.ok("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    let win_forecast = wait_forecast_ready(&windows);
    assert_eq!(win_forecast["features"]["transcription_send"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert_eq!(win_forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 0, "ram": 0 }));
    let win_outlook = windows.backend.core().resource_outlook().unwrap();
    assert_eq!(win_outlook.kinds[1..3], [Some("core.asr.openai"), Some("core.asr.openai")]);
    assert_eq!(windows.backend.core().configured_model_labels()[1..3], [None, None]);
    let win_readiness = windows.ok(ENDPOINT, None);
    assert_eq!(win_readiness["transcription_send"], json!({ "ready": true }));
    assert_eq!(win_readiness["transcription_receive"], json!({ "ready": true }));
    windows.stop();
}

#[test]
fn linux_refused_cloud_asr_node_does_not_claim_speechcpp_budget_or_kind() {
    use astarot_core::config::Platform;
    use astarot_core::controller::messages::plan::runtimes::OWN_RUNTIME;
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    const MIB: u64 = 1 << 20;

    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("downloaded_models");
    let model = |id: &str, file: &str| {
        let path = models.join(id).join("rev").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"GGUFtest").unwrap();
        path.to_string_lossy().into_owned()
    };
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "MIC_ENABLE_VAD": false,
        "SPEAKER_ENABLE_VAD": false,
        "REALTIME_ASR_SETTINGS": { "server": "bundled" },
        "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
            "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"),
            "vad_model": model("silero-vad-v62", "v.gguf")
        } } },
    });
    let services = common::Setup::default().services.with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
    });
    let ui = Ui::with(common::Setup {
        saved: Some(saved),
        services,
        platform: Platform::Linux,
        dir: Some(dir.path().to_path_buf()),
        ..common::Setup::default()
    });
    ui.ready();

    let core = ui.backend.core();
    let mut plan = core.default_project().duplicate("Mixed Linux".into());
    for (id, kind) in [("asr.mic", "core.asr.groq"), ("asr.speaker", "core.asr.speechcpp")] {
        let node = plan.graph.nodes.iter_mut().find(|node| node.id == id).unwrap();
        (node.kind, node.version) = (kind.into(), OWN_RUNTIME);
    }
    let saved_plan = core.save_project(plan).unwrap();
    assert!(core.select_project(saved_plan, core.delivery_epoch()));

    let mark = ui.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    let held = readiness_after(&ui, mark, "Listening held while refused mic node is not", |r| {
        r["transcription_receive"]["reason"] == "resource_budget"
    });
    assert_ne!(held["transcription_send"]["reason"], "resource_budget");
    let forecast = ui.ok("/get/data/resource_forecast", None);
    assert_eq!(forecast["features"]["transcription_send"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert_eq!(forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 1007 * MIB, "ram": 168 * MIB }));
    let outlook = core.resource_outlook().unwrap();
    assert!(outlook.recognition_apart);
    assert_eq!(outlook.kinds[1..3], [Some("core.asr.groq"), Some("core.asr.speechcpp")]);
    assert!(!outlook.predicts(1, "core.asr.speechcpp"));
    assert!(outlook.predicts(2, "core.asr.speechcpp"));
    assert_eq!(core.configured_model_labels()[1..3], [None, Some("qwen3-asr-06b-q8".to_owned())]);
    ui.stop();
}

#[test]
fn recorder_vad_does_not_claim_bundled_asr_budget_without_a_cloud_recorder() {
    use astarot_core::config::Platform;
    use astarot_core::controller::messages::plan::runtimes::OWN_RUNTIME;
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    const MIB: u64 = 1 << 20;

    let make_ui = |platform: Platform, engine: Value, mic_vad: bool, speaker_vad: bool| {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("downloaded_models");
        let model = |id: &str, file: &str| {
            let path = models.join(id).join("rev").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"GGUFtest").unwrap();
            path.to_string_lossy().into_owned()
        };
        let saved = json!({
            "SELECTED_TRANSCRIPTION_ENGINE": engine,
            "MIC_ENABLE_VAD": mic_vad,
            "SPEAKER_ENABLE_VAD": speaker_vad,
            "REALTIME_ASR_SETTINGS": { "server": "bundled" },
            "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
                "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"),
                "vad_model": model("silero-vad-v62", "v.gguf")
            } } },
        });
        let services = common::Setup::default().services.with(|s| {
            s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
        });
        let ui = Ui::with(common::Setup {
            saved: Some(saved),
            services,
            platform,
            dir: Some(dir.path().to_path_buf()),
            ..common::Setup::default()
        });
        ui.ready();
        (dir, ui)
    };
    let wait_forecast_ready = |ui: &Ui| {
        let deadline = std::time::Instant::now() + common::TIMEOUT;
        loop {
            let forecast = ui.ok("/get/data/resource_forecast", None);
            if forecast["state"] == "ready" {
                return forecast;
            }
            assert!(std::time::Instant::now() < deadline, "resource_forecast never became ready: {forecast}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };

    let (_win_unset_dir, win_unset) = make_ui(Platform::Windows, Value::Null, true, true);
    let win_unset_forecast = wait_forecast_ready(&win_unset);
    assert_eq!(win_unset_forecast["features"]["transcription_send"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert_eq!(win_unset_forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert!(win_unset.backend.core().resource_outlook().unwrap().recognition_apart);
    assert_eq!(win_unset.backend.core().configured_model_labels()[1..3], [None, None]);
    win_unset.stop();

    let (_linux_unset_dir, linux_unset) = make_ui(Platform::Linux, json!("UnknownEngine"), true, true);
    assert_eq!(linux_unset.ok("/get/data/selected_transcription_engine", None), Value::Null);
    let linux_unset_forecast = wait_forecast_ready(&linux_unset);
    assert_eq!(linux_unset_forecast["features"]["transcription_send"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert_eq!(linux_unset_forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert!(linux_unset.backend.core().resource_outlook().unwrap().recognition_apart);
    assert_eq!(linux_unset.backend.core().configured_model_labels()[1..3], [None, None]);
    linux_unset.stop();

    let (_linux_refused_dir, linux_refused) = make_ui(Platform::Linux, json!("SpeechCpp"), true, true);
    let core = linux_refused.backend.core();
    let mut plan = core.default_project().duplicate("Refused mic with VAD".into());
    for (id, kind) in [("asr.mic", "core.asr.groq"), ("asr.speaker", "core.asr.speechcpp")] {
        let node = plan.graph.nodes.iter_mut().find(|node| node.id == id).unwrap();
        (node.kind, node.version) = (kind.into(), OWN_RUNTIME);
    }
    let saved_plan = core.save_project(plan).unwrap();
    assert!(core.select_project(saved_plan, core.delivery_epoch()));
    let refused_forecast = wait_forecast_ready(&linux_refused);
    assert_eq!(refused_forecast["features"]["transcription_send"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert_eq!(refused_forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 1007 * MIB, "ram": 168 * MIB }));
    assert!(core.resource_outlook().unwrap().recognition_apart);
    assert_eq!(core.configured_model_labels()[1..3], [None, Some("qwen3-asr-06b-q8".to_owned())]);
    linux_refused.stop();

    let (_win_cloud_dir, win_cloud) = make_ui(Platform::Windows, json!("OpenAI_Whisper"), true, false);
    let win_cloud_forecast = wait_forecast_ready(&win_cloud);
    assert_eq!(win_cloud_forecast["features"]["transcription_send"]["adds"], json!({ "vram": 1007 * MIB, "ram": 168 * MIB }));
    assert_eq!(win_cloud_forecast["features"]["transcription_receive"]["adds"], json!({ "vram": 0, "ram": 0 }));
    assert!(win_cloud.backend.core().resource_outlook().unwrap().recognition_apart);
    assert_eq!(win_cloud.backend.core().configured_model_labels()[1..3], [Some("qwen3-asr-06b-q8".to_owned()), None]);
    win_cloud.stop();
}

#[test]
fn failed_translation_download_clears_translation_downloading_without_polling() {
    use astarot_ops::downloads::catalog::{Artifact, CATALOG_VERSION, Model};
    use astarot_ops::downloads::transport::{Body, Transport};
    use astarot_ops::downloads::{Downloads, Error, Options};
    use std::path::Path;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let gate_for_transport = Arc::clone(&gate);
    let transport: Arc<dyn Transport> = Arc::new(move |_url: &str| -> Result<Box<dyn Body>, Error> {
        let (lock, cond) = &*gate_for_transport;
        let mut state = lock.lock().unwrap();
        state.0 = true;
        cond.notify_all();
        while !state.1 {
            state = cond.wait(state).unwrap();
        }
        Err(Error::Code("download_http_error"))
    });
    let entry = Model {
        id: "m2m100-418m-onnx-int8".into(),
        target: "translation".into(),
        name: "Test M2M100".into(),
        provider: "Test".into(),
        repo: "test/models".into(),
        revision: "0123456789abcdef0123456789abcdef01234567".into(),
        license: "MIT".into(),
        licenses: vec!["https://example.invalid/LICENSE".into()],
        notice: "translation".into(),
        artifacts: vec![Artifact {
            filename: "manifest.json".into(),
            size: 64,
            sha256: "b5b15e9ef45baba45ea245a6986c481a123459e7d328ec8723b1f555d3584bbe".into(),
            role: "manifest".into(),
            remote: None,
        }],
    };
    let options = Options { reserve_bytes: 0, free_space: Arc::new(|_| Ok(1 << 40)) };
    let services = common::Setup::default().services.with(|s| {
        let entries = vec![entry.clone()];
        let transport = Arc::clone(&transport);
        let options = options.clone();
        s.ops.model_downloads = Arc::new(move |root: &Path| {
            Downloads::with(root, entries.clone(), Arc::clone(&transport), options.clone())
        });
    });
    let ui = Ui::with(common::Setup {
        saved: Some(json!({ "CTRANSLATE2_WEIGHT_TYPE": "m2m100_418M-ct2-int8" })),
        services,
        ..common::Setup::default()
    });
    let initial = ui.ready()[ENDPOINT].clone();
    assert_eq!(initial["translation"], json!({ "ready": false, "reason": "translation_model", "action": "translation" }));

    let start_mark = ui.send(
        "/run/start_model_download",
        Some(json!({
            "id": "m2m100-418m-onnx-int8",
            "consent": true,
            "catalog_version": CATALOG_VERSION,
        })),
    );
    let downloading = readiness_after(&ui, start_mark, "translation switches to downloading", |result| {
        result["translation"]["reason"] == "translation_downloading"
    });
    assert_eq!(downloading["translation"], json!({ "ready": false, "reason": "translation_downloading", "action": null }));

    {
        let (lock, cond) = &*gate;
        let mut state = lock.lock().unwrap();
        while !state.0 {
            state = cond.wait(state).unwrap();
        }
    }
    const WATCH_PACE_SETTLE: Duration = Duration::from_millis(250);
    std::thread::sleep(WATCH_PACE_SETTLE);

    let after_downloading = ui.lines().len();
    {
        let (lock, cond) = &*gate;
        lock.lock().unwrap().1 = true;
        cond.notify_all();
    }

    let recovered = readiness_after(&ui, after_downloading, "failed translation download returns to retryable model block", |result| {
        result["translation"]["reason"] == "translation_model"
    });
    assert_eq!(recovered["translation"], json!({ "ready": false, "reason": "translation_model", "action": "translation" }));
    ui.stop();
}

#[test]
fn completed_ocr_model_download_marks_chat_reading_ready_without_polling() {
    use astarot_ops::downloads::catalog::{Artifact, CATALOG_VERSION, Model};
    use astarot_ops::downloads::transport::{Body, Transport};
    use astarot_ops::downloads::{Downloads, Error, Options};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    use std::path::Path;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    struct Zeros(u64);

    impl Read for Zeros {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = (self.0 as usize).min(buf.len());
            buf[..n].fill(0);
            self.0 -= n as u64;
            Ok(n)
        }
    }

    impl Body for Zeros {}

    fn zeros_sha256(size: u64) -> String {
        let mut hasher = Sha256::new();
        let chunk = [0u8; 64 * 1024];
        let mut left = size;
        while left > 0 {
            let n = (left as usize).min(chunk.len());
            hasher.update(&chunk[..n]);
            left -= n as u64;
        }
        hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    let dir = tempfile::tempdir().unwrap();
    let models_root = dir.path().join("downloaded_models");

    let base_entry = astarot_model_catalog::of_target("ocr")
        .find(|entry| entry.id == "ppocrv6-small")
        .expect("base OCR catalog entry");
    let base_dir = models_root.join(base_entry.id).join(base_entry.revision);
    std::fs::create_dir_all(&base_dir).unwrap();
    for artifact in base_entry.artifacts {
        let file = std::fs::File::create(base_dir.join(artifact.filename)).unwrap();
        file.set_len(artifact.size).unwrap();
    }

    let thai_entry = astarot_model_catalog::of_target("ocr")
        .find(|entry| entry.id == "ppocrv5-thai")
        .expect("Thai OCR catalog entry");
    let test_artifacts: Vec<Artifact> = thai_entry
        .artifacts
        .iter()
        .map(|artifact| Artifact {
            filename: artifact.filename.into(),
            size: artifact.size,
            sha256: zeros_sha256(artifact.size),
            role: artifact.role.into(),
            remote: None,
        })
        .collect();
    let sizes: Vec<(String, u64)> = test_artifacts
        .iter()
        .map(|artifact| (artifact.filename.clone(), artifact.size))
        .collect();
    let entry = Model {
        id: thai_entry.id.into(),
        target: "ocr".into(),
        name: thai_entry.name.into(),
        provider: thai_entry.provider.into(),
        repo: thai_entry.repo.into(),
        revision: thai_entry.revision.into(),
        license: thai_entry.license.into(),
        licenses: thai_entry.licenses.iter().map(|s| (*s).into()).collect(),
        notice: thai_entry.notice.into(),
        artifacts: test_artifacts,
    };

    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let gate_for_transport = Arc::clone(&gate);
    let transport: Arc<dyn Transport> = Arc::new(move |url: &str| -> Result<Box<dyn Body>, Error> {
        let (lock, cond) = &*gate_for_transport;
        let mut state = lock.lock().unwrap();
        state.0 = true;
        cond.notify_all();
        while !state.1 {
            state = cond.wait(state).unwrap();
        }
        let size = sizes
            .iter()
            .find(|(name, _)| url.ends_with(name.as_str()))
            .map(|(_, size)| *size)
            .expect("artifact URL matches Thai OCR file");
        Ok(Box::new(Zeros(size)))
    });
    let options = Options { reserve_bytes: 0, free_space: Arc::new(|_| Ok(1 << 40)) };
    let services = common::Setup::default().services.with(|s| {
        let entries = vec![entry.clone()];
        let transport = Arc::clone(&transport);
        let options = options.clone();
        s.ops.model_downloads = Arc::new(move |root: &Path| {
            Downloads::with(root, entries.clone(), Arc::clone(&transport), options.clone())
        });
    });
    let ui = Ui::with(common::Setup {
        saved: Some(json!({ "OCR_SOURCE_LANGUAGE": "Thai" })),
        services,
        dir: Some(dir.path().to_path_buf()),
        ..common::Setup::default()
    });
    let initial = ui.ready()[ENDPOINT].clone();
    assert_eq!(initial["ocr"], json!({ "ready": false, "reason": "ocr_models", "action": "ocr_models" }));

    ui.ok(
        "/run/start_model_download",
        Some(json!({
            "id": "ppocrv5-thai",
            "consent": true,
            "catalog_version": CATALOG_VERSION,
        })),
    );
    {
        let (lock, cond) = &*gate;
        let mut state = lock.lock().unwrap();
        while !state.0 {
            state = cond.wait(state).unwrap();
        }
    }
    const WATCH_PACE_SETTLE: Duration = Duration::from_millis(250);
    std::thread::sleep(WATCH_PACE_SETTLE);

    let after_start = ui.lines().len();
    {
        let (lock, cond) = &*gate;
        lock.lock().unwrap().1 = true;
        cond.notify_all();
    }

    let ready = readiness_after(&ui, after_start, "OCR becomes ready once its missing model finishes downloading", |result| {
        result["ocr"]["ready"] == true
    });
    assert_eq!(ready["ocr"], json!({ "ready": true }));
    ui.stop();
}
