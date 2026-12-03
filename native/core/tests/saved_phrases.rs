//! The saved phrases' audio (#1746, the playback deck of #445) over the connection the UI uses: a
//! WAV file the user chooses is copied for its slot and played in place of reading the slot's
//! phrase aloud, by the rules of typed chat and never through the voice conversion.
//!
//! Speech servers are fakes on loopback ports (`common::fake_tts`) and outputs are in memory
//! (`common::fake_voice`). The WAV files are written by the test in its own folder.

mod common;

use common::fake_tts::FakeTts;
use common::fake_voice::FakeVoice;
use common::net::eventually;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use astarot_core::config::Platform;
use astarot_tts::Clip;

const OUTPUT: &str = "Windows WASAPI: CABLE Input (VB-Audio Virtual Cable)";
const FEATURES_ON: &str = r#"{"saved_phrases": true}"#;

struct Run {
    ui: Ui,
    voice: FakeVoice,
    /// Where the test keeps the files a user would choose.
    files: tempfile::TempDir,
}

fn start(saved: Value) -> Run {
    start_in(saved, None)
}

/// A run whose settings are in `dir`, kept after it ends; a folder of its own otherwise.
fn start_in(saved: Value, dir: Option<&Path>) -> Run {
    let voice = FakeVoice::new();
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, dir: dir.map(Path::to_path_buf), ..Setup::default() };
    setup.services.voice = voice.platform();
    let ui = Ui::with(setup);
    ui.ready();
    Run { ui, voice, files: tempfile::tempdir().unwrap() }
}

impl Run {
    fn feature(&self, on: bool) {
        self.ui.ok("/set/data/experimental_features", Some(json!({ "saved_phrases": on })));
    }

    /// A WAV file named `name` in the test's folder: `ms` milliseconds of a quiet square wave.
    fn wav(&self, name: &str, ms: u32, rate: u32, channels: u16) -> PathBuf {
        let frames = (rate * ms / 1000) as usize;
        let pcm: Vec<u8> = (0..frames * channels as usize).flat_map(|i| (if i % 40 < 20 { 900i16 } else { -900 }).to_le_bytes()).collect();
        let path = self.files.path().join(name);
        Clip::new(pcm, rate, channels).unwrap().save(&path).unwrap();
        path
    }

