//! The saved phrases' audio (#1746, the playback deck of #445): a WAV file the user chooses for a
//! slot, kept by the core as a copy of its own, and played in place of reading the slot's phrase
//! aloud.
//!
//! A slot of `SAVED_PHRASES` holds `"audio": {"file", "source", "name", "ms"}` beside its phrase
//! while it has audio (`schema::saved_phrase`). The file is in the folder `saved_phrases/` beside
//! `config.json`, under a name the core chose ([`is_saved_phrase_audio_file`]); a set of
//! the phrases keeps it, and only these endpoints change it:
//!
//! - `/run/import_saved_phrases_audio` `{"slot", "path"}`: reads the WAV file at `path`
//!   ([`astarot_tts::Clip::open`]), writes a copy into the folder and points the slot at it. The
//!   chosen file itself is only read. The answer is `SAVED_PHRASES`.
//! - `/run/remove_saved_phrases_audio` `{"slot"}`: the slot goes back to reading its phrase aloud.
//! - `/run/play_saved_phrases_audio` `{"slot"}`: plays the audio of a slot without a phrase, as a
//!   slot's hotkey and the control panel do (`Voice::play_saved_phrase`). A slot with a phrase is
//!   sent as typed text with `"saved_phrase"`, and its audio plays in place of reading the phrase
//!   aloud (`messages.rs`, `Voice::spoken`).
//! - `/run/record_saved_phrases_audio` `{"slot"}`: records the slot's phrase, read aloud as typed
//!   text would be and converted when TTS goes through the voice changer, into its audio
//!   (`voice/recording.rs`, decision 2 of the 2026-11-17 plan on #445). It answers at once with the
//!   recording's state, which `/get/data/saved_phrases_recording` gives while it runs and
//!   `/run/stop_saved_phrases_recording` ends. Nothing of it is played.
//!
//! The audio plays only as speech does: while TTS is on and the voice is not muted, and never
//! through the voice conversion. The endpoints refuse while the experimental feature
//! `saved_phrases` is off. After each change the folder keeps only the files a slot names, and
//! nothing else in it is touched. Every endpoint's name holds `saved_phrases`, so nothing of a
//! request reaches the log; the chosen file's path and name are never logged here.

