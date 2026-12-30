//! Mount the preview page directly in the frame. The normal menu and deep-link
//! exclusions are exercised in astarot-ui's settings_frame and ime_and_config.
mod support;

use astarot_core::config::keys;
use astarot_ui::core_link::talk_ai::{Consent, Phase};
use astarot_ui::settings_frame::PageId;
use cpui::{Key, accesskit::Role};
use std::sync::Arc;
use support::Run;
#[path = "support/talk_page.rs"]
mod talk_page;
use talk_page::mount;

struct Headset;

impl astarot_audio_routing::platform::AudioPlatform for Headset {
    fn default_playback(&self) -> Option<String> { Some("Speakers".into()) }
    fn local_playback(&self) -> Vec<String> { vec!["Speakers".into()] }
    fn backend(&self, _: Arc<dyn astarot_audio_routing::report::Reporter>) -> Arc<dyn astarot_audio_routing::manager::DeviceBackend> {
        Arc::new(support::TwoOfEach)
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<astarot_audio_routing::graph::OutputOption>> { Ok(Vec::new()) }
    fn cables(&self) -> Option<Arc<dyn astarot_audio_routing::virtual_mic::CableDevices>> { None }
}

#[test]
fn missing_manual_microphone_blocks_review_even_with_a_default() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        services.audio = Arc::new(Headset);
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        settings["AUTO_MIC_SELECT"] = false.into();
        settings["SELECTED_MIC_HOST"] = support::AUDIO_SYSTEM.into();
        settings["SELECTED_MIC_DEVICE_ID"] = "mic:Windows WASAPI:gone".into();
        settings["SELECTED_MIC_DEVICE"] = "Mic A".into();
    });
    let mut stage = mount(&run, 720.);
    stage.frames_until("why the microphone cannot start", |s| s.says("The selected microphone is unavailable"));
    assert!(stage.find(Role::Button, "Open Device settings").is_some(), "offers a direct path to Device selection");
    assert!(stage.node(Role::Button, "Start conversation").is_disabled());
    assert!(stage.find(Role::Button, "Agree and start").is_none());
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn changing_partner_clears_the_voice_and_never_starts_a_session() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_on(astarot_core::config::Platform::Linux, |_, _| {});
    let mut stage = mount(&run, 900.);
    let config = run.link.backend().core().config();
    stage.click(Role::TextInput, "AI voice name");
    stage.type_text("echo");
    stage.key(Key::Enter);
    stage.frames_until("saved voice", |_| config.read(keys::TALK_AI_VOICE) == "echo");
    stage.tab_to(Role::ComboBox, "AI service");
    stage.key(Key::Down);
    stage.frames_until("local partner", |s| {
        config.read(keys::TALK_AI_PROVIDER) == "vllm_omni"
            && s.node(Role::TextInput, "AI voice name").value().unwrap_or_default().is_empty()
    });
    assert_eq!(config.read(keys::TALK_AI_VOICE), "");
    assert!(stage.find(Role::ComboBox, "Screen to show").is_none());
    stage.click(Role::Switch, "Allow screen sharing with this server");
    stage.frames_until("image support", |s| s.find(Role::ComboBox, "Screen to show").is_some());
    stage.tab_to(Role::ComboBox, "AI service");
    stage.key(Key::Down);
    stage.frames_until("Gemini", |_| config.read(keys::TALK_AI_PROVIDER) == "gemini");
    stage.click(Role::TextInput, "Gemini Live model");
    stage.type_text("models/test-live");
    stage.key(Key::Enter);
    stage.frames_until("model", |_| config.read(keys::TALK_AI_GEMINI_MODEL) == "models/test-live");
    for name in
        ["Conversation use", "Screen to show", "Time between screenshots", "Screenshot size", "Image detail for OpenAI Realtime"]
    {
        stage.tab_to(Role::ComboBox, name);
        stage.key(Key::Down);
    }
    assert!(stage.says("Stream"));
    assert!(stage.says("Headset view"));
    stage.frames_until("image options", |_| {
        config.read(keys::TALK_AI_SCREEN_INTERVAL_MS) == 2000
            && config.read(keys::TALK_AI_SCREEN_LONG_EDGE) == 1536
            && config.read(keys::TALK_AI_SCREEN_DETAIL) == "low"
    });
    assert!(!run.received().iter().any(|e| e.contains("check_talk_ai")
        || matches!(e.as_str(), "/set/enable/talk_ai" | "/set/enable/talk_ai_screen" | "/set/enable/talk_ai_audio")));
}