    /// A 16-bit mono WAV file of `frames` samples of silence, written as a plain header and data,
    /// for lengths a clip would not take.
    fn raw_wav(&self, name: &str, frames: u32, rate: u32) -> PathBuf {
        let data = frames * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        bytes.resize(bytes.len() + data as usize, 0);
        let path = self.files.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn import(&self, slot: &str, path: &Path) -> Value {
        self.ui.request("/run/import_saved_phrases_audio", Some(json!({ "slot": slot, "path": path.to_string_lossy() })))
    }

    /// The files of the core's folder of the slots' audio.
    fn kept(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.ui.dir.join("saved_phrases"))
            .map(|entries| entries.flatten().map(|entry| entry.file_name().into_string().unwrap()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    fn status(&self) -> Value {
        self.ui.ok("/get/data/voice_status", None)
    }

    /// TTS on, reading typed chat aloud to `OUTPUT` from a fake speech.cpp server.
    fn speaking(&self, server: &FakeTts) {
        let settings = json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": server.url, "japanese_server": "external" });
        assert_eq!(self.ui.request("/set/data/voice_settings", Some(settings))["status"], 200);
        let generation = self.status()["tts_generation"].clone();
        let answer = self.ui.request("/run/enable_tts", Some(json!({ "generation": generation })));
        assert_eq!(answer["result"]["tts_enabled"], true, "{answer}");
    }

    fn played(&self) -> Vec<(u32, u16, usize)> {
        self.voice.played().iter().filter(|p| p.device == OUTPUT).map(|p| (p.rate, p.channels, p.bytes.len())).collect()
    }

    fn process_log(&self) -> String {
        std::fs::read_to_string(self.ui.dir.join("logs").join("process.log")).unwrap_or_default()
    }
}

#[test]
fn a_chosen_wav_is_copied_for_its_slot_kept_beside_the_phrase_and_removed_with_it() {
    let state = tempfile::tempdir().unwrap();
    let run = start_in(json!({ "SAVED_PHRASES": { "saved_phrase_1": { "text": "こんにちは" } } }), Some(state.path()));
    let hello = run.wav("hello there.wav", 1500, 22050, 2);
    // Nothing of the feature works while it is off.
    for (endpoint, data) in [
        ("/run/import_saved_phrases_audio", json!({ "slot": "saved_phrase_1", "path": hello.to_string_lossy() })),
        ("/run/remove_saved_phrases_audio", json!({ "slot": "saved_phrase_1" })),
        ("/run/play_saved_phrases_audio", json!({ "slot": "saved_phrase_1" })),
    ] {
        let answer = run.ui.request(endpoint, Some(data));
        assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(409), "saved_phrases_off"), "{endpoint}");
    }
    run.feature(true);
    for bad in [
        json!({ "slot": "saved_phrase_9", "path": hello.to_string_lossy() }),
        json!({ "slot": "saved_phrase_1" }),
        json!({ "slot": "saved_phrase_1", "path": "hello there.wav" }),
        json!({ "slot": "saved_phrase_1", "path": hello.to_string_lossy(), "more": true }),
        json!("saved_phrase_1"),
    ] {
        let answer = run.ui.request("/run/import_saved_phrases_audio", Some(bad.clone()));
        assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "saved_phrase_audio_request_invalid"), "{bad}");
    }
    let text = run.files.path().join("notes.wav");
    std::fs::write(&text, "not a wave file").unwrap();
    assert_eq!(error_code(&run.import("saved_phrase_1", &text)), "saved_phrase_audio_unreadable");
    assert_eq!(error_code(&run.import("saved_phrase_1", &run.files.path().join("gone.wav"))), "saved_phrase_audio_unreadable");
    let long = run.raw_wav("long.wav", 8000 * 30 + 1, 8000);
    assert_eq!(error_code(&run.import("saved_phrase_1", &long)), "saved_phrase_audio_too_long");
    assert!(run.kept().is_empty(), "nothing is kept of a refused file");

    let answer = run.import("saved_phrase_1", &hello);
    assert_eq!(answer["status"], 200, "{answer}");
    let audio = answer["result"]["saved_phrase_1"]["audio"].clone();
    assert_eq!((audio["source"].clone(), audio["name"].clone(), audio["ms"].clone()), (json!("file"), json!("hello there.wav"), json!(1500)));
    assert_eq!(answer["result"]["saved_phrase_1"]["text"], "こんにちは", "the phrase is kept");
    let file = audio["file"].as_str().unwrap().to_owned();
    assert!(astarot_core::config::schema::is_saved_phrase_audio_file("saved_phrase_1", &file), "{file}");
    assert_eq!(run.kept(), vec![file.clone()]);
    assert_eq!(Clip::open(&run.ui.dir.join("saved_phrases").join(&file)).unwrap(), Clip::open(&hello).unwrap(), "a copy of the chosen sound");
    std::fs::remove_file(&hello).unwrap();
    assert_eq!(run.kept(), vec![file.clone()], "the copy does not depend on the chosen file");

    // A set of the phrases keeps the audio and cannot change it.
    let stored = run.ui.ok("/set/data/saved_phrases", Some(json!({ "saved_phrase_1": { "text": "やあ" } })));
    assert_eq!(stored["saved_phrase_1"], json!({ "text": "やあ", "audio": audio }));
    for bad in [json!({ "saved_phrase_1": { "text": "x", "audio": null } }), json!({ "saved_phrase_2": { "text": "x", "audio": audio } })] {
        let answer = run.ui.request("/set/data/saved_phrases", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
        assert_eq!(answer["result"]["data"]["saved_phrase_1"]["audio"], audio, "{bad}");
    }

    // Another file takes the slot's place; the first copy goes.
    let mono = run.wav("mono.wav", 250, 48000, 1);
    let replaced = run.import("saved_phrase_1", &mono);
    let second = replaced["result"]["saved_phrase_1"]["audio"]["file"].as_str().unwrap().to_owned();
    assert_ne!(second, file);
    assert_eq!(run.kept(), vec![second.clone()]);
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["SAVED_PHRASES"]["saved_phrase_1"]["audio"]["file"], second, "kept in config.json");
    let log = run.process_log();
    for private in ["hello there", "mono.wav", run.files.path().to_str().unwrap(), "やあ"] {
        assert!(!log.contains(private), "{private} reached the log");
    }
    run.ui.stop();

    // The next run reads it again, and Remove leaves the slot with its phrase only.
    let dir = state.path().to_path_buf();
    let again = Ui::with(Setup { dir: Some(dir.clone()), ..Setup::default() });
    let snapshot = again.ready();
    assert_eq!(snapshot["/get/data/saved_phrases"]["saved_phrase_1"]["audio"]["file"], second);
    let removed = again.ok("/run/remove_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_1" })));
    assert_eq!(removed["saved_phrase_1"], json!({ "text": "やあ" }));
    assert_eq!(std::fs::read_dir(dir.join("saved_phrases")).unwrap().count(), 0, "the copy is removed");
    again.stop();
}

