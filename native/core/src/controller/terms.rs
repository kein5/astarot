//! The term dictionary in the pipeline (#446). The entries are the speech recognition
//! vocabulary of the realtime settings (`REALTIME_ASR_SETTINGS.vocabulary`: the user's terms and,
//! unless turned off, the built-in VRChat terms); `astarot_transcription::terms` applies them.
//!
//! - Recognition: a realtime session corrects its own captions; the recorder's engines (cloud
//!   Whisper, Deepgram) are corrected here, as their text enters the pipeline.
//! - Speech: Japanese text is read with the terms' readings, just before it is queued.
//! - Translation: the AI translators are told which of the user's own terms the text holds.
//!
//! Nothing here logs a term or a text.

use super::Core;
use astarot_transcription::terms::Dictionary;
use astarot_tts::SpeechMessageEvent;
use crate::config::keys;
use crate::voice_settings::Vocabulary;
use std::sync::{Arc, Mutex};

/// The most terms one translation's prompt lists.
const MAX_GLOSSARY: usize = 20;
const JAPANESE: &str = "Japanese";

/// The dictionaries made from the saved vocabulary, kept until it changes (#2049): with 2,000
/// terms one takes some milliseconds to make, and each message and caption used to make its own.
/// Each is keyed by what it was made from, so a change of the settings by any way makes it anew.
#[derive(Default)]
pub(crate) struct TermCache {
    /// Every term in use (the user's and the built-in ones), from the vocabulary as saved.
    all: Mutex<Option<(Vocabulary, Arc<Dictionary>)>>,
    /// The user's own terms only, for the translators' glossary.
    own: Mutex<Option<(Vec<String>, Arc<Dictionary>)>>,
}

/// The dictionary kept in `slot` for `key`, made with `make` when the key is not the one it was
/// made for.
fn kept<K: PartialEq>(slot: &Mutex<Option<(K, Arc<Dictionary>)>>, key: K, make: impl FnOnce(&K) -> Dictionary) -> Arc<Dictionary> {
    let mut slot = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, dictionary)) = slot.as_ref().filter(|(made_for, _)| *made_for == key) {
        return Arc::clone(dictionary);
    }
    let dictionary = Arc::new(make(&key));
    *slot = Some((key, Arc::clone(&dictionary)));
    dictionary
}

impl Core {
    /// The saved vocabulary, the user's terms first, then the built-in ones: made again only when
    /// the vocabulary changed ([`TermCache`]).
    pub(crate) fn term_dictionary(&self) -> Arc<Dictionary> {
        let vocabulary = self.config().read(keys::REALTIME_ASR_SETTINGS).vocabulary;
        kept(&self.terms.all, vocabulary, |vocabulary| Dictionary::new(&vocabulary.merged_terms()))
    }

    /// Recognised text with the dictionary's written forms (what a realtime session does to
    /// its own captions).
    pub(crate) fn corrected_recognition(&self, text: &str) -> String {
        self.term_dictionary().corrected(text)
    }