#[test]
fn an_unsaved_or_refused_address_never_checks_the_old_server() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    stage.click(Role::TextInput, "Server address");
    stage.type_text("?");
    assert!(stage.node(Role::Button, "Check connection").is_disabled());
    stage.click(Role::Button, "Check connection");
    stage.key(Key::Enter);
    stage.frames_until("refused address", |s| s.says("The Talk AI setting was not accepted"));
    assert!(stage.node(Role::Button, "Check connection").is_disabled());
    assert!(!run.received().iter().any(|e| e.contains("check_talk_ai")));
    assert_eq!(run.read("talk_ai_local_url"), "ws://127.0.0.1:8000/v1/realtime");
    stage.click(Role::TextInput, "Server address");
    stage.key(Key::Escape);
    assert!(!stage.node(Role::Button, "Check connection").is_disabled());
}

#[test]
fn keys_are_separate_masked_and_removed_without_echo() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    for (label, id) in [("OpenAI API key", "talk_ai_auth_key"), ("Gemini API key", "talk_ai_gemini_auth_key")] {
        let remove = format!("{label}: Remove key");
        stage.frames_until("key status", |s| !s.node(Role::PasswordInput, label).is_disabled());
        stage.click(Role::PasswordInput, label);
        stage.type_text("synthetic-entry");
        assert!(!stage.says("synthetic-entry"));
        stage.key(Key::Enter);
        stage.frames_until("key saved", |s| s.find(Role::Button, &remove).is_some());
        assert_eq!(run.read(id)["configured"], true);
        assert!(!stage.says("synthetic-entry"));
        stage.click(Role::PasswordInput, label);
        stage.key(Key::Enter);
        assert_eq!(run.read(id)["configured"], true);
        stage.click(Role::Button, &remove);
        assert_eq!(run.read(id)["configured"], true);
        stage.click(Role::Button, &format!("{label}: Cancel"));
        assert_eq!(run.read(id)["configured"], true);
        stage.click(Role::Button, &remove);
        stage.click(Role::Button, &format!("{label}: Confirm deletion"));
        stage.frames_until("key removed", |s| s.find(Role::Button, &remove).is_none());
        assert_eq!(run.read(id)["configured"], false);
        stage.frames_until("the keyboard is on the field of the key", |s| s.focused() == Some((Role::PasswordInput, label.to_owned())));
    }
}

#[test]
fn waiting_for_the_band_locks_the_page_and_drops_an_uncommitted_edit() {
    let _language = astarot_i18n::testing::use_language("ja");
    // This host has no band. Even a confirmed start must stay local.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let run = Run::start_with(|settings, _| {
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        settings["TALK_AI_LOCAL_URL"] = address.clone().into();
        settings["TALK_AI_LOCAL_VISION"] = true.into();
    });
    let mut stage = mount(&run, 600.);
    stage.tab_to(Role::TextInput, "AIの声の名前");
    stage.type_text("echo");
    assert!(run.link.start_talk_ai(Consent::Audio { provider: "vllm_omni", destination: &address }));
    assert_eq!(run.link.talk_ai().phase, Phase::Starting);
    stage.key(Key::Enter);
    for role in [Role::ComboBox, Role::TextInput, Role::PasswordInput, Role::MultilineTextInput, Role::Switch] {
        for name in stage.labels(role).into_iter().filter(|name| name != "設定を検索") {
            assert!(stage.node(role, &name).is_disabled(), "{role:?} {name}");
        }
    }
    assert!(stage.node(Role::Button, "接続確認").is_disabled());
    assert_eq!(run.read("talk_ai_voice"), "");
    assert!(stage.find(Role::Button, "対話を始める").is_none());
    assert!(stage.says("との対話を始めています"));
    stage.click(Role::Button, "対話を終える");
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    assert!(!run.received().iter().any(|name| name == "/set/enable/talk_ai"));
    drop(listener);
}

#[test]
fn only_a_press_checks_the_saved_address_and_editing_discards_its_answer() {
    let _language = astarot_i18n::testing::use_language("en");
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let run = Run::start_with(|settings, _| settings["TALK_AI_LOCAL_URL"] = address.into());
    let mut stage = mount(&run, 900.);
    assert!(stage.says("Address set (not checked)"));
    stage.click(Role::Button, "Check connection");
    assert!(stage.node(Role::Button, "Check connection").is_disabled());
    stage.click(Role::TextInput, "Server address");
    stage.type_text("?");
    drop(listener);
    assert_eq!(run.received().iter().filter(|e| e.as_str() == "/run/check_talk_ai_local_server").count(), 1);
    stage.key(Key::Escape);
    assert!(stage.says("Address set (not checked)"));
    assert!(!stage.says("No answer"));
}

