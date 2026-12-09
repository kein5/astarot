//! The pages of the settings against a running core: a row's change reaches the core and is
//! saved, a refusal is said in words, and a page asks nothing that its settings rule out.
//!
//! The core runs in-process with stand-ins (`support`): no audio device, a fake VR, and settings
//! that send nothing to a VRChat that may run on this PC.

mod support;

use std::sync::Arc;
use std::time::Instant;

use astarot_core::config::{Config, keys};
use astarot_platform::{RecordingUrlOpener, UpdateChannel, UpdateCheckResult, UpdateMode, UpdateService};
use astarot_ui::captions_page::CaptionsPage;
use astarot_ui::updater_page::{UpdateStatus, UpdaterPage};
use astarot_ui::core_link::{CoreLink, endpoint};
use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
use astarot_ui::vrchat_page::{Presence, VrchatPage};
use cpui::accesskit::{Role, Toggled};
use cpui::{App, Key, Ui};
use segal_cpui::SegalTheme;
use support::{Run, Stage, TIMEOUT, eventually};

/// Hosts the frame of the settings over a running core, as the settings window does.
struct Host {
    frame: SettingsFrame,
    link: Arc<CoreLink>,
    theme: SegalTheme,
    vrchat: VrchatPage,
    captions: CaptionsPage,
    updater_page: UpdaterPage,
    updater: Arc<dyn UpdateService>,
    urls: RecordingUrlOpener,
}

/// A copy of the app that looks for updates and is updated by hand; nothing newer is out.
struct ByHand;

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
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let link = Arc::clone(&self.link);
        let config = link.backend().core().config();
        let cx = FrameContext { theme: &theme, config, core: Some(&link), width, in_scroll: false, absent_sections: &[], kept_pages: &[] };
        self.updater_page.poll(Some(&link), config);
        let mut frame = std::mem::take(&mut self.frame);
        ui.column().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| match page.id() {
                PageId::Vrchat => {
                    self.vrchat.poll(&link, config, Instant::now());
                    if let Some(open) = self.vrchat.show(ui, &theme, page, config, Some(&link)) {
                        page_opened(open);
                    }
                }
                PageId::Updater => {
                    self.vrchat.left(config, Some(&link));
                    self.updater_page.show(ui, &theme, page, config, Some(&link), &self.updater, &self.urls);
                }
                PageId::Vr => {
                    self.vrchat.left(config, Some(&link));
                    let now = Instant::now();
                    self.captions.poll(&link, config, now);
                    self.captions.show(ui, &theme, page, config, Some(&link), now);
                }
                _ => {
                    // As the settings window does for a page that is no longer shown.
                    self.vrchat.left(config, Some(&link));
                    page.pending(ui);
                }
            });
        });
        self.frame = frame;
    }
}

/// A pointer to another page was pressed: nothing to do in these tests.
fn page_opened(_: PageId) {}

