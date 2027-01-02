//! The pages of the settings against a running core: a row's change reaches the core and is
//! saved, a refusal is said in words, and a page asks nothing that its settings rule out.
//!
//! The core runs in-process with stand-ins (`support`): no audio device, no screen to read, a
//! fake VR, and settings that send nothing to a VRChat that may run on this PC.

mod support;

use std::sync::Arc;
use std::time::Instant;

use astarot_core::config::{Config, keys};
use astarot_core::controller::messages::plan::node_values::{NodeValue, Saved};
use astarot_platform::{DialogOutcome, DialogService, MAIN_WINDOW_SCOPE, QueuedDialogs, RecordingUrlOpener, UpdateChannel, UpdateCheckResult, UpdateMode, UpdateService};
use astarot_ui::about_page::AboutPage;
use astarot_ui::advanced_page::AdvancedPage;
use astarot_ui::appearance_page::AppearancePage;
use astarot_ui::captions_page::CaptionsPage;
use astarot_ui::device_page::{DevicePage, Source};
use astarot_ui::experimental_page::{ExperimentalPage, feature_row_id};
use astarot_ui::hotkeys_page::HotkeysPage;
use astarot_ui::language_settings::LanguageSettings;
use astarot_ui::ocr_page::OcrPage;
use astarot_ui::plugins_page::PluginsPage;
use astarot_ui::resources_page::ResourcesPage;
use astarot_ui::rvc_page::RvcPage;
use astarot_ui::saved_phrases_page::SavedPhrasesPage;
use astarot_ui::talk_ai_page::TalkAiPage;
use astarot_ui::transcription_page::TranscriptionPage;
use astarot_ui::translation_page::{Server, TranslationPage};
use astarot_ui::tts_page::TtsPage;
use astarot_ui::updater_page::{UpdateStatus, UpdaterPage};
use astarot_ui::core_link::CoreLink;
use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
use astarot_ui::vrchat_page::{Presence, VrchatPage};
use cpui::accesskit::{Role, Toggled};
use cpui::{App, Key, Ui};
use segal_cpui::SegalTheme;
use support::{Run, Stage, TIMEOUT, eventually};

/// Hosts the frame of the settings over a running core, as the settings window does.
struct Host {
    applied_language: String,
    frame: SettingsFrame,
    link: Arc<CoreLink>,
    theme: SegalTheme,
    vrchat: VrchatPage,
    captions: CaptionsPage,
    /// Whether the desktop captions are on, where the PC can show them, and what their switch
    /// was pressed for, in order: the realtime controller's part in the settings window.
    desktop: Option<bool>,
    desktop_toggles: Vec<bool>,
    updater_page: UpdaterPage,
    updater: Arc<dyn UpdateService>,
    urls: RecordingUrlOpener,
    advanced: AdvancedPage,
    device: DevicePage,
    appearance: AppearancePage,
    /// The families the caption font offers: automatic, and one this PC may or may not have.
    caption_families: Vec<(String, String)>,
    /// The pickers the pages ask for: a test answers them in the user's place.
    dialogs: Arc<QueuedDialogs>,
    hotkeys: HotkeysPage,
    /// The app's global keys: a stand-in that records what it is asked.
    keys: Arc<KeysOnRecord>,
    ocr: OcrPage,
    translation: TranslationPage,
    languages: LanguageSettings,
    transcription: TranscriptionPage,
    tts: TtsPage,
    tts_live_servers: Option<serde_json::Value>,
    rvc: RvcPage,
    saved_phrases: SavedPhrasesPage,
    talk_ai: TalkAiPage,
    resources: ResourcesPage,
    plugins: PluginsPage,
    about: AboutPage,
    experimental: ExperimentalPage,
}

/// A copy of the app that looks for updates and is updated by hand; nothing newer is out.
struct ByHand;

/// [`ByHand`] that records the channels it is asked to look at.
#[derive(Default)]
struct ByHandOnRecord {
    channels: std::sync::Mutex<Vec<UpdateChannel>>,
}

impl UpdateService for ByHandOnRecord {
    fn current_version(&self) -> &str {
        ByHand.current_version()
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, channel: UpdateChannel) -> UpdateCheckResult {
        self.channels.lock().unwrap().push(channel);
        ByHand.check_for_update(channel)
    }
    fn mode(&self) -> UpdateMode {
        ByHand.mode()
    }
    fn install_kind(&self) -> &str {
        "windows_portable"
    }
}

impl UpdateService for ByHand {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        UpdateCheckResult::UpToDate
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Manual
    }
    fn install_kind(&self) -> &str {
        "windows_portable"
    }
}

impl Host {
    fn config(&self) -> &Config {
        self.link.backend().core().config()
    }
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let before = astarot_i18n::language();
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let link = Arc::clone(&self.link);
        let config = link.backend().core().config();
        let cx = FrameContext { theme: &theme, config, core: Some(&link), width, in_scroll: false, absent_sections: &[], kept_pages: &[] };
        self.updater_page.poll(Some(&link), config);
        let mut frame = std::mem::take(&mut self.frame);
        ui.column().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                // As the settings window does: every page that is not shown is told so, also
                // when another page with content is shown.
                let shown = page.id();
                if shown != PageId::Hotkeys && shown != PageId::SavedPhrases {
                    self.hotkeys.left(config, Some(&link), self.keys.as_ref());
                }
                if shown != PageId::SavedPhrases {
                    self.saved_phrases.left(config, Some(&link));
                }
                if shown != PageId::Ocr {
                    self.ocr.left(config, Some(&link));
                }
                if shown != PageId::Appearance {
                    self.appearance.left(config, Some(&link));
                }
                if shown != PageId::Device {
                    self.device.left(config, Some(&link));
                }
                if shown != PageId::AdvancedSettings {
                    self.advanced.left(config, Some(&link));
                }
                if shown != PageId::Vrchat {
                    self.vrchat.left(config, Some(&link));
                }
                if shown != PageId::Translation {
                    self.translation.left(config, Some(&link));
                }
                if shown != PageId::Transcription {
                    self.transcription.left(config, Some(&link));
                }
                if shown != PageId::Tts {
                    self.tts.left(config, Some(&link));
                }
                if shown != PageId::Rvc {
                    self.rvc.left(config, Some(&link));
                }
                if shown != PageId::ExperimentalFeatures {
                    self.experimental.left(config, Some(&link));
                }
                if shown != PageId::TalkAi {
                    self.talk_ai.left(Some(&link));
                }
                if shown != PageId::Resources {
                    self.resources.left();
                }
                match shown {
                PageId::Vrchat => {
                    self.vrchat.poll(&link, config, Instant::now());
                    if let Some(open) = self.vrchat.show(ui, &theme, page, config, Some(&link)) {
                        page_opened(open);
                    }
                }
                PageId::AdvancedSettings => {
                    self.vrchat.left(config, Some(&link));
                    self.advanced.poll(&link, self.dialogs.as_ref(), Instant::now());
                    self.advanced.show_head(ui, &theme, page, config, Some(&link), self.dialogs.as_ref());
                    self.advanced.show_rest(ui, &theme, page, config, Some(&link), &self.urls, self.dialogs.as_ref());
                }
                PageId::Device => {
                    self.device.poll(&link, Instant::now());
                    if let Some(open) = self.device.show(ui, &theme, page, config, Some(&link)) {
                        page_opened(open);
                    }
                }
                PageId::Updater => {
                    self.advanced.left(config, Some(&link));
                    self.vrchat.left(config, Some(&link));
                    self.updater_page.show(ui, &theme, page, config, Some(&link), &self.updater, &self.urls);
                }
                PageId::Vr => {
                    self.vrchat.left(config, Some(&link));
                    let now = Instant::now();
                    self.captions.poll(&link, config, now);
                    self.appearance.poll(&link, true);
                    self.captions.show(ui, &theme, page, config, Some(&link), self.desktop, now, |ui, page| {
                        self.appearance.show_caption_font(ui, &theme, page, config, Some(&link), &self.caption_families);
                    });
                    if let Some(on) = self.captions.take_desktop_toggle() {
                        self.desktop_toggles.push(on);
                        self.desktop = Some(on);
                    }
                }
                PageId::Appearance => {
                    self.appearance.poll(&link, false);
                    let _ = self.appearance.show_look(ui, &theme, page, config, Some(&link), None);
                    self.appearance.show_more(ui, &theme, page, config, Some(&link));
                }
                PageId::Hotkeys => {
                    self.hotkeys.poll(&link);
                    self.hotkeys.show(ui, &theme, page, config, Some(&link), self.keys.as_ref());
                }
                PageId::Ocr => {
                    let now = Instant::now();
                    self.ocr.poll(&link, now);
                    self.ocr.show(ui, &theme, page, config, Some(&link), &self.urls, now);
                }
                PageId::Translation => {
                    let now = Instant::now();
                    self.translation.poll(&link, now);
                    self.languages.poll(&link, now);
                    self.languages.show(ui, &theme, page, Some(&link));
                    self.translation.show_local(ui, &theme, page, config, Some(&link));
                    self.translation.show_rest(ui, &theme, page, config, Some(&link), &self.urls, now, |_, _| {});
                }
                PageId::Tts => {
                    let now = Instant::now();
                    if let Some(live) = self.tts_live_servers.clone() {
                        self.tts.poll_with_server_state_for_test(&link, config, now, live);
                    } else {
                        self.tts.poll(&link, config, now);
                    }
                    self.tts.show_main(ui, &theme, page, config, Some(&link));
                    self.tts.show_engines(ui, &theme, page, config, Some(&link));
                    if let Some(open) = self.tts.show_rest(ui, &theme, page, config, Some(&link), &self.urls, now) {
                        page_opened(open);
                    }
                }
                PageId::Transcription => {
                    let now = Instant::now();
                    self.transcription.poll(&link, config, now);
                    self.transcription.show(ui, &theme, page, config, Some(&link), &self.urls, now);
                }
                PageId::SavedPhrases => {
                    if !ui.window_focused() {
                        self.saved_phrases.left(config, Some(&link));
                        self.hotkeys.left(config, Some(&link), self.keys.as_ref());
                    }
                    self.hotkeys.poll(&link);
                    let _ = self.saved_phrases.poll(&link, self.dialogs.as_ref(), Instant::now());
                    self.saved_phrases.show(ui, &theme, page, config, Some(&link), self.dialogs.as_ref(), &mut self.hotkeys, self.keys.as_ref());
                }
                PageId::ExperimentalFeatures => {
                    self.experimental.poll(&link);
                    if let Some(open) = self.experimental.show(ui, &theme, page, config, Some(&link)) {
                        page_opened(open);
                    }
                }
                PageId::Rvc => {
                    let _ = self.rvc.poll(&link, config, self.dialogs.as_ref(), Instant::now());
                    if let Some(open) = self.rvc.show(ui, &theme, page, config, Some(&link), self.dialogs.as_ref()) {
                        page_opened(open);
                    }
                }
                PageId::TalkAi => {
                    if let Some(open) = self.talk_ai.show(ui, &theme, page, config, Some(&link), self.dialogs.as_ref(), &self.urls) {
                        page_opened(open);
                    }
                }
                PageId::Resources => {
                    let _ = self.resources.poll(&link, Instant::now());
                    let _ = self.resources.show(ui, &theme, page, config, Some(&link));
                }
                PageId::Plugins => {
                    let _ = self.plugins.show(ui, &theme, page, Some(link.backend().core()), self.dialogs.as_ref());
                }
                PageId::AboutVrct => {
                    self.about.show(ui, &theme, page, &config.environment().version, &self.urls, self.dialogs.as_ref());
                }
                }
            });
        });
        assert_eq!(astarot_i18n::language(), before, "a selector must not preview an unconfirmed language");
        astarot_ui::settings::apply_saved_language(ui, config, &mut self.applied_language);
        self.frame = frame;
    }
}

/// A pointer to another page was pressed: nothing to do in these tests.
fn page_opened(_: PageId) {}

/// The settings on `page` over the core of `run`, in a window high enough for the whole page.
fn stage_on(run: &Run, page: PageId) -> Stage<Host> {
    let config = run.link.backend().core().config();
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    let mut frame = SettingsFrame::new();
    frame.open_page(page);
    let applied_language = config.read(keys::UI_LANGUAGE);
    let host = Host { applied_language, frame, link: Arc::clone(&run.link), theme, vrchat: VrchatPage::new(), captions: CaptionsPage::new(), desktop: None, desktop_toggles: Vec::new(), updater_page: UpdaterPage::new(), updater: Arc::new(ByHand), urls: RecordingUrlOpener::default(), advanced: AdvancedPage::new(), device: DevicePage::new(), appearance: AppearancePage::new(), caption_families: caption_families(), dialogs: Arc::new(QueuedDialogs::new()), hotkeys: HotkeysPage::new(), keys: Arc::new(KeysOnRecord::default()), ocr: OcrPage::new(), translation: TranslationPage::new(), languages: LanguageSettings::new(), transcription: TranscriptionPage::new(), tts: TtsPage::new(), tts_live_servers: None, rvc: RvcPage::new(), saved_phrases: SavedPhrasesPage::new(), talk_ai: TalkAiPage::default(), resources: ResourcesPage::new(), plugins: PluginsPage::default(), about: AboutPage::new(), experimental: ExperimentalPage::new() };
    Stage::new(host, theme.to_cpui_theme(), 900.0, 2800.0)
}

// ------------------------------------------------------------------------- the VRChat page

#[test]
fn a_switch_of_the_vrchat_page_is_saved_by_the_core_and_a_refusal_is_said() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let mut page = VrchatPage::new();
    page.poll(link, config, Instant::now());

    // A plain switch: the core saves the other value, and the row is free again.
    assert!(!config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES), "off by default");
    let row = "vrchat.send_only_translated_messages";
    assert!(page.writes_mut().send_command(link, row, astarot_core::dispatch::CoreCommand::SetSwitch {
        switch: astarot_core::dispatch::CoreSwitch::SendOnlyTranslatedMessages,
        enabled: true,
    }));
    assert!(page.writes_mut().is_pending(row));
    assert!(page.writes_mut().send_command(link, row, astarot_core::dispatch::CoreCommand::SetSwitch {
        switch: astarot_core::dispatch::CoreSwitch::SendOnlyTranslatedMessages,
        enabled: false,
    }), "the next change waits behind the first");
    assert!(!run.received().iter().any(|e| e == "/set/disable/send_only_translated_messages"));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(row)
    });
    assert!(!config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES), "the second press wins");
    let changes: Vec<_> = run.received().into_iter().filter(|e| e.ends_with("/send_only_translated_messages") && e.starts_with("/set/")).collect();
    assert_eq!(changes, ["/set/enable/send_only_translated_messages", "/set/disable/send_only_translated_messages"]);
    assert_eq!(page.writes_mut().refusal(row), None);
    // That the change was answered is told once, for a row that reads its value again then.
    assert!(page.writes_mut().take_ended(row));
    assert!(!page.writes_mut().take_ended(row));
    assert!(!page.writes_mut().take_ended("vrchat.vrc_mic_mute_sync"), "another row was not changed");

    // The mute sync needs OSCQuery, which these settings have off: the core refuses, the row
    // says why in words, and the setting stays as it was.
    let sync = "vrchat.vrc_mic_mute_sync";
    assert!(page.writes_mut().send_command(link, sync, astarot_core::dispatch::CoreCommand::SetSwitch {
        switch: astarot_core::dispatch::CoreSwitch::VrcMicMuteSync,
        enabled: true,
    }));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(sync)
    });
    assert!(!config.read(keys::VRC_MIC_MUTE_SYNC), "refused, so it stays off");
    let words = page.writes_mut().refusal(sync).expect("the refusal is said").to_owned();
    assert!(!words.is_empty() && !words.contains("VRC_MIC_MUTE_SYNC_OSC_DISABLED"), "in words, not by its code: {words}");
    // Another row's refusal is not this one's.
    assert_eq!(page.writes_mut().refusal(row), None);
    assert!(page.writes_mut().send_command(link, row, astarot_core::dispatch::CoreCommand::SetSwitch {
        switch: astarot_core::dispatch::CoreSwitch::SendOnlyTranslatedMessages,
        enabled: true,
    }));
    eventually("the last change is saved", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(row) && config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES)
    });
    let restarted = run.restart();
    let saved = restarted.link.backend().core().config();
    assert!(saved.read(keys::SEND_ONLY_TRANSLATED_MESSAGES));
    assert!(!saved.read(keys::VRC_MIC_MUTE_SYNC));
}

#[test]
fn vrchat_is_not_looked_for_while_the_settings_rule_the_check_out() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let mut page = VrchatPage::new();

    // These settings have sending off: the readout says so, and the core is asked nothing.
    assert_eq!(page.poll(link, config, Instant::now()), None, "no look is due");
    assert_eq!(page.presence(config), Presence::SendingOff);
    // What the core said of OSC reception while it started is read from its own lines: with
    // OSCQuery off it is not ready, and the mute sync says that it cannot be used. The core
    // says it from a thread of its own, which may end after the start-up has.
    eventually("the core says whether OSC reception is ready", || {
        page.poll(link, config, Instant::now());
        page.reception().ready.is_some()
    });
    assert_eq!(page.reception().ready, Some(false), "{:?}", page.reception());
    assert!(page.reception().blocks_mute_sync().is_some());

    // With sending on, the check itself still rules it out here: OSCQuery is off.
    config.write(keys::SEND_MESSAGE_TO_VRC, true).expect("the setting is saved");
    assert_eq!(page.poll(link, config, Instant::now()), None);
    assert_eq!(page.presence(config), Presence::OscQueryOff);
    config.write(keys::VRCHAT_PRESENCE_CHECK, false).expect("the setting is saved");
    assert_eq!(page.presence(config), Presence::CheckOff);
    config.write(keys::SEND_MESSAGE_TO_VRC, false).expect("the setting is saved");
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn a_message_format_is_saved_whole_and_the_default_is_the_cores_own() {
    use astarot_core::config::SettingValue;
    use astarot_ui::message_format::{FormatKind, default_format};

    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    // What "Reset to default" writes is what a new profile has.
    assert_eq!(config.read(keys::SEND_MESSAGE_FORMAT_PARTS), default_format());
    assert_eq!(config.read(keys::RECEIVED_MESSAGE_FORMAT_PARTS), default_format());

    let mut page = VrchatPage::new();
    page.poll(link, config, Instant::now());
    let mut format = default_format();
    format.message.prefix = "[".into();
    format.message.suffix = "]".into();
    format.translation.separator = " / ".into();
    format.translation_first = true;
    let kind = FormatKind::Send;
    let send_format = <Option<astarot_core::protocol::input::MessageFormatInput> as astarot_core::protocol::input::FromRequest>::from_request(&format.to_stored());
    assert!(page.writes_mut().send_command(link, kind.id(), astarot_core::dispatch::CoreCommand::SetMessageFormatParts {
        kind: astarot_core::dispatch::MessageFormatKind::Send,
        format: send_format,
    }));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(kind.id())
    });
    assert_eq!(page.writes_mut().refusal(kind.id()), None);
    assert_eq!(config.read(keys::SEND_MESSAGE_FORMAT_PARTS), format);
    assert_eq!(config.read(keys::RECEIVED_MESSAGE_FORMAT_PARTS), default_format(), "the other format is left as it was");

    // A format with a part missing is refused whole: the saved one stays, and the row says so.
    let kind = FormatKind::Received;
    let broken = serde_json::json!({ "message": { "prefix": "" }, "separator": "\n" });
    let broken_format = <Option<astarot_core::protocol::input::MessageFormatInput> as astarot_core::protocol::input::FromRequest>::from_request(&broken);
    assert!(page.writes_mut().send_command(link, kind.id(), astarot_core::dispatch::CoreCommand::SetMessageFormatParts {
        kind: astarot_core::dispatch::MessageFormatKind::Received,
        format: broken_format,
    }));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(kind.id())
    });
    assert!(page.writes_mut().refusal(kind.id()).is_some());
    assert_eq!(config.read(keys::RECEIVED_MESSAGE_FORMAT_PARTS), default_format());
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn the_vrchat_page_is_used_with_the_keyboard_and_saves_what_is_typed() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Vrchat);

    // A switch at the head of the page: Tab reaches it, Space asks the core, and the row shows
    // the saved value once the core has answered.
    let only = "Send only translated messages";
    stage.tab_to(Role::Switch, only);
    assert_eq!(stage.node(Role::Switch, only).toggled(), Some(Toggled::False));
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::SEND_ONLY_TRANSLATED_MESSAGES));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Switch, only).is_disabled());
    assert_eq!(stage.node(Role::Switch, only).toggled(), Some(Toggled::True));

    // The mute sync cannot be used here (OSCQuery is off): its switch says why and takes no press.
    // The core says so from a thread of its own, which may end after the start-up has.
    stage.click(Role::Button, "More settings");
    stage.frames_until("the core says that OSC reception is not ready", |stage| {
        stage.says("Not available while OSCQuery is off. Turn it on in Advanced settings.")
    });
    assert!(stage.node(Role::Switch, "VRC mic mute sync").is_disabled());

    // A text of the format that is sent: typed, shown in the preview at once, saved on Enter.
    let before = "Before the original";
    stage.click(Role::TextInput, before);
    stage.type_text("[");
    assert!(stage.says("[Hello"), "the preview follows what is typed");
    assert_eq!(stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix, "", "not saved while it is typed");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the format", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix == "[");

    // Escape puts the saved text back, and nothing is sent.
    stage.frames_until("the fields take a press again", |stage| !stage.node(Role::TextInput, before).is_disabled());
    stage.type_text("((");
    assert_eq!(stage.node(Role::TextInput, before).value(), Some("[(("));
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, before).value(), Some("["));
    assert_eq!(stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix, "[");

    // Leaving the editor saves what was typed; a line break is typed as `\n`.
    stage.click(Role::TextInput, "After the original");
    stage.type_text("]\\n");
    stage.click(Role::Switch, only);
    stage.frames_until("the core saves the format", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.suffix == "]\n");

    // Another page chosen while a text is typed and not saved: it is saved as the page goes.
    stage.frames_until("the fields take a press again", |stage| !stage.node(Role::TextInput, before).is_disabled());
    stage.click(Role::TextInput, before);
    stage.type_text("<");
    assert_eq!(stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix, "[");
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix == "[<");
    // Back on the page, its fold is open as it was left.
    stage.app.frame.open_page(PageId::Vrchat);
    stage.frames(3);

    // The order is saved at once, and so is the reset.
    stage.frames_until("the editor takes a press again", |stage| !stage.node(Role::Button, "Swap the order (now Original first)").is_disabled());
    stage.click(Role::Button, "Swap the order (now Original first)");
    stage.frames_until("the core saves the order", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).translation_first);
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the "Captions and VR" page

#[test]
fn the_captions_page_turns_the_headsets_captions_on_with_the_keyboard() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Vr);

    // No SteamVR runs here (the VR runtime is a stand-in): the captions are turned on and kept,
    // and would show once SteamVR runs.
    let single = "Show captions (single line)";
    stage.tab_to(Role::Switch, single);
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Switch, single).is_disabled());
    assert_eq!(stage.node(Role::Switch, single).toggled(), Some(Toggled::True));
    assert!(!stage.app.config().read(keys::OVERLAY_LARGE_LOG), "the other overlay is a switch of its own");

    // SteamVR cannot start the app in these tests: once the core has said so, there is no row.
    stage.frames_until("the core says that SteamVR cannot start the app here", |stage| stage.app.captions.steamvr_supported() == Some(false));
    stage.frames(3);
    assert!(stage.find(Role::Switch, "Start with SteamVR").is_none());

    // Behind "More settings": what the captions show.
    stage.click(Role::Button, "More settings");
    let only = "Show only translated messages";
    stage.click(Role::Switch, only);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES));
    // Voice typing is left off: it would paste into whatever window has the keyboard.
    assert!(!stage.app.config().read(keys::ENABLE_CLIPBOARD));

    // Off again, so nothing of this test stays on.
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Switch, single).is_disabled());
    stage.click(Role::Switch, single);
    stage.frames_until("the core saves it", |stage| !stage.app.config().read(keys::OVERLAY_SMALL_LOG));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_launcher_inside_vr_starts_on_and_is_saved_apart_from_the_captions() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Vr);
    let launcher = "Show a launcher on your wrist";
    assert_eq!(stage.node(Role::Switch, launcher).toggled(), Some(Toggled::True));
    for on in [false, true] {
        stage.click(Role::Switch, launcher);
        stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::VR_LAUNCHER) == on);
        stage.frames_until("the row is free again", |stage| !stage.node(Role::Switch, launcher).is_disabled());
        assert_eq!(stage.node(Role::Switch, launcher).toggled(), Some(if on { Toggled::True } else { Toggled::False }));
    }
    let config = stage.app.config();
    assert!(!config.read(keys::OVERLAY_SMALL_LOG) && !config.read(keys::OVERLAY_LARGE_LOG), "the captions have switches of their own");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_look_of_a_caption_overlay_is_set_with_the_keyboard_and_saved_whole() {
    use astarot_ui::caption_look::{Log, default_look};

    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    // What "Reset to default settings" writes is what a new profile has.
    {
        let config = run.link.backend().core().config();
        assert_eq!(config.read_json(keys::OVERLAY_SMALL_LOG_SETTINGS), default_look(Log::Small));
        assert_eq!(config.read_json(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large));
    }
    let mut stage = stage_on(&run, PageId::Vr);
    stage.click(Role::Button, "More settings");

    // A step by the keyboard holds nothing: it is saved at once, with the rest of the look.
    stage.tab_to(Role::Slider, "Opacity");
    stage.key(Key::Left);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS)["opacity"] == serde_json::json!(0.95));
    let saved = stage.app.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS);
    assert_eq!(saved["tracker"], "HMD", "the other parts are as they were: {saved}");
    assert_eq!(saved["display_duration"], 5);
    assert_eq!(stage.app.config().read_json(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large), "the other overlay is not touched");
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Opacity").is_disabled());
    assert!(stage.says("95%"));

    // A part that something else changed since the editor read the look is not put back: the
    // change names its own part, and the core keeps the others as they are saved now.
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Opacity").is_disabled());
    let mut moved = stage.app.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS);
    moved["x_pos"] = serde_json::json!(0.25);
    stage.app.config().write_json(keys::OVERLAY_SMALL_LOG_SETTINGS, moved).expect("saved");
    stage.key(Key::Left);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS)["opacity"] == serde_json::json!(0.9));
    assert_eq!(stage.app.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS)["x_pos"], serde_json::json!(0.25));

    // A whole number of seconds is saved as one.
    stage.tab_to(Role::Slider, "Display duration");
    stage.key(Key::Right);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS)["display_duration"] == serde_json::json!(6));

    // No overlay is on: the sample text cannot be sent, and nothing was sent by drawing.
    let start = "Check how it looks: Send sample text to the caption overlay";
    assert!(stage.node(Role::Button, start).is_disabled());

    // Both overlays go back to their defaults: the other one is moved away from them first, so
    // that the reset is seen to reach it too.
    let mut large = stage.app.config().read_json(keys::OVERLAY_LARGE_LOG_SETTINGS);
    large["opacity"] = serde_json::json!(0.5);
    stage.app.config().write_json(keys::OVERLAY_LARGE_LOG_SETTINGS, large).expect("saved");
    assert_ne!(stage.app.config().read_json(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large));
    stage.frames_until("the rows are free again", |stage| !stage.node(Role::Button, "Reset both single-line and multi-line captions: Reset to default").is_disabled());
    stage.click(Role::Button, "Reset both single-line and multi-line captions: Reset to default");
    stage.frames_until("the core saves both defaults", |stage| {
        stage.app.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS) == default_look(Log::Small) && stage.app.config().read_json(keys::OVERLAY_LARGE_LOG_SETTINGS) == default_look(Log::Large)
    });
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_desktop_captions_are_turned_on_through_the_switch_and_their_look_is_saved_whole() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let saved_before = run.link.backend().core().config().read_json(keys::OVERLAY_DESKTOP_SETTINGS);
    assert_eq!(saved_before, serde_json::json!({ "position": "bottom", "font_size": 28, "display_duration": 6, "opacity": 0.6 }));
    let mut stage = stage_on(&run, PageId::Vr);
    // This PC can show them, and they are off.
    stage.app.desktop = Some(false);
    stage.frames(3);
    assert_eq!(stage.app.config().read_json(keys::OVERLAY_DESKTOP_SETTINGS), saved_before, "drawing writes nothing");

    // The switch asks the realtime controller, which opens the window and saves the choice.
    stage.tab_to(Role::Switch, "Show captions on the desktop");
    stage.key(Key::Space);
    stage.frames(2);
    assert_eq!(stage.app.desktop_toggles, [true]);
    assert_eq!(stage.node(Role::Switch, "Show captions on the desktop").toggled(), Some(Toggled::True));

    // A step by the keyboard is saved at once, with the rest of the look as it was.
    stage.tab_to(Role::Button, "More settings");
    stage.key(Key::Space);
    stage.tab_to(Role::Slider, "Caption text size");
    stage.key(Key::Right);
    stage.frames_until("the core saves the size", |stage| stage.app.config().read_json(keys::OVERLAY_DESKTOP_SETTINGS)["font_size"] == serde_json::json!(30));
    assert!(stage.says("30 px"));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Caption background darkness").is_disabled());
    stage.tab_to(Role::Slider, "Caption background darkness");
    stage.key(Key::Left);
    stage.frames_until("the core saves the darkness", |stage| stage.app.config().read_json(keys::OVERLAY_DESKTOP_SETTINGS)["opacity"] == serde_json::json!(0.55));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Caption display duration").is_disabled());
    stage.tab_to(Role::Slider, "Caption display duration");
    stage.key(Key::Right);
    stage.frames_until("the core saves the time", |stage| stage.app.config().read_json(keys::OVERLAY_DESKTOP_SETTINGS)["display_duration"] == serde_json::json!(7));
    let saved = stage.app.config().read_json(keys::OVERLAY_DESKTOP_SETTINGS);
    assert_eq!(saved["position"], "bottom", "the other parts are as they were: {saved}");
    // What the realtime controller draws follows the saved look.
    let look = astarot_ui::realtime::DesktopCaptionLook::from_config(stage.app.config());
    assert_eq!((look.top, look.font_size, look.display), (false, 30, std::time::Duration::from_secs(7)));
    assert!((look.opacity - 0.55).abs() < 1e-6);
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Updater page

