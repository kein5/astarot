//! The names of languages and countries in the language of the screen. The core names them in
//! English, and keeps them so in the settings and in what it sends.

use astarot_i18n::keys::language_names as text;
use astarot_i18n::{Key, tr};

/// A name as a part of a key: "Chinese Simplified" is `chinese_simplified`.
fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_ascii_lowercase).collect::<Vec<_>>().join("_")
}

/// A name this app has no words for is shown as the core gave it.
fn named(group: &str, name: &str) -> String {
    Key::find(&format!("language_names.{group}.{}", slug(name))).map_or_else(|| name.to_owned(), |key| key.to_string())
}

pub fn language(name: &str) -> String {
    named("language", name)
}

/// A language with the country it is spoken in, where it has one.
pub fn with_country(name: &str, country: &str) -> String {
    if country.is_empty() {
        return language(name);
    }
    tr!(text::WITH_COUNTRY, language = language(name), country = named("country", country)).to_string()
}

/// The languages of a preset as the core writes them, "Japanese → English, Korean", or of several
/// with " / " between them.
pub fn preset(words: &str) -> String {
    let each = |words: &str, between: &str, of: &dyn Fn(&str) -> String| words.split(between).map(of).collect::<Vec<_>>().join(between);
    each(words, " / ", &|preset| each(preset, " → ", &|side| each(side, ", ", &language)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_and_country_the_core_offers_has_a_name_of_its_own() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut labels = std::collections::BTreeSet::new();
        let mut offered = 0;
        for (name, countries) in astarot_core::languages::transcription() {
            assert!(!language(name).is_ascii(), "{name} has no Japanese name");
            for country in countries.as_object().expect("its countries").keys() {
                assert!(!named("country", country).is_ascii(), "{country} has no Japanese name");
                offered += 1;
                labels.insert(with_country(name, country).to_lowercase());
            }
        }
        assert_eq!(labels.len(), offered);
    }

    #[test]
    fn the_languages_of_presets_are_named_one_by_one() {
        let _language = astarot_i18n::testing::use_language("ja");
        assert_eq!(preset("Japanese → English, Chinese Simplified / Klingon → Korean"), "日本語 → 英語, 中国語（簡体字） / Klingon → 韓国語");
        assert_eq!((with_country("Korean", "South Korea"), with_country("Latin", "")), ("韓国語（韓国）".into(), "Latin".into()));
    }
}