#[test]
fn a_saved_file_naming_another_place_is_not_read_as_a_slots_audio() {
    let audio = |file: &str| json!({ "file": file, "source": "file", "name": "x.wav", "ms": 100 });
    let run = start(json!({ "SAVED_PHRASES": {
        "saved_phrase_1": { "text": "a", "audio": audio("../config.json") },
        "saved_phrase_2": { "text": "b", "audio": audio("saved_phrase_3-0123456789abcdef.wav") },
        "saved_phrase_3": { "text": "c", "audio": audio("saved_phrase_3-0123456789abcdef.wav") },
        "saved_phrase_4": { "text": "d", "audio": { "file": "saved_phrase_4-0123456789abcdef.wav", "source": "file", "name": "x.wav", "ms": 0 } },
    } }));
    let phrases = run.ui.ok("/get/data/saved_phrases", None);
    assert_eq!(phrases["saved_phrase_1"], json!({ "text": "a" }), "a path is not a slot's file");
    assert_eq!(phrases["saved_phrase_2"], json!({ "text": "b" }), "another slot's file is not this slot's");
    assert_eq!(phrases["saved_phrase_3"]["audio"]["file"], "saved_phrase_3-0123456789abcdef.wav");
    assert_eq!(phrases["saved_phrase_4"], json!({ "text": "d" }), "audio of no length is not read");
    run.ui.stop();
}