/// The app's updater as the core asks it: version 9.9.9 is out, on whichever channel.
struct NewerIsOut;

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOut {
    fn check(&self, _channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9" })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

#[test]
fn what_the_check_at_start_found_reaches_the_updater_page_and_is_said_once() {
    use astarot_ui::notices::Notices;

    let _language = astarot_i18n::testing::use_language("en");
    // "Check for updates at start" is on, and the app's updater says that 9.9.9 is out.
    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOut);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    // The core checks on a thread of its own, and says what it found by its own line.
    eventually("the core says what its check found", || link.latest_event(astarot_ui::core_link::LatestPush::SoftwareUpdateInfo).is_some());

    let mut page = UpdaterPage::new();
    assert_eq!(*page.status(), UpdateStatus::Idle);
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    let offered = page.offered().expect("an offer");
    assert_eq!(offered.version, "9.9.9");
    assert_eq!(offered.notes_url, "https://github.com/kein5/astarot/releases/tag/v9.9.9");
    // A line that does not say whether it can be installed from here is taken to be.
    assert!(offered.installable);

    // The same line is a notice for whichever window is open, told once.
    let mut notices = Notices::new();
    notices.poll(link);
    let told = notices.take();
    assert!(told.iter().any(|notice| notice.text == "Version 9.9.9 is available. See Settings > Updater."), "{told:?}");
    notices.poll(link);
    assert!(notices.take().is_empty());
    assert!(link.shutdown(TIMEOUT));
}

/// The window can be made after the core has started, and is still told what the core tells later.
#[test]
fn settings_that_cannot_be_saved_are_told_on_the_main_window_until_they_can_be_saved() {
    use astarot_core::config::SaveOutcome;
    use astarot_platform::Platform;
    use astarot_ui::SettingsApp;
    use segal_cpui::FontConfig;

    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let config = Arc::clone(run.link.backend().core().config());
    let app = SettingsApp::new(Arc::clone(&config), Platform::noop("test", true), FontConfig::default())
        .with_graph_workspace(true)
        .with_core_link(Arc::clone(&run.link))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let theme = app.theme().to_cpui_theme();
    let mut stage = Stage::new(app, theme, 1280., 720.);
    // Only the notice of a failed save names the file, whatever the reason is on this system.
    let file = config.path();
    let named = file.display().to_string();
    assert!(!stage.says(&named));

    // A folder where the file goes makes the save fail.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(matches!(config.try_save_now(), SaveOutcome::Failed { .. }));
    stage.frames_until("the notice that the settings are not saved", |stage| stage.says(&named));

    std::fs::remove_dir(&file).unwrap();
    assert_eq!(config.try_save_now(), SaveOutcome::Saved);
    stage.frames_until("the end of that notice", |stage| !stage.says(&named));
    assert!(run.link.shutdown(TIMEOUT));
}

/// The app's updater as the core asks it: version 9.9.9 is out, and its release has no file this
/// copy installs.
struct NewerIsOutByHand;

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOutByHand {
    fn check(&self, _channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9", "channel": "stable", "installable": false })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

#[test]
fn a_version_the_check_at_start_found_without_a_file_of_this_copy_is_offered_to_get_by_hand() {

    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOutByHand);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    eventually("the core says what its check found", || link.latest_event(astarot_ui::core_link::LatestPush::SoftwareUpdateInfo).is_some());

    // As a check of the page's own says it: no download is offered.
    let mut page = UpdaterPage::new();
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    let offered = page.offered().expect("an offer");
    assert_eq!(offered.version, "9.9.9");
    assert!(!offered.installable);
    assert!(link.shutdown(TIMEOUT));
}

/// The app's updater as the core asks it: version 9.9.9 is out, and the line names `on` as the
/// channel that was asked.
struct NewerIsOutOn(&'static str);

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOutOn {
    fn check(&self, _channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9", "channel": self.0 })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

/// A copy that is updated by hand, whose own check ends as given.
struct Answers(UpdateCheckResult);

impl UpdateService for Answers {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        self.0.clone()
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Manual
    }
}

#[test]
fn what_the_check_at_start_found_is_taken_for_its_channel_and_not_over_the_pages_own_answer() {

    let start = |on: &'static str| {
        let run = Run::start_with(move |settings, services| {
            settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
            services.software_updates = Arc::new(NewerIsOutOn(on));
        });
        run.ready();
        eventually("the core says what its check found", || run.link.latest_event(astarot_ui::core_link::LatestPush::SoftwareUpdateInfo).is_some());
        run
    };
    let until_free = |page: &mut UpdaterPage, link: &CoreLink, config: &Config| {
        eventually("the page's own check ends", || {
            page.poll(Some(link), config);
            !page.is_busy()
        });
    };

    // The line is of the beta channel, and the settings name the stable one: no offer.
    let run = start("beta");
    let config = run.link.backend().core().config();
    assert_eq!(config.read(keys::SELECTED_RELEASE_CHANNEL), "stable");
    let mut page = UpdaterPage::new();
    page.poll(Some(&run.link), config);
    assert_eq!(*page.status(), UpdateStatus::Idle);
    assert!(page.offered().is_none());
    assert!(run.link.shutdown(TIMEOUT));

    let run = start("stable");
    let config = run.link.backend().core().config();
    // The page's own check runs when the line is there, and fails: the line is kept for after
    // it, and its offer is shown.
    let mut page = UpdaterPage::new();
    let fails: Arc<dyn UpdateService> = Arc::new(Answers(UpdateCheckResult::Unavailable { reason: "update_check_network".into() }));
    assert!(page.check(&fails, UpdateChannel::Stable, true));
    until_free(&mut page, &run.link, config);
    // In the look the check ended in: nothing draws again for it afterwards.
    assert_eq!(*page.status(), UpdateStatus::Available);
    assert_eq!(page.offered().expect("the offer of the check at start").version, "9.9.9");

    // The page's own check found that nothing is newer: the older line is not taken after it.
    let mut page = UpdaterPage::new();
    let up_to_date: Arc<dyn UpdateService> = Arc::new(Answers(UpdateCheckResult::UpToDate));
    assert!(page.check(&up_to_date, UpdateChannel::Stable, true));
    until_free(&mut page, &run.link, config);
    page.poll(Some(&run.link), config);
    assert_eq!(*page.status(), UpdateStatus::UpToDate);
    assert!(page.offered().is_none());
    assert!(run.link.shutdown(TIMEOUT));
}

/// The app's updater as the core asks it: version 9.9.9 is out on the channel that is asked.
struct NewerIsOutAsAsked;

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOutAsAsked {
    fn check(&self, channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9", "channel": channel })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

/// A copy that fetches its updates: 9.9.9 is out, and its fetch ends, verified, once it is let go.
struct FetchesWhenLetGo(std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>);

impl UpdateService for FetchesWhenLetGo {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: None, installable: true }
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Install
    }
    fn fetch_update(
        &self,
        _: UpdateChannel,
        _: &str,
        _: &(dyn Fn(astarot_platform::UpdateFetchProgress) + Sync),
        _: &std::sync::atomic::AtomicBool,
    ) -> astarot_platform::UpdateFetchResult {
        if let Some(go) = self.0.lock().unwrap().take() {
            let _ = go.recv();
        }
        astarot_platform::UpdateFetchResult::Verified { version: "9.9.9".into(), path: "ASTAROT_setup.exe".into() }
    }
}

#[test]
fn a_fetch_of_the_channel_before_does_not_use_up_what_the_check_of_the_new_channel_said() {

    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOutAsAsked);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let said_on = |channel: &str| link.latest_event(astarot_ui::core_link::LatestPush::SoftwareUpdateInfo).is_some_and(|said| said.result["channel"] == channel);
    eventually("the core says what its check of the stable channel found", || said_on("stable"));

    // The offer of the stable channel is being fetched.
    let (go, wait) = std::sync::mpsc::channel();
    let updater: Arc<dyn UpdateService> = Arc::new(FetchesWhenLetGo(std::sync::Mutex::new(Some(wait))));
    let mut page = UpdaterPage::new();
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    assert!(page.fetch(&updater, UpdateChannel::Stable));

    // Meanwhile the beta channel is chosen, and the core says what its check of that one found.
    link.send_command(astarot_core::dispatch::CoreCommand::SetReleaseChannel(astarot_core::protocol::input::Text("beta".into())));
    eventually("the beta channel is saved and checked", || config.read(keys::SELECTED_RELEASE_CHANNEL) == "beta" && said_on("beta"));
    page.poll(Some(link), config);
    assert!(page.is_busy());

    // The fetch of the stable channel ends: its file is not the beta channel's, and the offer of
    // the beta channel is shown, in the look the fetch ended in.
    go.send(()).unwrap();
    eventually("the fetch ends", || {
        page.poll(Some(link), config);
        !page.is_busy()
    });
    assert_eq!(*page.status(), UpdateStatus::Available);
    assert_eq!(page.offered().expect("the offer of the beta channel").version, "9.9.9");
    assert!(link.shutdown(TIMEOUT));
}

/// A copy that installs its updates, on which 9.9.10 is out.
struct InstallsAnother;

impl UpdateService for InstallsAnother {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        UpdateCheckResult::Available { version: "9.9.10".into(), notes_url: None, installable: true }
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Install
    }
    fn fetch_update(
        &self,
        _: UpdateChannel,
        version: &str,
        _: &(dyn Fn(astarot_platform::UpdateFetchProgress) + Sync),
        _: &std::sync::atomic::AtomicBool,
    ) -> astarot_platform::UpdateFetchResult {
        astarot_platform::UpdateFetchResult::Verified { version: version.into(), path: "ASTAROT_setup.exe".into() }
    }
    fn install_update(&self, version: &str) -> astarot_platform::UpdateInstallResult {
        astarot_platform::UpdateInstallResult::Ready { version: version.into() }
    }
}

#[test]
fn an_update_that_waits_for_the_restart_gives_way_to_no_other_version_or_channel() {

    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOutAsAsked);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let updater: Arc<dyn UpdateService> = Arc::new(InstallsAnother);
    let mut page = UpdaterPage::new();
    let until_free = |page: &mut UpdaterPage| {
        eventually("what the page started ends", || {
            page.poll(None, config);
            *page.status() == UpdateStatus::Installing || !page.is_busy()
        });
    };
    assert!(page.check(&updater, UpdateChannel::Stable, true));
    until_free(&mut page);
    assert!(page.fetch(&updater, UpdateChannel::Stable));
    until_free(&mut page);
    assert!(page.install(&updater, None));
    eventually("the install is ready", || {
        page.poll(None, config);
        page.take_restart()
    });
    page.put_off_restart();

    // Another channel is chosen meanwhile, and the core finds another version on it.
    link.send_command(astarot_core::dispatch::CoreCommand::SetReleaseChannel(astarot_core::protocol::input::Text("beta".into())));
    eventually("the core checks the beta channel", || {
        config.read(keys::SELECTED_RELEASE_CHANNEL) == "beta" && link.latest_event(astarot_ui::core_link::LatestPush::SoftwareUpdateInfo).is_some_and(|said| said.result["channel"] == "beta")
    });
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Verified);
    assert_eq!(page.offered().expect("the version that waits").version, "9.9.10");
    assert!(page.install(&updater, None) && page.take_restart());
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn with_the_check_at_start_off_nothing_is_asked_and_nothing_is_offered() {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    struct Counting(Arc<std::sync::atomic::AtomicUsize>);
    impl astarot_core::controller::updates::SoftwareUpdates for Counting {
        fn check(&self, _channel: &str) -> serde_json::Value {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            serde_json::json!({ "is_update_available": true, "new_version": "9.9.9" })
        }
        fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
            Vec::new()
        }
        fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
            astarot_core::controller::updates::UpdateOutcome::DownloadFailed
        }
    }
    // The settings of these tests have the check at start off.
    let counted = Arc::clone(&asked);
    let run = Run::start_with(move |_, services| services.software_updates = Arc::new(Counting(counted)));
    run.ready();
    let link = &run.link;
    eventually("the core says that it did not look", || link.latest_event(astarot_ui::core_link::LatestPush::SoftwareUpdateInfo).is_some());
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0, "the updater is not asked");
    let mut page = UpdaterPage::new();
    page.poll(Some(link), link.backend().core().config());
    assert_eq!(*page.status(), UpdateStatus::Idle);
    assert!(page.offered().is_none());
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn the_update_channel_and_the_check_at_start_are_set_on_the_updater_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Updater);
    // An updater by hand that records the channels it is asked for.
    let asked = Arc::new(ByHandOnRecord::default());
    stage.app.updater = Arc::clone(&asked) as Arc<dyn UpdateService>;
    assert!(stage.says("The ZIP version cannot update itself."));

    // The check at start: off in these tests' settings, turned on with the keyboard.
    let at_start = "Check for updates at start";
    assert_eq!(stage.node(Role::Switch, at_start).toggled(), Some(Toggled::False));
    stage.tab_to(Role::Switch, at_start);
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::CHECK_SOFTWARE_UPDATES));
    // Turning it on does not look by itself: that is the next start's.
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Idle);

    // The channel: chosen once, it is kept as the user's choice.
    assert!(!stage.app.config().read(keys::RELEASE_CHANNEL_CHOSEN));
    stage.frames_until("the rows are free again", |stage| !stage.node(Role::Switch, at_start).is_disabled());
    let channel = stage.labels(Role::ComboBox).into_iter().find(|name| name == "Update channel").expect("the channel's select");
    stage.tab_to(Role::ComboBox, &channel);
    stage.key(Key::Down);
    stage.frames_until("the core saves the channel", |stage| stage.app.config().read(keys::SELECTED_RELEASE_CHANNEL) == "beta");
    assert!(stage.app.config().read(keys::RELEASE_CHANNEL_CHOSEN));
    // Once it is saved, the channel chosen is looked at, as in the shipping app: what the
    // other channel said is no answer for this one.
    stage.frames_until("the page looks at the beta channel", |stage| *stage.app.updater_page.status() == UpdateStatus::UpToDate);
    // It asked the updater for the beta channel.
    assert_eq!(asked.channels.lock().unwrap().last(), Some(&UpdateChannel::Beta));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the advanced page

/// Empties the text field that has the keyboard.
fn clear_field(stage: &mut Stage<Host>, label: &str) {
    // A press may have put the caret into the middle of a long text.
    stage.key(Key::End);
    for _ in 0..400 {
        if stage.node(Role::TextInput, label).value().unwrap_or_default().is_empty() {
            return;
        }
        stage.key(Key::Backspace);
    }
    panic!("{label} was not emptied");
}

#[test]
fn where_osc_is_sent_is_typed_checked_and_saved_on_the_advanced_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);

    // The port is checked whole: "1.5" is refused with the reason, not saved as 15.
    let port = "OSC port";
    stage.frames_until("the fields take typing", |stage| !stage.node(Role::TextInput, port).is_disabled());
    assert_eq!(stage.node(Role::TextInput, port).value(), Some("9000"));
    stage.click(Role::TextInput, port);
    clear_field(&mut stage, port);
    stage.type_text("1.5");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a whole number from 1 to 65535 for the OSC port."));
    stage.frames(3);
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9000);
    // A port is saved as a number on Enter.
    clear_field(&mut stage, port);
    stage.type_text("9001");
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9000, "not saved while it is typed");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the port", |stage| stage.app.config().read(keys::OSC_PORT) == 9001);

    // A port outside 1 to 65535 is not sent: the reason is said, and the saved one stays.
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, port).is_disabled());
    stage.type_text("99");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a whole number from 1 to 65535 for the OSC port."));
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9001);
    // Escape puts the saved port back, and the reason goes with what was typed.
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, port).value(), Some("9001"));
    assert!(!stage.says("Enter a whole number from 1 to 65535 for the OSC port."));

    // The address: one that is no IP address is not sent; one that is, is saved when the
    // keyboard leaves the field.
    let address = "OSC IP address";
    stage.click(Role::TextInput, address);
    clear_field(&mut stage, address);
    stage.type_text("localhost");
    stage.key(Key::Enter);
    assert!(stage.says("Enter an IPv4 address such as 127.0.0.1"));
    assert_eq!(stage.app.config().read(keys::OSC_IP_ADDRESS), "127.0.0.1");
    clear_field(&mut stage, address);
    assert!(!stage.says("Enter an IPv4 address such as 127.0.0.1"), "typed over, the reason is no longer said");
    stage.type_text("127.0.0.2");
    stage.click(Role::TextInput, port);
    stage.frames_until("the core saves the address", |stage| stage.app.config().read(keys::OSC_IP_ADDRESS) == "127.0.0.2");

    // Another page chosen while a port is typed and not saved: it is saved as the page goes.
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, port).is_disabled());
    stage.click(Role::TextInput, port);
    clear_field(&mut stage, port);
    stage.type_text("9002");
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9001);
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::OSC_PORT) == 9002);
    stage.app.frame.open_page(PageId::AdvancedSettings);
    stage.frames(3);

    // OSCQuery is a plain switch, reached with Tab.
    let query = "Use OSCQuery";
    stage.tab_to(Role::Switch, query);
    assert_eq!(stage.node(Role::Switch, query).toggled(), Some(Toggled::False), "off in these tests");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn leaving_advanced_settings_still_consumes_the_auto_save_reply() {
    let run = Run::start_with(|settings, _| settings["LOGGER_FEATURE"] = true.into());
    run.ready();
    let mut page = AdvancedPage::new();
    let logger = astarot_ui::advanced_page::rows::LOGGER;
    assert!(page.writes_mut().send_command(&run.link, logger, astarot_core::dispatch::CoreCommand::SetSwitch {
        switch: astarot_core::dispatch::CoreSwitch::LoggerFeature,
        enabled: false,
    }));
    eventually("the auto-save reply is taken away from the page", || {
        page.poll_away(&run.link, Instant::now());
        !page.writes_mut().is_pending(logger)
    });
    assert!(page.writes_mut().refusal(logger).is_none());
    assert!(!run.link.backend().core().config().read(keys::LOGGER_FEATURE));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn drawing_a_failed_log_folder_row_does_not_acknowledge_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let folder = "Conversation log destination";
    stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, folder).is_disabled());
    let dir = tempfile::tempdir().unwrap();
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(&dir.path().join("missing").to_string_lossy());
    stage.key(Key::Enter);
    stage.frames_until("the check failed", |stage| !stage.app.advanced.log_folder_is_pending());
    stage.frames(3);
    let config = run.link.backend().core().config();
    assert!(!stage.app.advanced.poll_folder_at_exit(config, &run.link, Instant::now() + TIMEOUT));
    assert!(config.path().with_file_name("config.json.log-folder-check-interrupted").is_file());
    assert!(run.link.shutdown(TIMEOUT));
}

fn close_with_log_folder(path: &str, saved: bool) {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let folder = "Conversation log destination";
    stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, folder).is_disabled());
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(path);
    let config = run.link.backend().core().config();
    assert_eq!(config.read(keys::CONVERSATION_LOG_DIRECTORY), None);
    stage.app.advanced.left_at_exit(config, Some(&run.link), TIMEOUT);
    let until = Instant::now() + TIMEOUT;
    while stage.app.advanced.poll_folder_at_exit(config, &run.link, until) {
        assert!(Instant::now() < until, "the core should answer the folder change");
        std::thread::yield_now();
    }
    let marker = config.path().with_file_name("config.json.log-folder-check-interrupted");
    assert_eq!(marker.is_file(), !saved);
    assert_eq!(config.read(keys::CONVERSATION_LOG_DIRECTORY).as_deref(), saved.then_some(path));
    assert!(!stage.app.advanced.log_folder_is_pending());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn closing_with_the_log_folder_still_focused_saves_it_without_another_frame() {
    let dir = tempfile::tempdir().unwrap();
    close_with_log_folder(&dir.path().to_string_lossy(), true);
}

#[test]
fn a_missing_log_folder_at_exit_leaves_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    close_with_log_folder(&dir.path().join("missing").to_string_lossy(), false);
}

#[cfg(target_os = "linux")]
#[test]
fn a_log_folder_the_core_refuses_at_exit_leaves_a_notice() {
    // procfs passes the UI directory check but cannot hold the core's write probe.
    assert!(std::path::Path::new("/proc/self").is_dir());
    close_with_log_folder("/proc/self", false);
}

