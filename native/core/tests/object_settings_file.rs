//! The settings whose value is an object keep their bytes in `config.json` (#1477).
//!
//! The core reads and writes these settings as Rust types of their own. These tests pin what the
//! file holds for each such setting after a start, a change and a save, byte for byte: the form
//! its check leaves, a newer version's value that this version cannot use (#560), and the default
//! when the value an older version saved is refused. Each expected text is the file's own lines
//! for the key, written out by hand, so that a change of the type cannot change them unnoticed.

mod common;

use astarot_speech_server::Profile;
use common::{Setup, Ui};
use serde_json::json;
use std::path::Path;

/// The lines of `config.json` that hold `key`, as the file has them: from the key's name to the
/// end of its value, with the comma after it.
fn entry(dir: &Path, key: &str) -> String {
    let text = std::fs::read_to_string(dir.join("config.json")).unwrap();
    let name = format!("    \"{key}\": ");
    let mut lines = text.lines().skip_while(|line| !line.starts_with(&name));
    let first = lines.next().unwrap_or_else(|| panic!("{key} is not in the file:\n{text}"));
    let mut entry = vec![first];
    // The value ends where the file's next key begins, or where the file's object ends.
    entry.extend(lines.take_while(|line| !line.starts_with("    \"") && *line != "}"));
    entry.join("\n")
}

/// Starts the core on `dir`, lets `act` change the settings, and saves them as the shutdown does.
fn run(dir: &Path, raw: Option<&str>, act: impl FnOnce(&Ui)) {
    let ui = Ui::with(Setup { dir: Some(dir.to_path_buf()), raw: raw.map(str::to_owned), ..Setup::default() });
    ui.ready();
    act(&ui);
    assert_eq!(ui.ok("/run/shutdown", None), true);
    ui.stop();
}

const SPEECH_SERVERS_DEFAULT: &str = r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 1,
        "profiles": {
            "japanese": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            },
            "multilingual": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            },
            "asr": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            }
        }
    },"#;

#[test]
fn a_new_install_saves_the_default_speech_server_settings() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "SPEECH_SERVER_SETTINGS"), SPEECH_SERVERS_DEFAULT);
}

#[test]
fn saved_speech_server_settings_are_written_back_whole_and_a_change_keeps_that_form() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by an earlier version: a part of each row, in another order, without the version.
    let saved = json!({ "SPEECH_SERVER_SETTINGS": { "profiles": {
        "asr": { "device": "Vulkan0", "vad_model": "/models/vad.gguf", "model": "/models/asr.gguf" },
        "japanese": { "low_latency": true, "model": "/models/ja.gguf" },
    } } });
    run(dir.path(), Some(&saved.to_string()), |_| {});
    assert_eq!(
        entry(dir.path(), "SPEECH_SERVER_SETTINGS"),
        r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 1,
        "profiles": {
            "japanese": {
                "model": "/models/ja.gguf",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": true
            },
            "multilingual": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            },
            "asr": {
                "model": "/models/asr.gguf",
                "vad_model": "/models/vad.gguf",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "Vulkan0",
                "low_latency": false
            }
        }
    },"#
    );

    // The Settings page sends a whole new value; a downloaded model then replaces one file of it.
    run(dir.path(), None, |ui| {
        let sent = json!({ "profiles": {
            "multilingual": { "voice_file": "/models/voice.gguf", "model": "/models/multi.gguf", "device": "cpu" },
            "asr": { "model": "/models/asr.gguf", "listening_model": "/models/listening.gguf", "vad_model": "/models/vad.gguf" },
        } });
        let answer = ui.ok("/set/data/speech_server_settings", Some(sent));
        assert_eq!(answer["profiles"]["japanese"]["model"], "", "a row not sent is the default");
        let core = ui.backend.core();
        assert_eq!(core.speech_servers().replace_model_file(core, Profile::Asr, "vad_model", "/models/vad.gguf", "/downloads/vad.gguf"), Ok(()));
    });
    assert_eq!(
        entry(dir.path(), "SPEECH_SERVER_SETTINGS"),
        r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 1,
        "profiles": {
            "japanese": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            },
            "multilingual": {
                "model": "/models/multi.gguf",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "/models/voice.gguf",
                "device": "cpu",
                "low_latency": false
            },
            "asr": {
                "model": "/models/asr.gguf",
                "vad_model": "/downloads/vad.gguf",
                "diarization_model": "",
                "listening_model": "/models/listening.gguf",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            }
        }
    },"#
    );
}

