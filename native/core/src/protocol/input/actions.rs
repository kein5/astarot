//! Action requests that carry JSON objects, decoded at the IPC boundary (#1476):
//! message sending, speaker names, saved-phrase audio operations, vocabulary export/fetch,
//! virtual microphone tests, and language hotkeys.

use super::{FromRequest, exactly};
use crate::config::schema::SAVED_PHRASE_IDS;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The most voices one `/set/data/speaker_names` request names.
const MAX_SPEAKER_LABELS: usize = 8;
/// The longest speaker name, in characters (`speakers::MAX_NAME`).
const MAX_SPEAKER_NAME: usize = 32;
const MAX_SPEAKER_NAMESPACE: usize = 128;

/// `/run/send_message_box`: either a regular typed/phrase message or an avatar menu phrase.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SendMessageBoxRequest {
    AvatarPhrase {
        slot: Option<usize>,
        epoch: Option<u64>,
        id: Value,
        voice_generation: Option<u64>,
    },
    Text {
        id: Value,
        message: String,
        voice_generation: Option<u64>,
        saved_phrase: Option<&'static str>,
    },
    Invalid,
}

impl FromRequest for SendMessageBoxRequest {
    fn from_request(data: &Value) -> Self {
        if let Some(slot) = data.get("avatar_phrase") {
            return Self::AvatarPhrase {
                slot: slot.as_u64().and_then(|n| usize::try_from(n).ok()),
                epoch: data["epoch"].as_u64(),
                id: data["id"].clone(),
                voice_generation: data["_voice_generation"].as_u64(),
            };
        }
        let (Some(id), Some(message)) = (data.get("id"), data.get("message")) else {
            return Self::Invalid;
        };
        let Some(text) = message.as_str() else {
            return Self::Invalid;
        };
        let saved_phrase = data
            .get("saved_phrase")
            .and_then(Value::as_str)
            .and_then(|slot| SAVED_PHRASE_IDS.iter().copied().find(|id| *id == slot));
        Self::Text {
            id: id.clone(),
            message: text.to_owned(),
            voice_generation: data.get("_voice_generation").and_then(Value::as_u64),
            saved_phrase,
        }
    }
}

fn is_speaker_label(label: &str) -> bool {
    (1..=3).contains(&label.len()) && label.bytes().all(|b| b.is_ascii_uppercase())
}

/// `/set/data/speaker_names`: `{"namespace": <session>, "names": {"A": "Mika", "B": ""}}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpeakerNamesRequest {
    pub namespace: String,
    pub names: Vec<(String, String)>,
}

impl FromRequest for Option<SpeakerNamesRequest> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["namespace", "names"])?;
        let namespace = object["namespace"]
            .as_str()
            .filter(|n| !n.is_empty() && n.len() <= MAX_SPEAKER_NAMESPACE && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))?;
        let names = object["names"].as_object().filter(|n| n.len() <= MAX_SPEAKER_LABELS)?;
        let mut result = Vec::new();
        for (label, name) in names {
            let name = name.as_str()?;
            if !is_speaker_label(label) || name.chars().any(char::is_control) {
                return None;
            }
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.chars().count() > MAX_SPEAKER_NAME {
                return None;
            }
            if !name.is_empty() {
                result.push((label.clone(), name));
            }
        }
        Some(SpeakerNamesRequest { namespace: namespace.to_owned(), names: result })
    }
}

fn saved_phrase_slot(value: &Value) -> Option<&'static str> {
    let slot = value.as_str()?;
    SAVED_PHRASE_IDS.iter().copied().find(|id| *id == slot)
}

/// `/run/remove_saved_phrases_audio` and `/run/record_saved_phrases_audio`: `{"slot"}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SavedPhraseSlotRequest {
    pub slot: &'static str,
}

impl FromRequest for Option<SavedPhraseSlotRequest> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &["slot"])?;
        Some(SavedPhraseSlotRequest { slot: saved_phrase_slot(&fields["slot"])? })
    }
}

/// `/run/import_saved_phrases_audio`: `{"slot", "path"}` where `path` is an absolute path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImportSavedPhraseAudioRequest {
    pub slot: &'static str,
    pub path: PathBuf,
}

impl FromRequest for Option<ImportSavedPhraseAudioRequest> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &["slot", "path"])?;
        let slot = saved_phrase_slot(&fields["slot"])?;
        let path = fields["path"].as_str().map(Path::new).filter(|p| p.is_absolute())?;
        Some(ImportSavedPhraseAudioRequest { slot, path: path.to_path_buf() })
    }
}