#[test]
fn a_saved_phrases_audio_plays_in_place_of_reading_it_aloud_and_its_words_go_on_as_typed() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": serde_json::from_str::<Value>(FEATURES_ON).unwrap(),
        "SAVED_PHRASES": { "saved_phrase_1": { "text": "hello" }, "saved_phrase_2": { "text": "" } } }));
    let server = FakeTts::speechcpp(0.2);
    run.speaking(&server);
    assert_eq!(run.import("saved_phrase_1", &run.wav("hello.wav", 400, 22050, 2))["status"], 200);
    assert_eq!(run.import("saved_phrase_2", &run.wav("laugh.wav", 300, 16000, 1))["status"], 200);

    // A phrase with audio: its words are sent, and the audio is heard in place of reading them.
    let answer = run.ui.ok("/run/send_message_box", Some(json!({ "id": "p-1", "message": "hello", "saved_phrase": "saved_phrase_1" })));
    assert_eq!(answer["original"]["message"], "hello");
    eventually("the audio plays", || run.played() == vec![(22050, 2, 22050 * 4 * 400 / 1000)]);
    eventually("the bus counts it", || run.status()["completed"] == 1);
    assert!(server.requests().is_empty(), "nothing was read aloud");
    // A slot without audio, or none named, is read aloud as typed text.
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "p-2", "message": "spoken words", "saved_phrase": "saved_phrase_3" })));
    eventually("it is read aloud", || server.requests().len() == 1);
    eventually("the bus counts it", || run.status()["completed"] == 2);
    // A phrase of audio only plays it.
    let played = run.ui.ok("/run/play_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_2" })));
    assert_eq!(played, json!({ "slot": "saved_phrase_2" }));
    eventually("the audio plays", || run.played().contains(&(16000, 1, 16000 * 2 * 300 / 1000)));
    // A Stop speech after the request was admitted (while it waited, or while its file was read)
    // refuses it, as it refuses typed text: the request carries the generation it was admitted at.
    let admitted = json!({ "slot": "saved_phrase_2", "_voice_generation": run.status()["tts_generation"] });
    run.ui.ok("/run/stop_voice", None);
    let late = run.ui.backend.dispatcher().call(Some("/run/play_saved_phrases_audio"), &admitted);
    assert_eq!((late.status, late.result["error_code"].clone()), (409, json!("saved_phrase_audio_stopped")));
    let missing = run.ui.request("/run/play_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_3" })));
    assert_eq!((missing["status"].clone(), error_code(&missing)), (json!(409), "saved_phrase_audio_missing"));

    // Muted, or with TTS off, nothing plays, as typed text would not be read.
    run.ui.ok("/run/mute_voice", None);
    eventually("the bus is muted", || run.status()["muted"] == true);
    assert_eq!(error_code(&run.ui.request("/run/play_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_2" })))), "saved_phrase_audio_muted");
    // The route takes a resume once the mute is confirmed.
    eventually("the mute is confirmed", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    run.ui.ok("/run/resume_voice", None);
    eventually("the bus is unmuted", || run.status()["muted"] == false);
    run.ui.ok("/run/disable_tts", None);
    assert_eq!(error_code(&run.ui.request("/run/play_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_2" })))), "saved_phrase_audio_speech_off");
    let mark = run.ui.lines().len();
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "p-3", "message": "hello", "saved_phrase": "saved_phrase_1" })));
    assert!(run.ui.on(mark, "/run/message_output_error").is_empty(), "nothing failed: speech is off");
    let log = run.process_log();
    assert!(!log.contains("hello.wav") && !log.contains("laugh.wav"), "a file's name reached the log");
    run.ui.stop();
}

#[test]
fn a_saved_phrases_audio_that_cannot_be_read_is_reported_as_its_speech_failing() {
    let run = start(json!({ "EXPERIMENTAL_FEATURES": serde_json::from_str::<Value>(FEATURES_ON).unwrap(),
        "SAVED_PHRASES": { "saved_phrase_1": { "text": "hello" }, "saved_phrase_2": { "text": "" } } }));
    let server = FakeTts::speechcpp(0.2);
    run.speaking(&server);
    for slot in ["saved_phrase_1", "saved_phrase_2"] {
        assert_eq!(run.import(slot, &run.wav("a.wav", 200, 48000, 1))["status"], 200);
    }
    for file in run.kept() {
        std::fs::write(run.ui.dir.join("saved_phrases").join(file), "damaged").unwrap();
    }
    let mark = run.ui.lines().len();
    let answer = run.ui.ok("/run/send_message_box", Some(json!({ "id": "p-1", "message": "hello", "saved_phrase": "saved_phrase_1" })));
    assert_eq!(answer["output_failures"], json!([{ "output": "tts", "error_code": "MESSAGE_OUTPUT_FAILED" }]));
    let failure = run.ui.wait_endpoint(mark, "/run/message_output_error");
    assert_eq!(failure["result"]["data"]["output"], "tts");
    assert!(server.requests().is_empty(), "the words are not read aloud in its place");
    let refused = run.ui.request("/run/play_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_2" })));
    assert_eq!((refused["status"].clone(), error_code(&refused)), (json!(409), "saved_phrase_audio_unreadable"));
    assert!(run.played().is_empty());
    run.ui.stop();
}