#[test]
fn the_folder_of_the_message_logs_is_typed_chosen_and_put_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let folder = "Conversation log destination";
    let default: String = stage.app.config().read(keys::PATH_LOGS);
    let saved = |stage: &Stage<Host>| stage.app.config().read(keys::CONVERSATION_LOG_DIRECTORY);
    stage.frames_until("the fields take typing", |stage| !stage.node(Role::TextInput, folder).is_disabled());
    assert_eq!(stage.node(Role::TextInput, folder).value(), Some(default.as_str()), "the default folder while none is chosen");
    assert_eq!(saved(&stage), None);

    // The switch of the logs is saved by the core.
    let logs = "Auto save message logs";
    stage.click(Role::Switch, logs);
    stage.frames_until("the core turns the logs on", |stage| stage.app.config().read(keys::LOGGER_FEATURE));

    // A text that is no whole path is not sent: the core would put the logs back to the default.
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text("logs");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a full path"), "{:?}", stage.labels(Role::Label));
    assert_eq!(saved(&stage), None);

    // A folder that is there is saved on Enter.
    let typed = tempfile::tempdir().expect("a folder");
    let typed_path = typed.path().to_string_lossy().into_owned();
    clear_field(&mut stage, folder);
    stage.type_text(&typed_path);
    stage.key(Key::Enter);
    stage.frames_until("the core keeps the folder", |stage| saved(stage).as_deref() == Some(typed_path.as_str()));
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, folder).is_disabled());

    // "Choose folder" asks for the system's picker; what is chosen there is saved.
    let chosen = tempfile::tempdir().expect("a folder");
    let chosen_path = chosen.path().to_string_lossy().into_owned();
    stage.click(Role::Button, "Conversation log destination: Choose folder");
    let (key, request) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    assert_eq!(request.initial_dir.as_deref(), Some(typed.path()), "it opens in the folder in use");
    assert_eq!(saved(&stage).as_deref(), Some(typed_path.as_str()), "nothing changes before a folder is chosen");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![chosen.path().to_path_buf()]));
    stage.frames_until("the core keeps the chosen folder", |stage| saved(stage).as_deref() == Some(chosen_path.as_str()));
    stage.frames_until("the field shows it", |stage| stage.node(Role::TextInput, folder).value() == Some(chosen_path.as_str()));
    // The core's answer frees the button: the field shows the folder before it comes.
    let choose = "Conversation log destination: Choose folder";
    stage.frames_until("the picker can be asked again", |stage| !stage.node(Role::Button, choose).is_disabled());

    // A picker closed without a choice changes nothing.
    stage.click(Role::Button, "Conversation log destination: Choose folder");
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    stage.app.dialogs.finish(&key, DialogOutcome::Cancelled);
    stage.frames(5);
    assert_eq!(saved(&stage).as_deref(), Some(chosen_path.as_str()));
    stage.frames_until("the picker can be asked again", |stage| !stage.node(Role::Button, choose).is_disabled());

    // A folder chosen in the picker that is gone by then is not sent either.
    stage.click(Role::Button, "Conversation log destination: Choose folder");
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![chosen.path().join("gone")]));
    stage.frames_until("the missing pick is reported", |stage| stage.says("does not exist"));
    assert_eq!(saved(&stage).as_deref(), Some(chosen_path.as_str()), "the folder chosen before stays");
    // A folder that is not there is not sent: the core would put the logs back into the
    // default folder. Why is said, and the folder chosen stays; Escape puts it back in the
    // field and ends what was said.
    let missing = chosen.path().join("not-here").to_string_lossy().into_owned();
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(&missing);
    stage.key(Key::Enter);
    stage.frames_until("the missing typed folder is reported", |stage| stage.says("does not exist"));
    assert_eq!(saved(&stage).as_deref(), Some(chosen_path.as_str()), "the folder chosen stays");
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, folder).value(), Some(chosen_path.as_str()));
    assert!(!stage.says("does not exist"), "what was typed is given up, and so is its reason");

    // "Reset to default" puts the default folder back. ("Open", which saves a changed folder
    // first, is not pressed here: it would open the file manager of this PC.)
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(&typed_path);
    stage.key(Key::Enter);
    stage.frames_until("the core keeps the folder", |stage| saved(stage).as_deref() == Some(typed_path.as_str()));
    stage.frames_until("the buttons take a press again", |stage| !stage.node(Role::Button, "Conversation log destination: Reset to default").is_disabled());
    stage.click(Role::Button, "Conversation log destination: Reset to default");
    stage.frames_until("the default folder is in use again", |stage| saved(stage).is_none());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_block_length_is_chosen_from_its_list_and_the_gpu_check_starts_on_a_press() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|_, services| {
        services.machine_memory = Arc::new(|| astarot_core::controller::resource_budget::Machine {
            gpu: Some(8 << 30), ram: Some(16 << 30),
        });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let item = |stage: &Stage<Host>, name: &str| {
        [Role::ListBoxOption, Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio]
            .into_iter()
            .find(|role| stage.find(*role, name).is_some())
            .unwrap_or_else(|| panic!("no option {name}"))
    };

    let has_item = |stage: &Stage<Host>, name: &str| {
        [Role::ListBoxOption, Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio]
            .into_iter()
            .any(|role| stage.find(role, name).is_some())
    };

    // The lengths are listed in a Select control; Escape closes its popup and returns focus.
    let block_label = "Conversion block length";
    stage.frames_until("the row takes a press", |stage| !stage.node(Role::ComboBox, block_label).is_disabled());
    assert_eq!(stage.app.config().read(keys::RVC_BLOCK_MS), 0);
    assert_eq!(stage.node(Role::ComboBox, block_label).value(), Some("Automatic"));
    // Opening the popup and pressing Escape closes it without changing the value.
    stage.click(Role::ComboBox, block_label);
    assert!(has_item(&stage, "40 ms"), "select popup should list 40 ms");
    stage.key(Key::Escape);
    stage.frames(3);
    assert!(!has_item(&stage, "40 ms"), "Escape closes the block-length select popup");
    assert_eq!(stage.focused(), Some((Role::ComboBox, block_label.to_owned())));
    // Choosing another length saves it.
    stage.click(Role::ComboBox, block_label);
    let role = item(&stage, "40 ms");
    stage.click(role, "40 ms");
    stage.frames_until("the core saves the length", |stage| stage.app.config().read(keys::RVC_BLOCK_MS) == 40);
    stage.frames_until("the select says it", |stage| {
        stage.find(Role::ComboBox, block_label).is_some_and(|combo| combo.value() == Some("40 ms") && !combo.is_disabled())
    });

    // Safe mode memory deduction also uses a Select control that closes on Escape.
    let budget_label = "Memory to leave for VRChat and the rest of the PC";
    stage.frames_until("the budget select takes a press", |stage| !stage.node(Role::ComboBox, budget_label).is_disabled());
    assert_eq!(stage.node(Role::ComboBox, budget_label).value(), Some("4 GiB"));
    stage.frames_until("the default memory limits", |stage| stage.says("VRAM 4.0 GiB") && stage.says("RAM 12.0 GiB"));
    stage.click(Role::ComboBox, budget_label);
    assert!(has_item(&stage, "2 GiB"), "select popup should list 2 GiB");
    stage.key(Key::Escape);
    stage.frames(3);
    assert!(!has_item(&stage, "2 GiB"), "Escape closes the safe-mode budget select popup");
    assert_eq!(stage.focused(), Some((Role::ComboBox, budget_label.to_owned())));
    stage.click(Role::ComboBox, budget_label);
    let role = item(&stage, "2 GiB");
    stage.click(role, "2 GiB");
    stage.frames_until("the core saves the budget deduction", |stage| stage.app.config().read(keys::RESOURCE_BUDGET_DEDUCTION_GIB) == 2);
    stage.frames_until("the budget select says it", |stage| {
        stage.find(Role::ComboBox, budget_label).is_some_and(|combo| combo.value() == Some("2 GiB") && !combo.is_disabled())
    });

    stage.frames_until("both limits rise after saving", |stage| stage.says("VRAM 6.0 GiB") && stage.says("RAM 14.0 GiB"));

    // Nothing asked for the state of the GPU check but once, and no check runs before a press.
    assert!(stage.says("Run the check"));
    assert_eq!(run.read("gpu_check_state")["run"], 0, "no check was started by showing the page");
    assert!(stage.find(Role::Button, "Stop").is_none());
    stage.click(Role::Button, "Run the check");
    stage.frames_until("the core starts a check", |stage| stage.app.advanced.gpu_mut().view().run == 1);
    // In these tests no speech server is there to measure with: the check ends, and the page
    // says how.
    stage.frames_until("the check ends", |stage| stage.app.advanced.gpu_mut().view().phase == astarot_ui::gpu_report::Phase::Idle && !stage.node(Role::Button, "Run the check").is_disabled());
    let view = stage.app.advanced.gpu_mut().view().clone();
    assert!(view.outcome.is_some(), "{view:?}");
    assert!(stage.find(Role::Button, "Stop").is_none(), "Stop is shown only while a check runs");
    assert!(run.link.shutdown(TIMEOUT));
}
#[test]
fn the_websocket_server_and_the_obs_page_are_set_up_without_being_started() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let free = |stage: &mut Stage<Host>, label: &str| {
        let label = label.to_owned();
        stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, &label).is_disabled());
    };
    // Types a text into a field in place of what it holds, and presses Enter.
    let enter = |stage: &mut Stage<Host>, label: &str, typed: &str| {
        free(stage, label);
        stage.click(Role::TextInput, label);
        clear_field(stage, label);
        stage.type_text(typed);
        stage.key(Key::Enter);
    };

    for (label, key) in [
        ("Include typed messages", keys::OBS_CHAT),
        ("Include other voices", keys::OBS_SPEAKER),
        ("Include text read by OCR", keys::OBS_OCR),
        ("Show speaker names in OBS", keys::OBS_NAMES),
    ] {
        assert!(!stage.app.config().read(key));
        stage.click(Role::Switch, label);
        stage.frames_until("the permission is saved", |stage| stage.app.config().read(key));
        stage.click(Role::Switch, label);
        stage.frames_until("the permission is revoked", |stage| !stage.app.config().read(key));
    }
    // The host: 0.0.0.0 would listen on every interface, and is not sent.
    let host = "WebSocket host (IPv4)";
    enter(&mut stage, host, "0.0.0.0");
    assert!(stage.says("0.0.0.0 cannot be used."));
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_HOST), "127.0.0.1");
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, host).value(), Some("127.0.0.1"));

    // The port is saved as a number. No server runs, so nothing is bound.
    enter(&mut stage, "WebSocket port", "2299");
    stage.frames_until("the core saves the port", |stage| stage.app.config().read(keys::WEBSOCKET_PORT) == 2299);

    // The URL is shown with dots in place of the key; the button copies it with the key.
    let token: String = stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN);
    assert!(!token.is_empty());
    stage.frames(3);
    assert!(stage.says("ws://127.0.0.1:2299/?token=••••••••"));
    assert!(!stage.says(&token), "the key is not on the screen");
    stage.click(Role::Button, "Copy the WebSocket URL");
    let copied = stage.clipboard.clone().expect("copied");
    assert!(copied.starts_with("ws://127.0.0.1:2299/?token=") && !copied.contains('•'), "{copied}");
    assert_eq!(copied, format!("ws://127.0.0.1:2299/?token={}", astarot_ui::gpu_report::encode_component(&token)));
    assert!(stage.says("Copied"));

    // A new key is made only after the question; Cancel leaves the key as it is.
    stage.click(Role::Button, "Make a new connection key");
    assert!(stage.says("Make a new connection key?"));
    assert_eq!(stage.focused(), Some((Role::Button, "Cancel".to_owned())), "Enter would make nothing");
    stage.click(Role::Button, "Cancel");
    stage.frames(5);
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN), token);
    stage.click(Role::Button, "Make a new connection key");
    stage.click(Role::Button, "Make a new key");
    stage.frames_until("the core makes a new key", |stage| stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN) != token);
    stage.frames_until("the page says so", |stage| stage.says("A new connection key was made."));
    assert!(!stage.says("Copied"), "the URL that was copied no longer works");
    let new_token: String = stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN);
    stage.click(Role::Button, "Copy the OBS URL");
    assert_eq!(stage.clipboard.as_deref(), Some(format!("http://127.0.0.1:2232/obs?token={}", astarot_ui::gpu_report::encode_component(&new_token)).as_str()));

    // The certificate without its key is not sent when the keyboard leaves the two fields.
    let (cert, key) = ("Certificate file", "Private key file");
    free(&mut stage, cert);
    stage.click(Role::TextInput, cert);
    stage.type_text("C:\\nowhere\\cert.pem");
    stage.click(Role::TextInput, key);
    stage.frames(3);
    assert!(!stage.says("Enter both the certificate and the private key"), "moving between the two fields saves nothing yet");
    stage.click(Role::TextInput, "WebSocket port");
    assert!(stage.says("Enter both the certificate and the private key"));
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_TLS_CERT_FILE), "");
    // Both are sent together; files that are not there are refused by the core, in words.
    stage.click(Role::TextInput, key);
    stage.type_text("C:\\nowhere\\key.pem");
    stage.key(Key::Enter);
    stage.frames_until("the core refuses the pair", |stage| stage.says("This certificate and key cannot be used."));
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_TLS_CERT_FILE), "");
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_TLS_KEY_FILE), "");
    stage.frames_until("the fields show what is saved", |stage| stage.node(Role::TextInput, cert).value().unwrap_or_default().is_empty());

    // A picker gives one of the two: it waits in its field, and nothing is sent for it alone.
    let pick = |stage: &mut Stage<Host>, field: &str, path: &str| {
        stage.click(Role::Button, &format!("Choose file for \"{field}\""));
        let (picker, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
        stage.app.dialogs.finish(&picker, DialogOutcome::Picked(vec![path.into()]));
    };
    pick(&mut stage, cert, "C:\\nowhere\\new-cert.pem");
    stage.frames(5);
    assert_eq!(stage.node(Role::TextInput, cert).value(), Some("C:\\nowhere\\new-cert.pem"), "the choice stays in its field");
    assert!(!stage.node(Role::TextInput, cert).is_disabled(), "nothing was sent for one of the two");
    assert!(!stage.says("Enter both the certificate and the private key"));
    // The other one is chosen too: the two are sent as one pair, and the core answers.
    pick(&mut stage, key, "C:\\nowhere\\new-key.pem");
    stage.frames_until("the core refuses the pair, and the fields show what is saved", |stage| {
        stage.node(Role::TextInput, cert).value().unwrap_or_default().is_empty() && stage.node(Role::TextInput, key).value().unwrap_or_default().is_empty()
    });

    // A number of the OBS page has its range; a color is # and six hexadecimal digits.
    let max = "Max messages";
    enter(&mut stage, max, "99");
    assert!(stage.says("Enter a whole number from 1 to 50."));
    assert_eq!(stage.app.config().read(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES), 14);
    enter(&mut stage, max, "20");
    stage.frames_until("the core saves the number", |stage| stage.app.config().read(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES) == 20);
    // A number with a point is not a whole number: it is refused, not saved as 15.
    enter(&mut stage, max, "1.5");
    assert!(stage.says("Enter a whole number from 1 to 50."));
    stage.frames(5);
    assert_eq!(stage.app.config().read(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES), 20);
    stage.key(Key::Escape);
    let color = "Font color (#RRGGBB)";
    enter(&mut stage, color, "red");
    assert!(stage.says("Enter the font color as # and six characters"));
    enter(&mut stage, color, "#12ab34");
    stage.frames_until("the core saves the color", |stage| stage.app.config().read(keys::OBS_BROWSER_SOURCE_FONT_COLOR) == "#12AB34");

    // Nothing here started a server.
    assert!(!stage.app.config().read(keys::WEBSOCKET_SERVER));
    assert!(!stage.app.config().read(keys::OBS_BROWSER_SOURCE));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Device page

#[test]
fn a_device_is_chosen_once_the_core_no_longer_chooses_it() {
    let _language = astarot_i18n::testing::use_language("en");
    // A PC with two microphones and two speakers; the core follows the system's default.
    let run = Run::start_with(|_, services| services.audio = Arc::new(support::TwoOfEach));
    run.ready();
    let mut stage = stage_on(&run, PageId::Device);
    let (auto, device) = ("Speaker device: Auto select", "Speaker device: Device");
    // The page asks for the speakers, the microphones and the host each on its own.
    stage.frames_until("the page has read both lists and the host", |stage| {
        stage.app.device.devices(Source::Speaker).len() == 2
            && stage.app.device.devices(Source::Mic).len() == 2
            && stage.says("Speaker A")
    });
    assert!(stage.find(Role::ComboBox, "Microphone device: Host/driver").is_none());
    let reads_before_refresh = run.received();
    stage.tab_to(Role::Button, "Microphone device: Refresh devices");
    stage.key(Key::Space);
    stage.frames(2);
    let received = run.received();
    let reads = &received[reads_before_refresh.len()..];
    for source in ["mic", "speaker"] {
        let endpoint = format!("/get/data/selectable_{source}_device_options");
        assert_eq!(reads.iter().filter(|name| **name == endpoint).count(), 1, "{reads:?}");
    }
    // While the core chooses, the choice takes no change.
    assert_eq!(stage.node(Role::Switch, auto).toggled(), Some(Toggled::True));
    assert!(stage.find(Role::ComboBox, device).is_none());
    assert!(stage.find(Role::ComboBox, "Microphone device: Device").is_none());

    // Auto select off, with the keyboard: the speaker can be chosen, the microphone still not.
    stage.tab_to(Role::Switch, auto);
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| !stage.app.config().read(keys::AUTO_SPEAKER_SELECT));
    stage.frames_until("the choice takes a change", |stage| !stage.node(Role::ComboBox, device).is_disabled());
    assert!(stage.find(Role::ComboBox, "Microphone device: Device").is_none());
    stage.tab_to(Role::ComboBox, device);
    stage.key(Key::Down);
    stage.frames_until("the core saves the speaker", |stage| stage.app.config().read(keys::SELECTED_SPEAKER_DEVICE) == "Speaker B");
    stage.frames_until("the row is free again", |stage| !stage.node(Role::ComboBox, device).is_disabled());
    assert_eq!(stage.node(Role::ComboBox, device).value(), Some("Speaker B"));
    assert!(stage.app.config().read(keys::AUTO_MIC_SELECT), "the microphone's own switch is untouched");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn refreshing_devices_keeps_the_missing_speaker_until_reselected_without_starting_capture() {
    let _language = astarot_i18n::testing::use_language("en");
    let saved = "pipewire:gone";
    let run = Run::start_on(astarot_core::config::Platform::Linux, |config, services| {
        services.audio = Arc::new(support::TestAudio::PipeWireSpeaker);
        config["AUTO_SPEAKER_SELECT"] = serde_json::json!(false);
        config["SELECTED_SPEAKER_DEVICE"] = serde_json::json!("Headset");
        config["SELECTED_SPEAKER_DEVICE_ID"] = serde_json::json!(saved);
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Device);
    let device = "Speaker device: Device";
    let warning = "Select a speaker again or turn on Auto select.";
    stage.frames_until("the missing speaker and its replacement", |s| {
        s.says(warning) && !s.node(Role::ComboBox, device).is_disabled()
    });
    assert_eq!(stage.node(Role::ComboBox, device).value(), Some("Disconnected · Headset"));
    let mark = run.received().len();
    stage.tab_to(Role::Button, "Speaker device: Refresh devices");
    stage.key(Key::Space);
    stage.frames(2);
    assert_eq!(run.received()[mark..].iter().filter(|p| *p == "/get/data/selectable_speaker_device_options").count(), 1);
    stage.frames_until("the refreshed speaker list", |s| !s.node(Role::ComboBox, device).is_disabled());
    assert_eq!(stage.app.config().read(keys::SELECTED_SPEAKER_DEVICE_ID), saved);
    assert_eq!(stage.node(Role::ComboBox, device).value(), Some("Disconnected · Headset"));
    assert!(stage.says(warning));

    stage.tab_to(Role::ComboBox, device);
    stage.key(Key::Down);
    stage.frames_until("the replacement is saved", |s| {
        s.app.config().read(keys::SELECTED_SPEAKER_DEVICE_ID) == "pipewire:usb" && !s.node(Role::ComboBox, device).is_disabled()
    });
    assert_eq!(stage.node(Role::ComboBox, device).value(), Some("Headset"));
    assert!(!stage.says(warning));
    assert_eq!(stage.app.device.checks_sent(Source::Speaker), 0);
    assert!(!stage.app.device.is_checking(Source::Speaker));
    assert!(!run.received()[mark..].iter().any(|p| matches!(p.as_str(), "/set/enable/check_speaker_threshold" | "/set/enable/transcription_receive")));
    assert!(run.link.shutdown(TIMEOUT));
}

/// Versions up to 0.8 let the realtime captions listen to an input of their own. No page offers
/// that choice any more, so a saved one is given up on the Device page.
#[test]
fn an_input_chosen_for_the_captions_alone_gives_way_to_the_device_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let own = |name: &str, media_class: &str| {
        serde_json::json!({ "endpoint": { "cookie": "7", "serial": "100", "name": name, "media_class": media_class }, "follow_default": false })
    };
    let run = Run::start_with(|config, services| {
        services.audio = Arc::new(support::TwoOfEach);
        // The microphone is connected, the output is not; the computer's own devices are not read.
        let capture = astarot_test_fakes::transcription_capture::FakeCapture::new();
        capture.add_endpoint(astarot_transcription::capture::Source::Mic, "alsa.mic", "Headset");
        services.transcription.capture = Arc::new(move |_| Arc::new(capture.clone()));
        config["REALTIME_ASR_SETTINGS"] = serde_json::json!({ "mic": own("alsa.mic", "Audio/Source"), "speaker": own("alsa.out", "Audio/Sink") });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Device);
    let own_inputs = |stage: &Stage<Host>| {
        let saved = stage.app.config().read(keys::REALTIME_ASR_SETTINGS);
        [saved.mic, saved.speaker].map(|input| (!input.follow_devices, input.endpoint.is_some()))
    };
    assert_eq!(own_inputs(&stage), [(true, true); 2], "what an earlier version saved is kept until it is given up");
    let microphone = "Realtime captions microphone: Use this page's microphone";
    let speaker = "Realtime captions listening: Use this page's speaker";

    stage.frames_until("both inputs are named from the list", |stage| {
        ["Headset", "the output chosen, which is not connected"].iter().all(|device| stage.says(&format!("Speech recognition listens to: {device}")))
    });
    stage.tab_to(Role::Button, microphone);
    stage.key(Key::Space);
    stage.frames_until("the microphone's row is gone", |stage| stage.find(Role::Button, microphone).is_none());
    stage.frames(1);
    assert_eq!(stage.focused(), Some((Role::Switch, "Microphone device: Auto select".into())), "the keyboard goes on from the choice above");
    assert_eq!(own_inputs(&stage), [(false, false), (true, true)], "the other input is untouched");

    stage.click(Role::Button, speaker);
    stage.frames_until("the speaker's row is gone", |stage| stage.find(Role::Button, speaker).is_none());
    assert_eq!(own_inputs(&stage), [(false, false); 2]);
    assert!(!stage.says("Speech recognition listens to:"));
    assert!(!run.received().iter().any(|name| name.starts_with("/set/enable/transcription")), "nothing starts to listen");
    assert!(run.link.shutdown(TIMEOUT));
}

/// Only a change that was taken moves the keyboard on: not the refusal, nor the row going later for
/// another reason.
#[test]
fn a_refused_change_of_the_captions_input_does_not_move_the_keyboard() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|config, services| {
        services.audio = Arc::new(support::TwoOfEach);
        config["REALTIME_ASR_SETTINGS"] = serde_json::json!({ "mic": { "follow_default": true, "follow_devices": false } });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Device);
    let button = "Realtime captions microphone: Use this page's microphone";
    stage.tab_to(Role::Button, button);
    let row = astarot_ui::device_page::rows::MIC_OF_CAPTIONS;
    stage.app.device.writes_mut().hold_for_test(row);
    stage.app.device.writes_mut().answer_for_test(row, Some("The change was refused"));
    stage.frames(3);
    assert!(stage.says("The change was refused"));
    assert_eq!(stage.focused(), Some((Role::Button, button.into())), "it can be pressed again");
    let speaker = "Speaker device: Auto select";
    stage.tab_to(Role::Switch, speaker);

    let mut realtime = stage.app.config().read(keys::REALTIME_ASR_SETTINGS);
    realtime.mic.follow_devices = true;
    stage.app.config().write(keys::REALTIME_ASR_SETTINGS, realtime).unwrap();
    stage.frames(3);
    assert!(stage.find(Role::Button, button).is_none());
    assert_eq!(stage.focused(), Some((Role::Switch, speaker.into())));
    assert!(run.link.shutdown(TIMEOUT));
}

/// The core listens to the device a node of the applied workflow holds before the captions' own:
/// neither what the row says nor what its button promises is true then.
#[test]
fn the_captions_own_input_is_not_shown_while_a_node_of_the_workflow_holds_the_device() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|config, services| {
        services.audio = Arc::new(support::TwoOfEach);
        let own = serde_json::json!({ "endpoint": null, "follow_default": true, "follow_devices": false });
        config["REALTIME_ASR_SETTINGS"] = serde_json::json!({ "mic": own, "speaker": own });
    });
    run.ready();
    let core = Arc::clone(run.link.backend().core());
    let mut plan = core.default_project().duplicate("Headset".into());
    let mic = Saved { host: support::AUDIO_SYSTEM.into(), name: "Mic B".into(), id: "endpoint-Mic B".into(), auto: false };
    assert!(plan.graph.nodes.iter_mut().find(|node| node.id == "in.mic").unwrap().set_own(&NodeValue::Capture(mic)));
    let plan = core.save_project(plan).unwrap();
    let mut stage = stage_on(&run, PageId::Device);
    let rows = |stage: &Stage<Host>| {
        ["Realtime captions microphone: Use this page's microphone", "Realtime captions listening: Use this page's speaker"]
            .map(|button| stage.find(Role::Button, button).is_some())
    };
    for (project, shown) in [(plan, [false, true]), (core.default_project(), [true, true])] {
        assert!(core.select_project(project, core.delivery_epoch()));
        stage.frames(3);
        assert_eq!(rows(&stage), shown);
    }
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_sensitivity_is_set_with_the_keyboard_and_a_volume_check_starts_only_on_a_press() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Device);
    stage.click(Role::Button, "More settings");
    let (mode, threshold, check) = ("Microphone sensitivity mode", "Microphone sensitivity", "Microphone sensitivity: Check volume");
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::ComboBox, mode).is_disabled());
    // Showing the page started no check, and asked the core for none.
    assert!(!stage.app.config().read(keys::ENABLE_CHECK_ENERGY_SEND) && !stage.app.config().read(keys::ENABLE_CHECK_ENERGY_RECEIVE));
    assert_eq!((stage.app.device.checks_sent(Source::Mic), stage.app.device.checks_sent(Source::Speaker)), (0, 0), "no start was sent");
    assert_eq!(stage.node(Role::Switch, check).toggled(), Some(Toggled::False));

    // The threshold: typed, kept within its range, and saved as a number on Enter.
    assert_eq!(stage.node(Role::TextInput, threshold).value(), Some("300"));
    stage.click(Role::TextInput, threshold);
    clear_field(&mut stage, threshold);
    // What is not a whole number is kept as typed and not sent, not read as another number.
    stage.type_text("4x50");
    assert_eq!(stage.node(Role::TextInput, threshold).value(), Some("4x50"));
    stage.key(Key::Enter);
    stage.frames(5);
    assert!(stage.says("Enter an integer from 0 to 2000."));
    assert_eq!(stage.node(Role::TextInput, threshold).value(), Some("4x50"));
    assert_eq!(stage.app.config().read(keys::MIC_THRESHOLD), 300, "4x50 is not sent as 450");
    clear_field(&mut stage, threshold);
    stage.type_text("450");
    assert_eq!(stage.app.config().read(keys::MIC_THRESHOLD), 300, "not saved while it is typed");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the threshold", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 450);
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, threshold).is_disabled());
    clear_field(&mut stage, threshold);
    stage.type_text("99999");
    stage.key(Key::Enter);
    stage.frames_until("the range is explained", |stage| stage.says("Enter an integer from 0 to 2000."));
    assert_eq!(stage.node(Role::TextInput, threshold).value(), Some("99999"));
    assert_eq!(stage.app.config().read(keys::MIC_THRESHOLD), 450);
    clear_field(&mut stage, threshold);
    stage.type_text("2000");
    stage.key(Key::Enter);
    stage.frames_until("the largest threshold is saved", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 2000);
    stage.frames_until("the field shows what was saved", |stage| stage.node(Role::TextInput, threshold).value() == Some("2000"));
    // The slider holds the same value: one step by the keyboard is saved at once.
    stage.tab_to(Role::Slider, threshold);
    stage.key(Key::Left);
    stage.frames_until("the step is saved", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 1999);
    assert_eq!(stage.app.config().read(keys::SPEAKER_THRESHOLD), 300, "the speaker's is its own");

    // A threshold typed and not saved when another page is chosen: saved as the page goes.
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, threshold).is_disabled());
    stage.click(Role::TextInput, threshold);
    clear_field(&mut stage, threshold);
    stage.type_text("120");
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 120);
    stage.app.frame.open_page(PageId::Device);
    stage.frames(3);

    // The mode: to automatic with the keyboard. The core then sets the threshold, and the
    // slider is gone.
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::ComboBox, mode).is_disabled());
    assert_eq!(stage.node(Role::ComboBox, mode).value(), Some("Manual"));
    stage.tab_to(Role::ComboBox, mode);
    stage.key(Key::Up);
    stage.frames_until("the core saves the mode", |stage| stage.app.config().read(keys::MIC_AUTOMATIC_THRESHOLD));
    assert!(!stage.app.config().read(keys::MIC_ENABLE_VAD));
    stage.frames_until("the slider is gone", |stage| stage.find(Role::Slider, threshold).is_none());
    assert!(stage.find(Role::Slider, "Speaker sensitivity").is_some());

    // The volume check: a press asks the core to start it. This PC has no microphone, so the
    // core answers that it does not run, and the page says so.
    assert_eq!(stage.app.device.checks_sent(Source::Mic), 0, "still none before the press");
    stage.tab_to(Role::Switch, check);
    stage.key(Key::Space);
    assert_eq!(stage.app.device.checks_sent(Source::Mic), 1, "the press sends one start");
    stage.frames_until("the core has answered", |stage| stage.says("Could not start the volume check."));
    assert_eq!(stage.node(Role::Switch, check).toggled(), Some(Toggled::False));
    assert!(!stage.app.device.is_checking(Source::Mic));
    assert!(!stage.says("Mute control failed"), "the route's report is its own");

    // A threshold typed and not saved is saved when another page with content is shown.
    stage.frames_until("the field takes typing", |stage| stage.find(Role::TextInput, "Speaker sensitivity").is_some_and(|field| !field.is_disabled()));
    stage.click(Role::TextInput, "Speaker sensitivity");
    clear_field(&mut stage, "Speaker sensitivity");
    stage.type_text("777");
    stage.app.frame.open_page(PageId::Appearance);
    stage.frames_until("the core saves the typed threshold", |stage| stage.app.config().read(keys::SPEAKER_THRESHOLD) == 777);
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Appearance page