#[test]
fn instructions_count_unicode_characters_and_save_on_leaving_the_field() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    let name = "Instructions for the AI (up to 1,000 characters)";
    stage.click(Role::MultilineTextInput, name);
    stage.type_text(&"あ".repeat(1001));
    stage.key(Key::Tab);
    assert!(stage.says("Shorten them"));
    assert_eq!(run.read("talk_ai_instructions"), "");
    stage.click(Role::MultilineTextInput, name);
    stage.key(Key::End);
    stage.key(Key::Backspace);
    stage.key(Key::Tab);
    stage.frames_until("1000 characters saved", |_| {
        run.link.backend().core().config().read(keys::TALK_AI_INSTRUCTIONS).chars().count() == 1000
    });
}

#[test]
fn review_cancel_and_consent_wait_for_a_painted_band() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        services.audio = Arc::new(Headset);
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
    });
    let mut stage = mount(&run, 720.);
    stage.tab_to(Role::Button, "Start conversation");
    stage.key(Key::Enter);
    stage.frames_until("review", |s| s.find(Role::Button, "Agree and start").is_some());
    assert!(stage.says("Game"));
    assert!(stage.says("Microphone") && stage.says("Mic A"));
    assert!(stage.focused().is_some_and(|(role, name)| role == Role::Button && name == "Cancel"));
    stage.click(Role::Button, "Cancel");
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    stage.click(Role::Button, "Start conversation");
    stage.frames_until("second review", |s| s.find(Role::Button, "Agree and start").is_some());
    stage.click(Role::Button, "Agree and start");
    stage.frames_until("microphone checked", |_| run.link.talk_ai().phase == Phase::Starting);
    assert_eq!(run.link.talk_ai().phase, Phase::Starting);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn changing_the_address_while_reviewing_revokes_the_confirmation() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        services.audio = Arc::new(Headset);
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
    });
    let mut stage = mount(&run, 720.);
    stage.click(Role::Button, "Start conversation");
    stage.frames_until("review", |s| s.find(Role::Button, "Agree and start").is_some());
    assert!(stage.says("Microphone") && stage.says("Mic A"));
    run.link.backend().core().config().write(keys::TALK_AI_LOCAL_URL, "ws://127.0.0.1:19347/v1/realtime".to_owned()).unwrap();
    stage.frames_until("revoked", |s| s.find(Role::Button, "Agree and start").is_none());
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn sharing_depends_on_the_selected_devices_for_each_use() {
    use astarot_audio_routing::{Result, graph::OutputOption, manager::DeviceBackend, platform::AudioPlatform,
        report::Reporter, virtual_mic::CableDevices};
    struct WithCable;
    impl AudioPlatform for WithCable {
        fn default_playback(&self) -> Option<String> { Some("Speakers".into()) }
        fn local_playback(&self) -> Vec<String> { vec!["Speakers".into()] }
        fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
            Arc::new(support::TwoOfEach)
        }
        fn outputs(&self, _: &[String]) -> Result<Vec<OutputOption>> {
            Ok(["Speakers", "vrct.managed.mix", "vrct.managed.tts", "VB-Audio-Virtual-Cable", "Unidentified", "CABLE Input (VB-Audio Virtual Cable)", "astarot.managed.tts"].map(|id| OutputOption {
                id: id.into(), label: id.into(),
            }).to_vec())
        }
        fn cables(&self) -> Option<Arc<dyn CableDevices>> { None }
    }
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        services.audio = Arc::new(WithCable);
    });
    let mut stage = mount(&run, 720.);
    let agree = "Agree and start";
    let share = "Allow others to hear answers through these outputs";
    for (down, device) in [(0, "Game output"), (1, "Stream output"), (2, "Game output")] {
        stage.tab_to(Role::ComboBox, "Conversation use");
        for _ in 0..down { stage.key(Key::Down); }
        stage.frames_until("devices", |s| !s.node(Role::ComboBox, device).is_disabled());
        stage.tab_to(Role::ComboBox, device);
        stage.key(Key::Down);
        stage.click(Role::Button, "Start conversation");
        stage.frames_until("checked devices", |s| s.find(Role::Button, agree).is_some());
        assert!(stage.find(Role::Button, share).is_none());
        assert!(stage.find(Role::Button, agree).is_some());
        for shared in ["vrct.managed.mix", "vrct.managed.tts", "VB-Audio-Virtual-Cable", "Unidentified", "CABLE Input (VB-Audio Virtual Cable)"] {
            stage.key(Key::Escape);
            assert!(stage.find(Role::Button, agree).is_none());
            stage.tab_to(Role::ComboBox, device);
            stage.key(Key::Down);
            assert!(stage.find(Role::Button, agree).is_none());
            stage.click(Role::Button, "Start conversation");
            stage.frames_until("checked devices", |s| s.find(Role::Button, share).is_some());
            assert!(stage.says(&format!("Others may hear answers · {shared}")));
            assert!(stage.find(Role::Button, agree).is_none());
            stage.tab_to(Role::Button, share);
            assert!(stage.says("Step 1 of 2"));
            let before = stage.node(Role::Button, share).bounds().unwrap();
            stage.key(Key::Enter);
            assert!(stage.says("Step 2 of 2"));
            let after = stage.node(Role::Button, agree).bounds().unwrap();
            assert!(before.y1 <= after.y0, "sharing and starting must have separate targets");
            stage.key(Key::Enter);
            stage.key(Key::Enter);
            assert!(stage.find(Role::Button, agree).is_some());
            assert!(stage.node(Role::Button, share).is_disabled());
            assert_eq!(run.link.talk_ai().phase, Phase::Idle);
        }
        stage.key(Key::Escape);
        assert!(stage.find(Role::Button, agree).is_none());
        stage.tab_to(Role::ComboBox, device);
        stage.key(Key::Down);
        assert!(stage.find(Role::Button, agree).is_none());
        assert!(stage.says("Others may hear answers · astarot.managed.tts"));
        stage.click(Role::Button, "Start conversation");
        stage.frames_until("checked devices", |s| s.find(Role::Button, share).is_some());
        assert!(stage.find(Role::Button, agree).is_none());
        stage.click(Role::Button, share);
        stage.click(Role::Button, share);
        assert!(stage.find(Role::Button, agree).is_some());
        assert_eq!(run.link.talk_ai().phase, Phase::Idle);
        if down == 2 {
            stage.key(Key::Escape);
            assert!(stage.find(Role::Button, agree).is_none());
            stage.tab_to(Role::ComboBox, "Stream output");
            stage.key(Key::Down);
            assert!(stage.find(Role::Button, agree).is_none());
            stage.click(Role::Button, "Start conversation");
            stage.frames_until("checked devices", |s| s.find(Role::Button, share).is_some());
            stage.click(Role::Button, share);
            stage.click(Role::Button, agree);
            stage.frames_until("microphone checked", |_| run.link.talk_ai().phase == Phase::Starting);
        } else {
            stage.click(Role::Button, "Cancel");
            assert!(stage.says("Game"));
        }
    }
    assert_eq!(run.link.talk_ai().phase, Phase::Starting);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