/// `/run/play_saved_phrases_audio`: `{"slot"}` with optional queue-stamped `"_voice_generation"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlaySavedPhraseAudioRequest {
    pub slot: &'static str,
    pub voice_generation: Option<u64>,
}

impl FromRequest for Option<PlaySavedPhraseAudioRequest> {
    fn from_request(data: &Value) -> Self {
        let fields = data.as_object()?;
        let has_gen = fields.contains_key("_voice_generation");
        if fields.len() != 1 + usize::from(has_gen) || !fields.contains_key("slot") {
            return None;
        }
        let slot = saved_phrase_slot(&fields["slot"])?;
        let voice_generation = fields.get("_voice_generation").and_then(Value::as_u64);
        Some(PlaySavedPhraseAudioRequest { slot, voice_generation })
    }
}

/// `/run/export_vocabulary`: a vocabulary object validated by `voice_settings::normalize_vocabulary`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VocabularyExportRequest(pub Value);

impl FromRequest for Option<VocabularyExportRequest> {
    fn from_request(data: &Value) -> Self {
        crate::voice_settings::normalize_vocabulary(Some(data)).ok().map(VocabularyExportRequest)
    }
}

/// `/run/fetch_vocabulary`: `{"url": "..."}` with whitespace trimmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VocabularyFetchRequest {
    pub url: String,
}

impl FromRequest for VocabularyFetchRequest {
    fn from_request(data: &Value) -> Self {
        let url = data.get("url").and_then(Value::as_str).map(str::trim).unwrap_or_default().to_owned();
        Self { url }
    }
}

/// `/run/virtual_mic_test`: `{"playback": "<device name>"}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VirtualMicTestRequest {
    pub playback: Option<String>,
}

impl FromRequest for VirtualMicTestRequest {
    fn from_request(data: &Value) -> Self {
        let playback = data.as_object().and_then(|o| o.get("playback")).and_then(Value::as_str).map(str::to_owned);
        Self { playback }
    }
}

/// `/run/swap_translation_languages` and `/run/next_language_preset`: the context snapshot
/// (`{"tab", "epoch", "generation", "running"}`) produced by `Core::language_hotkey_context`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LanguageHotkeyRequest {
    pub tab: String,
    pub epoch: u64,
    pub generation: u64,
    pub running: bool,
}

impl LanguageHotkeyRequest {
    pub(crate) fn to_value(&self) -> Value {
        json!({ "tab": self.tab, "epoch": self.epoch, "generation": self.generation, "running": self.running })
    }
}