#[test]
fn hovering_theme_cards_keeps_their_names_visible_and_selects_nothing_until_clicked() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Appearance);
    stage.frames_until("theme choices ready", |stage| !stage.node(Role::Button, "Wisteria").is_disabled());

    for name in ["Graphite", "Wisteria"] {
        let bounds = stage.node(Role::Button, name).bounds().expect("theme name");
        assert!(bounds.x1 - bounds.x0 >= 22.0 && bounds.y1 - bounds.y0 >= 10.0, "{name}: {bounds:?}");
        let x = f64::midpoint(bounds.x0, bounds.x1) as usize;
        let middle = f64::midpoint(bounds.y0, bounds.y1) as usize;
        stage.ctx.input.pointer = Some((x as f32, middle as f32));
        stage.frames(3);
        let snap = stage.target.snapshot();
        // Look inside the label, away from the rounded edges and the selection check.
        let background = snap.pixels[middle * snap.width as usize + x];
        assert!((middle - 4..middle + 4).any(|y| {
            let at = y * snap.width as usize + x;
            snap.pixels[at - 10..at + 10].iter().any(|pixel| *pixel != background)
        }), "hover covered {name}");
        assert_eq!(stage.node(Role::Button, "Graphite").toggled(), Some(Toggled::True));
        assert_eq!(stage.node(Role::Button, "Wisteria").toggled(), Some(Toggled::False));
    }
    stage.click(Role::Button, "Wisteria");
    stage.frames_until("the clicked theme is saved", |stage| stage.app.config().read(keys::THEME).preset == "wisteria");
    assert_eq!(stage.node(Role::Button, "Wisteria").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Button, "Graphite").toggled(), Some(Toggled::False));
}

#[test]
fn the_language_the_theme_and_the_reading_aids_are_saved_by_the_core() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Appearance);
    let theme_of = |stage: &Stage<Host>| stage.app.config().read(keys::THEME);
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::Button, "Graphite").is_disabled());

    // A preset, with the keyboard: the user's own colors stay as they are.
    let own = theme_of(&stage).custom;
    assert_eq!(theme_of(&stage).preset, "graphite");
    assert_eq!(stage.node(Role::Button, "Graphite").toggled(), Some(Toggled::True));
    stage.tab_to(Role::Button, "Nocturnal");
    stage.key(Key::Space);
    stage.frames_until("the core saves the theme", |stage| theme_of(stage).preset == "nocturnal");
    assert_eq!(stage.node(Role::Button, "Nocturnal").toggled(), Some(Toggled::True));
    assert_eq!(theme_of(&stage).custom, own);

    for (name, id) in [
        ("Burgundy", "burgundy"),
        ("Forest", "forest"),
        ("Amber", "amber"),
        ("Indigo", "indigo"),
        ("Diurnal", "diurnal"),
        ("Tabloid", "tabloid"),
        ("Papyrus", "papyrus"),
        ("Celeste", "celeste"),
        ("Sakura", "sakura"),
        ("Wisteria", "wisteria"),
        ("Graphite", "graphite"),
    ] {
        stage.frames_until("theme choices ready", |stage| !stage.node(Role::Button, name).is_disabled());
        stage.tab_to(Role::Button, name);
        stage.key(Key::Space);
        stage.frames_until("selected preset saved", |stage| theme_of(stage).preset == id);
        assert_eq!(stage.node(Role::Button, name).toggled(), Some(Toggled::True));
        assert_eq!(theme_of(&stage).custom, own);
    }

    // The user's own theme: a color is typed, checked, and saved in lower case on Enter.
    run.link.backend().core().config().write(keys::THEME, astarot_core::config::Theme { preset: "custom".into(), custom: own.clone() }).expect("saved");
    stage.frames_until("the colors are shown", |stage| stage.find(Role::TextInput, "Accent").is_some_and(|field| !field.is_disabled()));
    stage.click(Role::TextInput, "Accent");
    clear_field(&mut stage, "Accent");
    stage.type_text("#12");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a color as # and six hex digits, such as #a47af5."));
    assert_eq!(theme_of(&stage).custom, own, "what is no color is not sent");
    clear_field(&mut stage, "Accent");
    stage.type_text("#3FC8C2");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the color", |stage| theme_of(stage).custom.accent == "#3fc8c2");
    assert_eq!(theme_of(&stage).preset, "custom");
    assert_eq!(theme_of(&stage).custom.base, own.base);

    // The language: saved and applied immediately without requiring a restart.
    stage.frames_until("the rows are free again", |stage| !stage.node(Role::ComboBox, "UI language").is_disabled());
    stage.tab_to(Role::ComboBox, "UI language");
    stage.key(Key::Down);
    stage.frames_until("the saved language reaches the screen", |stage| {
        stage.app.config().read(keys::UI_LANGUAGE) == "ja" && stage.app.applied_language == "ja"
    });
    assert_eq!(astarot_i18n::language(), "ja", "UI language switches immediately");
    stage.frames_until("Japanese labels appear immediately", |stage| stage.find(Role::Button, "詳細設定").is_some());
    let restart_now = astarot_i18n::keys::config_page::common::restart_offer::RESTART_NOW.to_string();
    assert!(stage.find(Role::Button, &restart_now).is_none(), "no restart offer for UI language");

    // Behind "More settings": how the message box sends, and the reading aids.
    stage.click(Role::Button, "詳細設定");
    let send = astarot_i18n::keys::config_page::appearance::send_message_button_type::LABEL.to_string();
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::ComboBox, &send).is_disabled());
    stage.tab_to(Role::ComboBox, &send);
    stage.key(Key::Down);
    stage.frames_until("the core saves how it sends", |stage| stage.app.config().read(keys::SEND_MESSAGE_BUTTON_TYPE) == "show_and_disable_enter_key");
    let hiragana = astarot_i18n::keys::config_page::others::convert_message_to_hiragana::LABEL.to_string();
    stage.tab_to(Role::Switch, &hiragana);
    stage.key(Key::Space);
    stage.frames_until("the core saves the reading aid", |stage| stage.app.config().read(keys::CONVERT_MESSAGE_TO_HIRAGANA));
    assert!(!stage.app.config().read(keys::CONVERT_MESSAGE_TO_ROMAJI));
    assert!(run.link.shutdown(TIMEOUT));
}

/// A family the core can find on this PC, as the overlay's font library finds it: none on a PC
/// without fonts. Read once: it reads every font's names.
fn installed_family() -> Option<&'static str> {
    use astarot_core::vr_overlay::fonts::FontLibrary;
    static FOUND: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let library = FontLibrary::new(Vec::new());
            library.family_names().into_iter().find(|name| library.has_family(name) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '))
        })
        .as_deref()
}

/// A family name no PC has.
const NO_SUCH_FAMILY: &str = "No Such Family For The Test";

/// The caption font's choices in these tests: automatic, and a family of this PC (or, on a PC
/// without fonts, one that is not there).
fn caption_families() -> Vec<(String, String)> {
    let second = installed_family().unwrap_or(NO_SUCH_FAMILY).to_owned();
    vec![(String::new(), "Noto Sans JP".to_owned()), (second.clone(), second)]
}

#[test]
fn the_font_of_the_captions_is_chosen_on_the_captions_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Vr);
    let font = "Caption font";
    stage.frames_until("the row takes a change", |stage| !stage.node(Role::ComboBox, font).is_disabled());
    assert_eq!(stage.app.config().read(keys::OVERLAY_FONT_FAMILY), "");
    stage.tab_to(Role::ComboBox, font);
    stage.key(Key::Down);
    match installed_family() {
        // A family of this PC is saved. The fonts differ from PC to PC: the test takes one that
        // the core finds here.
        Some(family) => {
            stage.frames_until("the core saves the font", |stage| stage.app.config().read(keys::OVERLAY_FONT_FAMILY) == family);
            // Whether the core names languages no installed font can show depends on the fonts
            // of the PC (a CI runner has no CJK font): it is not checked here.
            stage.frames_until("the row is free again", |stage| !stage.node(Role::ComboBox, font).is_disabled());
        }
        // A PC without fonts: the family is refused, and why is said.
        None => {
            stage.frames_until("the core refuses the font", |stage| stage.says("That font is not installed on your PC."));
            assert_eq!(stage.app.config().read(keys::OVERLAY_FONT_FAMILY), "");
        }
    }
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Hotkeys page

/// The app's global keys as a stand-in: it records what it is asked, and refuses Ctrl+Alt+Q as
/// a key another program holds.
#[derive(Default)]
struct KeysOnRecord {
    desktop: Option<astarot_platform::hotkey::ShortcutStatus>,
    calls: std::sync::Mutex<Vec<String>>,
}

impl KeysOnRecord {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn forget(&self) {
        self.calls.lock().unwrap().clear();
    }
}

impl astarot_platform::hotkey::DesktopShortcuts for KeysOnRecord {
    fn replace(&self, bindings: Vec<(astarot_platform::HotkeyBinding, String)>) {
        let keys = bindings.into_iter().map(|(binding, label)| {
            assert!(!label.is_empty());
            format!("{} {}", binding.id.0, binding.accelerator)
        }).collect::<Vec<_>>();
        self.calls.lock().unwrap().push(keys.join(", "));
    }
    fn pause(&self) { self.calls.lock().unwrap().push("pause".into()); }
    fn status(&self) -> astarot_platform::hotkey::ShortcutStatus { self.desktop.clone().unwrap() }
    fn configure(&self) { self.calls.lock().unwrap().push("configure".into()); }
    fn retry(&self) { self.calls.lock().unwrap().push("retry".into()); }
}

impl astarot_platform::HotkeyService for KeysOnRecord {
    fn desktop(&self) -> Option<&dyn astarot_platform::hotkey::DesktopShortcuts> {
        self.desktop.as_ref().map(|_| self as _)
    }
    fn is_supported(&self) -> bool {
        true
    }
    fn register(&self, binding: astarot_platform::HotkeyBinding) -> Result<(), astarot_platform::HotkeyError> {
        self.calls.lock().unwrap().push(format!("register {} {}", binding.id.0, binding.accelerator));
        if binding.accelerator == "Ctrl+Alt+Q" {
            return Err(astarot_platform::HotkeyError::AlreadyRegistered(binding.accelerator));
        }
        Ok(())
    }
    fn unregister(&self, id: &astarot_platform::HotkeyId) -> Result<(), astarot_platform::HotkeyError> {
        self.calls.lock().unwrap().push(format!("unregister {}", id.0));
        Ok(())
    }
    fn unregister_all(&self) {
        self.calls.lock().unwrap().push("unregister_all".to_owned());
    }
}

/// Presses `key` with the modifiers, as the keyboard does while a row waits for keys.
fn press_keys(stage: &mut Stage<Host>, key: impl Into<cpui::KeyCode>, ctrl: bool, shift: bool, alt: bool) {
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods { cmd: false, ctrl, alt, shift }, key: key.into() });
    stage.frames(3);
}

fn saved_hotkey(stage: &Stage<Host>, action: &str) -> serde_json::Value {
    stage.app.config().hotkey_bindings()[action].clone()
}

/// Presses, with the keyboard, a button that goes away with what it removes, and waits until it
/// has. Left there, the keyboard is lost: the next Tab starts again at the top of the window.
fn press_away(stage: &mut Stage<Host>, button: &str) {
    stage.tab_to(Role::Button, button);
    press_space(stage);
    stage.frames_until("the button goes away", |stage| stage.find(Role::Button, button).is_none());
    stage.frames(3);
}

/// Presses Space as a window delivers it, with the character it types. Held, it comes again like
/// this: nothing says when it is let go.
fn press_space(stage: &mut Stage<Host>) {
    stage.ctx.input.push_shortcut(cpui::Shortcut::new(Key::Space));
    stage.frames(3);
}

#[test]
fn clearing_a_hotkey_leaves_the_keyboard_on_the_hotkey() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| settings["HOTKEYS"] = serde_json::json!({ "stop_voice": ["Ctrl", "1"] }));
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    stage.tab_to(Role::Button, "Clear shortcut: Stop speech");
    press_space(&mut stage);
    // Wait for the core's reply without advancing the frame clock past REPEAT_GAP, so the button
    // is re-enabled and still inside the held-key suppression window.
    eventually("the hotkey clear is answered", || !stage.app.hotkeys.waits(&run.link));
    stage.frames(3);
    assert!(stage.find(Role::Button, "Clear shortcut: Stop speech").is_none());
    assert!(!stage.node(Role::Button, "Stop speech: Not set").is_disabled());
    assert_eq!(saved_hotkey(&stage, "stop_voice"), serde_json::Value::Null);
    assert_eq!(stage.focused(), Some((Role::Button, "Stop speech: Not set".to_owned())));
    for _ in 0..3 {
        press_space(&mut stage);
        assert!(!stage.says("Esc cancels."), "a Space still held does not start the wait for keys");
    }
    // Longer than a keyboard's delay before it repeats.
    stage.frames(100);
    press_space(&mut stage);
    assert!(stage.says("Esc cancels."), "pressed again, it does");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_conflict_in_old_settings_does_not_discard_unrelated_desktop_shortcuts() {
    let service = KeysOnRecord {
        desktop: Some(astarot_platform::hotkey::ShortcutStatus::Empty),
        ..Default::default()
    };
    let saved = serde_json::json!({
        "stop_voice": ["Shift","Ctrl","+"],
        "talk_ai_stop": ["Ctrl","Shift","="],
        "talk_ai_end_turn": ["Ctrl","Enter"],
        "talk_ai_resume": ["Ctrl","R"]
    });
    let failed = astarot_ui::hotkeys_page::bind_saved_hotkeys(
        &service, &saved, &["stop_voice","talk_ai_stop","talk_ai_end_turn"]
    );
    assert_eq!(service.calls(), ["stop_voice Ctrl+Shift+=, talk_ai_end_turn Ctrl+Enter"]);
    assert!(matches!(failed.as_slice(), [(action, astarot_platform::HotkeyError::AlreadyRegistered(_))] if action == "talk_ai_stop"));
}

#[test]
fn desktop_hotkeys_show_actual_assignments_and_submit_one_batch_without_trials() {
    use astarot_platform::hotkey::ShortcutStatus;
    for (language, assigned, unassigned, configure) in [
        ("en", "Desktop shortcut: Meta+S", "No key assigned by the desktop", "Change desktop shortcuts"),
        ("ja", "デスクトップの割り当ては「Meta+S」です。", "デスクトップでの割り当てなし", "デスクトップのショートカットを変更"),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        let run = Run::start_with(|settings, _| {
            settings["UI_LANGUAGE"] = serde_json::json!(language);
            settings["HOTKEYS"] = serde_json::json!({"stop_voice":["Ctrl","S"], "toggle_voice_mute":["Ctrl","M"]});
        });
        run.ready();
        let mut stage = stage_on(&run, PageId::Translation);
        stage.app.keys = Arc::new(KeysOnRecord {
            desktop: Some(ShortcutStatus::Active {
                configurable: true,
                assigned: std::collections::HashMap::from([("stop_voice".into(), "Meta+S".into())]).into(),
            }),
            ..Default::default()
        });
        stage.target = cpui::Offscreen::new(620.0, 1200.0, 1.0).unwrap();
        stage.app.frame.open_page(PageId::Hotkeys);
        stage.frames(3);
        assert!(stage.says(assigned), "{language}");
        assert!(stage.says(unassigned), "{language}");
        stage.click(Role::Button, configure);
        assert_eq!(saved_hotkey(&stage,"stop_voice"),serde_json::json!(["Ctrl","S"]));
        if language == "en" {
            stage.click(Role::Button, "Stop speech: Ctrl + S");
            press_keys(&mut stage, 't', true, false, false);
            stage.frames_until("save preferred shortcut", |stage| saved_hotkey(stage,"stop_voice") == serde_json::json!(["Ctrl","T"]));
        }
        assert_eq!(stage.app.keys.calls(), ["pause","configure"]);
        stage.app.frame.open_page(PageId::Translation);
        stage.frames_until("submit one batch", |stage| stage.app.keys.calls().len() == 3);
        let key = if language == "en" { "T" } else { "S" };
        assert_eq!(stage.app.keys.calls()[2],format!("stop_voice Ctrl+{key}, toggle_voice_mute Ctrl+M, open_quick_chat Ctrl+Shift+Q"));
        assert!(run.link.shutdown(TIMEOUT));
    }
}

// CT-13 (docs/spec/contracts.md): the page identifies the action that kept the shortcut.
#[test]
fn quick_chat_names_the_action_that_already_uses_its_default() {
    for (language, reason) in [
        ("en", "Ctrl+Shift+Q is already assigned to “Stop speech”."),
        ("ja", "Ctrl+Shift+Qは「読み上げを停止」に割り当て済みです。"),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        let run = Run::start_with(|settings, _| {
            settings["UI_LANGUAGE"] = serde_json::json!(language);
            settings["HOTKEYS"] = serde_json::json!({"stop_voice": ["Shift", "Ctrl", "Q"]});
        });
        run.ready();
        let mut stage = stage_on(&run, PageId::Hotkeys);
        stage.target = cpui::Offscreen::new(620.0, 1200.0, 1.0).unwrap();
        stage.frames(3);
        assert_eq!(saved_hotkey(&stage, "open_quick_chat"), serde_json::Value::Null);
        assert!(stage.says(reason), "{language}");
        assert!(run.link.shutdown(TIMEOUT));
    }
}

// CT-13 (docs/spec/contracts.md): losing focus on the Hotkeys page resumes hotkeys and cancels recording.
#[test]
fn losing_focus_on_the_hotkeys_page_resumes_hotkeys_and_cancels_recording() {
    use astarot_platform::hotkey::ShortcutStatus;

    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Translation);
    stage.app.keys = Arc::new(KeysOnRecord {
        desktop: Some(ShortcutStatus::Active {
            configurable: true,
            assigned: std::collections::HashMap::from([("open_quick_chat".into(), "Ctrl+Shift+Q".into())]).into(),
        }),
        ..Default::default()
    });
    stage.target = cpui::Offscreen::new(620.0, 1200.0, 1.0).unwrap();

    // Opening the Hotkeys page while focused shows Quick Chat directly and pauses desktop hotkeys.
    stage.app.frame.open_page(PageId::Hotkeys);
    stage.frames(3);
    assert!(stage.app.hotkeys.is_paused());
    assert!(stage.says("Hotkeys pause while this page has focus."));
    assert!(stage.find(Role::Button, "Open quick chat: Ctrl + Shift + Q").is_some());
    assert!(stage.says("Desktop shortcut: Ctrl+Shift+Q"));
    assert_eq!(stage.app.keys.calls(), ["pause"]);

    // Starting recording and losing focus (switching to desktop shortcut settings, another app,
    // or minimizing on Wayland) cancels recording and resumes hotkeys.
    stage.click(Role::Button, "Stop speech: Not set");
    assert_eq!(stage.app.hotkeys.recording(), Some("stop_voice"));
    stage.ctx.set_window_focused(false);
    stage.frames(3);
    assert!(!stage.app.hotkeys.is_paused());
    assert_eq!(stage.app.hotkeys.recording(), None);
    assert!(stage.says("Hotkeys pause while this page has focus."));
    let before = stage.node(Role::Button, "Stop speech: Not set").bounds().unwrap();
    assert_eq!(stage.app.keys.calls(), ["pause", "open_quick_chat Ctrl+Shift+Q"]);

    // Returning focus to the Hotkeys page pauses hotkeys again without moving the rows.
    stage.ctx.set_window_focused(true);
    stage.frames(3);
    assert!(stage.app.hotkeys.is_paused());
    assert!(stage.says("Hotkeys pause while this page has focus."));
    assert_eq!(stage.node(Role::Button, "Stop speech: Not set").bounds(), Some(before));
    assert_eq!(stage.app.keys.calls(), ["pause", "open_quick_chat Ctrl+Shift+Q", "pause"]);
    assert!(run.link.shutdown(TIMEOUT));
}

// CT-13 (docs/spec/contracts.md): losing focus on Saved phrases resumes hotkeys and refocusing pauses them again.
#[test]
fn losing_focus_on_saved_phrases_resumes_hotkeys_and_refocusing_pauses_again() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let exp = <Option<astarot_core::protocol::input::ExperimentalFeaturesChange> as astarot_core::protocol::input::FromRequest>::from_request(&serde_json::json!({ "saved_phrases": true }));
    let id = run.link.request_command(astarot_core::dispatch::CoreCommand::SetExperimentalFeatures(exp));
    eventually("saved phrases feature enabled", || run.link.take_reply(id).is_some());
    let mut stage = stage_on(&run, PageId::SavedPhrases);
    stage.frames(3);
    assert!(stage.app.hotkeys.is_paused());
    assert!(stage.says(&astarot_i18n::keys::config_page::hotkeys::DISABLED_NOTICE.to_string()));

    stage.app.keys.forget();
    stage.ctx.set_window_focused(false);
    stage.frames(3);
    assert!(!stage.app.hotkeys.is_paused());
    assert!(!stage.says(&astarot_i18n::keys::config_page::hotkeys::DISABLED_NOTICE.to_string()));
    assert_eq!(stage.app.keys.calls(), ["unregister_all", "register open_quick_chat Ctrl+Shift+Q"]);

    stage.app.keys.forget();
    stage.ctx.set_window_focused(true);
    stage.frames(3);
    assert!(stage.app.hotkeys.is_paused());
    assert_eq!(stage.app.keys.calls(), ["unregister_all"]);
    assert!(run.link.shutdown(TIMEOUT));
}

// CT-13 (docs/spec/contracts.md): pause shortcuts during recording and restore them on exit.
#[test]
fn a_hotkey_is_recorded_checked_and_saved_and_the_keys_are_paused_while_the_page_is_shown() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    // Shown, the page drops the hotkeys and changes no key.
    assert_eq!(stage.app.keys.calls(), ["unregister_all"]);
    assert!(stage.says("Hotkeys pause while this page has focus."));
    assert_eq!(saved_hotkey(&stage, "stop_voice"), serde_json::Value::Null);

    // The button waits for keys; the first key pressed with the modifiers held is taken.
    stage.click(Role::Button, "Stop speech: Not set");
    assert!(stage.says("Esc cancels."));
    assert_eq!(stage.focused(), Some((Role::Button, "Stop speech: Press a key…".to_owned())));
    press_keys(&mut stage, 's', true, true, false);
    stage.frames_until("the core saves the keys", |stage| saved_hotkey(stage, "stop_voice") == serde_json::json!(["Ctrl", "Shift", "S"]));
    // The core saves the keys before it answers: the rows take the next press once it has.
    let mute_row = "Mute or unmute ASTAROT's audio output: Not set";
    stage.frames_until("the rows are free again", |stage| stage.find(Role::Button, mute_row).is_some_and(|row| !row.is_disabled()));
    assert!(stage.find(Role::Button, "Stop speech: Ctrl + Shift + S").is_some());
    // They were tried before they were saved, under an id of no action.
    assert!(stage.app.keys.calls().contains(&"register hotkeys_page.trial Ctrl+Shift+S".to_owned()), "{:?}", stage.app.keys.calls());

    // The same keys for another action are refused, in words, and nothing is sent.
    stage.click(Role::Button, "Mute or unmute ASTAROT's audio output: Not set");
    press_keys(&mut stage, 's', true, true, false);
    assert!(stage.says("Ctrl + Shift + S is already assigned to “Stop speech”. Choose another shortcut, or clear that one first."));
    stage.frames(5);
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // The Quick Chat default participates in the same conflict check.
    stage.click(Role::Button, mute_row);
    press_keys(&mut stage, 'q', true, true, false);
    assert!(stage.says("Ctrl + Shift + Q is already assigned to “Open quick chat”."));
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // Keys another program holds are refused the same way.
    stage.click(Role::Button, "Mute or unmute ASTAROT's audio output: Not set");
    press_keys(&mut stage, 'q', true, false, true);
    assert!(stage.says("The hotkey (Ctrl + Alt + Q) for \"Mute or unmute ASTAROT's audio output\""));
    stage.frames(5);
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // Esc stops waiting: nothing is taken, and the row says its keys again.
    stage.click(Role::Button, "Mute or unmute ASTAROT's audio output: Not set");
    press_keys(&mut stage, cpui::Key::Escape, false, false, false);
    assert!(!stage.says("Esc cancels."));
    press_keys(&mut stage, 'm', true, false, false);
    stage.frames(5);
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // A single key is taken too, and the keys of the switches are behind "More settings".
    stage.click(Role::Button, "More settings");
    stage.click(Role::Button, "Toggle Translation: Not set");
    press_keys(&mut stage, cpui::Key::F7, false, false, false);
    stage.frames_until("the core saves the key", |stage| saved_hotkey(stage, "toggle_translation") == serde_json::json!(["F7"]));
    stage.frames_until("the rows are free again", |stage| stage.find(Role::Button, "Clear shortcut: Stop speech").is_some_and(|button| !button.is_disabled()));

    // Clear removes the keys.
    stage.click(Role::Button, "Clear shortcut: Stop speech");
    stage.frames_until("the core clears the keys", |stage| saved_hotkey(stage, "stop_voice") == serde_json::Value::Null);
    assert!(stage.find(Role::Button, "Stop speech: Not set").is_some());

    // Another page shown: the saved keys are bound again, the cleared one not.
    stage.app.keys.forget();
    stage.app.frame.open_page(PageId::Translation);
    // The keys are bound again once the core has answered the change: that takes real time.
    stage.frames_until("the saved keys are bound again", |stage| {
        stage.app.keys.calls() == ["unregister_all", "register open_quick_chat Ctrl+Shift+Q", "register toggle_translation F7"]
    });
    // Shown again, the page drops them again, once.
    stage.app.keys.forget();
    stage.app.frame.open_page(PageId::Hotkeys);
    stage.frames_until("the page drops the keys", |stage| stage.app.keys.calls() == ["unregister_all"]);
    stage.frames(3);
    assert_eq!(stage.app.keys.calls(), ["unregister_all"]);
    assert!(run.link.shutdown(TIMEOUT));
}

/// An action whose experimental feature is off keeps its keys and has no row to clear them in.
#[test]
fn keys_of_an_action_whose_feature_is_off_are_refused_with_the_feature_to_turn_on() {
    let everything_off = serde_json::json!({});
    let talk_on = serde_json::json!({ "talk_ai_conversation": true });
    for (language, features, key, row, refusal) in [
        ("en", &everything_off, '1', "Stop speech: Not set", "Ctrl + 1 is already assigned to “Key for saved phrase 1”. Choose another shortcut, or turn on “Saved phrases” under Settings → “Experimental” and clear that one first."),
        ("en", &everything_off, '2', "Stop speech: Not set", "Ctrl + 2 is already assigned to “End the Talk AI conversation”. Choose another shortcut, or turn on “Talk AI” under"),
        ("en", &everything_off, '3', "Stop speech: Not set", "or turn on “Talk AI” under"),
        ("en", &talk_on, '3', "Stop speech: Not set", "or turn on “Talk AI proxy conversation” under"),
        ("ja", &everything_off, '1', "読み上げを停止: 未割り当て", "Ctrl + 1は「定型文1のホットキー」に割り当て済みです。別のキーを選ぶか、「設定」→「実験的機能」で「定型文」をオンにしてから、そちらのキーを外してください。"),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        let run = Run::start_with(|settings, _| {
            settings["UI_LANGUAGE"] = serde_json::json!(language);
            settings["EXPERIMENTAL_FEATURES"] = features.clone();
            settings["HOTKEYS"] = serde_json::json!({ "saved_phrase_1": ["Ctrl", "1"], "talk_ai_stop": ["Ctrl", "2"], "talk_ai_resume": ["Ctrl", "3"] });
        });
        run.ready();
        let mut stage = stage_on(&run, PageId::Hotkeys);
        stage.click(Role::Button, row);
        press_keys(&mut stage, key, true, false, false);
        assert!(stage.says(refusal), "{language} {features} Ctrl+{key}");
        stage.frames(5);
        assert_eq!(saved_hotkey(&stage, "stop_voice"), serde_json::Value::Null);
        assert_eq!(saved_hotkey(&stage, "saved_phrase_1"), serde_json::json!(["Ctrl", "1"]), "the keys of a feature that is off are kept");
        assert!(run.link.shutdown(TIMEOUT));
    }
}

