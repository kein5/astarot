//! The languages the recognition on this PC can listen for, as the Speech recognition page offers
//! them. The core refuses to start an input whose model does not take its language.

use astarot_core::config::{Config, TabSlots, keys};
use astarot_core::controller::audio_devices::Source;
use astarot_core::languages::{preset_language, recognition_code};
use astarot_core::voice_settings::InputLanguage;
use astarot_i18n::keys::companion::LIST_SEPARATOR;
use astarot_i18n::keys::cpui::settings::transcription as text;
use astarot_i18n::keys::realtime::AUTO_LANGUAGE;
use astarot_i18n::{Key, tr};
use segal_cpui::NamedOption;

use crate::model_downloads::CatalogModel;

/// The saved value with which the model tells the language itself.
const AUTO: &str = "auto";
/// The option that follows the language preset. No language has a code this long.
pub const PRESET: &str = "preset";

/// The option of a saved choice.
pub fn option_of(saved: &InputLanguage) -> &str {
    match saved {
        InputLanguage::Preset => PRESET,
        InputLanguage::Chosen(code) => code,
    }
}

/// The languages that the preset chosen in the settings gives an input.
pub fn settings_preset(config: &Config, source: Source) -> TabSlots {
    let tab = config.read(keys::SELECTED_TAB_NO);
    match source {
        Source::Mic => config.read(keys::SELECTED_YOUR_LANGUAGES).tab(&tab).clone(),
        Source::Speaker => config.read(keys::SELECTED_TARGET_LANGUAGES).tab(&tab).clone(),
    }
}

/// The name of a language, by its code.
fn named(code: &str) -> Option<Key> {
    if code == AUTO { Some(AUTO_LANGUAGE) } else { Key::find(&format!("cpui.settings.recognition_languages.{code}")) }
}

/// A language by its code. One without a name here is shown by its code.
fn name_of(code: &str) -> String {
    named(code).map_or_else(|| code.to_owned(), |key| key.to_string())
}

/// A language as the list has it. It is found by its English name too.
fn option(code: &str) -> NamedOption<String> {
    NamedOption { value: code.to_owned(), label: name_of(code), also: named(code).map(|key| key.reference_text().to_owned()).into_iter().collect() }
}