// CT-16 (docs/spec/contracts.md): neither the settings, their readiness nor moving between pages starts a session.
#[test]
fn proxy_settings_preserve_the_switch_and_never_start_from_readiness_or_navigation() {
    use astarot_i18n::keys::{cpui::settings::talk_ai as labels, talk_ai::proxy as p};
    let _language = astarot_i18n::testing::use_language("ja");
    let run = Run::start_with(|settings, _| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({"talk_ai_proxy": true});
        settings["TALK_AI_PROXY_OPTIONS"] = serde_json::json!({"per_minute": 4, "auto_stop_minutes": 0});
    });
    let mut stage = mount(&run, 720.);
    let config = run.link.backend().core().config();
    stage.frames_until("missing names", |s| s.says(&p::missing::TALK_PROXY_NAMES_REQUIRED.to_string()));
    assert!(!run.received().iter().any(|e| e.ends_with("talk_ai_proxy_transcript")));
    stage.click(Role::Button, &p::transcript::SHOW.to_string());
    stage.frames_until("empty transcript", |s| s.says(&p::transcript::EMPTY.to_string()));
    assert!(stage.node(Role::Button, &p::transcript::COPY.to_string()).is_disabled());
    assert!(stage.node(Role::Button, &p::transcript::CLEAR.to_string()).is_disabled());
    assert!(stage.clipboard.is_none());
    assert!(!run.received().iter().any(|e| e.ends_with("talk_ai_proxy_clear_transcript")));
    stage.click(Role::Button, &p::transcript::HIDE.to_string());
    stage.frames(2);
    assert!(stage.find(Role::Button, &p::transcript::CLEAR.to_string()).is_none());
    assert!(stage.node(Role::Button, &p::START.to_string()).is_disabled());
    stage.click(Role::TextInput, &p::names::LABEL.to_string());
    stage.type_text("Mio、 Mio2");
    stage.key(Key::Enter);
    stage.frames_until("two names", |_| config.read(keys::TALK_AI_PROXY_NAMES) == ["Mio", "Mio2"]);
    stage.tab_to(Role::ComboBox, &p::backend::LABEL.to_string());
    stage.key(Key::Down);
    stage.frames_until("local server", |s| s.find(Role::TextInput, &p::local_url::LABEL.to_string()).is_some());
    stage.click(Role::TextInput, &p::model::LABEL.to_string());
    stage.type_text("local:1");
    stage.key(Key::Enter);
    stage.frames_until("saved model", |_| config.read(keys::TALK_AI_PROXY_MODEL) == "local:1");
    let model = p::model::LABEL.to_string();
    let error = p::model::errors::TALK_SETTINGS_INVALID.to_string();
    stage.frames_until("model editable", |s| !s.node(Role::TextInput, &model).is_disabled());
    stage.click(Role::TextInput, &model);
    stage.key(Key::End);
    stage.type_text(" invalid");
    stage.key(Key::Enter);
    stage.frames_until("invalid model", |s| s.says(&error));
    assert_eq!(config.read(keys::TALK_AI_PROXY_MODEL), "local:1");
    assert_eq!(stage.node(Role::TextInput, &model).value(), Some("local:1 invalid"));
    stage.click(Role::TextInput, &model);
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, &model).value(), Some("local:1"));
    assert!(!stage.says(&error));
    let url = p::local_url::LABEL.to_string();
    let url_error = p::local_url::errors::TALK_SETTINGS_INVALID.to_string();
    stage.click(Role::TextInput, &url);
    stage.key(Key::End);
    stage.type_text("?");
    stage.key(Key::Enter);
    stage.frames_until("invalid local URL", |s| s.says(&url_error));
    stage.click(Role::TextInput, &url);
    stage.key(Key::End);
    stage.key(Key::Backspace);
    stage.key(Key::Enter);
    assert!(!stage.says(&url_error));
    assert_eq!(stage.node(Role::TextInput, &url).value(), Some(config.read(keys::TALK_AI_PROXY_LOCAL_URL).as_str()));
    stage.click(Role::Switch, &p::chatbox::LABEL.to_string());
    stage.frames_until("chatbox", |_| config.read(keys::TALK_AI_PROXY_OPTIONS).chatbox);
    let options = config.read(keys::TALK_AI_PROXY_OPTIONS);
    assert_eq!((options.per_minute, options.auto_stop_minutes), (4, 0));
    stage.frames_until("listening required", |s| s.says(&p::missing::TALK_PROXY_LISTENING_REQUIRED.to_string()));
    for (action, target) in [(labels::PROXY_LISTENING, PageId::Transcription), (labels::PROXY_SPEECH, PageId::Tts)] {
        stage.tab_to(Role::Button, &action.to_string());
        stage.key(Key::Enter);
        assert_eq!(stage.app.open.take(), Some(target));
    }
    stage.click(Role::Button, &labels::PROXY_LISTENING.to_string());
    assert_eq!(stage.app.open.take(), Some(PageId::Transcription));
    assert!(run.link.start_talk_ai(Consent::Audio { provider: "openai", destination: "test" }));
    stage.frames(3);
    assert!(stage.says(&p::OTHER_OPEN.to_string()));
    assert!(stage.find(Role::Button, &p::START.to_string()).is_none());
    assert!(run.link.stop_talk_ai());
    assert_eq!(config.read_json(keys::EXPERIMENTAL_FEATURES)["talk_ai_proxy"], true);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/") || e.ends_with("/set/data/talk_ai_proxy_notice_ack")));
}