/// The steps the refusal gives lead to the keys: the feature on, its page, the clear button.
#[test]
fn the_keys_of_a_feature_that_was_off_can_be_freed_as_the_refusal_says() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| settings["HOTKEYS"] = serde_json::json!({ "saved_phrase_1": ["Ctrl", "1"] }));
    run.ready();
    let mut stage = stage_on(&run, PageId::ExperimentalFeatures);
    stage.click(Role::Switch, "Saved phrases");
    stage.frames_until("the feature is on", |stage| astarot_ui::saved_phrases_page::is_on(stage.app.config()));

    // From the phrases' page the keys of the Hotkeys page are named too.
    stage.app.frame.open_page(PageId::SavedPhrases);
    stage.frames(3);
    stage.click(Role::Button, "Key for saved phrase 2: Not set");
    press_keys(&mut stage, 'q', true, true, false);
    assert!(stage.says("Ctrl + Shift + Q is already assigned to “Open quick chat”. Choose another shortcut, or clear that one first."));

    stage.click(Role::Button, "Clear shortcut: Key for saved phrase 1");
    stage.frames_until("the core clears the keys", |stage| saved_hotkey(stage, "saved_phrase_1") == serde_json::Value::Null);

    stage.app.frame.open_page(PageId::Hotkeys);
    let row = "Stop speech: Not set";
    stage.frames_until("the rows are free", |stage| stage.find(Role::Button, row).is_some_and(|row| !row.is_disabled()));
    stage.click(Role::Button, row);
    press_keys(&mut stage, '1', true, false, false);
    stage.frames_until("the core saves the keys", |stage| saved_hotkey(stage, "stop_voice") == serde_json::json!(["Ctrl", "1"]));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn keys_that_come_with_the_starting_keys_repeat_in_one_frame_are_taken() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    // Space on the row starts the wait; Space held repeats, and the keys pressed next come in
    // the same frame as a repeat of it.
    stage.tab_to(Role::Button, "Stop speech: Not set");
    // Space comes as a key and as a shortcut, as the keyboard gives it.
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods::default(), key: cpui::Key::Space.into() });
    stage.key(cpui::Key::Space);
    assert!(stage.says("Esc cancels."));
    // A frame of the repeat alone, as a shortcut and as a key that presses the button: the wait
    // goes on.
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods::default(), key: cpui::Key::Space.into() });
    stage.key(cpui::Key::Space);
    assert!(stage.says("Esc cancels."), "a repeat does not end the wait");
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods::default(), key: cpui::Key::Space.into() });
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods { cmd: false, ctrl: true, alt: false, shift: true }, key: 's'.into() });
    stage.frames_until("the core saves the keys after the repeat", |stage| saved_hotkey(stage, "stop_voice") == serde_json::json!(["Ctrl", "Shift", "S"]));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn keys_saved_where_they_cannot_be_bound_are_said_under_their_row() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    // Saved before, and held by another program: binding them on leaving fails.
    let config = run.link.backend().core().config();
    let hotkeys = <Option<astarot_core::protocol::input::HotkeysChange> as astarot_core::protocol::input::FromRequest>::from_request(&serde_json::json!({ "stop_voice": ["Ctrl", "Alt", "Q"] }));
    run.link.request_command(astarot_core::dispatch::CoreCommand::SetHotkeys(hotkeys));
    eventually("the core saves the keys", || config.hotkeys().hotkeys.keys("stop_voice") == Some(&["Ctrl".to_owned(), "Alt".to_owned(), "Q".to_owned()][..]));
    stage.app.frame.open_page(PageId::Translation);
    stage.frames(3);
    stage.app.frame.open_page(PageId::Hotkeys);
    stage.frames(3);
    assert!(stage.says("The hotkey (Ctrl + Alt + Q) for \"Stop speech\" is unavailable because it is in use by another application."));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Chat reading (OCR) page

#[test]
fn the_ocr_page_reads_its_status_and_saves_where_and_how_often_it_reads() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Ocr);

    // Shown, the page reads the readiness and what chat reading does; it starts nothing.
    stage.frames_until("the page has read the core", |stage| stage.app.ocr.readiness().is_some() && stage.app.ocr.capture().is_some());
    assert!(!stage.says("Checking chat reading status…"));
    assert!(stage.says("Chat reading is off."));
    assert_eq!(stage.app.ocr.capture().and_then(|capture| capture["active"].as_bool()), Some(false));
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // The language is chosen with the keyboard, and the readiness is read again for it.
    stage.tab_to(Role::ComboBox, "Source language");
    stage.key(Key::Down);
    stage.frames_until("the core saves the language", |stage| stage.app.config().read(keys::OCR_SOURCE_LANGUAGE) != "auto");
    let language = stage.app.config().read(keys::OCR_SOURCE_LANGUAGE);
    stage.frames_until("the readiness is of the new language", |stage| {
        stage.app.ocr.readiness().and_then(|readiness| readiness["language"].as_str().map(str::to_owned)) == Some(language.clone())
    });

    stage.click(Role::Button, "More settings");
    // The window name: an empty one is not sent, and the reason is said; one that is, is saved
    // trimmed on Enter.
    let name = "Window name";
    stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, name).is_disabled());
    stage.click(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.key(Key::Enter);
    assert!(stage.says("The window name is empty."));
    assert_eq!(stage.app.config().read(keys::OCR_WINDOW_TITLE), "VRChat");
    stage.type_text("  VRChat Beta ");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the name", |stage| stage.app.config().read(keys::OCR_WINDOW_TITLE) == "VRChat Beta");

    // A step of the keyboard on a slider is saved at once.
    stage.tab_to(Role::Slider, "Capture interval (ms)");
    stage.key(Key::Right);
    stage.frames_until("the core saves the interval", |stage| stage.app.config().read(keys::OCR_POLL_INTERVAL_MS) == 800);
    stage.tab_to(Role::Slider, "Minimum confidence");
    stage.key(Key::Left);
    stage.frames_until("the core saves the confidence", |stage| (stage.app.config().read(keys::OCR_MIN_CONFIDENCE) - 0.84).abs() < 1e-9);

    // Moving the left edge narrows the area, which stays inside the window.
    stage.tab_to(Role::Slider, "Desktop window reading area: Left (%)");
    stage.key(Key::Right);
    stage.frames_until("the core saves the area", |stage| stage.app.config().read_json(keys::OCR_CAPTURE_REGION)["x"].as_f64() == Some(0.01));
    assert_eq!(stage.app.config().read_json(keys::OCR_CAPTURE_REGION)["width"].as_f64(), Some(0.99));
    stage.frames_until("the area can be put back", |stage| !stage.node(Role::Button, "Use the whole window").is_disabled());
    stage.click(Role::Button, "Use the whole window");
    stage.frames_until("the core saves the whole window", |stage| stage.app.config().read_json(keys::OCR_CAPTURE_REGION)["x"].as_f64() == Some(0.0));

    // The preview and sliders describe the same crop. Dragging previews both axes locally,
    // then sends the window crop on release without changing the headset crop.
    stage.frames(4);
    let headset = stage.app.config().read_json(keys::OCR_VR_CAPTURE_REGION);
    let bounds = stage.node(Role::Image, "Desktop window reading area").bounds().unwrap();
    let (x, y) = (bounds.x0 as f32 + 5., bounds.y0 as f32 + 5.);
    stage.ctx.input.pointer = Some((x, y));
    stage.frames(1);
    stage.ctx.input.pressed = true;
    stage.ctx.input.down = true;
    stage.frames(1);
    stage.ctx.input.pressed = false;
    stage.ctx.input.pointer = Some((x + (bounds.width() as f32 - 10.) * 0.25, y + (bounds.height() as f32 - 10.) * 0.5));
    stage.frames(3);
    assert_eq!(stage.node(Role::Image, "Desktop window reading area").value(), Some("75% × 50%"));
    assert_eq!(stage.app.config().read_json(keys::OCR_CAPTURE_REGION)["x"].as_f64(), Some(0.));
    stage.ctx.input.down = false;
    stage.ctx.input.released = true;
    stage.frames(1);
    stage.ctx.input.pointer = None;
    stage.ctx.input.released = false;
    stage.frames_until("the core saves the dragged corner", |stage| {
        stage.app.config().read(keys::OCR_CAPTURE_REGION).coordinates() == Some([0.25, 0.5, 0.75, 0.5])
    });
    assert_eq!(stage.app.config().read_json(keys::OCR_VR_CAPTURE_REGION), headset);

    // Another page chosen while a name is typed and not saved: it is saved as the page goes.
    stage.click(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.type_text("VRChat");
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::OCR_WINDOW_TITLE) == "VRChat");
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Translation page

/// They were on the control panel, which has no settings now.
#[test]
fn the_languages_of_the_default_workflow_and_its_translator_are_set_on_the_translation_page() {
    use astarot_i18n::keys::{cpui::settings::translation as own, io_flow, main_page as text, vr_panel::language::PRESET_NUMBER};
    let _language = astarot_i18n::testing::use_language("ja");
    let run = Run::start();
    run.ready();
    let core = Arc::clone(run.link.backend().core());
    let saved = core.save_project(core.default_project().duplicate("字幕のみ".into())).unwrap();
    let mut stage = stage_on(&run, PageId::Translation);
    let (yours, target) = (text::YOUR_LANGUAGE.to_string(), text::TARGET_LANGUAGE.to_string());
    let field = |stage: &Stage<Host>, name: &str| stage.node(Role::ComboBox, name).value().unwrap_or_default().to_owned();
    stage.frames_until("the choices are read", |stage| !stage.node(Role::ComboBox, &yours).is_disabled());
    assert!(stage.says(&own::LANGUAGES_TITLE.to_string()) && stage.says(&own::LANGUAGES_DESCRIPTION.to_string()));
    assert_eq!((field(&stage, &yours), field(&stage, &target)), ("日本語（日本）".into(), "英語（アメリカ）".into()));

    // Typed by its English name on a Japanese screen, and saved with the preset in use.
    assert!(stage.app.frame.open_setting("translation.your_language"));
    stage.frames_until("the keyboard is on the language", |stage| stage.focused() == Some((Role::ComboBox, yours.clone())));
    stage.key(Key::SelectAll);
    stage.type_text("Korean");
    stage.key(Key::Enter);
    let own_language = |stage: &Stage<Host>, preset: &str| stage.app.config().get("SELECTED_YOUR_LANGUAGES")[preset]["1"]["language"].clone();
    stage.frames_until("the core has the language", |stage| own_language(stage, "1") == "Korean");
    stage.frames_until("the page shows it", |stage| field(stage, &yours) == "韓国語（韓国）");

    // A second language to translate into, which alone can be removed again.
    let (add, remove) = (text::ADD_TARGET_LANGUAGE.to_string(), text::REMOVE_TARGET_LANGUAGE.to_string());
    assert!(stage.find(Role::Button, &remove).is_none());
    stage.click(Role::Button, &add);
    stage.frames_until("there are two", |stage| stage.find(Role::ComboBox, &format!("{target} 2")).is_some());
    stage.frames_until("it can be removed", |stage| stage.find(Role::Button, &remove).is_some_and(|button| !button.is_disabled()));
    stage.click(Role::Button, &remove);
    stage.frames_until("there is one", |stage| stage.find(Role::ComboBox, &target).is_some() && stage.find(Role::Button, &remove).is_none());

    let swap = text::SWAP_BUTTON_LABEL.to_string();
    stage.frames_until("they can be swapped", |stage| !stage.node(Role::Button, &swap).is_disabled());
    stage.click(Role::Button, &swap);
    stage.frames_until("they are swapped", |stage| (field(stage, &yours), field(stage, &target)) == ("英語（アメリカ）".into(), "韓国語（韓国）".into()));

    // No translator is ready. A compatible service can be selected for setup before it has a key.
    let opener = format!("{}: {}", text::TRANSLATOR, astarot_ui::language_settings::engine_label("CTranslate2"));
    stage.frames_until("the translator can be chosen", |stage| stage.find(Role::Button, &opener).is_some_and(|button| !button.is_disabled()));
    stage.click(Role::Button, &opener);
    let deepl = astarot_ui::language_settings::engine_label("DeepL_API");
    let listed = |stage: &Stage<Host>| [Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio].into_iter().find_map(|role| stage.find(role, &deepl));
    stage.frames_until("the menu is open", |stage| listed(stage).is_some());
    assert!(!listed(&stage).unwrap().is_disabled(), "DeepL is available for setup");
    assert!(stage.says(&own::TRANSLATOR_SETUP.to_string()));
    stage.key(Key::Escape);

    // Another preset has languages of its own.
    assert!(stage.app.frame.open_setting("translation.preset"));
    let preset = io_flow::LANGUAGE_PRESET.to_string();
    stage.frames_until("the keyboard is on the preset", |stage| stage.focused() == Some((Role::ComboBox, preset.clone())));
    stage.key(Key::Down);
    stage.frames_until("the second preset is in use", |stage| {
        field(stage, &preset) == astarot_i18n::tr!(PRESET_NUMBER, n = 2).to_string() && field(stage, &yours) == "日本語（日本）"
    });
    assert_eq!(own_language(&stage, "1"), "English");

    // A saved workflow keeps its own.
    assert_eq!(core.saved_projects().into_iter().find(|project| project.id == saved.id).unwrap().languages(), saved.languages());
}

