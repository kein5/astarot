//! The keys of the services that take one, as Rust types (#1477): the translation services'
//! (`AUTH_KEYS`, [`AuthKeys`]) and the recognition services' (`TRANSCRIPTION_AUTH_KEYS`,
//! [`TranscriptionKeys`]).
//!
//! Each setting's check (`credentials` in [`schema`](super::schema)) keeps one entry for each
//! service of the value in memory, in its order: a key, or `null` for none. The defaults list every
//! service of the setting, so the value always holds them all. The key store keeps the keys
//! (`secrets`); in memory the setting holds them all. A [`ServiceKeys`] reads that value by service,
//! and writes every service in the setting's order, so the check passes it as it is and
//! `config.json` holds the same bytes. Its `Debug` names the services that have a key, never a key.

use super::typed::SettingValue;
use serde_json::{Value, json};
use std::marker::PhantomData;

/// The translation services that take a key (`AUTH_KEYS`), in the order of the setting.
pub const KEY_SERVICES: [&str; 9] = [
    "DeepL_API",
    "Plamo_API",
    "Gemini_API",
    "OpenAI_API",
    "OpenAI_Compatible",
    "Groq_API",
    "OpenRouter_API",
    "Google_Cloud_API",
    "Papago_API",
];

/// The recognition services that take a key (`TRANSCRIPTION_AUTH_KEYS`), in the order of the
/// setting.
pub const TRANSCRIPTION_KEY_SERVICES: [&str; 4] = ["Groq_Whisper", "OpenAI_Whisper", "Custom_Whisper", "Deepgram"];

/// The services of one key setting.
pub trait KeyServices {
    /// The services, in the order of the setting.
    const SERVICES: &'static [&'static str];
    /// The type's name, as its `Debug` gives it.
    const NAME: &'static str;
}

/// `AUTH_KEYS`: the translation services of [`KEY_SERVICES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslationServices {}

impl KeyServices for TranslationServices {
    const SERVICES: &'static [&'static str] = &KEY_SERVICES;
    const NAME: &'static str = "AuthKeys";
}

/// `TRANSCRIPTION_AUTH_KEYS`: the recognition services of [`TRANSCRIPTION_KEY_SERVICES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecognitionServices {}

impl KeyServices for RecognitionServices {
    const SERVICES: &'static [&'static str] = &TRANSCRIPTION_KEY_SERVICES;
    const NAME: &'static str = "TranscriptionKeys";
}

/// The key of each service of `S`, or none.
#[derive(Clone, PartialEq, Eq)]
pub struct ServiceKeys<S> {
    /// In the order of `S::SERVICES`, one for each.
    keys: Vec<Option<String>>,
    services: PhantomData<fn() -> S>,
}

/// `AUTH_KEYS`.
pub type AuthKeys = ServiceKeys<TranslationServices>;
/// `TRANSCRIPTION_AUTH_KEYS`.
pub type TranscriptionKeys = ServiceKeys<RecognitionServices>;

impl<S: KeyServices> ServiceKeys<S> {
    fn index(service: &str) -> Option<usize> {
        S::SERVICES.iter().position(|known| *known == service)
    }

    /// The key saved for `service`: none if there is none, or if the service takes no key here.
    pub fn get(&self, service: &str) -> Option<&str> {
        Self::index(service).and_then(|index| self.keys[index].as_deref())
    }

    /// Whether a key that is not empty is saved for `service`.
    pub fn has(&self, service: &str) -> bool {
        self.get(service).is_some_and(|key| !key.is_empty())
    }

    /// Sets the key of `service`, or removes it. `false`, and nothing changed, for a service that
    /// takes no key here.
    pub fn set(&mut self, service: &str, key: Option<&str>) -> bool {
        let Some(index) = Self::index(service) else { return false };
        self.keys[index] = key.map(str::to_owned);
        true
    }
}

impl<S: KeyServices> Default for ServiceKeys<S> {
    fn default() -> Self {
        Self { keys: vec![None; S::SERVICES.len()], services: PhantomData }
    }
}

impl<S: KeyServices> std::fmt::Debug for ServiceKeys<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kept: Vec<&str> = S::SERVICES.iter().zip(&self.keys).filter(|(_, key)| key.is_some()).map(|(service, _)| *service).collect();
        f.debug_struct(S::NAME).field("kept", &kept).finish()
    }
}

impl<S: KeyServices> SettingValue for ServiceKeys<S> {
    fn from_stored(value: &Value) -> Self {
        Self { keys: S::SERVICES.iter().map(|service| value.get(service).and_then(Value::as_str).map(str::to_owned)).collect(), services: PhantomData }
    }
    fn to_stored(&self) -> Value {
        Value::Object(S::SERVICES.iter().zip(&self.keys).map(|(service, key)| ((*service).to_owned(), json!(key))).collect())
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}