#[test]
fn leaving_before_the_band_cancels_both_kinds_of_start_without_sending() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    for consent in [
        Consent::Proxy { backend: "local", destination: "http://localhost/v1", virtual_mic_ack: true },
        Consent::Audio { provider: "openai", destination: "test" },
    ] {
        stage.frames(2);
        assert!(run.link.start_talk_ai(consent));
        assert_eq!(run.link.talk_ai().phase, Phase::Starting);
        stage.app.page.left(Some(&run.link));
        assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    }
    assert!(!run.received().iter().any(|e| e.starts_with("/set/") && e.contains("talk_ai")));
}

#[test]
fn restoring_a_saved_voice_clears_the_refusal_without_another_write() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        services.audio = Arc::new(Headset);
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        settings["TALK_AI_VOICE"] = "echo".into();
    });
    let mut stage = mount(&run, 900.);
    let error = astarot_i18n::keys::talk_ai::voice::errors::TALK_SETTINGS_INVALID.to_string();
    stage.click(Role::TextInput, "AI voice name");
    stage.key(Key::End);
    stage.type_text("?");
    assert!(stage.says("Save or undo your changes"));
    stage.key(Key::Enter);
    stage.frames_until("voice refused", |s| s.says(&error));
    assert!(stage.says("Check “AI voice name” before starting"));
    assert!(stage.node(Role::Button, "Start conversation").is_disabled());
    stage.click(Role::TextInput, "AI voice name");
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, "AI voice name").value(), Some("echo"));
    assert!(!stage.says(&error));
    assert!(!stage.node(Role::Button, "Start conversation").is_disabled());
    assert_eq!(run.received().iter().filter(|e| e.as_str() == "/set/data/talk_ai_voice").count(), 1);
}