#[test]
fn the_translation_page_checks_what_is_typed_hides_keys_and_asks_for_a_non_commercial_license() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Translation);

    // Shown, the page reads what the core keeps; no server is checked and nothing is downloaded.
    stage.frames_until("the page has read the core", |stage| {
        stage.app.translation.connected(Server::LmStudio).is_some() && stage.app.translation.connected(Server::Ollama).is_some()
    });
    assert_eq!(stage.app.translation.connected(Server::LmStudio), Some(false));
    assert!(stage.says("LM Studio connection required"));
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // A key the core refuses by its form: the reason is said, nothing is saved, and the field
    // does not keep what was typed.
    let key = "Gemini API key";
    // The model catalog can move the fields between aiming the pointer and pressing.
    assert!(stage.app.frame.open_setting("translation.gemini_auth_key"));
    stage.frames_until("the keyboard is on the key field", |stage| stage.focused() == Some((Role::PasswordInput, key.to_owned())));
    stage.type_text("too-short");
    stage.key(Key::Enter);
    stage.frames_until("the core refuses the key", |stage| stage.says("The Gemini API key is too short."));
    assert!(!stage.app.config().read(keys::AUTH_KEYS).has("Gemini_API"));
    assert!(!stage.says("too-short"), "what was typed is not shown");
    // The field itself is empty: a masked draft would not show either.
    assert_eq!(stage.node(Role::PasswordInput, key).value().unwrap_or_default(), "", "what was typed is not kept");
    assert!(stage.says("Not saved"));

    // An address without http:// is not sent, and Escape puts the saved one back.
    let url = "LM Studio URL";
    let saved_url = stage.app.config().translation().lmstudio_url;
    assert!(stage.app.frame.open_setting("translation.lmstudio_url"));
    stage.frames_until("the keyboard is on the URL", |stage| stage.focused() == Some((Role::TextInput, url.to_owned())));
    clear_field(&mut stage, url);
    stage.type_text("localhost:1234");
    stage.key(Key::Enter);
    assert!(stage.says("Enter the address of the LM Studio server, starting with http:// or https://"));
    assert_eq!(stage.app.config().translation().lmstudio_url, saved_url);
    stage.key(Key::Escape);
    stage.frames(2);
    assert_eq!(stage.node(Role::TextInput, url).value(), Some(saved_url.as_str()));

    // The temperature, under "More settings": one out of range is not sent; one in range is
    // saved on Enter.
    // The page is long: the setting is reached as a search result reaches it, which opens the
    // fold and puts the keyboard on the field.
    let temperature = "Temperature";
    assert!(stage.app.frame.open_setting("translation.temperature"));
    stage.frames_until("the fold opens on the field", |stage| stage.focused() == Some((Role::TextInput, temperature.to_owned())));
    stage.type_text("3");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a temperature from 0 to 2 with at most two decimal places"));
    assert_eq!(stage.app.config().translation().llm_temperature, "");
    clear_field(&mut stage, temperature);
    stage.type_text("0.3");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the temperature", |stage| stage.app.config().translation().llm_temperature == "0.3");

    // A model with a non-commercial license is used only after its license was agreed to.
    let config = run.link.backend().core().config();
    config
        .write_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT, serde_json::json!({ "m2m100_418M-ct2-int8": true, "nllb-200-distilled-600M-ct2-int8": true }))
        .expect("the models on this PC are set");
    let model = "Translation model";
    stage.frames_until("the model can be chosen", |stage| !stage.node(Role::ComboBox, model).is_disabled());
    // The page is long: the row is reached as a search result reaches it.
    assert!(stage.app.frame.open_setting("translation.model"));
    stage.frames_until("the keyboard is on the model", |stage| stage.focused() == Some((Role::ComboBox, model.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the license is asked for", |stage| stage.find(Role::Button, "Use this model").is_some());
    assert!(stage.node(Role::Button, "Use this model").is_disabled(), "not before the license is agreed to");
    stage.click(Role::Button, "Cancel");
    stage.frames(3);
    assert_eq!(stage.app.config().translation().weight_type, "m2m100_418M-ct2-int8", "nothing was sent");

    // The page is long: the row is reached as a search result reaches it.
    assert!(stage.app.frame.open_setting("translation.model"));
    stage.frames_until("the keyboard is on the model", |stage| stage.focused() == Some((Role::ComboBox, model.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the license is asked for again", |stage| stage.find(Role::Button, "Use this model").is_some());
    stage.click(Role::CheckBox, "I have read the license and will use this model only for non-commercial purposes.");
    stage.click(Role::Button, "Use this model");
    stage.frames_until("the core saves the model", |stage| stage.app.config().translation().weight_type == "nllb-200-distilled-600M-ct2-int8");
    assert!(stage.says("Non-commercial license (CC-BY-NC-4.0)"));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn deleting_a_key_leaves_the_keyboard_on_the_keys_field() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Translation);
    let saved = |stage: &Stage<Host>| stage.app.config().read(keys::AUTH_KEYS).has("DeepL_API");
    stage.app.config().update_key(keys::AUTH_KEYS, "DeepL_API", Some("synthetic-saved")).expect("a key is saved");
    assert!(stage.app.frame.open_setting("translation.deepl_auth_key"));
    stage.frames(3);
    // The question asks first, on the button that keeps the key.
    stage.tab_to(Role::Button, "DeepL API key: Delete the key");
    stage.key(Key::Space);
    assert_eq!(stage.focused(), Some((Role::Button, "DeepL API key: Cancel".to_owned())));
    press_away(&mut stage, "DeepL API key: Confirm deletion");
    stage.frames_until("the core deletes the key", |stage| !saved(stage));
    stage.frames(3);
    assert_eq!(stage.focused(), Some((Role::PasswordInput, "DeepL API key".to_owned())));
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Speech recognition page

#[test]
fn removing_a_word_leaves_the_keyboard_on_the_next_word_or_the_field_that_adds_more() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| settings["MIC_WORD_FILTER"] = serde_json::json!(["spam", "ham", "eggs"]));
    run.ready();
    let mut stage = stage_on(&run, PageId::Transcription);
    let filter = (Role::TextInput, "Mic input word filter".to_owned());
    for (word, back, next) in [("ham", 2, (Role::Button, "Remove eggs".to_owned())), ("eggs", 1, filter.clone()), ("spam", 1, filter)] {
        // The words are before the field that adds more.
        assert!(stage.app.frame.open_setting("transcription.mic_word_filter"));
        stage.frames_until("the keyboard is on the field", |stage| stage.focused().is_some_and(|(role, _)| role == Role::TextInput));
        for _ in 0..back {
            stage.ctx.input.shift = true;
            stage.key(Key::Tab);
            stage.ctx.input.shift = false;
        }
        press_away(&mut stage, &format!("Remove {word}"));
        assert_eq!(stage.focused(), Some(next), "after {word}");
    }
    assert!(stage.app.config().transcription().mic_word_filter.is_empty());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_transcription_page_saves_the_word_filter_the_timeouts_the_address_and_the_engine() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Transcription);

    // Shown, the page asks no service and downloads nothing.
    let engine = "Transcription engine used for speech recognition";
    stage.frames_until("the engine can be chosen", |stage| !stage.node(Role::ComboBox, engine).is_disabled());
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // The word filter: Enter adds the words typed, split at commas and without the doubles; a
    // word's button removes it.
    let filter = "Mic input word filter";
    assert!(stage.app.frame.open_setting("transcription.mic_word_filter"));
    stage.frames_until("the keyboard is on the word filter", |stage| stage.focused() == Some((Role::TextInput, filter.to_owned())));
    stage.type_text(" spam , ham,spam");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the words", |stage| stage.app.config().transcription().mic_word_filter == ["spam", "ham"]);
    stage.frames_until("the field empties", |stage| stage.node(Role::TextInput, filter).value().unwrap_or_default().is_empty());
    // The buttons take a press again once the core has answered the change before.
    stage.frames_until("the word's button can be pressed", |stage| !stage.node(Role::Button, "Remove spam").is_disabled());
    // By the keyboard, back from the field to the word's button: a press by the pointer can
    // miss a button that the list moved meanwhile.
    for _ in 0..6 {
        if stage.focused() == Some((Role::Button, "Remove spam".to_owned())) {
            break;
        }
        stage.ctx.input.shift = true;
        stage.ctx.input.keys.push(Key::Tab);
        stage.frames(1);
        stage.ctx.input.shift = false;
        stage.frames(2);
    }
    assert_eq!(stage.focused(), Some((Role::Button, "Remove spam".to_owned())));
    stage.key(Key::Space);
    stage.frames_until("the core removes the word", |stage| stage.app.config().transcription().mic_word_filter == ["ham"]);

    // A record timeout longer than the phrase timeout is not sent; once the phrase timeout is
    // longer, it is.
    let record = "Mic input record timeout";
    let phrase = "Mic input phrase timeout";
    assert_eq!((stage.app.config().transcription().mic_record_timeout, stage.app.config().transcription().mic_phrase_timeout), (3, 3));
    assert!(stage.app.frame.open_setting("transcription.mic_record_timeout"));
    stage.frames_until("the keyboard is on the record timeout", |stage| stage.focused() == Some((Role::ComboBox, record.to_owned())));
    stage.key(Key::Down);
    assert!(stage.says("The record timeout cannot be longer than the phrase timeout."));
    assert_eq!(stage.app.config().transcription().mic_record_timeout, 3, "nothing was sent");
    assert!(stage.app.frame.open_setting("transcription.mic_phrase_timeout"));
    stage.frames_until("the keyboard is on the phrase timeout", |stage| stage.focused() == Some((Role::ComboBox, phrase.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the phrase timeout", |stage| stage.app.config().transcription().mic_phrase_timeout == 4);
    assert!(stage.app.frame.open_setting("transcription.mic_record_timeout"));
    stage.frames_until("the keyboard is on the record timeout again", |stage| stage.focused() == Some((Role::ComboBox, record.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the record timeout", |stage| stage.app.config().transcription().mic_record_timeout == 4);

    // One's own server: an address the core refuses is said, a good one is saved.
    let url = "Custom Whisper server URL";
    assert!(stage.app.frame.open_setting("transcription.custom_whisper_url"));
    stage.frames_until("the keyboard is on the address", |stage| stage.focused() == Some((Role::TextInput, url.to_owned())));
    stage.type_text("ftp://example.com");
    stage.key(Key::Enter);
    stage.frames_until("the core refuses the address", |stage| stage.says("The URL is invalid or the server could not be reached."));
    assert_eq!(stage.app.config().transcription().custom_url, "", "the address was not saved");
    assert!(stage.app.frame.open_setting("transcription.custom_whisper_url"));
    stage.frames_until("the keyboard is on the address again", |stage| stage.focused() == Some((Role::TextInput, url.to_owned())));
    clear_field(&mut stage, url);
    stage.type_text("http://127.0.0.1:8000/v1");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the address", |stage| stage.app.config().transcription().custom_url == "http://127.0.0.1:8000/v1");

    // The engine is chosen among the ones the core says it can use; the others are listed in the
    // engine section's info hint with what they need.
    let config = run.link.backend().core().config();
    assert_eq!(config.transcription().engine, None, "none is chosen in a new profile");
    let has_hint = |stage: &Stage<Host>, needle: &str| {
        stage
            .ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.description().is_some_and(|d| d.contains(needle)))
    };
    assert!(has_hint(&stage, "Groq Whisper: Register its API key"));
    config.write_json(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS, serde_json::json!({ "Deepgram": true })).expect("the usable engines are set");
    assert!(stage.app.frame.open_setting("transcription.engine"));
    stage.frames_until("the keyboard is on the engine", |stage| stage.focused() == Some((Role::ComboBox, engine.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the engine", |stage| stage.app.config().transcription().engine.as_deref() == Some("Deepgram"));
    assert!(!stage.app.transcription.engine_not_chosen());
    assert!(!has_hint(&stage, "Deepgram: Register its API key"), "a usable engine is not listed as one that needs something");
    drop(stage);
    let restarted = run.restart();
    let saved = restarted.link.backend().core().config().transcription();
    assert_eq!(saved.mic_word_filter, ["ham"]);
    assert_eq!((saved.mic_record_timeout, saved.mic_phrase_timeout), (4, 4));
    assert_eq!(saved.custom_url, "http://127.0.0.1:8000/v1");
    assert_eq!(saved.engine.as_deref(), Some("Deepgram"));
}
// ------------------------------------------------------------------------- the TTS page

#[test]
fn the_tts_page_saves_what_is_read_the_voice_the_engine_and_the_monitor() {
    let _language = astarot_i18n::testing::use_language("en");
    // VOICEVOX is looked for on a server of the test's own, not at its usual port of this PC:
    // it counts the connections and closes each at once.
    let engine_server = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let engine_url = format!("http://{}", engine_server.local_addr().expect("its address"));
    let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&reached);
    std::thread::spawn(move || {
        for stream in engine_server.incoming().flatten() {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            drop(stream);
        }
    });
    let run = Run::start_with(move |settings, _| settings["VOICE_SETTINGS"]["voicevox_url"] = serde_json::json!(engine_url));
    run.ready();
    let mut stage = stage_on(&run, PageId::Tts);
    let voice = |stage: &Stage<Host>, field: &str| stage.app.config().get("VOICE_SETTINGS")[field].as_str().unwrap_or_default().to_owned();

    // Shown, the page reaches no engine and downloads nothing.
    let mode = "Chat voice";
    stage.frames_until("what is read can be chosen", |stage| !stage.node(Role::ComboBox, mode).is_disabled());
    assert!(stage.app.tts.engine_result().is_none(), "no engine was checked");
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // What is read: chosen with the keyboard. With no output device on the external route the
    // core refuses it, and the refusal is said in its words.
    assert!(stage.app.frame.open_setting("tts.mode"));
    stage.frames_until("the keyboard is on what is read", |stage| stage.focused() == Some((Role::ComboBox, mode.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core refuses what is read", |stage| stage.says("Not saved. Choose an output and the server to use."));
    assert_eq!(voice(&stage, "mode"), "off", "nothing was saved");
    // It is said under the row that was changed, before the next one.
    let refused: Vec<_> = stage.ctx.accessibility().nodes.iter()
        .filter(|(_, n)| [n.label(), n.value()].contains(&Some("Not saved. Choose an output and the server to use.")))
        .filter_map(|(_, n)| n.bounds()).collect();
    let [row, next] = [mode, "Translation to read aloud"].map(|name| stage.node(Role::ComboBox, name).bounds().expect("bounds"));
    assert!(!refused.is_empty() && refused.iter().all(|said| said.y0 >= row.y0 && said.y1 <= next.y0), "{refused:?} is not between {row:?} and {next:?}");
    assert_eq!(stage.node(Role::ComboBox, mode).value(), Some("Off / silent send"), "the saved choice again");

    // A voice name is saved on Enter; an empty field is no reference recording.
    let name = "Multilingual voice name";
    assert!(stage.app.frame.open_setting("tts.multilingual_voice"));
    stage.frames_until("the keyboard is on the voice", |stage| stage.focused() == Some((Role::TextInput, name.to_owned())));
    clear_field(&mut stage, name);
    stage.type_text("aiden");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the voice", |stage| voice(stage, "multilingual_voice") == "aiden");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());
    assert!(stage.app.frame.open_setting("tts.multilingual_voice"));
    stage.frames_until("the keyboard is on the voice again", |stage| stage.focused() == Some((Role::TextInput, name.to_owned())));
    clear_field(&mut stage, name);
    stage.key(Key::Enter);
    stage.frames_until("the core saves no reference recording", |stage| voice(stage, "multilingual_voice") == "none");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());

    // Another engine: the voice of the one before is forgotten, and the chosen one is checked.
    let engine = "Engine that reads Japanese";
    assert!(stage.app.frame.open_setting("tts.engine"));
    stage.frames_until("the keyboard is on the engine", |stage| stage.focused() == Some((Role::ComboBox, engine.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the engine", |stage| voice(stage, "japanese_engine") == "voicevox");
    assert_eq!(voice(&stage, "engine_voice_id"), "");
    stage.frames_until("the engine was checked", |stage| stage.app.tts.engine_result().is_some());
    assert_eq!(stage.app.tts.engine_result().expect("an answer")["engine"], "voicevox");
    assert!(reached.load(std::sync::atomic::Ordering::SeqCst) > 0, "the check went to the test's server");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());

    // Follow search to each reading slider and check the core's reply.
    use astarot_i18n::keys::voice_ui::engine::audio_query as reading;
    for (field, label, key, value) in [
        ("speed", reading::SPEED, Key::Right, "1.01"),
        ("volume", reading::VOLUME, Key::Left, "0.99"),
        ("pitch", reading::PITCH, Key::Left, "-0.01"),
        ("intonation", reading::INTONATION, Key::Right, "1.01"),
    ] {
        assert!(stage.app.frame.open_setting(&format!("tts.{field}")));
        stage.frames_until("reading slider has focus", |s| s.focused() == Some((Role::Slider, label.to_string())));
        stage.key(key);
        stage.frames_until("the engine setting is saved", |s| {
            !s.app.tts.is_saving() && voice(s, &format!("voicevox_{field}")) == value
        });
        assert_eq!(run.link.backend().core().config().read_json(keys::VOICE_SETTINGS)[format!("voicevox_{field}")], value);
    }

    // The monitor, under "More settings": on, then a step of its volume by the keyboard.
    assert!(stage.app.frame.open_setting("tts.monitor"));
    stage.frames_until("the keyboard is on the monitor", |stage| stage.focused() == Some((Role::ComboBox, "Hear it on my speakers".to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the monitor", |stage| voice(stage, "monitor") == "on");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());
    assert!(stage.app.frame.open_setting("tts.monitor_volume"));
    stage.frames_until("the keyboard is on the volume", |stage| stage.focused() == Some((Role::Slider, "Monitor volume".to_owned())));
    stage.key(Key::Left);
    stage.frames_until("the core saves the volume", |stage| voice(stage, "monitor_volume") == "95");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn in_app_voicevox_lists_downloaded_pack_voices_and_saves_choice_through_core() {
    use astarot_core::controller::voice::{NativeVoice, VoicePlatform};
    use astarot_voice_conversion::runtime::{Target, voicevox_runtime};

    struct ShippedVoicevox(std::path::PathBuf);
    impl VoicePlatform for ShippedVoicevox {
        fn direct_sources(&self) -> astarot_audio_routing::Result<Vec<astarot_audio_routing::graph::Source>> {
            NativeVoice.direct_sources()
        }
        fn default_microphone(&self) -> Option<String> {
            None
        }
        fn speech_output(&self, device: &str, rate: u32, channels: u16) -> astarot_audio_routing::Result<Box<dyn astarot_audio_routing::router::Output>> {
            NativeVoice.speech_output(device, rate, channels)
        }
        fn monitor_output(&self) -> astarot_audio_routing::monitor::MonitorFactory {
            NativeVoice.monitor_output()
        }
        fn gate(&self, app_dir: &std::path::Path) -> Arc<dyn astarot_audio_routing::voice_route::Gate> {
            NativeVoice.gate(app_dir)
        }
        fn passthrough(&self, app_dir: &std::path::Path, output: Option<&str>) -> astarot_voice_conversion::Result<Box<dyn astarot_voice_conversion::DirectBackend>> {
            NativeVoice.passthrough(app_dir, output)
        }
        fn route_devices(&self) -> Option<Arc<dyn astarot_audio_routing::windows_route::RouteDevices>> {
            NativeVoice.route_devices()
        }
        fn rvc_worker(&self, app_dir: &std::path::Path) -> std::path::PathBuf {
            NativeVoice.rvc_worker(app_dir)
        }
        fn voicevox_worker(&self, _app_dir: &std::path::Path) -> Option<std::path::PathBuf> {
            Some(self.0.clone())
        }
        fn runtime_transport(&self) -> Arc<dyn astarot_ops::downloads::transport::Transport> {
            NativeVoice.runtime_transport()
        }
        fn nvidia_driver(&self) -> bool {
            false
        }
        fn runtime_target(&self) -> Option<Target> {
            Some(Target::Linux)
        }
    }

    let _language = astarot_i18n::testing::use_language("en");
    let worker_dir = tempfile::tempdir().expect("worker dir");
    let worker = worker_dir.path().join("astarot-voicevox-worker");
    std::fs::write(&worker, b"stub-worker").expect("write stub worker");

    let run = Run::start_with(move |_, services| {
        services.voice = Arc::new(ShippedVoicevox(worker));
    });
    run.ready();

    // Place a downloaded 0.vvm (from the catalog's own destination) and the VOICEVOX runtime
    // files into the test core's state_dir.
    let state_dir = run.link.backend().core().config().path().parent().expect("state dir").to_path_buf();
    let catalog = run.read("model_download_catalog");
    let pack = catalog["models"].as_array().expect("models").iter().find(|m| m["id"] == "voicevox-vvm-0").expect("0.vvm in catalog");
    let model_dir = state_dir.join(pack["destination"].as_str().expect("destination"));
    std::fs::create_dir_all(&model_dir).expect("mkdir model");
    let filename = pack["artifacts"][0]["filename"].as_str().expect("filename");
    std::fs::write(model_dir.join(filename), b"vvm").expect("write 0.vvm");
    let runtime = voicevox_runtime(Target::Linux);
    let rt_catalog = run.read("vc_runtime_catalog");
    let rt_entry = rt_catalog["runtimes"].as_array().expect("runtimes").iter().find(|r| r["id"] == "voicevox").expect("voicevox runtime in catalog");
    let rt_dir = state_dir.join("vc_runtimes").join(runtime.id);
    let lib_dir = rt_dir.join("lib");
    std::fs::create_dir_all(&lib_dir).expect("mkdir runtime");
    std::fs::write(rt_dir.join("receipt.json"), serde_json::json!({ "version": rt_entry["version"] }).to_string()).expect("write receipt");
    for lib in &runtime.libraries {
        for (_, dst) in &lib.members {
            std::fs::write(lib_dir.join(dst), b"stub").expect("write runtime member");
        }
    }

    let mut stage = stage_on(&run, PageId::Tts);
    let voice = |stage: &Stage<Host>, field: &str| stage.app.config().get("VOICE_SETTINGS")[field].as_str().unwrap_or_default().to_owned();

    // Wait for the runtime catalog to arrive so in-app VOICEVOX is offered.
    stage.frames_until("VOICEVOX runtime catalog arrives", |stage| stage.app.tts.runtimes_mut().has("voicevox"));
    assert!(stage.says("VOICEVOX in the app"));

    // Choosing the first option below AI voice selects VOICEVOX (in the app) and lists 0.vvm voices.
    assert!(stage.app.frame.open_setting("tts.engine"));
    stage.frames_until("engine focused", |stage| stage.focused() == Some((Role::ComboBox, "Engine that reads Japanese".to_owned())));
    stage.key(Key::Down);
    stage.frames_until("core saves voicevox_core", |stage| voice(stage, "japanese_engine") == "voicevox_core");
    stage.frames_until("in-app VOICEVOX voices listed", |stage| {
        stage.app.tts.engine_result().is_some_and(|r| r["engine"] == "voicevox_core" && r["connected"] == true)
    });
    assert!(stage.says("Ready (VOICEVOX CORE 0.17.1)"));
    assert!(!stage.node(Role::ComboBox, "Voice").is_disabled());

    // Select Shikoku Metan (first voice, id "2") and verify core persistence + credit display.
    stage.frames_until("rows free again", |stage| !stage.app.tts.is_saving());
    stage.tab_to(Role::ComboBox, "Voice");
    stage.key(Key::Down);
    stage.frames_until("core saves voice", |stage| voice(stage, "engine_voice_id") == "2");
    assert_eq!(voice(&stage, "engine_voice_speaker"), "四国めたん");
    assert_eq!(voice(&stage, "engine_voice_style"), "ノーマル");
    assert!(stage.says("Credit: VOICEVOX:四国めたん"));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn tts_page_reentry_rereads_runtime_state_installed_from_another_page() {
    use astarot_core::controller::voice::{NativeVoice, VoicePlatform};
    use astarot_voice_conversion::runtime::{Target, voicevox_runtime};

    struct ShippedVoicevox(std::path::PathBuf);
    impl VoicePlatform for ShippedVoicevox {
        fn direct_sources(&self) -> astarot_audio_routing::Result<Vec<astarot_audio_routing::graph::Source>> { NativeVoice.direct_sources() }
        fn default_microphone(&self) -> Option<String> { None }
        fn speech_output(&self, device: &str, rate: u32, channels: u16) -> astarot_audio_routing::Result<Box<dyn astarot_audio_routing::router::Output>> { NativeVoice.speech_output(device, rate, channels) }
        fn monitor_output(&self) -> astarot_audio_routing::monitor::MonitorFactory { NativeVoice.monitor_output() }
        fn gate(&self, app_dir: &std::path::Path) -> Arc<dyn astarot_audio_routing::voice_route::Gate> { NativeVoice.gate(app_dir) }
        fn passthrough(&self, app_dir: &std::path::Path, output: Option<&str>) -> astarot_voice_conversion::Result<Box<dyn astarot_voice_conversion::DirectBackend>> { NativeVoice.passthrough(app_dir, output) }
        fn route_devices(&self) -> Option<Arc<dyn astarot_audio_routing::windows_route::RouteDevices>> { NativeVoice.route_devices() }
        fn rvc_worker(&self, app_dir: &std::path::Path) -> std::path::PathBuf { NativeVoice.rvc_worker(app_dir) }
        fn voicevox_worker(&self, _app_dir: &std::path::Path) -> Option<std::path::PathBuf> { Some(self.0.clone()) }
        fn runtime_transport(&self) -> Arc<dyn astarot_ops::downloads::transport::Transport> { NativeVoice.runtime_transport() }
        fn nvidia_driver(&self) -> bool { false }
        fn runtime_target(&self) -> Option<Target> { Some(Target::Linux) }
    }

    let _language = astarot_i18n::testing::use_language("en");
    let worker_dir = tempfile::tempdir().expect("worker dir");
    let worker = worker_dir.path().join("astarot-voicevox-worker");
    std::fs::write(&worker, b"stub-worker").expect("write stub worker");

    let run = Run::start_with(move |settings, services| {
        services.voice = Arc::new(ShippedVoicevox(worker));
        settings["VOICE_SETTINGS"] = serde_json::json!({ "japanese_engine": "voicevox_core" });
    });
    run.ready();

    // Place 0.vvm without the VOICEVOX runtime yet.
    let state_dir = run.link.backend().core().config().path().parent().expect("state dir").to_path_buf();
    let catalog = run.read("model_download_catalog");
    let pack = catalog["models"].as_array().expect("models").iter().find(|m| m["id"] == "voicevox-vvm-0").expect("0.vvm in catalog");
    let model_dir = state_dir.join(pack["destination"].as_str().expect("destination"));
    std::fs::create_dir_all(&model_dir).expect("mkdir model");
    std::fs::write(model_dir.join(pack["artifacts"][0]["filename"].as_str().expect("filename")), b"vvm").expect("write 0.vvm");

    let mut stage = stage_on(&run, PageId::Tts);
    stage.frames_until("VOICEVOX runtime catalog arrives", |stage| stage.app.tts.runtimes_mut().has("voicevox"));
    stage.frames_until("initial in-app VOICEVOX check arrives", |stage| {
        stage.app.tts.engine_result().is_some_and(|r| r["engine"] == "voicevox_core")
    });
    assert!(!stage.app.tts.runtimes_mut().is_installed("voicevox"));
    assert_eq!(stage.app.tts.engine_result().expect("result")["connected"], false);

    // Leave TTS (e.g. to Advanced settings where another RuntimeSetup installs VOICEVOX).
    stage.app.frame.open_page(PageId::Appearance);
    stage.frames(2);

    // Simulate VOICEVOX runtime installation completed while away from the TTS page.
    let runtime = voicevox_runtime(Target::Linux);
    let rt_catalog = run.read("vc_runtime_catalog");
    let rt_entry = rt_catalog["runtimes"].as_array().expect("runtimes").iter().find(|r| r["id"] == "voicevox").expect("voicevox runtime");
    let rt_dir = state_dir.join("vc_runtimes").join(runtime.id);
    let lib_dir = rt_dir.join("lib");
    std::fs::create_dir_all(&lib_dir).expect("mkdir runtime");
    std::fs::write(rt_dir.join("receipt.json"), serde_json::json!({ "version": rt_entry["version"] }).to_string()).expect("write receipt");
    for lib in &runtime.libraries {
        for (_, dst) in &lib.members {
            std::fs::write(lib_dir.join(dst), b"stub").expect("write runtime member");
        }
    }

    // Returning to TTS re-reads runtime state and updates in-app VOICEVOX readiness.
    stage.app.frame.open_page(PageId::Tts);
    stage.frames_until("re-entered TTS picks up installed runtime", |stage| stage.app.tts.runtimes_mut().is_installed("voicevox"));
    stage.frames_until("re-entered TTS sees ready in-app VOICEVOX", |stage| {
        stage.app.tts.engine_result().is_some_and(|r| r["engine"] == "voicevox_core" && r["connected"] == true)
    });
    assert!(stage.says("Ready (VOICEVOX CORE 0.17.1)"));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn tts_page_never_auto_queries_external_server_while_voice_save_is_pending_or_returning_to_bundled() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, mpsc};
    use astarot_ui::core_link::Hooks;

    let _language = astarot_i18n::testing::use_language("en");
    let external = std::net::TcpListener::bind("127.0.0.1:0").expect("loopback external listener");
    let external_url = format!("http://{}", external.local_addr().expect("external addr"));
    let external_hits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&external_hits);
    std::thread::spawn(move || {
        for stream in external.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });

    // Pause replies to the 1st (`external` -> `bundled`) and 2nd (`bundled` -> `external`) saves
    // of `/set/data/voice_settings` so we can drive polls while the core still holds `external`.
    let voice_replies = Arc::new(AtomicUsize::new(0));
    let (notify1, held1) = mpsc::channel();
    let (release1, wait1) = mpsc::channel();
    let wait1 = Arc::new(Mutex::new(wait1));
    let (notify2, held2) = mpsc::channel();
    let (release2, wait2) = mpsc::channel();
    let wait2 = Arc::new(Mutex::new(wait2));

    let hooks = Hooks {
        line: Some(Arc::new(move |line| {
            if line.contains("/set/data/voice_settings") {
                let n = voice_replies.fetch_add(1, Ordering::SeqCst) + 1;
                if n == 1 {
                    let _ = notify1.send(());
                    let _ = wait1.lock().unwrap().recv_timeout(TIMEOUT);
                } else if n == 2 {
                    let _ = notify2.send(());
                    let _ = wait2.lock().unwrap().recv_timeout(TIMEOUT);
                }
            }
        })),
        ..Hooks::default()
    };

    let run = Run::start_with_hooks(
        move |settings, _| {
            settings["VOICE_SETTINGS"] = serde_json::json!({
                "multilingual_server": "external",
                "multilingual_url": external_url,
            });
        },
        hooks,
    );
    run.ready();

    let mut stage = stage_on(&run, PageId::Tts);
    let voice = |stage: &Stage<Host>, field: &str| stage.app.config().get("VOICE_SETTINGS")[field].as_str().unwrap_or_default().to_owned();
    let ready_gen1 = serde_json::json!({ "multilingual": { "state": "ready", "generation": 1, "base_url": "http://127.0.0.1:18081" } });

    // Wait for initial `speech_server_state` fetch, then simulate a ready bundled server while the
    // persisted setting is still `external`: no automatic query may reach the external URL.
    stage.frames(3);
    stage.app.tts_live_servers = Some(ready_gen1);
    stage.frames(4);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(external_hits.load(Ordering::SeqCst), 0, "persisted external setting must never be auto-queried");
    assert!(!run.received().iter().any(|ep| ep == "/get/data/tts_model_options"), "no auto-query while persisted server is external");

    // Transition A: switch `external` -> `bundled`. Hold the reply in flight and poll repeatedly.
    assert!(stage.app.frame.open_setting("tts.multilingual_server"));
    stage.frames_until("multilingual server focused", |stage| {
        stage.focused() == Some((Role::ComboBox, "Multilingual server".to_owned()))
    });
    stage.key(Key::Up);
    assert!(stage.app.tts.is_saving());
    held1.recv_timeout(TIMEOUT).expect("first save reached core");
    stage.frames(4);
    assert_eq!(external_hits.load(Ordering::SeqCst), 0, "pending external->bundled save must not auto-query external URL");
    let _ = release1.send(());
    stage.frames_until("bundled save settles", |stage| !stage.app.tts.is_saving() && voice(stage, "multilingual_server") == "bundled");
    stage.frames(3);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(external_hits.load(Ordering::SeqCst), 0, "settled bundled save must not hit external URL");

    // Transition B (CodeRabbit's `request.next` race): from `bundled`, switch to `external`, wait
    // until the core has persisted `external` (reply still held), immediately switch back to
    // `bundled` (queued in `request.next`), and poll with a new ready generation.
    let ready_gen2 = serde_json::json!({ "multilingual": { "state": "ready", "generation": 2, "base_url": "http://127.0.0.1:18082" } });
    stage.app.tts_live_servers = Some(ready_gen2);
    assert!(stage.app.frame.open_setting("tts.multilingual_server"));
    stage.frames_until("multilingual server focused again", |stage| {
        stage.focused() == Some((Role::ComboBox, "Multilingual server".to_owned()))
    });
    stage.key(Key::Down);
    held2.recv_timeout(TIMEOUT).expect("external save committed in core while reply held");
    assert_eq!(voice(&stage, "multilingual_server"), "external", "core now holds external");
    // User switches back to bundled before the external reply reaches the UI.
    stage.key(Key::Up);
    assert!(stage.app.tts.is_saving());
    // Polling now sees patched `bundled` while the core still holds `external`!
    stage.frames(5);
    assert_eq!(external_hits.load(Ordering::SeqCst), 0, "returning to bundled while external save is in flight must not connect to external URL");
    let _ = release2.send(());
    stage.frames_until("queued bundled save settles", |stage| !stage.app.tts.is_saving() && voice(stage, "multilingual_server") == "bundled");
    stage.frames(3);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(external_hits.load(Ordering::SeqCst), 0, "external URL must remain untouched after queued bundled save completes");
    assert!(
        run.received().iter().filter(|ep| ep.as_str() == "/get/data/tts_model_options").count() >= 2,
        "bundled auto-query must still run once each bundled save settles"
    );
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn switching_to_speechcpp_voice_dropdown_forgets_stale_typed_voice_on_leave() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["VOICE_SETTINGS"] = serde_json::json!({
            "multilingual_server": "bundled",
            "multilingual_voice": "aiden",
        });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Tts);
    let voice = |stage: &Stage<Host>, field: &str| stage.app.config().get("VOICE_SETTINGS")[field].as_str().unwrap_or_default().to_owned();

    // User focuses the voice text field and types a draft without committing it.
    let field = "Multilingual voice name";
    assert!(stage.app.frame.open_setting("tts.multilingual_voice"));
    stage.frames_until("voice text field focused", |stage| stage.focused() == Some((Role::TextInput, field.to_owned())));
    clear_field(&mut stage, field);
    stage.type_text("stale_typing");
    assert_eq!(stage.node(Role::TextInput, field).value(), Some("stale_typing"));

    // Bundled server voice options arrive, switching the row from TextInput to ComboBox.
    let ready = serde_json::json!({ "multilingual": { "state": "ready", "generation": 1, "base_url": "http://127.0.0.1:18081" } });
    let options = serde_json::json!({
        "role": "multilingual",
        "server": "bundled",
        "server_generation": 1,
        "base_url": "http://127.0.0.1:18081",
        "options": { "voices": [{ "name": "aiden", "language": "en" }, { "name": "ono_anna", "language": "ja" }] }
    });
    stage.app.tts_live_servers = Some(ready.clone());
    stage.app.tts.set_model_options_for_test("multilingual", ready, options);
    stage.frames(2);
    assert!(stage.find(Role::TextInput, field).is_none());
    assert_eq!(stage.node(Role::ComboBox, field).value(), Some("aiden · en"));

    // Leave the page without picking a voice: stale typed text must not overwrite the saved voice.
    stage.app.frame.open_page(PageId::Appearance);
    stage.frames(3);
    stage.frames_until("no pending save", |stage| !stage.app.tts.is_saving());
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(voice(&stage, "multilingual_voice"), "aiden", "stale draft must be forgotten when dropdown takes over");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn stopping_bundled_speech_server_reverts_voice_dropdown_to_text_input_without_reentry() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["VOICE_SETTINGS"] = serde_json::json!({
            "multilingual_server": "bundled",
            "multilingual_voice": "ryan",
        });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Tts);
    let field = "Multilingual voice name";
    stage.frames(3);

    // While the bundled server is ready and its voice list has loaded, the row is a ComboBox.
    let ready = serde_json::json!({ "multilingual": { "state": "ready", "generation": 1, "base_url": "http://127.0.0.1:18081" } });
    let options = serde_json::json!({
        "role": "multilingual",
        "server": "bundled",
        "server_generation": 1,
        "base_url": "http://127.0.0.1:18081",
        "options": { "voices": [{ "name": "ono_anna", "language": "ja" }, { "name": "ryan", "language": "en" }] }
    });
    stage.app.tts_live_servers = Some(ready.clone());
    stage.app.tts.set_model_options_for_test("multilingual", ready, options);
    stage.frames(2);
    assert!(stage.find(Role::TextInput, field).is_none());
    assert_eq!(stage.node(Role::ComboBox, field).value(), Some("ryan · en"));

    // The server stops while the user remains on the TTS page (no re-entry, no Reload press):
    // normal polling reads the core's live stopped state and reverts the voice row to TextInput.
    stage.app.tts_live_servers = None;
    stage.frames(2);
    assert!(stage.find(Role::ComboBox, field).is_none(), "stale voice dropdown must disappear once server stops");
    assert_eq!(stage.node(Role::TextInput, field).value(), Some("ryan"));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn pdd_decoder_and_voice_caption_save_separately_and_escape_discards_an_edit() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| settings["VOICE_SETTINGS"]["japanese_server"] = serde_json::json!("bundled"));
    run.ready();
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["japanese"]["model"] = serde_json::json!("local.gguf");
        next
    });
    let mut stage = stage_on(&run, PageId::Tts);
    stage.frames_until("the download inventory arrived", |stage| {
        let downloads = stage.app.tts.downloads_mut();
        !downloads.models().is_empty() && !downloads.is_busy()
    });
    stage.app.tts.downloads_mut().set_for_test(
        &serde_json::json!({"models":[{"id":"irodori-v5-pdd4-q8","name":"PDD4","target":"japanese","total_bytes":1,"license":"MIT"}]}),
        &serde_json::json!({"downloaded":{"irodori-v5-pdd4-q8":{"model":"local.gguf"}}}),
    );
    let voice = || config.get("VOICE_SETTINGS");
    stage.frames(2);
    assert_eq!(stage.node(Role::ComboBox, "Japanese model").value(), Some("PDD4"));
    assert_eq!(stage.node(Role::ComboBox, "Codec Decoder").value(), Some("Original (default)"));
    stage.tab_to(Role::ComboBox, "Codec Decoder");
    stage.key(Key::Down);
    stage.frames_until("the decoder is saved", |stage| !stage.app.tts.is_saving() && voice()["japanese_codec_decoder"] == "w384-48k");

    let caption = "Voice Caption";
    stage.tab_to(Role::TextInput, caption);
    stage.type_text(&"a".repeat(501));
    stage.key(Key::Enter);
    stage.frames(2);
    assert!(stage.says("Use up to 500 characters. Remove any control characters."));
    assert_eq!(voice()["japanese_voice_caption"], "");
    stage.click(Role::TextInput, caption);
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, caption).value().unwrap_or_default(), "");
    stage.click(Role::TextInput, caption);
    stage.type_text("calm");
    stage.key(Key::Enter);
    stage.key(Key::Enter);
    stage.frames_until("one caption is saved", |stage| !stage.app.tts.is_saving() && voice()["japanese_voice_caption"] == "calm");
    stage.click(Role::TextInput, caption);
    stage.type_text("more");
    stage.key(Key::Escape);
    assert_eq!(voice()["japanese_voice_caption"], "calm");
    assert_eq!(stage.node(Role::TextInput, caption).value(), Some("calm"));
    stage.click(Role::TextInput, caption);
    clear_field(&mut stage, caption);
    stage.key(Key::Tab);
    stage.frames_until("leaving an empty caption clears it", |stage| !stage.app.tts.is_saving() && voice()["japanese_voice_caption"] == "");
    assert_eq!(voice()["japanese_codec_decoder"], "w384-48k");
    assert!(run.received().iter().all(|line| !line.contains("start_model_download")));
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Saved phrases page

/// A WAV file of `ms` milliseconds of silence, 16-bit mono at 16 kHz.
fn silent_wav(path: &std::path::Path, ms: u32) {
    let samples = 16 * ms;
    let data = samples * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&16_000u32.to_le_bytes());
    bytes.extend_from_slice(&32_000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.resize(bytes.len() + data as usize, 0);
    std::fs::write(path, bytes).expect("the WAV file");
}

#[test]
fn a_phrase_is_saved_by_itself_and_its_audio_is_chosen_and_removed() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let config = run.link.backend().core().config();
    let exp = <Option<astarot_core::protocol::input::ExperimentalFeaturesChange> as astarot_core::protocol::input::FromRequest>::from_request(&serde_json::json!({ "saved_phrases": true }));
    let id = run.link.request_command(astarot_core::dispatch::CoreCommand::SetExperimentalFeatures(exp));
    eventually("the feature is on", || run.link.take_reply(id).is_some());
    let mut stage = stage_on(&run, PageId::SavedPhrases);
    let phrases = |stage: &Stage<Host>| stage.app.config().read_json(keys::SAVED_PHRASES);

    // The hotkeys are paused while the page is shown, and each slot has its key's row.
    stage.frames(3);
    assert!(stage.app.hotkeys.is_paused());
    assert!(stage.find(Role::Button, "Key for saved phrase 8: Not set").is_some(), "{:?}", stage.labels(Role::Button));

    // A phrase, saved on Enter, by itself.
    stage.click(Role::TextInput, "Saved phrase 2");
    stage.type_text("Nice to meet you");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the phrase", |stage| phrases(stage)["saved_phrase_2"]["text"] == "Nice to meet you");
    assert_eq!(phrases(&stage)["saved_phrase_1"]["text"], "", "the other slots stay as they were");

    // Its audio: a WAV file chosen in the picker, of which the core keeps a copy.
    let dir = tempfile::tempdir().expect("tempdir");
    let wav = dir.path().join("hello.wav");
    silent_wav(&wav, 500);
    stage.click(Role::Button, "Audio settings for saved phrase 2");
    assert!(stage.says("No audio (reads phrase aloud)"));
    stage.click(Role::Button, "Audio for saved phrase 2: Choose file");
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![wav.clone()]));
    // The frame that takes the pick asks the core to keep it; an exit waits for that answer
    // as it waits for the words, so the audio is in once nothing waits.
    stage.frames(1);
    eventually("the audio's change is answered", || !stage.app.saved_phrases.waits(&run.link));
    assert_eq!(phrases(&stage)["saved_phrase_2"]["audio"]["name"], "hello.wav", "nothing waited while the audio was taken in");
    stage.frames_until("the core keeps the audio", |stage| phrases(stage)["saved_phrase_2"]["audio"]["name"] == "hello.wav");
    stage.frames_until("the row says it plays", |stage| stage.says("hello.wav · 0.5s"));
    std::fs::remove_file(&wav).expect("the chosen file is only read");

    // Audition plays the slot's audio through the core; with TTS off, the refusal is shown inline.
    stage.click(Role::Button, "Play the audio of saved phrase 2");
    stage.frames_until("the speech-off refusal appears", |stage| stage.says("Text to speech (TTS) is off"));

    // Removed: read aloud again.
    stage.click(Role::Button, "Remove the audio of saved phrase 2");
    stage.frames_until("the core removes the audio", |stage| phrases(stage)["saved_phrase_2"].get("audio").is_none_or(serde_json::Value::is_null));
    // Recording needs words: an empty slot cannot record. The page takes the removal's answer
    // in a frame after the core has saved it.
    stage.frames_until("the slot can record again", |stage| !stage.node(Role::Button, "Record the voice of saved phrase 2").is_disabled());
    stage.click(Role::Button, "Audio settings for saved phrase 1");
    assert!(stage.node(Role::Button, "Record the voice of saved phrase 1").is_disabled());
    stage.click(Role::Button, "Audio settings for saved phrase 2");

    // New words, and Record pressed before they are saved: the recording waits for the save.
    // The page left before then, the recording does not start, there or on coming back.
    stage.click(Role::TextInput, "Saved phrase 2");
    stage.key(Key::SelectAll);
    stage.type_text("See you");
    let b = stage.node(Role::Button, "Record the voice of saved phrase 2").bounds().expect("bounds");
    stage.ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
    stage.frames(1);
    // Pressed and released in one frame: the words are sent as the field loses the keyboard,
    // and Record waits for their save, which no frame has taken yet.
    (stage.ctx.input.pressed, stage.ctx.input.released, stage.ctx.input.down) = (true, true, false);
    stage.frames(1);
    stage.ctx.input.pointer = None;
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves the new words", |stage| phrases(stage)["saved_phrase_2"]["text"] == "See you");
    stage.app.frame.open_page(PageId::SavedPhrases);
    stage.frames(10);
    let recording = stage.app.saved_phrases.recording();
    assert_eq!((recording.slot, recording.failed.clone()), (None, None), "no recording was asked for");

    // Another page shown: the hotkeys are bound again.
    stage.app.frame.open_page(PageId::Translation);
    stage.frames(3);
    assert!(!stage.app.hotkeys.is_paused());
    let _ = config;
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn saved_phrases_fits_all_eight_slots_within_the_default_window_even_with_one_drawer_open() {
    let _language = astarot_i18n::testing::use_language("ja");
    let run = Run::start_with(|settings, _| {
        settings["UI_LANGUAGE"] = serde_json::json!("ja");
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({ "saved_phrases": true });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::SavedPhrases);
    stage.target = cpui::Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    stage.frames(4);

    let slot8_label = astarot_i18n::tr!(astarot_i18n::keys::config_page::saved_phrases::slot::LABEL, number = 8).to_string();
    let slot8_bounds = stage.node(Role::TextInput, &slot8_label).bounds().expect("slot 8 bounds");
    assert!(slot8_bounds.y1 <= 654.0, "slot 8 collapsed bottom {} exceeds 654px", slot8_bounds.y1);

    let toggle8 = astarot_i18n::tr!(astarot_i18n::keys::config_page::saved_phrases::audio::TOGGLE_FOR, number = 8).to_string();
    stage.click(Role::Button, &toggle8);
    let choose8 = format!(
        "{}: {}",
        astarot_i18n::tr!(astarot_i18n::keys::config_page::saved_phrases::audio::LABEL, number = 8),
        astarot_i18n::keys::path_picker::CHOOSE_FILE
    );
    let choose8_bounds = stage.node(Role::Button, &choose8).bounds().expect("slot 8 drawer bounds");
    assert!(choose8_bounds.y1 <= 654.0, "slot 8 expanded drawer bottom {} exceeds 654px", choose8_bounds.y1);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn removing_a_phrases_audio_leaves_the_keyboard_on_choosing_another() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let exp = <Option<astarot_core::protocol::input::ExperimentalFeaturesChange> as astarot_core::protocol::input::FromRequest>::from_request(&serde_json::json!({ "saved_phrases": true }));
    let id = run.link.request_command(astarot_core::dispatch::CoreCommand::SetExperimentalFeatures(exp));
    eventually("the feature is on", || run.link.take_reply(id).is_some());
    let mut stage = stage_on(&run, PageId::SavedPhrases);
    let dir = tempfile::tempdir().expect("tempdir");
    let wav = dir.path().join("hello.wav");
    silent_wav(&wav, 500);
    stage.click(Role::Button, "Audio settings for saved phrase 2");
    let choose = "Audio for saved phrase 2: Choose file";
    stage.click(Role::Button, choose);
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![wav]));
    let remove = "Remove the audio of saved phrase 2";
    stage.frames_until("the audio can be removed", |stage| stage.find(Role::Button, remove).is_some_and(|button| !button.is_disabled()));
    stage.tab_to(Role::Button, remove);
    press_space(&mut stage);
    // The core clears the saved setting before pruning the old file and replying. Wait for the
    // page to receive that reply without advancing the frame clock past REPEAT_GAP, so "Choose
    // file" is re-enabled (and back in TabStops) before testing held Space and Tab navigation.
    eventually("the audio removal is answered", || !stage.app.saved_phrases.waits(&run.link));
    stage.frames(3);
    assert!(stage.find(Role::Button, remove).is_none());
    assert!(!stage.node(Role::Button, choose).is_disabled());
    assert_eq!(stage.focused(), Some((Role::Button, choose.to_owned())));
    press_space(&mut stage);
    assert!(stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).is_none(), "a Space still held does not open the picker");
    // Another key says that Space was let go.
    stage.key(Key::Tab);
    stage.ctx.input.shift = true;
    stage.key(Key::Tab);
    stage.ctx.input.shift = false;
    assert_eq!(stage.focused(), Some((Role::Button, choose.to_owned())));
    press_space(&mut stage);
    assert!(stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).is_some());
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Experimental page

#[test]
fn a_feature_is_turned_on_and_the_avatar_links_names_are_checked_before_they_are_saved() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::config_page::experimental_features::items::avatar_parameters as avatar;
    let run = Run::start_with(|settings, _| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({ "talk_ai_proxy": true });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::ExperimentalFeatures);
    let features = |stage: &Stage<Host>| stage.app.config().read_json(keys::EXPERIMENTAL_FEATURES);

    let proxy = astarot_i18n::keys::config_page::experimental_features::items::talk_ai_proxy::LABEL.to_string();
    let talk = astarot_i18n::keys::config_page::experimental_features::items::talk_ai_conversation::LABEL.to_string();
    assert!(stage.find(Role::Switch, &proxy).is_none());
    assert!(stage.find(Role::Link, &talk).is_none());
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("Talk AI");
    let results = stage.labels(Role::ListBoxOption);
    assert!(results.contains(&talk));
    // Locked settings remain discoverable. Visiting one only focuses its prerequisite.
    assert!(results.contains(&proxy), "{results:?}");
    assert!(results.contains(&astarot_i18n::keys::config_page::hotkeys::talk_ai_stop::LABEL.to_string()), "{results:?}");
    let before = features(&stage);
    stage.type_text(proxy.strip_prefix("Talk AI").unwrap());
    stage.frames(3);
    stage.click(Role::ListBoxOption, &proxy);
    stage.frames(4);
    assert_eq!(stage.focused(), Some((Role::Switch, talk.clone())));
    assert_eq!(features(&stage), before);
    assert!(stage.find(Role::Switch, &proxy).is_none());
    stage.key(Key::Escape);
    stage.tab_to(Role::Switch, &talk);
    stage.key(Key::Space);
    stage.frames_until("Talk AI appears in the menu", |s| s.find(Role::Link, &talk).is_some());
    // The saved value can change before the switch accepts another press.
    let proxy_row = feature_row_id("talk_ai_proxy");
    for enabled in [false, true] {
        let wanted = if enabled { "on" } else { "off" };
        stage.click(Role::Switch, &proxy);
        stage.frames_until(&format!("a reply to the request to turn the proxy {wanted}"), |stage| stage.app.experimental.writes_mut().take_ended(proxy_row));
        assert_eq!(stage.app.experimental.writes_mut().refusal(proxy_row), None, "the core refused to turn the proxy {wanted}");
        assert_eq!(features(&stage)["talk_ai_proxy"], serde_json::json!(enabled));
        assert!(!stage.node(Role::Switch, &proxy).is_disabled(), "the proxy switch takes a press again");
    }
    stage.click(Role::Switch, &talk);
    stage.frames_until("Talk AI disappears", |s| s.find(Role::Link, &talk).is_none() && s.find(Role::Switch, &proxy).is_none());
    assert!(!run.received().iter().any(|endpoint| endpoint.starts_with("/set/enable/talk_ai")));
    // Turning on the avatar link leaves the proxy setting alone.
    let link_switch = avatar::LABEL.to_string();
    stage.tab_to(Role::Switch, &link_switch);
    stage.key(Key::Space);
    stage.frames_until("the core saves the feature", |stage| features(stage)["avatar_parameters"] == serde_json::json!(true));
    assert_eq!(features(&stage)["saved_phrases"], serde_json::json!(false));
    assert_eq!(features(&stage)["talk_ai_proxy"], serde_json::json!(true));
    stage.frames_until("its parts show", |stage| stage.find(Role::Switch, &avatar::controls::LABEL.to_string()).is_some());

    // A part turned off: saved, and its names go.
    let controls = avatar::controls::LABEL.to_string();
    stage.click(Role::Switch, &controls);
    stage.frames_until("the core saves the part", |stage| stage.app.config().read_json(keys::AVATAR_PARAMETERS)["controls"] == serde_json::json!(false));
    stage.frames_until("its names go", |stage| stage.find(Role::TextInput, &avatar::names::toggle_tts::LABEL.to_string()).is_none());

    // A name the core would refuse is not sent, and why is said under it.
    let rvc = avatar::names::rvc::LABEL.to_string();
    stage.click(Role::TextInput, &rvc);
    stage.key(Key::SelectAll);
    stage.type_text("ASTAROT/Speaking");
    stage.key(Key::Enter);
    assert!(stage.says("Another value already uses this name."), "the speaking value has it");
    assert_eq!(stage.app.config().read_json(keys::AVATAR_PARAMETERS)["names"]["rvc"], serde_json::json!("ASTAROT/RVC"));

    // A good one is saved by itself, the other names as they were.
    stage.key(Key::SelectAll);
    stage.type_text("Mine/RVC");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the name", |stage| stage.app.config().read_json(keys::AVATAR_PARAMETERS)["names"]["rvc"] == serde_json::json!("Mine/RVC"));
    assert_eq!(stage.app.config().read_json(keys::AVATAR_PARAMETERS)["names"]["speaking"], serde_json::json!("ASTAROT/Speaking"));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Voice changer page

#[test]
fn rvc_adjustments_save_independently_without_starting_conversion() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::voice;
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Rvc);
    stage.frames_until("the state is read", |stage| !stage.says(&voice::INPUT_UNKNOWN.to_string()));
    for (key, label, text) in [
        ("rvc_protect", voice::VC_RVC_PROTECT, "0.33"),
        ("rvc_filter_radius", voice::VC_RVC_FILTER_RADIUS, "5"),
        ("rvc_rms_mix_rate", voice::VC_RVC_RMS_MIX_RATE, "0.75"),
    ] {
        let label = label.to_string();
        assert!(stage.app.frame.open_setting(&format!("rvc.{key}")));
        stage.frames_until("field focused", |stage| stage.focused() == Some((Role::TextInput, label.clone())));
        stage.key(Key::SelectAll);
        stage.type_text(text);
        stage.key(Key::Enter);
        let expected: serde_json::Value = serde_json::from_str(text).unwrap();
        stage.frames_until("value saved", |stage| stage.app.config().read_json(keys::DIRECT_VOICE_SETTINGS)[key] == expected);
        stage.frames_until("save complete", |stage| !stage.node(Role::TextInput, &label).is_disabled());
    }
    assert_eq!(run.read("direct_voice_state")["requested"], serde_json::json!(false));
}

#[test]
fn rvc_is_chosen_by_its_own_press_and_each_field_saves_by_itself() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::{voice, voice_ui};
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Rvc);
    let direct = |stage: &Stage<Host>| stage.app.config().read_json(keys::DIRECT_VOICE_SETTINGS);
    stage.frames_until("the state is read", |stage| !stage.says(&voice::INPUT_UNKNOWN.to_string()));
    // Showing the page started nothing.
    assert_eq!(run.read("direct_voice_state")["requested"], serde_json::json!(false));

    // A field saved before RVC is chosen keeps the mode as it was.
    let pitch = voice::VC_RVC_PITCH.to_string();
    assert!(stage.app.frame.open_setting("rvc.rvc_pitch"));
    stage.frames_until("the pitch is visible", |stage| stage.focused() == Some((Role::TextInput, pitch.clone())));
    stage.click(Role::TextInput, &pitch);
    stage.key(Key::SelectAll);
    stage.type_text("7");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the pitch", |stage| direct(stage)["rvc_pitch"] == serde_json::json!(7));
    assert_ne!(direct(&stage)["mode"], serde_json::json!("converted"), "saving a field switches nothing");

    // A number out of range is not sent, and why is said.
    stage.frames_until("the fields take typing again", |stage| !stage.node(Role::TextInput, &pitch).is_disabled());
    stage.click(Role::TextInput, &pitch);
    stage.key(Key::SelectAll);
    stage.type_text("30");
    stage.key(Key::Enter);
    assert!(stage.says("Enter an integer from -24 to 24."));
    assert_eq!(direct(&stage)["rvc_pitch"], serde_json::json!(7));
    stage.key(Key::Escape);

    // Choosing RVC: its own press.
    stage.click(Role::Button, &voice_ui::SELECT_RVC.to_string());
    stage.frames_until("the core saves converted RVC", |stage| direct(stage)["mode"] == serde_json::json!("converted") && direct(stage)["engine"] == serde_json::json!("rvc"));
    assert_eq!(direct(&stage)["rvc_pitch"], serde_json::json!(7), "the other fields stay");

    // A runtime folder picked: saved at once.
    stage.frames_until("the buttons take a press again", |stage| !stage.node(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME)).is_disabled());
    stage.click(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME));
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    let folder = tempfile::tempdir().expect("tempdir");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![folder.path().to_path_buf()]));
    stage.frames_until("the core saves the runtime", |stage| direct(stage)["rvc_runtime"].as_str() == Some(&*folder.path().to_string_lossy()));

    // Still no model: Start waits, and says for what; nothing was started.
    assert!(stage.node(Role::Button, &voice::INPUT_START.to_string()).is_disabled());
    assert_eq!(run.read("direct_voice_state")["requested"], serde_json::json!(false));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn rvc_a_change_kept_behind_another_is_sent_after_the_page_is_left() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::voice;
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Rvc);
    let direct = |stage: &Stage<Host>| stage.app.config().read_json(keys::DIRECT_VOICE_SETTINGS);
    stage.frames_until("the state is read", |stage| !stage.says(&voice::INPUT_UNKNOWN.to_string()));
    // A runtime folder and a model picked at once: the folder is sent, and the model is kept
    // until the folder's change is answered.
    let folder = tempfile::tempdir().expect("tempdir");
    let model = folder.path().join("voice.pth");
    stage.click(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME));
    let (runtime_key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the folder picker is asked for");
    stage.click(Role::Button, &format!("{}: Choose file", voice::VC_RVC_MODEL));
    let (model_key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the file picker is asked for");
    stage.app.dialogs.finish(&runtime_key, DialogOutcome::Picked(vec![folder.path().to_path_buf()]));
    stage.app.dialogs.finish(&model_key, DialogOutcome::Picked(vec![model.clone()]));
    stage.frames(1);
    assert!(stage.app.rvc.holds(), "the model waits behind the folder");
    // Another page is shown before the RVC page is drawn again: the model is still saved.
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves the folder and the model", |stage| {
        direct(stage)["rvc_runtime"].as_str() == Some(&*folder.path().to_string_lossy()) && direct(stage)["rvc_model"].as_str() == Some(&*model.to_string_lossy())
    });
    assert!(!stage.app.rvc.holds());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn rvc_a_change_on_its_way_when_the_core_ends_is_not_waited_for() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::voice;
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Rvc);
    stage.frames_until("the state is read", |stage| !stage.says(&voice::INPUT_UNKNOWN.to_string()));
    // A runtime folder picked: it is sent in the frame that takes the pick, and the core ends
    // before a later frame takes the answer.
    stage.click(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME));
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    let folder = tempfile::tempdir().expect("tempdir");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![folder.path().to_path_buf()]));
    stage.frames(1);
    assert!(run.link.shutdown(TIMEOUT));
    assert!(!run.link.is_ready());
    // At exit the page waits no longer than for the core to say how the change ended.
    let config = run.link.backend().core().config();
    eventually("the change is answered", || !stage.app.rvc.waits(config, &run.link));
}
// ------------------------------------------------------------------------- the rows' descriptions