impl FromRequest for Option<LanguageHotkeyRequest> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &["tab", "epoch", "generation", "running"])?;
        Some(LanguageHotkeyRequest {
            tab: fields["tab"].as_str()?.to_owned(),
            epoch: fields["epoch"].as_u64()?,
            generation: fields["generation"].as_u64()?,
            running: fields["running"].as_bool()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    #[test]
    fn send_message_box_decodes_text_and_avatar_phrases() {
        assert_eq!(
            SendMessageBoxRequest::from_request(&json!({"id": "1", "message": "hi", "_voice_generation": 9, "saved_phrase": "saved_phrase_1"})),
            SendMessageBoxRequest::Text {
                id: json!("1"),
                message: "hi".into(),
                voice_generation: Some(9),
                saved_phrase: Some("saved_phrase_1"),
            }
        );
        assert_eq!(
            SendMessageBoxRequest::from_request(&json!({"avatar_phrase": 2, "epoch": 5, "id": "a", "_voice_generation": 3})),
            SendMessageBoxRequest::AvatarPhrase { slot: Some(2), epoch: Some(5), id: json!("a"), voice_generation: Some(3) }
        );
        for bad in [json!(null), json!({}), json!({"id": "1"}), json!({"id": "1", "message": 123})] {
            assert_eq!(SendMessageBoxRequest::from_request(&bad), SendMessageBoxRequest::Invalid, "{bad}");
        }
    }

    #[test]
    fn speaker_names_checks_fields_and_tidies_spaces() {
        let parsed = Option::<SpeakerNamesRequest>::from_request(&json!({
            "namespace": "0a1b",
            "names": { "A": "  ミカ   さん ", "B": "" }
        }))
        .unwrap();
        assert_eq!(parsed.namespace, "0a1b");
        assert_eq!(parsed.names, vec![("A".to_string(), "ミカ さん".to_string())]);
        for bad in [
            json!(null),
            json!({ "namespace": "0a1b" }),
            json!({ "namespace": "", "names": {} }),
            json!({ "namespace": "a/b", "names": {} }),
            json!({ "namespace": "0a1b", "names": { "a": "x" } }),
            json!({ "namespace": "0a1b", "names": { "ABCD": "x" } }),
            json!({ "namespace": "0a1b", "names": { "A": 1 } }),
            json!({ "namespace": "0a1b", "names": { "A": "a\nb" } }),
            json!({ "namespace": "0a1b", "names": { "A": "x".repeat(33) } }),
            json!({ "namespace": "0a1b", "names": {}, "extra": 1 }),
        ] {
            assert_eq!(Option::<SpeakerNamesRequest>::from_request(&bad), None, "{bad}");
        }
        let nine: Map<String, Value> = (0..9).map(|i| (char::from(b'A' + i).to_string(), json!("x"))).collect();
        assert_eq!(Option::<SpeakerNamesRequest>::from_request(&json!({ "namespace": "n", "names": nine })), None);
    }

    #[test]
    fn saved_phrase_audio_requests_check_slots_paths_and_generation() {
        assert_eq!(
            Option::<SavedPhraseSlotRequest>::from_request(&json!({"slot": "saved_phrase_1"})),
            Some(SavedPhraseSlotRequest { slot: "saved_phrase_1" })
        );
        assert_eq!(Option::<SavedPhraseSlotRequest>::from_request(&json!({"slot": "saved_phrase_9"})), None);
        assert_eq!(Option::<SavedPhraseSlotRequest>::from_request(&json!({"slot": "saved_phrase_1", "extra": 1})), None);

        let abs = std::env::temp_dir().join("clip.wav");
        assert_eq!(
            Option::<ImportSavedPhraseAudioRequest>::from_request(&json!({"slot": "saved_phrase_2", "path": abs})),
            Some(ImportSavedPhraseAudioRequest { slot: "saved_phrase_2", path: abs })
        );
        assert_eq!(Option::<ImportSavedPhraseAudioRequest>::from_request(&json!({"slot": "saved_phrase_2", "path": "rel.wav"})), None);

        assert_eq!(
            Option::<PlaySavedPhraseAudioRequest>::from_request(&json!({"slot": "saved_phrase_3", "_voice_generation": 4})),
            Some(PlaySavedPhraseAudioRequest { slot: "saved_phrase_3", voice_generation: Some(4) })
        );
        assert_eq!(
            Option::<PlaySavedPhraseAudioRequest>::from_request(&json!({"slot": "saved_phrase_3"})),
            Some(PlaySavedPhraseAudioRequest { slot: "saved_phrase_3", voice_generation: None })
        );
        assert_eq!(Option::<PlaySavedPhraseAudioRequest>::from_request(&json!({"slot": "saved_phrase_3", "extra": 1})), None);
    }

    #[test]
    fn vocabulary_virtual_mic_and_language_hotkey_requests_decode_cleanly() {
        assert!(Option::<VocabularyExportRequest>::from_request(&json!({"builtin": true, "terms": []})).is_some());
        assert!(Option::<VocabularyExportRequest>::from_request(&json!({"unknown": 1})).is_none());

        assert_eq!(VocabularyFetchRequest::from_request(&json!({"url": " https://example.com/a.txt "})).url, "https://example.com/a.txt");
        assert_eq!(VocabularyFetchRequest::from_request(&Value::Null).url, "");

        assert_eq!(VirtualMicTestRequest::from_request(&json!({"playback": "Cable"})).playback.as_deref(), Some("Cable"));
        assert_eq!(VirtualMicTestRequest::from_request(&json!("Cable")).playback, None);

        let hotkey = Option::<LanguageHotkeyRequest>::from_request(&json!({"tab": "1", "epoch": 2, "generation": 3, "running": false})).unwrap();
        assert_eq!(hotkey.to_value(), json!({"tab": "1", "epoch": 2, "generation": 3, "running": false}));
        for bad in [
            json!({"tab": "1", "epoch": 2, "generation": 3}),
            json!({"tab": "1", "epoch": 2, "generation": 3, "running": false, "extra": 1}),
            json!({"tab": 1, "epoch": 2, "generation": 3, "running": false}),
        ] {
            assert_eq!(Option::<LanguageHotkeyRequest>::from_request(&bad), None, "{bad}");
        }
    }
}
