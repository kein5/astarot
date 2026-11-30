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