use super::routes::{Builder, OPEN};
use super::{Core, ok};
use crate::config::keys;
use crate::errors::UiErrorCode;
use crate::config::schema::{SAVED_PHRASE_AUDIO_NAME_MAX_CHARS, SAVED_PHRASE_IDS, is_saved_phrase_audio_file};
use crate::protocol::Reply;
use astarot_tts::{Clip, ClipError};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The experimental feature the saved phrases are (#445).
const FEATURE: &str = "saved_phrases";
/// The folder of the slots' audio, beside `config.json`.
const FOLDER: &str = "saved_phrases";
const REQUEST_INVALID: UiErrorCode = UiErrorCode::SavedPhraseAudioRequestInvalid;
const FEATURE_OFF: UiErrorCode = UiErrorCode::SavedPhrasesOff;
/// A slot without audio was asked to play it.
const MISSING: UiErrorCode = UiErrorCode::SavedPhraseAudioMissing;

/// One change of the slots' audio at a time: each writes or removes a file and then the setting.
static CHANGES: Mutex<()> = Mutex::new(());

fn refused(status: u16, code: &str) -> Reply {
    Reply::status(status, json!({ "error_code": code }))
}

/// 16 lower-case hexadecimal digits from the OS's random bytes.
pub(crate) fn random_hex() -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the OS gives random bytes");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the settings show of a chosen file: its own name, on one line and cut to
/// [`SAVED_PHRASE_AUDIO_NAME_MAX_CHARS`] characters.
fn shown_name(path: &Path) -> String {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line: String = line.trim().chars().take(SAVED_PHRASE_AUDIO_NAME_MAX_CHARS).collect();
    let line = line.trim_end().to_owned();
    if line.is_empty() { "audio.wav".into() } else { line }
}

/// How long a clip plays, in whole milliseconds and at least one.
fn length_ms(clip: &Clip) -> u64 {
    u64::try_from(clip.duration().as_millis()).unwrap_or(u64::MAX).max(1)
}

/// Removes the files of the folder that no slot of `phrases` names: those the core wrote (by
/// their names, [`is_saved_phrase_audio_file`]) and their unfinished copies (`.part`). Anything
/// else in the folder is left alone.
fn prune(folder: &Path, phrases: &Value) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let named: Vec<&str> = SAVED_PHRASE_IDS.iter().filter_map(|id| phrases.get(*id)?.get("audio")?.get("file")?.as_str()).collect();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let file = name.strip_suffix(".part").unwrap_or(name);
        let ours = SAVED_PHRASE_IDS.iter().any(|id| is_saved_phrase_audio_file(id, file));
        if ours && (name != file || !named.contains(&name)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

impl Core {
    /// The folder of the slots' audio.
    pub(crate) fn saved_phrases_folder(&self) -> PathBuf {
        self.config().environment().state_dir.join(FOLDER)
    }

    fn saved_phrases_on(&self) -> bool {
        self.config().experimental().is_on(FEATURE)
    }

    /// Whether `slot` has audio to play in place of its phrase while the feature is on.
    pub(crate) fn saved_phrase_has_audio(&self, slot: &str) -> bool {
        self.saved_phrases_on() && self.config().read(keys::SAVED_PHRASES).get(slot).is_some_and(|phrase| phrase.audio.is_some())
    }

    /// The audio of `slot`, read from the folder: `None` when the slot has none.
    pub(crate) fn saved_phrase_clip(&self, slot: &str) -> Option<Result<Clip, ClipError>> {
        let phrases = self.config().read(keys::SAVED_PHRASES);
        let file = phrases.get(slot)?.audio.as_ref()?.file();
        // The settings were checked when they were read: the name is one of the folder's.
        Some(Clip::open(&self.saved_phrases_folder().join(file)))
    }

    /// Points `slot` at `audio`, or at none, and removes the files no slot names any more.
    fn set_saved_phrase_audio(&self, slot: &str, audio: Option<Value>) -> Value {
        let stored = self.config().update(keys::SAVED_PHRASES.name(), |current| {
            let mut phrases = current.clone();
            if let Some(phrase) = phrases.get_mut(slot).and_then(Value::as_object_mut) {
                match audio {
                    Some(audio) => {
                        phrase.insert("audio".into(), audio);
                    }
                    None => {
                        phrase.remove("audio");
                    }
                }
            }
            phrases
        });
        prune(&self.saved_phrases_folder(), &stored);
        stored
    }

    pub(crate) fn import_saved_phrase_audio(&self, request: Option<crate::protocol::input::actions::ImportSavedPhraseAudioRequest>) -> Reply {
        let Some(crate::protocol::input::actions::ImportSavedPhraseAudioRequest { slot, path }) = request else {
            return refused(400, REQUEST_INVALID.as_str());
        };
        if !self.saved_phrases_on() {
            return refused(409, FEATURE_OFF.as_str());
        }
        let clip = match Clip::open(&path) {
            Ok(clip) => clip,
            Err(error) => return refused(400, error.code()),
        };
        let _change = CHANGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let folder = self.saved_phrases_folder();
        let file = format!("{slot}-{}.wav", random_hex());
        let saved = std::fs::create_dir_all(&folder).map_err(|_| ClipError::WriteFailed).and_then(|()| clip.save(&folder.join(&file)));
        if let Err(error) = saved {
            self.step(&format!("[saved phrases] the audio could not be kept ({})", error.code()));
            return refused(500, error.code());
        }
        let audio = json!({ "file": file, "source": "file", "name": shown_name(&path), "ms": length_ms(&clip) });
        ok(self.set_saved_phrase_audio(slot, Some(audio)))
    }

    /// Keeps a recording of `slot`'s words `text` as its audio (#1746): `converted` when the voice
    /// changer converted it. `check` says whether the recording was stopped: asked once the other
    /// changes of the slots' audio have ended and again once the file is written, so a Stop before
    /// the slot names the file keeps nothing and leaves the slot's audio as it was.
    pub(crate) fn keep_recorded_saved_phrase(
        &self,
        slot: &'static str,
        clip: &Clip,
        text: &str,
        converted: bool,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        let _change = CHANGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        check()?;
        let folder = self.saved_phrases_folder();
        let file = format!("{slot}-{}.wav", random_hex());
        let saved = std::fs::create_dir_all(&folder).map_err(|_| ClipError::WriteFailed).and_then(|()| clip.save(&folder.join(&file)));
        if let Err(error) = saved {
            self.step(&format!("[saved phrases] the recording could not be kept ({})", error.code()));
            return Err(error.code().to_owned());
        }
        if let Err(stopped) = check() {
            let _ = std::fs::remove_file(folder.join(&file));
            return Err(stopped);
        }
        let audio = json!({ "file": file, "source": "recording", "text": text, "converted": converted, "ms": length_ms(clip) });
        self.set_saved_phrase_audio(slot, Some(audio));
        Ok(())
    }

    pub(crate) fn record_saved_phrase_audio(&self, request: Option<crate::protocol::input::actions::SavedPhraseSlotRequest>) -> Reply {
        let Some(crate::protocol::input::actions::SavedPhraseSlotRequest { slot }) = request else {
            return refused(400, REQUEST_INVALID.as_str());
        };
        if !self.saved_phrases_on() {
            return refused(409, FEATURE_OFF.as_str());
        }
        let phrases = self.config().read(keys::SAVED_PHRASES);
        let text = phrases.get(slot).map(|phrase| phrase.text.trim()).unwrap_or_default().to_owned();
        if text.is_empty() {
            return refused(409, UiErrorCode::SavedPhraseRecordingNoText.as_str());
        }
        let Some(voice) = self.voice() else { return refused(409, UiErrorCode::SavedPhraseRecordingSpeechOff.as_str()) };
        // The language the user speaks, as typed text is read aloud in it.
        let language = super::messages::Snapshot::capture(self, &super::messages::CHAT, None).source_language;
        voice.start_saved_phrase_recording(self, slot, text, language)
    }

    pub(crate) fn remove_saved_phrase_audio(&self, request: Option<crate::protocol::input::actions::SavedPhraseSlotRequest>) -> Reply {
        let Some(crate::protocol::input::actions::SavedPhraseSlotRequest { slot }) = request else {
            return refused(400, REQUEST_INVALID.as_str());
        };
        if !self.saved_phrases_on() {
            return refused(409, FEATURE_OFF.as_str());
        }
        let _change = CHANGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        ok(self.set_saved_phrase_audio(slot, None))
    }

    pub(crate) fn play_saved_phrase_audio(&self, request: Option<crate::protocol::input::actions::PlaySavedPhraseAudioRequest>) -> Reply {
        // The speech's generation at the request's admission (`Core::stamp_voice`): a Stop speech
        // while it waited, or while the file is read, refuses it, as it refuses typed text.
        let Some(crate::protocol::input::actions::PlaySavedPhraseAudioRequest { slot, voice_generation: stamped }) = request else {
            return refused(400, REQUEST_INVALID.as_str());
        };
        if !self.saved_phrases_on() {
            return refused(409, FEATURE_OFF.as_str());
        }
        let Some(voice) = self.voice() else { return refused(409, UiErrorCode::SavedPhraseAudioSpeechOff.as_str()) };
        let generation = stamped.or_else(|| self.voice_generation()).unwrap_or_default();
        let clip = match self.saved_phrase_clip(slot) {
            Some(Ok(clip)) => clip,
            Some(Err(error)) => return refused(409, error.code()),
            None => return refused(409, MISSING.as_str()),
        };
        match voice.play_chat_clip(clip, astarot_tts::scheduler::ClipOrigin::Recording, generation) {
            Ok(()) => {
                // The user speaks: proxy conversation yields, as it does to typed text (#1563). Only
                // once the audio is queued: a press that plays nothing says nothing for the user.
                // The proxy then stops its own answer only, so the audio queued plays on.
                self.proxy_user_typed();
                ok(json!({ "slot": slot }))
            }
            Err(code) => refused(409, code),
        }
    }
    pub(crate) fn stop_saved_phrases_recording(&self) -> Reply {
        match self.voice() {
            Some(voice) => ok(voice.stop_saved_phrase_recording()),
            None => refused(409, UiErrorCode::SavedPhraseRecordingSpeechOff.as_str()),
        }
    }

    pub(crate) fn saved_phrases_recording_reply(&self) -> Reply {
        match self.voice() {
            Some(voice) => ok(voice.saved_phrase_recording()),
            None => refused(409, UiErrorCode::SavedPhraseRecordingSpeechOff.as_str()),
        }
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.command("/run/import_saved_phrases_audio", OPEN, |core, request| core.import_saved_phrase_audio(request));
    b.command("/run/remove_saved_phrases_audio", OPEN, |core, request| core.remove_saved_phrase_audio(request));
    b.command("/run/play_saved_phrases_audio", OPEN, |core, request| core.play_saved_phrase_audio(request));
    b.command("/run/record_saved_phrases_audio", OPEN, |core, request| core.record_saved_phrase_audio(request));
    b.with("/get/data/saved_phrases_recording", OPEN, |core, _| match core.voice() {
        Some(voice) => ok(voice.saved_phrase_recording()),
        None => refused(409, UiErrorCode::SavedPhraseRecordingSpeechOff.as_str()),
    });
    // Answered as it arrives: it only stops.
    b.with("/run/stop_saved_phrases_recording", OPEN, |core, _| core.stop_saved_phrases_recording());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_one_known_slot_and_nothing_else() {
        use crate::protocol::input::{
            FromRequest,
            actions::{ImportSavedPhraseAudioRequest, SavedPhraseSlotRequest},
        };
        assert_eq!(Option::<SavedPhraseSlotRequest>::from_request(&json!({ "slot": "saved_phrase_3" })), Some(SavedPhraseSlotRequest { slot: "saved_phrase_3" }));
        assert_eq!(Option::<SavedPhraseSlotRequest>::from_request(&json!({ "slot": "saved_phrase_9" })), None);
        assert_eq!(Option::<SavedPhraseSlotRequest>::from_request(&json!({ "slot": 3 })), None);
        assert_eq!(Option::<SavedPhraseSlotRequest>::from_request(&json!({ "slot": "saved_phrase_3", "more": 1 })), None);
        assert_eq!(Option::<ImportSavedPhraseAudioRequest>::from_request(&json!({ "slot": "saved_phrase_3" })), None);
        assert_eq!(Option::<SavedPhraseSlotRequest>::from_request(&json!(["saved_phrase_3"])), None);
    }

    #[test]
    fn a_chosen_file_is_shown_by_its_own_name_on_one_line() {
        assert_eq!(shown_name(Path::new("/home/user/voices/greeting.wav")), "greeting.wav");
        assert_eq!(shown_name(Path::new("/tmp/a\nb.wav")), "a b.wav");
        let long = format!("/tmp/{}.wav", "あ".repeat(300));
        assert_eq!(shown_name(Path::new(&long)).chars().count(), SAVED_PHRASE_AUDIO_NAME_MAX_CHARS);
        assert_eq!(shown_name(Path::new("/")), "audio.wav");
    }

    #[test]
    fn the_folder_keeps_only_the_files_a_slot_names_and_what_is_not_the_cores() {
        let dir = tempfile::tempdir().unwrap();
        let kept = "saved_phrase_1-0123456789abcdef.wav";
        let names = [kept, "saved_phrase_2-0123456789abcdef.wav", "saved_phrase_1-fedcba9876543210.wav.part", "notes.txt", "saved_phrase_1-x.wav"];
        for name in names {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        prune(dir.path(), &json!({ "saved_phrase_1": { "text": "", "audio": { "file": kept } }, "saved_phrase_2": { "text": "" } }));
        let mut left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, vec!["notes.txt", kept, "saved_phrase_1-x.wav"]);
        prune(&dir.path().join("missing"), &json!({}));
        assert_eq!(random_hex().len(), 16);
        assert!(is_saved_phrase_audio_file("saved_phrase_1", &format!("saved_phrase_1-{}.wav", random_hex())));
    }
}