/// With the core running the rows take the keyboard. On every page and in its "More settings",
/// each control whose keyboard focus opens its row's tooltip is described by the tooltip's words
/// (DESIGN.md: the words stay the control's accessible description): a screen reader says what
/// the tooltip shows.
#[test]
fn a_control_that_opens_its_rows_tooltip_is_described_by_its_words() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_ui::settings_frame::{PAGES, SETTINGS};
    let run = Run::start_with(|settings, _| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({ "saved_phrases": true, "talk_ai_conversation": true, "talk_ai_proxy": true, "avatar_parameters": true, "external_cli_translation": true });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Translation);
    let mut described = 0;
    for spec in PAGES {
        // The page with its "More settings" open, as a search result inside the fold opens it.
        match SETTINGS.iter().find(|entry| entry.page == spec.id && entry.advanced) {
            Some(entry) => assert!(stage.app.frame.open_setting(entry.id), "{}", entry.id),
            None => stage.app.frame.open_page(spec.id),
        }
        // What the page asks the core is answered before Tab goes round: its rows take the
        // keyboard once they have read what they show.
        stage.frames(6);
        assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
        stage.frames(6);
        let mut first = None;
        for _ in 0..300 {
            stage.ctx.input.keys.push(Key::Tab);
            stage.frames(1);
            let tree = stage.ctx.accessibility();
            if first == Some(tree.focus) {
                break;
            }
            first.get_or_insert(tree.focus);
            // The row's own bubble carries its words as its value; CPUI's tooltips have none.
            let Some(shown) = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Tooltip).find_map(|(_, n)| n.value()) else {
                continue;
            };
            let (_, focused) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).expect("the focused node");
            assert!(
                focused.description().is_some_and(|said| said.contains(shown)),
                "{:?}: {:?} {:?} opens the tooltip {shown:?} but is described as {:?}",
                spec.id,
                focused.role(),
                focused.label(),
                focused.description()
            );
            described += 1;
        }
    }
    // Most rows with a description take the keyboard once the core is ready: far fewer would
    // mean that Tab no longer reaches them.
    assert!(described >= 80, "only {described} focused controls opened their row's tooltip");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_recognition_server_can_be_changed_by_keyboard_without_starting_a_download() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Transcription);
    assert!(stage.app.frame.open_setting("transcription.server"));
    let was_bundled = stage.app.config().read(keys::REALTIME_ASR_SETTINGS).bundled();
    let current = if was_bundled { "Bundled server" } else { "External server" };
    stage.frames_until("the selected server has keyboard focus", |stage| {
        stage.focused() == Some((Role::RadioButton, current.to_owned()))
    });
    stage.key(if was_bundled { Key::Right } else { Key::Left });
    stage.frames_until("the core saves the new server", |stage| {
        stage.app.config().read(keys::REALTIME_ASR_SETTINGS).bundled() != was_bundled
    });
    let received = run.received();
    assert!(received.iter().any(|line| line.contains("/set/data/realtime_asr_settings")), "{received:?}");
    assert!(!received.iter().any(|line| line.contains("start_model_download")), "{received:?}");
    assert!(run.read("model_download_state")["jobs"].as_object().is_none_or(serde_json::Map::is_empty));
}

#[test]
fn an_unsupported_preset_offers_a_review_without_consent_or_selection() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| settings["REALTIME_ASR_SETTINGS"]["server"] = serde_json::json!("bundled"));
    run.ready();
    let before = run.read("realtime_asr_settings");
    run.link.backend().core().config().update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = serde_json::json!("primary.gguf");
        next
    });
    let mut stage = stage_on(&run, PageId::Transcription);
    stage.frames_until("download inventory", |stage| {
        let downloads = stage.app.transcription.downloads_mut();
        !downloads.models().is_empty() && !downloads.is_busy()
    });
    stage.app.transcription.downloads_mut().set_for_test(
        &serde_json::json!({"models":[
            {"id":"primary","name":"Primary","target":"asr","speech":{"languages":["en"]}},
            {"id":"qwen3-asr-test","name":"Qwen3-ASR","target":"asr","license":"Apache-2.0","total_bytes":123,"speech":{"languages":["en","ja"],"detects":true}}
        ]}),
        &serde_json::json!({"downloaded":{"primary":{"model":"primary.gguf"}}}),
    );
    assert!(stage.app.frame.open_setting("transcription.downloads"));
    stage.frames(2);
    stage.tab_to(Role::Button, "Review download (Qwen3-ASR)");
    stage.key(Key::Enter);
    stage.frames_until("review opened", |stage| stage.app.transcription.downloads_mut().reviewed() == Some("qwen3-asr-test"));
    assert!(!stage.app.transcription.downloads_mut().start_reviewed(&run.link, Instant::now()));
    assert_eq!(run.read("realtime_asr_settings"), before);
    assert!(!run.received().iter().any(|line| line.contains("start_model_download")));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn choosing_and_clearing_a_fallback_by_keyboard_changes_only_that_input() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| settings["REALTIME_ASR_SETTINGS"]["server"] = serde_json::json!("bundled"));
    run.ready();
    let before = run.read("realtime_asr_settings");
    let mut stage = stage_on(&run, PageId::Transcription);
    stage.frames_until("download inventory", |stage| {
        let downloads = stage.app.transcription.downloads_mut();
        !downloads.models().is_empty() && !downloads.is_busy()
    });
    stage.app.transcription.downloads_mut().set_for_test(
        &serde_json::json!({"models":[
            {"id":"other","name":"Other","target":"asr","speech":{"languages":["ja"]}},
            {"id":"qwen3-asr-test","name":"Qwen3-ASR","target":"asr","speech":{"languages":["en","ja"],"detects":true}}
        ]}),
        &serde_json::json!({"downloaded":{"other":{"model":"one.gguf"},"qwen3-asr-test":{"model":"two.gguf"}}}),
    );
    for (input, setting, label) in [
        ("mic", "transcription.mic_fallback", "Mic input fallback model"),
        ("speaker", "transcription.listening_fallback", "Listening fallback model"),
    ] {
        assert!(stage.app.frame.open_setting(setting));
        stage.frames_until("fallback selector focused", |stage| stage.focused() == Some((Role::ComboBox, label.into())));
        assert_eq!(stage.node(Role::ComboBox, label).value(), Some("None"));
        stage.key(Key::Down);
        let mut expected = before.clone();
        expected[input]["fallback_model"] = serde_json::json!("qwen3-asr-test");
        stage.frames_until("only this input has a fallback", |stage| {
            run.read("realtime_asr_settings") == expected && stage.node(Role::ComboBox, label).value() == Some("Qwen3-ASR")
        });
        stage.key(Key::Up);
        stage.frames_until("cleared", |_| run.read("realtime_asr_settings") == before);
    }
    assert!(!run.received().iter().any(|line| line.contains("start_model_download")));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn faster_microphone_translation_is_off_until_the_user_chooses_it() {
    for (language, label) in [("en", "Translate microphone speech sooner"), ("ja", "マイクの音声を早く翻訳する")] {
        let _language = astarot_i18n::testing::use_language(language);
        let run = Run::start();
        run.ready();
        let before = run.read("realtime_asr_settings");
        let mut stage = stage_on(&run, PageId::Transcription);
        assert!(stage.app.frame.open_setting("transcription.mic_fast_translation"));
        stage.frames_until("the translation switch has focus", |stage| {
            stage.focused() == Some((Role::Switch, label.to_owned()))
        });
        assert_eq!(stage.node(Role::Switch, label).toggled(), Some(Toggled::False));
        for (enabled, shown) in [(true, Toggled::True), (false, Toggled::False)] {
            stage.key(Key::Space);
            stage.frames_until("the switch reflects the saved choice", |stage| {
                stage.app.config().read(keys::MIC_FAST_TRANSLATION) == enabled
                    && stage.node(Role::Switch, label).toggled() == Some(shown)
            });
        }
        assert_eq!(run.read("realtime_asr_settings"), before);
        assert!(run.link.shutdown(TIMEOUT));
    }
}