#[test]
fn choosing_an_avatar_saves_only_the_file_and_keeps_conversation_off() {
    use astarot_platform::{DialogOutcome, DialogService, MAIN_WINDOW_SCOPE};
    use astarot_i18n::keys::talk_ai::avatar::{corner,enable,model,size};
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    let config = run.link.backend().core().config();
    stage.tab_to(Role::Button, &model::CHOOSE.to_string());
    stage.key(Key::Enter);
    let (key, request) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
    assert_eq!(request.filters[0].extensions, ["vrm"]);
    assert!(run.link.start_talk_ai(Consent::Audio { provider: "openai", destination: "test" }));
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec!["partner.vrm".into()]));
    stage.frames(3);
    assert!(config.read(keys::TALK_AI_AVATAR_MODEL).is_empty());
    assert!(run.link.stop_talk_ai());
    stage.frames_until("save VRM", |_| config.read(keys::TALK_AI_AVATAR_MODEL) == "partner.vrm");
    assert!(!config.read(keys::TALK_AI_AVATAR_OVERLAY));
    stage.click(Role::Switch, &enable::LABEL.to_string());
    stage.frames_until("enable avatar", |_| config.read(keys::TALK_AI_AVATAR_OVERLAY));
    stage.tab_to(Role::ComboBox, &corner::LABEL.to_string());
    stage.key(Key::Down);
    stage.frames_until("left", |_| config.read(keys::TALK_AI_AVATAR_CORNER) == "bottom_left");
    stage.tab_to(Role::ComboBox, &size::LABEL.to_string());
    stage.key(Key::Down);
    stage.frames_until("large", |_| config.read(keys::TALK_AI_AVATAR_SIZE) == 60);
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
}