#[test]
fn speech_server_settings_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    // A newer version's value (#560), beside a key this version does not know and one it retired.
    let newer = json!({
        mark: "99.0.0",
        "SPEECH_SERVER_SETTINGS": { "version": 2, "profiles": { "asr": { "model": "/models/asr.gguf", "engine": "next" } } },
        "SETTING_OF_A_NEWER_VERSION": { "kept": true },
        "WHISPER_WEIGHT_TYPE": "base",
    });
    run(dir.path(), Some(&newer.to_string()), |ui| {
        assert_eq!(ui.ok("/get/data/speech_server_settings", None)["profiles"]["asr"]["model"], "", "this version uses its default");
    });
    assert_eq!(
        entry(dir.path(), "SPEECH_SERVER_SETTINGS"),
        r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 2,
        "profiles": {
            "asr": {
                "model": "/models/asr.gguf",
                "engine": "next"
            }
        }
    },"#
    );
    assert_eq!(
        entry(dir.path(), "SETTING_OF_A_NEWER_VERSION"),
        r#"    "SETTING_OF_A_NEWER_VERSION": {
        "kept": true
    }"#
    );
    assert!(!std::fs::read_to_string(dir.path().join("config.json")).unwrap().contains("WHISPER_WEIGHT_TYPE"));

    // The same value saved by this version or an older one is refused, and the default is saved.
    let older = json!({ "SPEECH_SERVER_SETTINGS": { "version": 2, "profiles": { "asr": { "model": "/models/asr.gguf", "engine": "next" } } } });
    run(dir.path(), Some(&older.to_string()), |_| {});
    assert_eq!(entry(dir.path(), "SPEECH_SERVER_SETTINGS"), SPEECH_SERVERS_DEFAULT);
}

/// The speech settings of a new install. The reading values 0.6 added are left out while they
/// hold their defaults, so that 0.5 can still read the file (`voice_settings::file_voice`).
const VOICE_DEFAULT: &str = r#"    "VOICE_SETTINGS": {
        "mode": "off",
        "mic_mode": "off",
        "direct_policy": "suppress",
        "target_slot": "1",
        "japanese_server": "bundled",
        "japanese_url": "http://127.0.0.1:8080",
        "japanese_voice": "none",
        "multilingual_url": "",
        "multilingual_voice": "ryan",
        "multilingual_server": "bundled",
        "japanese_seed": "",
        "multilingual_seed": "",
        "japanese_instructions": "",
        "multilingual_instructions": "",
        "output_device": "",
        "routing": "external",
        "monitor": "off",
        "monitor_device": "",
        "monitor_volume": "100",
        "conversion": "off",
        "japanese_engine": "speechcpp",
        "voicevox_url": "http://127.0.0.1:50021",
        "coeiroink_url": "http://127.0.0.1:50032",
        "aivis_url": "http://127.0.0.1:10101",
        "sharevox_url": "http://127.0.0.1:50025",
        "engine_voice_id": "",
        "engine_voice_speaker": "",
        "engine_voice_style": "",
        "coeiroink_speed": "1.0",
        "coeiroink_volume": "1.0",
        "coeiroink_pitch": "0.0",
        "coeiroink_intonation": "1.0",
        "coeiroink_pre_phoneme": "0.1",
        "coeiroink_post_phoneme": "0.1",
        "coeiroink_sampling_rate": "24000"
    },"#;