#[test]
fn the_language_of_each_input_is_chosen_on_the_page_and_saved_alone() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let before = run.read("realtime_asr_settings");
    let mut stage = stage_on(&run, PageId::Transcription);
    for (setting, label, input, preset, first, next, code) in [
        ("transcription.mic_language", "Mic input language", "mic", "Japanese (language preset)", "Detect automatically (auto)", "Arabic", "ar"),
        ("transcription.listening_language", "Listening language", "speaker", "English (language preset)", "Detect automatically (auto)", "Arabic", "ar"),
    ] {
        assert!(stage.app.frame.open_setting(setting), "{setting}");
        stage.frames_until("the choice has the keyboard and the catalog's languages", |stage| {
            stage.focused() == Some((Role::ComboBox, label.to_owned())) && !stage.app.transcription.downloads_mut().models().is_empty()
        });
        assert_eq!(stage.node(Role::ComboBox, label).value(), Some(preset));
        let saved = |language: &str| run.read("realtime_asr_settings")[input]["language"] == language;
        // The list opens at what is chosen. A language is found by a part of its name too.
        for (typed, keys, shown, language) in [
            ("", [Key::Down, Key::Down].as_slice(), first, "auto"),
            ("", &[Key::Down, Key::Down], next, code),
            ("", &[Key::Down, Key::Up], first, "auto"),
            ("rabi", &[], next, code),
        ] {
            stage.type_text(typed);
            keys.iter().for_each(|key| stage.key(*key));
            stage.key(Key::Enter);
            stage.frames_until("the page shows the language the core saved", |stage| saved(language) && stage.node(Role::ComboBox, label).value() == Some(shown));
        }
        let mut expected = before.clone();
        expected[input]["language"] = serde_json::json!(code);
        assert_eq!(run.read("realtime_asr_settings"), expected, "the other input keeps its preset");
        // Back to the preset: the settings are as they were.
        for shown in [first, preset] {
            for key in [Key::Down, Key::Up, Key::Enter] {
                stage.key(key);
            }
            stage.frames_until("the page shows the choice before", |stage| stage.node(Role::ComboBox, label).value() == Some(shown));
        }
        assert_eq!(run.read("realtime_asr_settings"), before);
    }
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn listening_can_clear_a_whitespace_only_override_with_the_keyboard() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = serde_json::json!("mic.gguf");
        next["profiles"]["asr"]["listening_model"] = serde_json::json!(" ");
        next
    });
    let path = || config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["listening_model"].clone();
    assert_eq!(path(), " ");
    let mut stage = stage_on(&run, PageId::Transcription);
    assert!(stage.app.frame.open_setting("transcription.listening_model"));
    stage.frames_until("Listening's model has focus", |stage| {
        stage.focused() == Some((Role::ComboBox, "Listening's model".to_owned()))
    });
    stage.key(Key::Up);
    stage.frames_until("Listening shares the mic model", |_| path() == "");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn listening_shows_why_it_cannot_share_an_unset_mic_model() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = serde_json::json!("  ");
        next["profiles"]["asr"]["listening_model"] = serde_json::json!("listening.gguf");
        next
    });
    let mut stage = stage_on(&run, PageId::Transcription);
    assert!(stage.app.frame.open_setting("transcription.listening_model"));
    stage.frames(3);
    assert!(stage.node(Role::ComboBox, "Listening's model").is_disabled());
    assert!(stage.says("Choose a model for Mic input before sharing it with Listening."));
    assert!(run.link.shutdown(TIMEOUT));
}

// CT-42: two panels write the same endpoint. Each must take its own answer, and the
// refused panel must read the other panel's change even before the next periodic poll.
#[test]
fn a_refused_language_change_reads_back_the_other_panels_saved_target() {
    use astarot_ui::language_settings::LanguageSettings;

    let run = Run::start();
    run.ready();
    let link = &run.link;
    let now = Instant::now();
    let mut desktop = LanguageSettings::new();
    let mut other = LanguageSettings::new();
    let settle = |panel: &mut LanguageSettings| {
        eventually("the panel has fresh language choices", || {
            panel.poll(link, now);
            panel.is_fresh()
        });
        panel.view().expect("loaded")
    };
    let before = settle(&mut desktop);
    assert_eq!(settle(&mut other).targets, before.targets);
    assert!(!before.targets[1].1);

    // An unknown language keeps the old value, so exercise the core's refusal with
    // an incomplete slot instead. Only the second panel's cached snapshot is damaged.
    let mut targets = run.read("selected_target_languages");
    targets["1"]["1"].as_object_mut().unwrap().remove("enable");
    other.set_for_test("1", run.read("selected_your_languages"), targets, run.read("selected_translation_engines"), &[], &[]);

    // Leave the successful answer unread while the other panel handles its refusal.
    assert!(desktop.set_target_count(link, true));
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(other.set_target(link, 0, &before.yours));
    assert!(!other.set_preset(link, 1));
    let recovered = settle(&mut other);
    assert!(other.refusal().is_some());
    assert_eq!(recovered.targets[0], before.targets[0]);
    assert!(recovered.targets[1].1, "the second target was enabled on the other panel");
    assert_eq!(settle(&mut desktop).targets, recovered.targets);
    assert_eq!(desktop.refusal(), None);

    assert!(other.set_target_count(link, false));
    assert_eq!(settle(&mut other).targets, before.targets);
    assert_eq!(other.refusal(), None);
    let reopened = run.restart();
    assert_eq!(reopened.read("selected_target_languages")["1"]["2"]["enable"], false);
}

// CT-43: the same focus changes as the browser's autoSave test, through the native
// field and the running core. A rejected edit must not come back after a restart.
#[test]
fn the_window_name_saves_on_blur_and_a_refused_edit_does_not_survive_leaving() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let name = "Window name";
    // Opening the row by its setting id avoids clicking a moving disclosure
    // while the core fills in model readiness above it.
    let reveal = |stage: &mut Stage<Host>| {
        assert!(stage.app.frame.open_setting(astarot_ui::ocr_page::rows::WINDOW_TITLE));
        stage.frames_until("the field takes typing", |stage| {
            stage.find(Role::TextInput, name).is_some_and(|field| !field.is_disabled())
        });
    };
    let open = |run: &Run| {
        let mut stage = stage_on(run, PageId::Ocr);
        stage.frames_until("chat reading is ready", |stage| stage.app.ocr.readiness().is_some());
        reveal(&mut stage);
        stage
    };
    let mut stage = open(&run);
    stage.tab_to(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.type_text("VRChat Beta");
    stage.key(Key::Tab);
    // The core changes the saved value before its reply enables the field again.
    stage.frames_until("focus loss saves the name and the field accepts another edit", |stage| {
        stage.app.config().read(keys::OCR_WINDOW_TITLE) == "VRChat Beta" && !stage.node(Role::TextInput, name).is_disabled()
    });

    stage.tab_to(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.key(Key::Tab);
    stage.frames_until("the empty name is refused", |stage| stage.says("The window name is empty."));
    stage.app.frame.open_page(PageId::Translation);
    stage.frames(3);
    assert_eq!(stage.app.config().read(keys::OCR_WINDOW_TITLE), "VRChat Beta");
    assert!(stage.find(Role::TextInput, name).is_none());
    reveal(&mut stage);
    stage.frames_until("returning drops the rejected edit", |stage| {
        stage.node(Role::TextInput, name).value() == Some("VRChat Beta") && !stage.says("The window name is empty.")
    });
    drop(stage);

    let reopened = run.restart();
    let mut stage = open(&reopened);
    stage.frames_until("the saved value is on screen", |stage| stage.node(Role::TextInput, name).value() == Some("VRChat Beta"));
    assert!(!stage.says("The window name is empty."));
}

#[test]
fn microphone_caption_permission_is_local_and_keyboard_operable() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["REALTIME_ASR_SETTINGS"] = serde_json::json!({
            "server":"external", "base_url":"http://127.0.0.1:8080", "model":"local-test"
        });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Transcription);
    let core = run.link.backend().core();
    assert!(!core.caption_permission().selected);
    stage.tab_to(Role::Button, "Allow for captions only");
    stage.key(Key::Space);
    stage.frames_until("permission saved", |_| core.caption_permission().approved);
    assert_eq!(run.read("realtime_asr_state")["mic"]["requested"], false);
    drop(stage);
    let run = run.restart();
    let mut stage = stage_on(&run, PageId::Transcription);
    let core = run.link.backend().core();
    assert!(core.caption_permission().approved);
    stage.tab_to(Role::Button, "Revoke and use direct recognition");
    stage.key(Key::Space);
    stage.frames_until("permission revoked", |_| !core.caption_permission().selected);
    assert_eq!(run.read("realtime_asr_state")["mic"]["requested"], false);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn microphone_caption_permission_can_be_repaired_from_the_keyboard() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["REALTIME_ASR_SETTINGS"] = serde_json::json!({
            "server":"external", "base_url":"http://127.0.0.1:8080", "model":"local-test"
        });
    });
    run.ready();
    let path = run.link.backend().core().config().environment().state_dir.join("mic-caption-worker.json");
    let mut run = run;
    for (allow, label) in [(true, "Allow for captions only"), (false, "Revoke and use direct recognition")] {
        std::fs::write(&path, b"{").unwrap();
        run = run.restart();
        let mut stage = stage_on(&run, PageId::Transcription);
        let core = run.link.backend().core();
        assert!(core.caption_permission().needs_repair);
        stage.tab_to(Role::Button, label);
        stage.key(Key::Space);
        stage.frames_until("permission repaired", |_| !core.caption_permission().needs_repair);
        assert_eq!(core.caption_permission().approved, allow);
        assert_eq!(run.read("realtime_asr_state")["mic"]["requested"], false);
    }
    assert!(run.link.shutdown(TIMEOUT));
}

// CT-14 (docs/spec/contracts.md), in part: an address the user took back is never sent the key.
#[test]
fn cancelled_destinations_never_receive_a_key_even_on_blur_or_page_exit() {
    let _language = astarot_i18n::testing::use_language("en");
    for (page, service, url_id, key_id, url, key) in [
        (PageId::Translation, "OpenAI_Compatible", "translation.openai_compatible_url", "translation.openai_compatible_auth_key", "Server URL", "Server API key"),
        (PageId::Transcription, "Custom_Whisper", "transcription.custom_whisper_url", "transcription.custom_whisper_auth_key", "Custom Whisper server URL", "Custom Whisper server API key"),
    ] {
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let run = Run::start_with(|_, services| {
            let count = Arc::clone(&requests);
            services.translation.transport = Arc::new(move |request, _| {
                if request.url.contains("cancelled.invalid") {
                    count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                Ok(astarot_translation::http::Response::new(401, vec![]))
            });
            services.transcription.transport = services.translation.transport.clone();
        });
        run.ready();
        let mut stage = stage_on(&run, page);
        if page == PageId::Translation {
            stage.app.config().update_key(keys::AUTH_KEYS, service, Some("synthetic-saved")).unwrap();
        } else {
            stage.app.config().update_key(keys::TRANSCRIPTION_AUTH_KEYS, service, Some("synthetic-saved")).unwrap();
        }
        assert!(stage.app.frame.open_setting(url_id));
        stage.frames_until("address focused", |s| s.focused() == Some((Role::TextInput, url.into())));
        clear_field(&mut stage, url);
        stage.type_text("https://cancelled.invalid/v1");
        stage.key(Key::Enter);
        stage.frames_until("the candidate is shown", |s| s.says("Press Enter to send the key to https://cancelled.invalid/v1. Esc cancels both edits."));
        assert!(stage.app.frame.open_setting(key_id));
        stage.frames_until("key focused", |s| s.focused() == Some((Role::PasswordInput, key.into())));
        stage.type_text("synthetic-draft");
        stage.key(Key::Escape);
        stage.frames(2);
        assert!(!stage.says("Press Enter to send the key to https://cancelled.invalid/v1. Esc cancels both edits."));
        assert!(stage.app.frame.open_setting(key_id));
        stage.frames_until("key focused again", |s| s.focused() == Some((Role::PasswordInput, key.into())));
        stage.key(Key::Enter);
        stage.key(Key::Enter);
        stage.type_text("synthetic-blur");
        stage.key(Key::Tab);
        assert!(stage.app.frame.open_setting(key_id));
        stage.frames_until("focus before leaving the page", |s| s.focused() == Some((Role::PasswordInput, key.into())));
        stage.type_text("synthetic-exit");
        stage.app.frame.open_page(PageId::Appearance);
        stage.frames(2);
        let endpoints = run.received();
        assert!(!endpoints.iter().any(|e| (e.starts_with("/set/") || e.starts_with("/delete/")) && e.contains("auth_key")), "{endpoints:?}");
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(if page == PageId::Translation { stage.app.config().read(keys::AUTH_KEYS).has(service) }
            else { stage.app.config().read(keys::TRANSCRIPTION_AUTH_KEYS).has(service) });
    }
}

// ------------------------------------------------------------------------- where a result leads

/// The settings over the core of `run`, in a window of the default size: a long page scrolls.
fn stage_in_the_default_window(run: &Run) -> Stage<Host> {
    let mut stage = stage_on(run, PageId::Translation);
    stage.target = cpui::Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    stage
}

/// Opens a setting from another page, as a search result or the setup card does, and draws until
/// its page has what it asks the core.
fn open_from_another_page(run: &Run, stage: &mut Stage<Host>, id: &str, page: PageId) {
    stage.app.frame.open_page(if page == PageId::Appearance { PageId::Translation } else { PageId::Appearance });
    stage.frames(2);
    assert!(stage.app.frame.open_setting(id), "{id}");
    for _ in 0..2 {
        stage.frames(2);
        assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    }
    stage.frames(3);
}

/// What is in view of the page open: from under its name to its end.
fn view(stage: &Stage<Host>) -> std::ops::RangeInclusive<f64> {
    let page = stage.app.frame.layout().page;
    let name = stage.node(Role::Heading, &stage.app.frame.page().label().to_string());
    name.bounds().expect("bounds").y1..=f64::from(page.y + page.h) + 0.5
}

/// The setup card leads to these settings when a model is missing. The list of the models stands
/// under other rows of its part of the page.
#[test]
fn a_setting_that_names_a_list_of_models_opens_on_what_can_be_downloaded() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| settings["SELECTED_TRANSCRIPTION_ENGINE"] = serde_json::json!("SpeechCpp"));
    run.ready();
    let mut stage = stage_in_the_default_window(&run);
    for (id, page) in [("transcription.downloads", PageId::Transcription), ("translation.downloads", PageId::Translation), ("tts.downloads", PageId::Tts)] {
        open_from_another_page(&run, &mut stage, id, page);
        let view = view(&stage);
        let tree = stage.ctx.accessibility();
        let in_view: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| {
            let label = node.label()?;
            let bounds = node.bounds()?;
            (node.role() == Role::Button && label.starts_with("Review download")
                && view.contains(&bounds.y0) && view.contains(&bounds.y1)).then_some((bounds.y0, label))
        }).collect();
        // Two: the first of the Speech recognition page is the voice activity detector's.
        assert!(in_view.len() >= 2, "{id}: {} models can be downloaded from what is in view", in_view.len());
        // Speech pages start with a collapsible group. Translation starts with the first model.
        let first = match page {
            PageId::Transcription => "Voice activity detection (VAD) (",
            PageId::Tts => "Reading Japanese (",
            _ => in_view.iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1,
        };
        stage.key(Key::Tab);
        assert!(matches!(stage.focused(), Some((Role::Button, label)) if label.starts_with(first)), "{id}: {:?}", stage.focused());
    }
    assert!(run.link.shutdown(TIMEOUT));
}

/// Whatever keeps a setting from being changed now, what a result leads to is the setting: it is
/// in view, and so is the place of the keyboard.
#[test]
fn every_setting_the_page_draws_is_in_view_when_a_result_leads_to_it() {
    use astarot_ui::settings_frame::SETTINGS;
    let _language = astarot_i18n::testing::use_language("ja");
    let run = Run::start_with(|settings, services| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({ "saved_phrases": true, "talk_ai_conversation": true, "talk_ai_proxy": true, "avatar_parameters": true, "external_cli_translation": true });
        services.audio = Arc::new(support::TwoOfEach);
    });
    run.ready();
    let mut stage = stage_in_the_default_window(&run);
    stage.app.desktop = Some(true);
    let (mut drawn, mut hidden, mut lost) = (0, Vec::new(), Vec::new());
    for entry in SETTINGS {
        open_from_another_page(&run, &mut stage, entry.id, entry.page);
        let (name, view) = (entry.label_text(), view(&stage));
        let tree = stage.ctx.accessibility();
        // The place at the head of a section, 1 px high, is named as the setting too.
        let row = |n: &cpui::accesskit::Node| n.bounds().filter(|b| b.y1 - b.y0 > 1.5 && b.y0 >= *view.start());
        let named: Vec<_> = tree.nodes.iter().filter(|(_, n)| [n.label(), n.value()].into_iter().flatten().any(|said| said.contains(&name)))
            .filter_map(|(_, n)| row(n)).collect();
        if named.is_empty() || stage.app.frame.revealed_setting().is_none() {
            continue;
        }
        drawn += 1;
        // The control with the keyboard is the setting's, by whatever name.
        let focused = tree.nodes.iter().find(|(id, n)| *id == tree.focus && n.role() != Role::Window).map(|(_, n)| n);
        if focused.and_then(cpui::accesskit::Node::bounds).is_none_or(|b| !view.contains(&b.y0) || !view.contains(&b.y1)) {
            lost.push(entry.id);
        }
        let focused = focused.and_then(row);
        if !named.into_iter().chain(focused).any(|b| view.contains(&b.y1)) {
            hidden.push(entry.id);
        }
    }
    assert!(hidden.is_empty() && lost.is_empty(), "out of view: {hidden:?}, keyboard lost or out of view: {lost:?}");
    assert!(drawn >= 150, "only {drawn} settings were found on their pages");

    // An unavailable service keeps its prerequisite on the model control, without
    // repeating a separate instruction below each disabled choice.
    open_from_another_page(&run, &mut stage, "translation.select_openai_model", PageId::Translation);
    let view = view(&stage);
    let model = stage.node(Role::ComboBox, "OpenAIモデルを選択");
    let why = astarot_i18n::keys::config_page::common::CORRECT_AUTH_KEY_REQUIRED.to_string();
    assert!(model.is_disabled());
    assert!(model.description().is_some_and(|text| text.contains(&why)));
    assert!(view.contains(&model.bounds().expect("bounds").y1));
    assert!(run.link.shutdown(TIMEOUT));
}

/// Every section and row actually drawn across all visible settings pages must be represented in
/// `SETTINGS` (or in the explicit allowlist of read-only/sub-row controls covered by a parent entry),
/// and searching for Talk AI's "ai service" must open the Talk AI page on that control.
#[test]
fn every_drawn_settings_section_and_row_is_in_the_search_index() {
    use astarot_ui::settings_frame::{PAGES, SETTINGS, SettingEntry, sections};
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({
            "saved_phrases": true,
            "talk_ai_conversation": true,
            "talk_ai_proxy": true,
            "avatar_parameters": true,
            "external_cli_translation": true,
        });
        services.audio = Arc::new(support::TwoOfEach);
    });
    run.ready();
    let mut stage = stage_in_the_default_window(&run);
    stage.app.desktop = Some(true);
    stage.app.frame.record_drawn_for_test(true);

    for spec in PAGES.iter().filter(|spec| !spec.hidden) {
        match SETTINGS.iter().find(|entry| entry.page == spec.id && entry.advanced) {
            Some(entry) => assert!(stage.app.frame.open_setting(entry.id), "{}", entry.id),
            None => stage.app.frame.open_page(spec.id),
        }
        for _ in 0..2 {
            stage.frames(2);
            assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
        }
        stage.frames(3);
    }

    let (drawn_sections, drawn_rows) = stage.app.frame.drawn_ids_for_test();
    let unindexed_sections: Vec<_> = drawn_sections
        .iter()
        .copied()
        .filter(|(page, section)| {
            !matches!(*section, sections::TTS_ROUTE | sections::RESOURCES_MODELS | sections::RESOURCES_HOLDS)
                && !SETTINGS.iter().any(|entry| entry.page == *page && entry.section == *section)
        })
        .collect();
    assert!(unindexed_sections.is_empty(), "drawn sections missing from SETTINGS: {unindexed_sections:?}");

    let is_intentionally_grouped = |page: PageId, id: &str| -> bool {
        (page == PageId::SavedPhrases && (id.starts_with("saved_phrase_") || id.starts_with("hotkeys.saved_phrase_")))
            || (page == PageId::ExperimentalFeatures
                && (id.starts_with("experimental_features.avatar_parameters.") || id.starts_with("avatar_parameter_")))
            || (page == PageId::Vr && id.starts_with("vr.look."))
            || (page == PageId::Ocr && (id.starts_with("ocr.region_") || id.starts_with("ocr.vr_region_")))
            || matches!(
                id,
                "tts.codec_decoder"
                    | "tts.irodori_cpu_precision"
                    | "tts.irodori_cpu_threads"
                    | "tts.irodori_cpu_low_memory"
                    | "tts.voice_caption"
                    | "tts.servers"
                    | "device.mic_of_captions"
                    | "device.speaker_of_captions"
                    | "device.mic_threshold_entry"
                    | "device.speaker_threshold_entry"
                    | "rvc.select"
            )
    };
    let unindexed_rows: Vec<_> = drawn_rows
        .iter()
        .filter(|(page, id)| {
            !is_intentionally_grouped(*page, id)
                && !SettingEntry::find(id).is_some_and(|entry| entry.page == *page)
        })
        .collect();
    assert!(unindexed_rows.is_empty(), "drawn setting rows missing from SETTINGS: {unindexed_rows:?}");

    // End-to-end search in the live Settings frame: "ai service" finds Talk AI's provider row and focuses it.
    stage.app.frame.open_page(PageId::Appearance);
    stage.frames(3);
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("ai service");
    assert_eq!(stage.labels(Role::ListBoxOption), ["AI service"]);
    stage.key(Key::Enter);
    stage.frames(4);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    stage.frames(4);
    assert_eq!(stage.app.frame.page(), PageId::TalkAi);
    assert_eq!(stage.focused(), Some((Role::ComboBox, "AI service".to_owned())));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn lan_remote_settings_show_plaintext_warning_and_optional_auth_without_auto_probing() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        services.audio = Arc::new(support::TwoOfEach);
        settings["REALTIME_ASR_SETTINGS"] = serde_json::json!({
            "version": 1,
            "server": "external",
            "base_url": "http://192.168.1.10:8080",
            "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": true, "terms": [] }
        });
        settings["VOICE_SETTINGS"] = serde_json::json!({
            "japanese_engine": "speechcpp",
            "japanese_server": "external",
            "japanese_url": "http://192.168.1.10:8080"
        });
        settings["OPENAI_COMPATIBLE_URL"] = serde_json::json!("http://192.168.1.10:8000/v1");
    });
    run.ready();
    let mut stage = stage_in_the_default_window(&run);
    let warning = astarot_i18n::keys::cpui::settings::translation::PLAINTEXT_LAN_WARNING.to_string();
    let not_set = astarot_i18n::keys::cpui::settings::translation::REMOTE_KEY_NOT_SET.to_string();
    let has_text = |stage: &Stage<Host>, needle: &str| {
        stage
            .ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| [n.label(), n.value()].into_iter().flatten().any(|s| s.contains(needle)))
    };

    // Speech recognition page: external LAN URL shows plaintext warning, optional key, check button, and CLI hint.
    stage.app.frame.open_page(PageId::Transcription);
    stage.frames(2);
    assert!(has_text(&stage, &warning), "Transcription page must show plaintext LAN warning");
    assert!(has_text(&stage, &not_set), "Transcription page must show optional remote API key status");
    assert!(has_text(&stage, "speech serve --host 0.0.0.0"), "Transcription page must show minimal remote command hint");

    // Text to speech page: external LAN URL shows plaintext warning, optional key, check button, and CLI hint.
    stage.app.frame.open_page(PageId::Tts);
    stage.frames(2);
    assert!(has_text(&stage, &warning), "TTS page must show plaintext LAN warning");
    assert!(has_text(&stage, &not_set), "TTS page must show optional remote API key status");
    assert!(has_text(&stage, "speech serve --host 0.0.0.0"), "TTS page must show minimal remote command hint");

    // Translation page: keyless LAN OpenAI-compatible URL shows plaintext warning and enabled Connection check button.
    stage.app.frame.open_page(PageId::Translation);
    stage.frames(2);
    assert!(has_text(&stage, &warning), "Translation page must show plaintext LAN warning");
    let check_label = format!(
        "{}: {}",
        astarot_i18n::keys::cpui::settings::translation::COMPATIBLE_CONNECTION,
        astarot_i18n::keys::config_page::common::connection_check::BUTTON_LABEL
    );
    let tree = stage.ctx.accessibility();
    let check_btn = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some(check_label.as_str()))
        .map(|(_, n)| n)
        .expect("OpenAI-compatible Connection check button");
    assert!(!check_btn.is_disabled(), "Keyless LAN OpenAI-compatible Connection check button must be enabled");

    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn lan_server_warns_before_start_and_refuses_overlay_addresses() {
    use astarot_i18n::keys::config_page::advanced_settings::remote_server as text;
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let host = stage_on(&run, PageId::AdvancedSettings).app;
    let mut stage = Stage::new(host, SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme(), 900.0, 4000.0);
    assert!(stage.says(&text::WARNING.to_string()));
    let field = text::ADDRESS.to_string();
    stage.click(Role::TextInput, &field);
    stage.type_text("100.64.0.1:8080");
    assert_eq!(stage.node(Role::TextInput, &field).value(), Some("100.64.0.1:8080"));
    stage.click(Role::Button, &text::START.to_string());
    stage.frames_until("plaintext on the overlay is refused", |stage| stage.says(&text::FAILED.to_string()));
    let store = run.link.backend().core().config().secret_store();
    assert!(store.read("REMOTE_SERVER_KEY").unwrap().is_none());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn extra_hotkeys_register_on_leave_and_never_turn_a_hold_into_a_toggle() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    stage.click(Role::Button, "More settings");
    assert!(stage.find(Role::Button, "Recognize speech while holding the keys: Not set").unwrap().is_disabled());
    stage.click(Role::Button, "Next language preset and translator: Not set");
    press_keys(&mut stage, cpui::Key::F7, false, false, false);
    stage.frames_until("the new table saves the key", |stage| saved_hotkey(stage, "next_language_preset") == serde_json::json!(["F7"]));
    assert!(stage.app.config().hotkeys().hotkeys.get("next_language_preset").is_none());
    stage.app.keys.forget();
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the preset has its own binding", |stage| {
        stage.app.keys.calls().contains(&"register next_language_preset F7".to_owned())
    });
}

#[test]
fn diagnostic_summary_copies_and_saves_the_same_preview_until_refresh() {
    use astarot_core::errors::{DiagnosticCause, UiErrorCode};
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let log = run.link.backend().core().log();
    let cause = DiagnosticCause::new("translation.load", "missing");
    log.diagnostic(UiErrorCode::TranslationModelLoadFailed, &cause);
    let mut stage = stage_on(&run, PageId::AboutVrct);
    stage.frames(3);
    assert!(stage.find(Role::Button, "Save summary").is_none());
    stage.click(Role::Button, "Show summary");
    stage.click(Role::Button, "Copy summary");
    let copied = stage.clipboard.clone().unwrap();
    assert!(copied.contains("translation.load / TRANSLATION_MODEL_LOAD_FAILED / missing / 1"));
    stage.click(Role::Button, "Save summary");
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
    log.diagnostic(UiErrorCode::TranslationModelLoadFailed, &cause);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("summary.txt");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![path.clone()]));
    stage.frames_until("the summary was saved", |stage| stage.says("Summary saved."));
    assert_eq!(std::fs::read_to_string(path).unwrap(), copied);
    stage.click(Role::Button, "Refresh summary");
    stage.click(Role::Button, "Copy summary");
    assert!(stage.clipboard.as_deref().unwrap().contains("translation.load / TRANSLATION_MODEL_LOAD_FAILED / missing / 2"));
}
