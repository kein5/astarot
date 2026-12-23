//! The languages the recognition on this PC can listen for, as the Speech recognition page offers
//! them. The core refuses to start an input whose model does not take its language.

use astarot_i18n::keys::cpui::settings::transcription as text;
use astarot_i18n::keys::realtime::AUTO_LANGUAGE;
use astarot_i18n::{Key, tr};

use crate::model_downloads::CatalogModel;

/// The saved value with which the model tells the language itself.
const AUTO: &str = "auto";

/// A language by its code. One without a name here is shown by its code.
fn name_of(code: &str) -> String {
    if code == AUTO {
        return AUTO_LANGUAGE.to_string();
    }
    Key::find(&format!("cpui.settings.recognition_languages.{code}")).map_or_else(|| code.to_owned(), |key| key.to_string())
}

/// What an input can be set to: detection where a model has it, then the languages by name. They
/// are those of `model`, the one the input uses, or of the whole `catalog` where it is not known.
/// `saved` is among them also when the model does not take it.
pub fn options(model: Option<&CatalogModel>, catalog: &[CatalogModel], saved: &str) -> Vec<(String, String)> {
    let models = model.map_or(catalog, std::slice::from_ref);
    let mut codes: Vec<&str> = models.iter().filter(|model| model.target == "asr").flat_map(|model| &model.languages).map(String::as_str).collect();
    if models.iter().any(|model| model.detects) {
        codes.push(AUTO);
    }
    codes.push(saved);
    let mut options: Vec<(String, String)> = codes.into_iter().map(|code| (code.to_owned(), name_of(code))).collect();
    options.sort_by(|(code, name), (other_code, other)| (code != AUTO, name, code).cmp(&(other_code != AUTO, other, other_code)));
    options.dedup();
    options
}

/// Why an input cannot start with `saved` on `model`, in words.
pub fn refusal(model: &CatalogModel, saved: &str) -> Option<String> {
    if saved == AUTO {
        return (!model.detects).then(|| tr!(text::LANGUAGE_UNDETECTED, model = &model.name).to_string());
    }
    (!model.languages.iter().any(|code| code == saved)).then(|| tr!(text::LANGUAGE_UNSUPPORTED, model = &model.name, language = name_of(saved)).to_string())
}

#[cfg(test)]
mod tests {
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
        let shown = |model: Option<usize>, saved: &str| -> Vec<String> {
            options(model.map(|index| &models[index]), models, saved).into_iter().map(|(code, name)| format!("{code}={name}")).collect()
        };
        let detect = "auto=Detect automatically (auto)";
        assert_eq!(shown(Some(0), "de"), [detect, "bg=Bulgarian", "en=English", "de=German"]);
        assert_eq!(shown(Some(1), "ja"), ["ja=Japanese"]);
        assert_eq!(shown(Some(1), "auto"), [detect, "ja=Japanese"]);
        assert_eq!(shown(Some(1), "ja-JP"), ["ja=Japanese", "ja-JP=ja-JP"]);
        assert_eq!(shown(None, "ja"), [detect, "bg=Bulgarian", "en=English", "de=German", "ja=Japanese"]);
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