/// [`VOICE_DEFAULT`] with the text of these fields changed, each on its own line.
fn voice_with(values: &[(&str, &str)]) -> String {
    let mut entry = VOICE_DEFAULT.to_owned();
    for (field, value) in values {
        let line = |text: &str| format!("\n        \"{field}\": \"{text}\"");
        let old = VOICE_DEFAULT.lines().find_map(|text| text.strip_prefix(&format!("        \"{field}\": \""))).unwrap_or_else(|| panic!("{field}"));
        let old = old.trim_end_matches(',').trim_end_matches('"');
        assert_eq!(entry.matches(&line(old)).count(), 1, "{field}");
        entry = entry.replace(&line(old), &line(value));
    }
    entry
}

#[test]
fn a_new_install_saves_the_default_speech_settings() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), VOICE_DEFAULT);
}

#[test]
fn saved_speech_settings_are_written_back_whole_and_a_change_keeps_that_form() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by an earlier version that named no server: it keeps the external ones (#566).
    let saved = json!({ "VOICE_SETTINGS": { "output_device": "Speakers", "japanese_voice": "ono_anna", "mode": "translated" } });
    run(dir.path(), Some(&saved.to_string()), |_| {});
    let restored = voice_with(&[
        ("mode", "translated"),
        ("japanese_server", "external"),
        ("japanese_voice", "ono_anna"),
        ("multilingual_server", "external"),
        ("output_device", "Speakers"),
    ]);
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), restored);

    // The page sends the fields it changed. A reading value 0.6 added is saved once it differs
    // from its default, after the others.
    run(dir.path(), None, |ui| {
        let sent = json!({ "aivis_speed": "1.25", "mode": "original", "monitor": "on", "monitor_volume": "40" });
        let answer = ui.ok("/set/data/voice_settings", Some(sent));
        assert_eq!((answer["mode"].as_str(), answer["voicevox_speed"].as_str()), (Some("original"), Some("1.0")), "the answer holds every field");
    });
    let changed = voice_with(&[
        ("mode", "original"),
        ("japanese_server", "external"),
        ("japanese_voice", "ono_anna"),
        ("multilingual_server", "external"),
        ("output_device", "Speakers"),
        ("monitor", "on"),
        ("monitor_volume", "40"),
    ])
    .replace("\"coeiroink_sampling_rate\": \"24000\"\n", "\"coeiroink_sampling_rate\": \"24000\",\n        \"aivis_speed\": \"1.25\"\n");
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), changed);
}

#[test]
fn a_managed_route_carried_over_to_windows_is_saved_as_the_external_output() {
    let dir = tempfile::tempdir().unwrap();
    let saved = json!({ "VOICE_SETTINGS": {
        "mode": "original", "mic_mode": "original", "routing": "managed", "japanese_voice": "ono_anna",
        "japanese_server": "bundled", "multilingual_server": "bundled",
    } });
    let ui = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), raw: Some(saved.to_string()), platform: astarot_core::config::Platform::Windows, ..Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/run/shutdown", None), true);
    ui.stop();
    // No such route on Windows: the speech is off until an output is chosen.
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), voice_with(&[("japanese_voice", "ono_anna")]));
}

#[test]
fn speech_settings_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    let value = json!({ "mode": "sing", "japanese_server": "bundled", "multilingual_server": "external" });
    let newer = json!({ mark: "99.0.0", "VOICE_SETTINGS": value });
    run(dir.path(), Some(&newer.to_string()), |ui| {
        assert_eq!(ui.ok("/get/data/voice_settings", None)["mode"], "off", "this version uses its default");
    });
    assert_eq!(
        entry(dir.path(), "VOICE_SETTINGS"),
        r#"    "VOICE_SETTINGS": {
        "mode": "sing",
        "japanese_server": "bundled",
        "multilingual_server": "external"
    },"#
    );

    let older = json!({ "VOICE_SETTINGS": value });
    run(dir.path(), Some(&older.to_string()), |_| {});
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), VOICE_DEFAULT);
}