/// The settings on `page` over the core of `run`, in a window high enough for the whole page.
fn stage_on(run: &Run, page: PageId) -> Stage<Host> {
    let config = run.link.backend().core().config();
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let mut frame = SettingsFrame::new();
    frame.open_page(page);
    let host = Host { frame, link: Arc::clone(&run.link), theme, vrchat: VrchatPage::new(), captions: CaptionsPage::new(), updater_page: UpdaterPage::new(), updater: Arc::new(ByHand), urls: RecordingUrlOpener::default() };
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
    assert!(page.writes_mut().send(link, row, &endpoint::set_enabled("send_only_translated_messages", true), None));
    assert!(page.writes_mut().is_pending(row));
    assert!(!page.writes_mut().send(link, row, &endpoint::set_enabled("send_only_translated_messages", false), None), "no second change while one is on its way");
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(row)
    });
    assert!(config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES));
    assert_eq!(page.writes_mut().refusal(row), None);
    // That the change was answered is told once, for a row that reads its value again then.
    assert!(page.writes_mut().take_ended(row));
    assert!(!page.writes_mut().take_ended(row));
    assert!(!page.writes_mut().take_ended("vrchat.vrc_mic_mute_sync"), "another row was not changed");

    // The mute sync needs OSCQuery, which these settings have off: the core refuses, the row
    // says why in words, and the setting stays as it was.
    let sync = "vrchat.vrc_mic_mute_sync";
    assert!(page.writes_mut().send(link, sync, &endpoint::set_enabled("vrc_mic_mute_sync", true), None));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(sync)
    });
    assert!(!config.read(keys::VRC_MIC_MUTE_SYNC), "refused, so it stays off");
    let words = page.writes_mut().refusal(sync).expect("the refusal is said").to_owned();
    assert!(!words.is_empty() && !words.contains("VRC_MIC_MUTE_SYNC_OSC_DISABLED"), "in words, not by its code: {words}");
    // Another row's refusal is not this one's.
    assert_eq!(page.writes_mut().refusal(row), None);
    assert!(link.shutdown(TIMEOUT));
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
    assert!(page.writes_mut().send(link, kind.id(), &endpoint::set_data(kind.name()), Some(&format.to_stored())));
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
    assert!(page.writes_mut().send(link, kind.id(), &endpoint::set_data(kind.name()), Some(&broken)));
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
fn the_look_of_a_caption_overlay_is_set_with_the_keyboard_and_saved_whole() {
    use astarot_ui::caption_look::{Log, default_look};

    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    // What "Reset to default settings" writes is what a new profile has.
    {
        let config = run.link.backend().core().config();
        assert_eq!(config.read(keys::OVERLAY_SMALL_LOG_SETTINGS), default_look(Log::Small));
        assert_eq!(config.read(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large));
    }
    let mut stage = stage_on(&run, PageId::Vr);
    stage.click(Role::Button, "More settings");

    // A step by the keyboard holds nothing: it is saved at once, with the rest of the look.
    stage.tab_to(Role::Slider, "Opacity");
    stage.key(Key::Left);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["opacity"] == serde_json::json!(0.95));
    let saved = stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS);
    assert_eq!(saved["tracker"], "HMD", "the other parts are as they were: {saved}");
    assert_eq!(saved["display_duration"], 5);
    assert_eq!(stage.app.config().read(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large), "the other overlay is not touched");
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Opacity").is_disabled());
    assert!(stage.says("95%"));

    // A part that something else changed since the editor read the look is not put back: the
    // change names its own part, and the core keeps the others as they are saved now.
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Opacity").is_disabled());
    let mut moved = stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS);
    moved["x_pos"] = serde_json::json!(0.25);
    stage.app.config().write(keys::OVERLAY_SMALL_LOG_SETTINGS, moved).expect("saved");
    stage.key(Key::Left);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["opacity"] == serde_json::json!(0.9));
    assert_eq!(stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["x_pos"], serde_json::json!(0.25));

    // A whole number of seconds is saved as one.
    stage.tab_to(Role::Slider, "Display duration");
    stage.key(Key::Right);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["display_duration"] == serde_json::json!(6));

    // No overlay is on: the sample text cannot be sent, and nothing was sent by drawing.
    let start = "Check how it looks: Send sample text to the caption overlay";
    assert!(stage.node(Role::Button, start).is_disabled());

    // Both overlays go back to their defaults.
    stage.frames_until("the rows are free again", |stage| !stage.node(Role::Button, "Reset to default settings: Reset to default").is_disabled());
    stage.click(Role::Button, "Reset to default settings: Reset to default");
    stage.frames_until("the core saves the defaults", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS) == default_look(Log::Small));
    assert_eq!(stage.app.config().read(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large));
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
    use astarot_ui::updater_page::UPDATE_INFO_LINE;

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
    eventually("the core says what its check found", || link.latest_push(UPDATE_INFO_LINE).is_some());

    let mut page = UpdaterPage::new();
    assert_eq!(*page.status(), UpdateStatus::Idle);
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    let offered = page.offered().expect("an offer");
    assert_eq!(offered.version, "9.9.9");
    assert_eq!(offered.notes_url, "https://github.com/kein5/astarot/releases/tag/v9.9.9");

    // The same line is a notice for whichever window is open, told once.
    let mut notices = Notices::new();
    notices.poll(link);
    let told = notices.take();
    assert!(told.iter().any(|notice| notice.text == "Version 9.9.9 is available. See Settings > Updater."), "{told:?}");
    notices.poll(link);
    assert!(notices.take().is_empty());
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
    use astarot_ui::updater_page::UPDATE_INFO_LINE;

    let start = |on: &'static str| {
        let run = Run::start_with(move |settings, services| {
            settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
            services.software_updates = Arc::new(NewerIsOutOn(on));
        });
        run.ready();
        eventually("the core says what its check found", || run.link.latest_push(UPDATE_INFO_LINE).is_some());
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
        UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: None }
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Install
    }
    fn fetch_update(
        &self,
        _: UpdateChannel,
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
    use astarot_ui::updater_page::UPDATE_INFO_LINE;

    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOutAsAsked);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let said_on = |channel: &str| link.latest_push(UPDATE_INFO_LINE).is_some_and(|said| said.result["channel"] == channel);
    eventually("the core says what its check of the stable channel found", || said_on("stable"));

    // The offer of the stable channel is being fetched.
    let (go, wait) = std::sync::mpsc::channel();
    let updater: Arc<dyn UpdateService> = Arc::new(FetchesWhenLetGo(std::sync::Mutex::new(Some(wait))));
    let mut page = UpdaterPage::new();
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    assert!(page.fetch(&updater, UpdateChannel::Stable));

    // Meanwhile the beta channel is chosen, and the core says what its check of that one found.
    link.send(&endpoint::set_data("release_channel"), Some(&serde_json::json!("beta")));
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
    eventually("the core says that it did not look", || link.latest_push(astarot_ui::updater_page::UPDATE_INFO_LINE).is_some());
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
    assert!(run.link.shutdown(TIMEOUT));
}