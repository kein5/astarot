//! What each page of the settings is set to now, in a few words for its row of the menu. The
//! words are read from the settings; nothing is asked of the core.

use astarot_core::config::{Config, keys};
use astarot_i18n::Key;
use astarot_i18n::keys::config_page::{advanced_settings, appearance::theme as theme_text, translation, usage_presets};
use astarot_i18n::keys::cpui::settings::frame::summary as text;
use astarot_i18n::keys::io_flow::output_short;
use astarot_i18n::keys::node_graph::stage2 as node_text;
use astarot_i18n::tr;
use astarot_platform::UpdateChannel;
use segal_cpui::themes::CUSTOM_PRESET;
use serde_json::Value;

use super::pages::PageId;
use crate::{appearance_page, hotkeys_page, language_settings, saved_phrases_page, transcription_page, tts_page, updater_page};

/// What the settings themselves do not say, from the host of the frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuNews {
    /// A newer version that was found.
    pub update: Option<String>,
    /// Whether the user was asked about usage data and has not answered.
    pub usage_data_unanswered: bool,
    /// Number of plugins registered on this device.
    pub plugin_count: usize,
}

/// The words under a page's name in the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub words: String,
    /// Something on the page waits for the user. The words say what.
    pub attention: bool,
}

/// What `page` is set to now.
pub fn summary(page: PageId, config: &Config, news: &MenuNews) -> Summary {
    let mut attention = false;
    let words = match page {
        PageId::Appearance => join([
            theme_name(&config.read(keys::THEME)),
            language_name(&config.read(keys::UI_LANGUAGE)),
            tr!(text::PERCENT, count = config.read(keys::UI_SCALING)).to_string(),
        ]),
        PageId::Hotkeys => {
            let saved = config.hotkey_bindings();
            let served = hotkeys_page::served_actions(config);
            match served.into_iter().filter(|action| hotkeys_page::saved_keys(&saved, action).is_some()).count() {
                0 => text::HOTKEYS_NONE.to_string(),
                count => tr!(text::HOTKEYS, count = count).to_string(),
            }
        }
        PageId::Updater => match &news.update {
            Some(version) => {
                attention = true;
                tr!(text::UPDATE_FOUND, version = version).to_string()
            }
            None => join([
                match updater_page::channel_of(config) {
                    UpdateChannel::Stable => text::CHANNEL_STABLE,
                    UpdateChannel::Beta => text::CHANNEL_BETA,
                }
                .to_string(),
                if config.read(keys::CHECK_SOFTWARE_UPDATES) { text::CHECKED_AT_START } else { text::NOT_CHECKED }.to_string(),
            ]),
        },
        PageId::Resources => switched(advanced_settings::safe_mode::LABEL, config.read(keys::SAFE_MODE)),
        PageId::Plugins => match news.plugin_count {
            0 => text::PLUGINS_NONE.to_string(),
            count => tr!(text::PLUGINS, count = count).to_string(),
        },
        PageId::AdvancedSettings => {
            attention = news.usage_data_unanswered;
            let log = switched(text::LOG, config.read(keys::LOGGER_FEATURE));
            if attention { join([log, text::USAGE_DATA_UNANSWERED.to_string()]) } else { log }
        }
        PageId::ExperimentalFeatures => {
            let features = config.read_json(keys::EXPERIMENTAL_FEATURES);
            let on = |id: &str| features[id] == true;
            // The proxy conversation is a part of Talk AI, and does nothing without it.
            // `talk_ai_codex` has no CPUI switch in this stage (#3038, ADR-020 D5).
            let counts = |id: &str| on(id) && id != "talk_ai_codex" && (id != "talk_ai_proxy" || on("talk_ai_conversation"));
            match features.as_object().map_or(0, |all| all.keys().filter(|id| counts(id)).count()) {
                0 => text::FEATURES_NONE.to_string(),
                count => tr!(text::FEATURES, count = count).to_string(),
            }
        }
        PageId::AboutVrct => config.environment().version.clone(),
        PageId::Translation => {
            let tab = config.read(keys::SELECTED_TAB_NO);
            language_settings::engine_label(config.read(keys::SELECTED_TRANSLATION_ENGINES).engine(&tab))
        }
        PageId::Transcription => match config.transcription().engine {
            Some(engine) if !engine.is_empty() => transcription_page::engine_name(&engine),
            _ => translation::select_translation_engine::UNSELECTED.to_string(),
        },
        PageId::Vrchat => switched(output_short::CHATBOX, config.read(keys::SEND_MESSAGE_TO_VRC)),
        PageId::Vr => {
            let headset = config.read(keys::OVERLAY_SMALL_LOG) || config.read(keys::OVERLAY_LARGE_LOG);
            match (headset, config.read(keys::OVERLAY_DESKTOP)) {
                (true, true) => node_text::SUMMARY_CAPTION_VR_DESKTOP,
                (true, false) => node_text::SUMMARY_CAPTION_VR_ONLY,
                (false, true) => node_text::SUMMARY_CAPTION_DESKTOP_ONLY,
                (false, false) => node_text::SUMMARY_CAPTION_OFF,
            }
            .to_string()
        }
        PageId::TalkAi => match config.read(keys::TALK_AI_PROVIDER).as_str() {
            "gemini" => node_text::SUMMARY_TALK_AI_GEMINI,
            "vllm_omni" => node_text::SUMMARY_TALK_AI_LOCAL,
            "chatgpt_plan" => node_text::SUMMARY_TALK_AI_CHATGPT_PLAN,
            _ => node_text::SUMMARY_TALK_AI_OPENAI,
        }
        .to_string(),
        PageId::SavedPhrases => {
            let saved = config.read(keys::SAVED_PHRASES);
            let slots = saved_phrases_page::SLOTS;
            let written = slots.iter().filter(|slot| saved.get(slot).is_some_and(|phrase| !phrase.text.trim().is_empty())).count();
            tr!(text::PHRASES, count = written, all = slots.len()).to_string()
        }
        PageId::Device => {
            let device = |auto: bool, name: String| match name.trim() {
                _ if auto => node_text::SUMMARY_AUTO_DEVICE.to_string(),
                "" | "NoDevice" => node_text::SUMMARY_DEVICE_UNSET.to_string(),
                name => name.to_owned(),
            };
            let microphone = device(config.read(keys::AUTO_MIC_SELECT), config.read(keys::SELECTED_MIC_DEVICE));
            let speaker = device(config.read(keys::AUTO_SPEAKER_SELECT), config.read(keys::SELECTED_SPEAKER_DEVICE));
            if microphone == speaker { microphone } else { join([microphone, speaker]) }
        }
        PageId::Tts => tts_page::engine_words(&tts_page::engine_of(&config.read_json(keys::VOICE_SETTINGS))),
        PageId::Rvc => {
            let saved = config.read_json(keys::DIRECT_VOICE_SETTINGS);
            let model = saved["rvc_model"].as_str().unwrap_or_default().trim();
            match model.rsplit(['/', '\\']).next().unwrap_or_default() {
                "" => node_text::SUMMARY_MODEL_UNSET.to_string(),
                file => file.to_owned(),
            }
        }
        PageId::Ocr => tr!(text::WINDOW, title = config.read(keys::OCR_WINDOW_TITLE)).to_string(),
    };
    Summary { words, attention }
}