// CT-17: a click on an old confirmation cannot authorize a replacement, even by the same name.
#[test]
fn system_output_is_read_on_review_and_again_on_agreement() {
    use astarot_audio_routing::{Code, Error, Result, graph, manager::DeviceBackend, platform::AudioPlatform,
        report::Reporter, virtual_mic::CableDevices};
    use serde_json::json;
    use std::sync::Mutex;

    struct Outputs(Mutex<Option<graph::Graph>>);
    impl AudioPlatform for Outputs {
        fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
            Arc::new(support::TwoOfEach)
        }
        fn outputs(&self, _: &[String]) -> Result<Vec<graph::OutputOption>> { Ok(Vec::new()) }
        fn cables(&self) -> Option<Arc<dyn CableDevices>> { None }
        fn talk_graph(&self) -> Result<Option<Arc<graph::Graph>>> {
            self.0.lock().unwrap().clone().map(|data| Some(Arc::new(data))).ok_or(Error::new(Code::PipewireUnavailable))
        }
    }
    let snapshot = |name: &str, serial: u64| Some(vec![
        json!({"type":graph::CORE,"info":{"cookie":42}}),
        json!({"type":graph::METADATA,"props":{"metadata.name":"default"},
            "metadata":[{"subject":0,"key":"default.audio.sink","value":{"name":name}}]}),
        json!({"type":graph::NODE,"info":{"props":{"node.name":"First","media.class":"Audio/Sink","object.serial":1}}}),
        json!({"type":graph::NODE,"info":{"props":{"node.name":"Second","media.class":"Audio/Sink","object.serial":serial}}}),
    ]);
    let _language = astarot_i18n::testing::use_language("en");
    // Remove the selected node while leaving the system default intact,
    // then remove the default while leaving the other node intact.
    for explicit in [true, false] {
        let outputs = Arc::new(Outputs(Mutex::new(snapshot("Second", 2))));
        let run = Run::start_on(astarot_core::config::Platform::Linux, |settings, services| {
            settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
            services.audio = outputs.clone();
        });
        let mut stage = mount(&run, 720.);
        let start = "Start conversation";
        stage.frames_until("outputs", |s| !s.node(Role::Button, start).is_disabled());
        if explicit {
            stage.tab_to(Role::ComboBox, "Game output");
            stage.key(Key::Down);
        }
        stage.click(Role::Button, start);
        let share = "Allow others to hear answers through these outputs";
        stage.frames_until("review", |s| s.find(Role::Button, share).is_some());
        stage.click(Role::Button, share);
        outputs.0.lock().unwrap().as_mut().unwrap().remove(if explicit { 2 } else { 3 });
        stage.click(Role::Button, "Agree and start");
        stage.frames_until("missing output", |s| s.find(Role::Button, start).is_some());
        assert_eq!(stage.says("selected for “Game output”"), explicit);
        assert_eq!(stage.says("system output is unavailable"), !explicit);
        assert!(stage.node(Role::Button, start).is_disabled());
        stage.click(Role::Button, start);
        stage.click(Role::Button, start);
        assert_eq!(run.link.talk_ai().phase, Phase::Idle);
        assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
    }
    let outputs = Arc::new(Outputs(Mutex::new(snapshot("First", 2))));
    let run = Run::start_on(astarot_core::config::Platform::Linux, |settings, services| {
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        services.audio = outputs.clone();
    });
    let mut stage = mount(&run, 900.);
    let start = "Start conversation";
    let share = "Allow others to hear answers through these outputs";
    let agree = "Agree and start";
    stage.frames_until("initial outputs", |s| !s.node(Role::Button, start).is_disabled());
    // Hold the device read across repeated clicks. A reply arriving after
    // cancellation must not re-open the review or start the conversation.
    for final_check in [false, true] {
        if final_check {
            stage.click(Role::Button, start);
            stage.frames_until("sharing", |s| s.find(Role::Button, share).is_some());
            stage.click(Role::Button, share);
        }
        let graph = outputs.0.lock().unwrap();
        let button = if final_check { agree } else { start };
        stage.click(Role::Button, button);
        assert!(stage.says("Checking output devices"));
        assert!(stage.node(Role::Button, button).is_disabled());
        stage.click(Role::Button, button);
        stage.click(Role::Button, "Cancel");
        drop(graph);
        stage.frames_until("cancelled", |s| s.find(Role::Button, start).is_some_and(|n| !n.is_disabled()));
        assert!(stage.find(Role::Button, agree).is_none());
        assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    }
    *outputs.0.lock().unwrap() = snapshot("Second", 2);
    stage.click(Role::Button, start);
    stage.frames_until("new default", |s| s.says("Game · Others may hear answers · Second"));
    for change in [snapshot("Second", 3), snapshot("First", 3), None] {
        stage.click(Role::Button, share);
        *outputs.0.lock().unwrap() = change;
        stage.click(Role::Button, agree);
        stage.frames_until("old approval cleared", |s| s.find(Role::Button, agree).is_none());
        assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    }
    assert!(stage.says("Could not check the output devices"));
    assert!(stage.node(Role::Button, start).is_disabled());
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn windows_explains_why_screen_choices_are_unavailable_before_start() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_on(astarot_core::config::Platform::Windows, |settings, _| {
        settings["TALK_AI_LOCAL_VISION"] = true.into();
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
    });
    let mut stage = mount(&run, 600.);
    let vision = "Allow screen sharing with this server";
    assert!(stage.node(Role::Switch, vision).is_disabled());
    assert!(stage.says("Screen sharing is unavailable on Windows because"));
    stage.click(Role::Switch, vision);
    assert!(stage.find(Role::ComboBox, "Screen to show").is_none());
    assert!(stage.find(Role::Button, "Start screen sharing").is_none());
    assert!(run.link.backend().core().config().read(keys::TALK_AI_LOCAL_VISION));
    assert!(!run.received().iter().any(|e| e.starts_with("/set/") && e.contains("talk_ai")));
}