/// The languages an input hears from its preset, by name: the name the list has for the language,
/// or for one that no model of the `catalog` recognizes, the app's own.
fn preset_names(preset: &TabSlots, catalog: &[CatalogModel]) -> String {
    let codes: Vec<String> = catalog.iter().filter(|model| model.target == "asr").flat_map(|model| model.languages.iter().cloned()).collect();
    let mut names: Vec<String> = Vec::new();
    for (_, slot) in preset.enabled() {
        let name = recognition_code(&slot.language, &slot.country, &codes).map_or_else(|| crate::language_names::language(&slot.language), name_of);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(&LIST_SEPARATOR.to_string())
}

/// What an input can be set to: its language `preset`, detection where a model has it, then the
/// languages by name. They are those of `model`, the one the input uses, or of the whole `catalog`
/// where it is not known. A language `saved` for the input is among them also when the model does
/// not take it.
pub fn options(model: Option<&CatalogModel>, catalog: &[CatalogModel], preset: &TabSlots, saved: &InputLanguage) -> Vec<NamedOption<String>> {
    let models = model.map_or(catalog, std::slice::from_ref);
    let mut codes: Vec<&str> = models.iter().filter(|model| model.target == "asr").flat_map(|model| &model.languages).map(String::as_str).collect();
    if models.iter().any(|model| model.detects) {
        codes.push(AUTO);
    }
    if let InputLanguage::Chosen(saved) = saved {
        codes.push(saved);
    }
    let mut options: Vec<NamedOption<String>> = codes.into_iter().map(option).collect();
    options.sort_by(|one, other| (one.value != AUTO, &one.label, &one.value).cmp(&(other.value != AUTO, &other.label, &other.value)));
    options.dedup();
    let label = tr!(text::LANGUAGE_OF_PRESET, languages = preset_names(preset, catalog)).to_string();
    // The core has the languages of a preset by their English names.
    let also = preset.enabled().map(|(_, slot)| slot.language.clone()).collect();
    options.insert(0, NamedOption { value: PRESET.to_owned(), label, also });
    options
}

/// That `model` hears one language only, and where a model for the others is. The list has nothing
/// else to choose then, and does not say why.
pub fn only_language(model: &CatalogModel) -> Option<String> {
    let [language] = model.languages.as_slice() else { return None };
    (!model.detects).then(|| tr!(text::LANGUAGE_ONLY, model = &model.name, language = name_of(language)).to_string())
}

/// Why an input cannot start with `saved` on `model`, in words.
pub fn refusal(model: &CatalogModel, catalog: &[CatalogModel], preset: &TabSlots, saved: &InputLanguage) -> Option<String> {
    let unsupported = |language: String| tr!(text::LANGUAGE_UNSUPPORTED, model = &model.name, language = language).to_string();
    match saved {
        InputLanguage::Preset => preset_language(preset, &model.languages, model.detects).is_none().then(|| unsupported(preset_names(preset, catalog))),
        InputLanguage::Chosen(code) if code == AUTO => (!model.detects).then(|| tr!(text::LANGUAGE_UNDETECTED, model = &model.name).to_string()),
        InputLanguage::Chosen(code) => (!model.languages.contains(code)).then(|| unsupported(name_of(code))),
    }
}

#[cfg(test)]
mod tests {
    use astarot_core::config::{LanguageChoice, TargetLanguages};
    use serde_json::json;

    use super::*;
    use crate::model_downloads::ModelDownloads;

    fn catalog() -> ModelDownloads {
        let mut downloads = ModelDownloads::new();
        downloads.set_for_test(
            &json!({"models":[
                {"id":"european","name":"European","target":"asr","speech":{"languages":["bg","de","en"],"detects":true}},
                {"id":"japanese","name":"Japanese only","target":"asr","speech":{"languages":["ja"],"detects":false}},
                {"id":"own","name":"A file of one's own","target":"asr"},
                {"id":"voice","name":"A voice","target":"multilingual","speech":{"languages":["sw"],"detects":true}}
            ]}),
            &json!({}),
        );
        downloads
    }

    #[test]
    fn an_input_is_offered_the_languages_of_its_model_and_keeps_the_saved_one() {
        let _language = astarot_i18n::testing::use_language("en");
        let downloads = catalog();
        let models = downloads.models();
        let mut preset = TargetLanguages::default().tab("1").clone();
        let of_preset = |preset: &TabSlots, model: Option<usize>, saved: InputLanguage| -> Vec<String> {
            assert!(options(None, models, preset, &saved).iter().any(|option| option.value == option_of(&saved)));
            options(model.map(|index| &models[index]), models, preset, &saved).into_iter().map(|option| format!("{}={}", option.value, option.label)).collect()
        };
        let shown = |model: Option<usize>, saved: &str| of_preset(&preset, model, InputLanguage::Chosen(saved.into()));
        let (follow, detect) = ("preset=English (language preset)", "auto=Detect automatically (auto)");
        assert_eq!(shown(Some(0), "de"), [follow, detect, "bg=Bulgarian", "en=English", "de=German"]);
        assert_eq!(shown(Some(1), "ja"), [follow, "ja=Japanese"]);
        assert_eq!(shown(Some(1), "auto"), [follow, detect, "ja=Japanese"]);
        assert_eq!(shown(Some(1), "ja-JP"), [follow, "ja=Japanese", "ja-JP=ja-JP"]);
        assert_eq!(shown(None, "ja"), [follow, detect, "bg=Bulgarian", "en=English", "de=German", "ja=Japanese"]);
        // Every language of the preset is named, also one that no model of the catalog recognizes.
        *preset.get_mut("2").unwrap() = LanguageChoice::new("Icelandic", "Iceland", true);
        *preset.get_mut("3").unwrap() = LanguageChoice::new("English", "United Kingdom", true);
        assert_eq!(of_preset(&preset, Some(1), InputLanguage::Preset), ["preset=English, Icelandic (language preset)", "ja=Japanese"]);
    }

    #[test]
    fn a_model_of_one_language_says_where_the_others_are() {
        let _language = astarot_i18n::testing::use_language("ja");
        let downloads = catalog();
        let models = downloads.models();
        let said = only_language(&models[1]).expect("it hears Japanese only");
        assert!(said.contains("Japanese only") && said.contains("日本語"), "{said}");
        assert_eq!((only_language(&models[0]), only_language(&models[2])), (None, None));
    }

    #[test]
    fn a_language_is_found_by_its_english_name_on_a_japanese_screen() {
        let _language = astarot_i18n::testing::use_language("ja");
        let options = options(None, catalog().models(), &TargetLanguages::default().tab("1").clone(), &InputLanguage::Preset);
        let german = options.iter().find(|option| option.value == "de").expect("German");
        assert_eq!((german.label.as_str(), german.also.as_slice()), ("ドイツ語", ["German".to_owned()].as_slice()));
        assert_eq!((options[0].label.as_str(), options[0].also.as_slice()), ("英語（言語プリセット）", ["English".to_owned()].as_slice()));
    }

    /// A language without a name would be shown by its code, which few people read.
    #[test]
    fn every_language_of_the_offered_models_has_a_name() {
        let data: serde_json::Value = serde_json::from_str(include_str!("../../ops/data/speechcpp_models.json")).unwrap();
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let codes: std::collections::BTreeSet<&str> = data["models"].as_array().unwrap().iter().filter(|model| model["task"] == "recognition").flat_map(|model| model["languages"].as_array().unwrap()).filter_map(serde_json::Value::as_str).collect();
            assert!(codes.contains("ja"));
            let names: std::collections::BTreeSet<String> = codes.iter().map(|code| name_of(code)).collect();
            assert_eq!(names.len(), codes.len(), "{language}: each has a name of its own");
            assert_eq!(codes.iter().filter(|code| name_of(code) == **code).collect::<Vec<_>>(), Vec::<&&str>::new(), "{language}");
        }
    }
}