fn join<const N: usize>(parts: [String; N]) -> String {
    parts.join(&usage_presets::LIST_SEPARATOR.to_string())
}

fn switched(name: Key, on: bool) -> String {
    let words = if on { text::ON } else { text::OFF };
    words.message().arg("name", name.to_string()).to_string()
}

fn theme_name(saved: &astarot_core::config::Theme) -> String {
    match appearance_page::preset_choice(&saved.preset) {
        CUSTOM_PRESET => theme_text::CUSTOM.to_string(),
        preset => Key::find(&format!("config_page.appearance.theme.presets.{preset}")).map_or_else(|| preset.to_owned(), |key| key.to_string()),
    }
}

fn language_name(code: &str) -> String {
    appearance_page::LANGUAGES.iter().find(|(id, _)| *id == code).map_or(code, |(_, name)| name).to_owned()
}

#[cfg(test)]
mod tests {
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Environment, Platform};
    use serde_json::json;

    use super::*;

    fn config(dir: &std::path::Path) -> std::sync::Arc<Config> {
        let path = || dir.to_path_buf();
        let env = Environment {
            version: "1.2.3".into(),
            state_dir: path(),
            app_dir: path(),
            data_dir: path(),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        Config::open_with(env, MemoryStore::new())
    }

    #[test]
    fn every_page_says_what_it_is_set_to_in_both_languages() {
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            let dir = tempfile::tempdir().unwrap();
            let config = config(dir.path());
            for page in PageId::all() {
                let said = summary(page, &config, &MenuNews::default());
                assert!(!said.words.trim().is_empty() && !said.attention, "{language} {page:?}: {said:?}");
                assert!(!said.words.contains(['{', '\n']), "{language} {page:?}: {said:?}");
            }
        }
    }

    #[test]
    fn the_words_follow_the_settings() {
        let _language = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let said = |page| summary(page, &config, &MenuNews::default()).words;
        assert_eq!(said(PageId::Appearance), "Graphite, English, 100%");
        config.write_json(keys::THEME, json!({ "preset": "midnight", "custom": { "base": "#261633", "accent": "#a47af5" } })).unwrap();
        config.write(keys::UI_LANGUAGE, "ja".into()).unwrap();
        config.write(keys::UI_SCALING, 125).unwrap();
        assert_eq!(said(PageId::Appearance), "Midnight, 日本語, 125%");

        assert_eq!(said(PageId::Hotkeys), "None set");
        let mut hotkeys = config.read_json(keys::HOTKEYS);
        hotkeys["stop_all"] = json!(["Ctrl", "Shift", "S"]);
        // Its feature is off, so its row is not on the page.
        hotkeys["saved_phrase_1"] = json!(["Ctrl", "Shift", "1"]);
        config.write_json(keys::HOTKEYS, hotkeys).unwrap();
        assert_eq!(said(PageId::Hotkeys), "1 set");

        assert_eq!(said(PageId::Updater), "Stable, checked at start");
        config.write(keys::CHECK_SOFTWARE_UPDATES, false).unwrap();
        assert_eq!(said(PageId::Updater), "Stable, no automatic check");

        assert_eq!(said(PageId::ExperimentalFeatures), "All off");
        // The proxy conversation alone does nothing.
        config.write_json(keys::EXPERIMENTAL_FEATURES, json!({ "saved_phrases": true, "talk_ai_proxy": true })).unwrap();
        assert_eq!(said(PageId::ExperimentalFeatures), "1 on");
        config.write_json(keys::EXPERIMENTAL_FEATURES, json!({ "saved_phrases": true, "talk_ai_conversation": true, "talk_ai_proxy": true })).unwrap();
        assert_eq!(said(PageId::ExperimentalFeatures), "3 on");

        assert_eq!(said(PageId::Device), "Automatic device");
        config.write(keys::AUTO_SPEAKER_SELECT, false).unwrap();
        assert_eq!(said(PageId::Device), "Automatic device, No device selected");
        assert_eq!(said(PageId::Rvc), "No model selected");
        assert_eq!(said(PageId::AboutVrct), "1.2.3");
        assert_eq!((said(PageId::Vr), said(PageId::SavedPhrases)), ("Display off".into(), "0 of 8 written".into()));
        config.write(keys::OVERLAY_LARGE_LOG, true).unwrap();
        assert_eq!(said(PageId::Vr), "VR only");
    }

    #[test]
    fn what_waits_for_the_user_is_marked_and_said() {
        let _language = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let news = MenuNews { update: Some("9.9.9".into()), usage_data_unanswered: true, ..MenuNews::default() };
        let marked: Vec<(PageId, String)> =
            PageId::all().map(|page| (page, summary(page, &config, &news))).filter(|(_, said)| said.attention).map(|(page, said)| (page, said.words)).collect();
        assert_eq!(marked, [
            (PageId::Updater, "9.9.9 is out".to_owned()),
            (PageId::AdvancedSettings, "Conversation log off, usage data unanswered".to_owned()),
        ]);
    }
}