#[test]
fn missing_keys_model_and_blank_address_explain_the_disabled_start() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|_, services| services.audio = Arc::new(Headset));
    let mut stage = mount(&run, 720.);
    let start = "Start conversation";
    stage.frames_until("missing key", |s| s.says("OpenAI Realtime needs an API key"));
    assert!(stage.node(Role::Button, start).is_disabled());
    stage.tab_to(Role::ComboBox, "AI service");
    stage.key(Key::Down);
    stage.frames_until("local server", |s| !s.node(Role::Button, start).is_disabled());
    stage.click(Role::TextInput, "Server address");
    stage.key(Key::End);
    for _ in "ws://127.0.0.1:8000/v1/realtime".chars() {
        stage.ctx.input.keys.push(Key::Backspace);
    }
    stage.frames(3);
    assert!(stage.says("Enter a server address before starting"));
    assert!(stage.node(Role::Button, start).is_disabled());
    stage.key(Key::Escape);
    stage.tab_to(Role::ComboBox, "AI service");
    stage.key(Key::Down);
    stage.frames_until("missing Gemini key", |s| s.says("Gemini Live needs a Gemini API key"));
    stage.click(Role::PasswordInput, "Gemini API key");
    stage.type_text("synthetic-entry");
    assert!(stage.says("Press Enter to save API keys"));
    stage.key(Key::Enter);
    stage.frames_until("missing model", |s| s.says("Gemini Live needs a model name"));
    assert!(stage.node(Role::Button, start).is_disabled());
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn chatgpt_plan_requires_consent_before_sign_in_and_blocks_start_until_signed_in() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        settings["TALK_AI_PROVIDER"] = "chatgpt_plan".into();
        services.audio = Arc::new(Headset);
    });
    let mut stage = mount(&run, 720.);
    stage.frames_until("signed out", |s| {
        s.says("Sign in with ChatGPT before starting a ChatGPT Plan conversation.")
    });
    assert!(stage.node(Role::Button, "Start conversation").is_disabled());
    assert!(stage.node(Role::Button, "Sign in with ChatGPT").is_disabled());
    assert!(stage.node(Role::Button, "Sign out").is_disabled());

    stage.click(Role::CheckBox, "Allow ChatGPT Plan in Talk AI");
    stage.frames_until("sign in enabled", |s| !s.node(Role::Button, "Sign in with ChatGPT").is_disabled());
    assert!(stage.node(Role::Button, "Start conversation").is_disabled());
    assert!(stage.find(Role::ComboBox, "Time between screenshots").is_none());

    stage.click(Role::Button, "ChatGPT usage settings");
    assert_eq!(stage.app.urls.opened(), vec!["https://chatgpt.com/settings/usage"]);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn codex_selection_requires_opt_in_and_reviews_the_saved_folder_without_starting() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        settings["TALK_AI_PROVIDER"] = "chatgpt_plan".into();
        services.audio = Arc::new(Headset);
        services.talk_ai.codex_spawn = Arc::new(|| panic!("choosing Codex must not run it"));
    });
    let config = run.link.backend().core().config();
    let mut stage = mount(&run, 870.);
    assert!(!stage.says("codex login"));
    config.write_json(keys::EXPERIMENTAL_FEATURES, serde_json::json!({"talk_ai_codex":true})).unwrap();
    stage.frames_until("updated catalog", |s| s.find(Role::ComboBox, "AI service").is_some());
    stage.tab_to(Role::ComboBox, "AI service");
    stage.key(Key::Down);
    stage.frames_until("Codex selected", |s| config.read(keys::TALK_AI_PROVIDER) == "codex" && s.says("codex login"));
    assert!(!config.read(keys::TALK_AI_CODEX_CONSENT));
    assert!(stage.node(Role::Button, "Start conversation").is_disabled());
    stage.click(Role::Button, "Copy Codex sign-in command");
    assert_eq!(stage.clipboard.as_deref(), Some("codex login"));
    assert!(stage.app.urls.opened().is_empty());
    stage.click(Role::CheckBox, "Allow Talk AI to send tasks to Codex");
    stage.frames_until("consent saved", |_| config.read(keys::TALK_AI_CODEX_CONSENT));
    assert!(stage.node(Role::Button, "Start conversation").is_disabled());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().to_str().unwrap();
    stage.click(Role::TextInput, "Working folder");
    stage.type_text(folder);
    stage.key(Key::Enter);
    stage.frames_until("folder saved", |s| config.read(keys::TALK_AI_CODEX_WORKDIR) == folder
        && !s.node(Role::Button, "Start conversation").is_disabled());
    stage.click(Role::Button, "Start conversation");
    stage.frames_until("review", |s| s.find(Role::Button, "Agree and start").is_some());
    assert!(stage.says(folder) && stage.says("Read only") && stage.says("Send each task manually"));
    stage.click(Role::Button, "Cancel");
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    config.write_json(keys::EXPERIMENTAL_FEATURES, serde_json::json!({"talk_ai_codex":false})).unwrap();
    stage.frames(4);
    assert!(stage.says("turn on both Talk AI and Codex Talk AI"));
    assert!(stage.find(Role::TextInput, "Working folder").is_none());
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai") || e.ends_with("_sign_in")));
}