    /// The user's own terms that appear in a text to translate. The built-in VRChat terms are
    /// left to the translator; they are mostly ordinary words.
    pub(crate) fn translation_glossary(&self, text: &str) -> Vec<String> {
        let own = self.config().read(keys::REALTIME_ASR_SETTINGS).vocabulary.terms;
        if own.is_empty() {
            return Vec::new();
        }
        kept(&self.terms.own, own, |own| Dictionary::new(own)).occurring(text, MAX_GLOSSARY)
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn a_dictionary_is_made_once_for_each_vocabulary() {
        let slot = Mutex::new(None);
        let made = std::cell::Cell::new(0);
        let make = |terms: &Vec<String>| {
            made.set(made.get() + 1);
            Dictionary::new(terms)
        };
        let first = kept(&slot, vec!["猫丸=ねこまる".to_string()], make);
        let again = kept(&slot, vec!["猫丸=ねこまる".to_string()], make);
        assert!(Arc::ptr_eq(&first, &again), "the same vocabulary keeps its dictionary");
        assert_eq!(made.get(), 1);
        let changed = kept(&slot, vec!["猫丸=ねこまる,ねこ".to_string()], make);
        assert_eq!(made.get(), 2, "a changed vocabulary makes a new one");
        assert_eq!(changed.corrected("ねこが来た"), "猫丸が来た");
        assert_eq!(first.corrected("ねこが来た"), "ねこが来た", "one already handed out stays as it was");
    }
}

/// A speech event's Japanese texts read with the terms' readings ("VRChat" is read
/// "ブイアールチャット"). Text in another language is left as it is: the readings are kana.
pub(crate) fn read_terms(event: &mut SpeechMessageEvent, terms: &Dictionary) {
    if event.source_language.as_deref() == Some(JAPANESE) {
        event.original_text = spoken_outside_tags(terms, &event.original_text);
    }
    if event.target_language.as_deref() == Some(JAPANESE) {
        if let Some(text) = event.translated_text.as_mut() {
            *text = spoken_outside_tags(terms, text);
        }
    }
}

/// `text` with the terms' readings outside its tags: the words of a tag in square brackets
/// (`[public speech]`) and the name of one in angle brackets (`<whisper>`, `</whisper>`) are kept
/// as they were typed. They are how Irodori-TTS v5 is told how to speak (#1998), not words it says,
/// and they stay as typed in the chatbox and the translation too. A tag holds no other bracket, so a
/// bracket that is not closed before the next one opens no tag: it is read as text, and the tags
/// after it are still kept.
fn spoken_outside_tags(terms: &Dictionary, text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    // The text not yet read starts at `start`; the next bracket is looked for from `from`.
    let (mut start, mut from) = (0, 0);
    while let Some(found) = text[from..].find(['[', '<']) {
        let open = from + found;
        // A bracket is one byte, so the next character starts right after it.
        let after = open + 1;
        let close = if text[open..].starts_with('[') { ']' } else { '>' };
        let next = text[after..].find(['[', ']', '<', '>']).map(|length| after + length);
        match next.filter(|&next| text[next..].starts_with(close)) {
            Some(next) => {
                result.push_str(&terms.spoken(&text[start..open]));
                result.push_str(&text[open..=next]);
                (start, from) = (next + 1, next + 1);
            }
            None => from = after,
        }
    }
    result.push_str(&terms.spoken(&text[start..]));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary() -> Dictionary {
        Dictionary::new(&["VRChat=ブイアールチャット".to_owned(), "Public=パブリック".to_owned(), "猫丸=ねこまる".to_owned()])
    }

    #[test]
    fn the_readings_leave_the_tags_as_they_were_typed() {
        let terms = dictionary();
        assert_eq!(spoken_outside_tags(&terms, "[public speech]VRChatで<whisper>猫丸と</whisper>Public"),
            "[public speech]ブイアールチャットで<whisper>ねこまると</whisper>パブリック");
        // A bracket that is never closed opens no tag; one of the other kind does not close it.
        assert_eq!(spoken_outside_tags(&terms, "[VRChat> 猫丸"), "[ブイアールチャット> ねこまる");
        assert_eq!(spoken_outside_tags(&terms, "<VRChat] 猫丸"), "<ブイアールチャット] ねこまる");
        assert_eq!(spoken_outside_tags(&terms, "VRChat]で[Public"), "ブイアールチャット]で[パブリック");
        // The tags after it are kept all the same.
        assert_eq!(spoken_outside_tags(&terms, "VRChat < 猫丸 [Public]<soft>Public</soft>"), "ブイアールチャット < ねこまる [Public]<soft>パブリック</soft>");
        // Text without tags reads as it did before.
        for text in ["猫丸とVRChatで", "", "[]<>", "VRChat"] {
            assert_eq!(spoken_outside_tags(&terms, text), terms.spoken(text), "{text}");
        }
    }

    #[test]
    fn both_the_original_and_the_translation_keep_their_tags() {
        let mut event = SpeechMessageEvent {
            source_language: Some(JAPANESE.into()),
            target_language: Some(JAPANESE.into()),
            translated_text: Some("[Public]VRChat".into()),
            ..SpeechMessageEvent::new("1", astarot_tts::Source::Chat, "<VRChat>VRChat</VRChat>")
        };
        read_terms(&mut event, &dictionary());
        assert_eq!(event.original_text, "<VRChat>ブイアールチャット</VRChat>");
        assert_eq!(event.translated_text.as_deref(), Some("[Public]ブイアールチャット"));
    }
}
