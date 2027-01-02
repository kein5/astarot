//! The pages of the settings, drawn off screen inside the frame with made-up answers of the
//! core: what each page says, in which order, what a search result leads to, and where Tab goes.
//!
//! No core runs here, so no row can be changed: the rows show the saved values and take no
//! press. What a press sends is covered against a running core in `native/app/tests`.


use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment as CoreEnvironment, Platform as CorePlatform, keys};
use astarot_i18n::keys::config_page::others as vrchat_text;
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use astarot_ui::settings_frame::{FrameContext, PAGES, PageId, PageUi, SETTINGS, SettingsFrame};
use astarot_platform::{QueuedDialogs, RecordingUrlOpener, UpdateChannel, UpdateCheckResult, UpdateFetchProgress, UpdateFetchResult, UpdateInstallResult, UpdateMode, UpdateService};
use astarot_ui::about_page::AboutPage;
use astarot_ui::advanced_page::AdvancedPage;
use astarot_ui::appearance_page::AppearancePage;
use astarot_ui::device_page::{DevicePage, Source};
use astarot_ui::experimental_page::ExperimentalPage;
use astarot_ui::hotkeys_page::HotkeysPage;
use astarot_ui::rvc_page::RvcPage;
use astarot_ui::ocr_page::OcrPage;
use astarot_ui::transcription_page::TranscriptionPage;
use astarot_ui::translation_page::{Server, TranslationPage};
use astarot_ui::tts_page::TtsPage;
use astarot_ui::gpu_report::{CheckView, Phase};
use astarot_ui::captions_page::{CaptionsPage, SteamVr};
use astarot_ui::updater_page::{UpdateStatus, UpdaterPage};
use astarot_ui::vrchat_page::{OscReception, VrchatPage};
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::{FontConfig, SegalTheme};

fn open_config(dir: &Path) -> Arc<Config> {
    let env = CoreEnvironment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![CoreEnvironment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

/// Hosts the frame as the settings window does, with the pages under test.
struct Host {
    frame: SettingsFrame,
    config: Arc<Config>,
    theme: SegalTheme,
    vrchat: VrchatPage,
    captions: CaptionsPage,
    /// Whether the desktop captions are on, where the PC can show them, and what their switch
    /// was pressed for, in order: the realtime controller's part in the settings window.
    desktop: Option<bool>,
    desktop_toggles: Vec<bool>,
    updater_page: UpdaterPage,
    about: AboutPage,
    advanced: AdvancedPage,
    device: DevicePage,
    appearance: AppearancePage,
    hotkeys: HotkeysPage,
    ocr: OcrPage,
    translation: TranslationPage,
    transcription: TranscriptionPage,
    tts: TtsPage,
    rvc: RvcPage,
    experimental: ExperimentalPage,
    /// The models of one's own, and the uses the catalog lets them have.
    user_models: astarot_ui::user_models::UserModels,
    uses: Vec<astarot_ui::user_models::Use>,
    /// Whether a row asked for a restart.
    restart: bool,
    dialogs: QueuedDialogs,
    /// The app's updater: a stand-in that answers as it was told to.
    updater: Arc<dyn UpdateService>,
    urls: RecordingUrlOpener,
    /// The pages a row asked to open, in order.
    opened: Vec<PageId>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let config = Arc::clone(&self.config);
        let cx = FrameContext { theme: &theme, config: &config, core: None, width, in_scroll: false, absent_sections: &[], kept_pages: &[] };
        // As the settings window does on any page: what a check or a fetch found is taken.
        self.updater_page.poll(None, &config);
        let mut frame = std::mem::take(&mut self.frame);
        ui.column().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| match page.id() {
                PageId::Vrchat => self.opened.extend(self.vrchat.show(ui, &theme, page, &config, None)),
                PageId::Vr => {
                    let families = [(String::new(), "Noto Sans JP".to_owned()), ("Meiryo".to_owned(), "Meiryo".to_owned())];
                    self.captions.show(ui, &theme, page, &config, None, self.desktop, Instant::now(), |ui, page| {
                        self.appearance.show_caption_font(ui, &theme, page, &config, None, &families);
                    });
                    if let Some(on) = self.captions.take_desktop_toggle() {
                        self.desktop_toggles.push(on);
                        self.desktop = Some(on);
                    }
                }
                PageId::Appearance => {
                    self.restart |= self.appearance.show_look(ui, &theme, page, &config, None, None);
                    self.appearance.show_more(ui, &theme, page, &config, None);
                }
                PageId::Updater => self.updater_page.show(ui, &theme, page, &config, None, &self.updater, &self.urls),
                PageId::AboutVrct => self.about.show(ui, &theme, page, self.updater.current_version(), &self.urls, &self.dialogs),
                PageId::AdvancedSettings => {
                    self.advanced.show_head(ui, &theme, page, &config, None, &self.dialogs);
                    self.advanced.show_rest(ui, &theme, page, &config, None, &self.urls, &self.dialogs);
                    self.user_models.show(ui, &theme, page, &config, None, &self.uses, &self.dialogs, Instant::now());
                }
                PageId::Device => {
                    if let Some(open) = self.device.show(ui, &theme, page, &config, None) {
                        self.opened.push(open);
                    }
                }
                // A session with no global keys, as a Wayland session is for now.
                PageId::Hotkeys => self.hotkeys.show(ui, &theme, page, &config, None, &astarot_platform::NoopHotkeys),
                PageId::Ocr => self.ocr.show(ui, &theme, page, &config, None, &self.urls, Instant::now()),
                PageId::Translation => {
                    self.translation.show_local(ui, &theme, page, &config, None);
                    self.translation.show_rest(ui, &theme, page, &config, None, &self.urls, Instant::now(), |_, _| {});
                }
                PageId::Transcription => self.transcription.show(ui, &theme, page, &config, None, &self.urls, Instant::now()),
                PageId::Tts => {
                    self.tts.show_main(ui, &theme, page, &config, None);
                    self.tts.show_engines(ui, &theme, page, &config, None);
                    self.opened.extend(self.tts.show_rest(ui, &theme, page, &config, None, &self.urls, Instant::now()));
                }
                PageId::ExperimentalFeatures => self.opened.extend(self.experimental.show(ui, &theme, page, &config, None)),
                PageId::Rvc => self.opened.extend(self.rvc.show(ui, &theme, page, &config, None, &self.dialogs)),
                _ => page.pending(ui),
            });
        });
        self.frame = frame;
    }
}

/// An updater that answers as it is told to without a network.
struct FakeUpdater {
    mode: UpdateMode,
    kind: &'static str,
    check: UpdateCheckResult,
    fetch: UpdateFetchResult,
    /// When set, the fetch waits for this signal before it acknowledges a stop.
    finish: Option<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>,
    install: UpdateInstallResult,
    /// The versions a fetch was asked for, in order.
    fetched: Arc<std::sync::Mutex<Vec<String>>>,
    /// The versions an install was asked for, in order.
    installed: Arc<std::sync::Mutex<Vec<String>>>,
}

impl FakeUpdater {
    /// A copy that fetches its updates, with version 9.9.9 out.
    fn installer() -> Self {
        Self {
            mode: UpdateMode::Install,
            kind: "windows_installer",
            check: UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: Some("https://github.com/kein5/astarot/releases/tag/v9.9.9".into()), installable: true },
            fetch: UpdateFetchResult::Verified { version: "9.9.9".into(), path: "ASTAROT_setup.exe".into() },
            install: UpdateInstallResult::Ready { version: "9.9.9".into() },
            finish: None,
            fetched: Arc::default(),
            installed: Arc::default(),
        }
    }
}

impl UpdateService for FakeUpdater {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        self.check.clone()
    }
    fn mode(&self) -> UpdateMode {
        self.mode.clone()
    }
    fn install_kind(&self) -> &str {
        self.kind
    }
    fn fetch_update(&self, _: UpdateChannel, version: &str, progress: &(dyn Fn(UpdateFetchProgress) + Sync), stop: &std::sync::atomic::AtomicBool) -> UpdateFetchResult {
        self.fetched.lock().unwrap().push(version.to_owned());
        progress(UpdateFetchProgress { received: 50, total: Some(100) });
        if let Some(finish) = &self.finish {
            let _ = finish.lock().unwrap().recv();
            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                return UpdateFetchResult::Cancelled;
            }
        }
        self.fetch.clone()
    }
    fn install_update(&self, version: &str) -> UpdateInstallResult {
        self.installed.lock().unwrap().push(version.to_owned());
        self.install.clone()
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
    /// What the last press put on the clipboard.
    clipboard: Option<String>,
    _dir: tempfile::TempDir,
}

impl Stage {
    /// The settings on `page`, in a window high enough for the whole of it.
    fn on(page: PageId) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut frame = SettingsFrame::new();
        frame.open_page(page);
        let app = Host { frame, config, theme, vrchat: VrchatPage::new(), captions: CaptionsPage::new(), desktop: None, desktop_toggles: Vec::new(), updater_page: UpdaterPage::new(), about: AboutPage::new(), advanced: AdvancedPage::new(), device: DevicePage::new(), appearance: AppearancePage::new(), hotkeys: HotkeysPage::new(), ocr: OcrPage::new(), translation: TranslationPage::new(), transcription: TranscriptionPage::new(), tts: TtsPage::new(), rvc: RvcPage::new(), experimental: ExperimentalPage::new(), user_models: astarot_ui::user_models::UserModels::new(), uses: Vec::new(), restart: false, dialogs: QueuedDialogs::new(), updater: Arc::new(FakeUpdater::installer()), urls: RecordingUrlOpener::default(), opened: Vec::new() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(900.0, 4200.0, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0, clipboard: None, _dir: dir };
        stage.frames(3);
        stage
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let output = self.ctx.frame(&mut self.target, &mut self.app);
            if output.clipboard.is_some() {
                self.clipboard = output.clipboard;
            }
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    fn click(&mut self, role: Role, label: &str) {
        let b = self.node(role, label).bounds().expect("bounds");
        let r = Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
        self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn find(&self, role: Role, label: &str) -> Option<Node> {
        self.nodes().into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
    }

    fn node(&self, role: Role, label: &str) -> Node {
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.labels(role)))
    }

    fn labels(&self, role: Role) -> Vec<String> {
        self.nodes().into_iter().filter(|(_, n)| n.role() == role).map(|(_, n)| n.label().unwrap_or_default().to_owned()).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    /// Opens the page's "More settings".
    fn open_more(&mut self) {
        self.click(Role::Button, "More settings");
    }
}

// ------------------------------------------------------------------------- the VRChat page

#[test]
fn the_vrchat_page_starts_with_whether_a_message_can_arrive() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    // Sending is off on a new install, and the page says so before anything about VRChat.
    assert!(stage.says("Sending messages to VRChat is off."));
    assert!(!stage.says("Looking for VRChat…"));
    assert_eq!(stage.node(Role::Switch, "Send message to VRChat").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::Switch, "Send only translated messages").toggled(), Some(Toggled::False));
    // Without a core no row takes a press: the saved value is shown, and nothing is sent.
    assert!(stage.node(Role::Switch, "Send message to VRChat").is_disabled());

    // Turned on, with nothing answered yet: VRChat is being looked for.
    stage.app.config.write(keys::SEND_MESSAGE_TO_VRC, true).expect("saved");
    stage.frames(3);
    assert!(stage.says("Looking for VRChat…"));
    assert_eq!(stage.node(Role::Switch, "Send message to VRChat").toggled(), Some(Toggled::True), "the row shows what is saved");
    stage.app.vrchat.set_for_test(Some("not_found"), OscReception::default());
    stage.frames(3);
    assert!(stage.says("No VRChat with OSC enabled was found on your PC."));
    assert!(stage.says("set Options → OSC to Enabled"), "with the step that turns OSC on");
    stage.app.vrchat.set_for_test(Some("found"), OscReception::default());
    stage.frames(3);
    assert!(stage.says("VRChat with OSC enabled was found on your PC."));
    assert!(!stage.says("set Options → OSC to Enabled"));

    // What rules the check out is said in place of the answer, sending first.
    stage.app.config.write(keys::VRCHAT_PRESENCE_CHECK, false).expect("saved");
    stage.frames(3);
    assert!(stage.says("Checking for VRChat is off. Messages are still sent."));
    stage.app.config.write(keys::SEND_MESSAGE_TO_VRC, false).expect("saved");
    stage.frames(3);
    assert!(stage.says("Sending messages to VRChat is off."));
    assert_eq!(stage.node(Role::Switch, "Send message to VRChat").toggled(), Some(Toggled::False), "the row shows what is saved");
}

#[test]
fn the_rest_of_the_vrchat_page_is_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    let sync = vrchat_text::vrc_mic_mute_sync::LABEL.to_string();
    assert!(stage.find(Role::Switch, &sync).is_none(), "closed until asked for");
    stage.open_more();
    for (name, on) in [
        (vrchat_text::notification_vrc_sfx::LABEL, true),
        (vrchat_text::send_received_message_to_vrc::LABEL, false),
        (vrchat_text::vrc_mic_mute_sync::LABEL, false),
        (vrchat_text::vrchat_presence_check::LABEL, true),
    ] {
        let expected = if on { Toggled::True } else { Toggled::False };
        assert_eq!(stage.node(Role::Switch, &name.to_string()).toggled(), Some(expected), "{name:?}");
    }
    assert!(!stage.says("Not available while OSCQuery is off"), "nothing is said before the core has said");

    // While the core says OSC reception is not ready, the mute sync says why it cannot be used.
    stage.app.vrchat.set_for_test(None, OscReception { ready: Some(false), reason: Some("turned_off".into()) });
    stage.frames(3);
    assert!(stage.says("Not available while OSCQuery is off. Turn it on in Advanced settings."));
    assert!(stage.node(Role::Switch, &sync).is_disabled());

    // A refusal of a row is said under it.
    stage.app.vrchat.writes_mut().refuse_for_test("vrchat.notification_vrc_sfx", "The core said no.");
    stage.frames(3);
    assert!(stage.says("The core said no."));
}

#[test]
fn the_vrchat_page_leads_to_the_pages_that_set_the_rest() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    stage.open_more();
    // No way is shown before its page has what it leads to.
    assert!(!stage.says("Set on other pages"));
    assert!(stage.find(Role::Button, "Open Chat reading (OCR)").is_none());
    stage.app.vrchat.offer_way_to(PageId::Tts, true);
    stage.frames(3);
    assert!(stage.find(Role::Button, "Speech output: Choose the output").is_some());
    assert!(stage.find(Role::Button, "OSC destination: Change the destination").is_none(), "each page is said for itself");
    for page in [PageId::AdvancedSettings, PageId::Ocr] {
        stage.app.vrchat.offer_way_to(page, true);
    }
    stage.frames(3);
    // Each button says where it leads; its row says what is set there.
    stage.click(Role::Button, "OSC destination: Change the destination");
    stage.click(Role::Button, "Speech output: Choose the output");
    stage.click(Role::Button, "Open Chat reading (OCR)");
    assert_eq!(stage.app.opened, [PageId::AdvancedSettings, PageId::Tts, PageId::Ocr]);
}

#[test]
fn a_search_result_leads_into_the_vrchat_pages_fold() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Translation);
    // Every setting of the page is one the search finds, with the page's own words.
    let ids: Vec<&str> = SETTINGS.iter().filter(|entry| entry.page == PageId::Vrchat).map(|entry| entry.id).collect();
    assert_eq!(
        ids,
        [
            "vrchat.send_message_to_vrc",
            "vrchat.send_only_translated_messages",
            "vrchat.notification_vrc_sfx",
            "vrchat.send_received_message_to_vrc",
            "vrchat.vrc_mic_mute_sync",
            "vrchat.vrchat_presence_check",
            "vrchat.send_message_format",
            "vrchat.received_message_format",
        ]
    );
    // A result that is inside "More settings" opens the page and the fold around it.
    assert!(stage.app.frame.open_setting("vrchat.vrchat_presence_check"));
    stage.frames(4);
    assert_eq!(stage.app.frame.page(), PageId::Vrchat);
    assert!(stage.find(Role::Switch, "Check for VRChat on your PC").is_some(), "{:?}", stage.labels(Role::Switch));
    // Without a core the switch takes no keyboard, so the result lands on its section's head.
    stage.key(Key::Tab);
    assert!(stage.focused().is_some());
}

#[test]
fn a_message_format_shows_its_preview_and_its_texts() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    stage.open_more();
    assert!(stage.says("Message format (send)") && stage.says("Message format (received)"));
    // The preview of the default format: the original, then its translation on the next line.
    assert!(stage.says("Original + translation"));
    assert!(stage.says("Hello") && stage.says("こんにちは"));
    let key = astarot_i18n::keys::config_page::others::message_format_common::example_view::AFFIXES.to_string();
    assert!(!stage.says(&key));
    stage.click(Role::Button, "Preview color key");
    assert!(stage.says(&key));
    stage.click(Role::Button, "Preview color key");
    assert!(!stage.says(&key));
    // The examples kept for later are behind their own fold, for the format that is sent:
    // not shown until it is opened.
    assert!(!stage.says("Translation only (multi-language)"));
    stage.click(Role::Button, "More examples (3)");
    assert!(stage.says("Translation only (multi-language)"));
    stage.click(Role::Button, "More examples (3)");
    assert!(!stage.says("Translation only (multi-language)"));

    // A line break is shown as it is typed. Both formats have the five texts; only the one
    // that is sent has the text between several translations.
    let fields = stage.labels(Role::TextInput);
    for name in ["Before the original", "After the original", "Between original and translation", "Before the translation", "After the translation"] {
        assert_eq!(fields.iter().filter(|field| field.as_str() == name).count(), 2, "{name}: {fields:?}");
    }
    assert_eq!(fields.iter().filter(|field| field.as_str() == "Between translations").count(), 1);
    let between = stage.node(Role::TextInput, "Between original and translation");
    assert_eq!(between.value(), Some("\\n"));
    // Without a core nothing can be changed.
    assert!(between.is_disabled());
    assert!(stage.node(Role::Button, "Swap the order (now Original first)").is_disabled());

    // The saved order shows in the button and in the order of the fields.
    let mut format = stage.app.config.read(keys::SEND_MESSAGE_FORMAT_PARTS);
    format.translation_first = true;
    format.message.prefix = "「".into();
    format.message.suffix = "」".into();
    stage.app.config.write(keys::SEND_MESSAGE_FORMAT_PARTS, format).expect("saved");
    stage.frames(3);
    assert!(stage.find(Role::Button, "Swap the order (now Translation first)").is_some(), "{:?}", stage.labels(Role::Button));
    assert!(stage.says("「Hello」"), "the preview follows what is saved");
    let fields = stage.labels(Role::TextInput);
    let at = |name: &str| fields.iter().position(|field| field == name).expect("the field");
    assert!(at("Before the translation") < at("Before the original"), "{fields:?}");
}

#[test]
fn a_pointer_of_the_settings_window_opens_its_page_at_either_height_of_the_window() {
    let _language = astarot_i18n::testing::use_language("en");
    // A window of the usual height, and one so low that the menu and the page scroll as one:
    // the settings window draws the page in another way for each.
    for height in [654.0, 380.0] {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        app.settings_frame_mut().open_page(PageId::Vrchat);
        // The way to chat reading is not offered yet in the app: shown here to use it.
        app.vrchat_page_mut().offer_way_to(PageId::Ocr, true);
        let mut target = Offscreen::new(870.0, height, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let start = Instant::now();
        let mut ms = 0;
        let mut frames = |ctx: &mut Context, app: &mut SettingsApp, count: u32| {
            for _ in 0..count {
                ms += 16;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let _ = ctx.frame(&mut target, app);
            }
        };
        frames(&mut ctx, &mut app, 3);
        // The way to chat reading at the foot of the page. Tab brings it into view, in the low
        // window by scrolling the whole frame; it is pressed where it is then.
        let button = |ctx: &Context| {
            let node = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("Open Chat reading (OCR)"))?.1;
            let b = node.bounds()?;
            // Above the bar with the stop, which does not scroll.
            (b.y0 >= 0.0 && b.y1 <= f64::from(height) - 64.0).then(|| (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        };
        for _ in 0..120 {
            if button(&ctx).is_some() {
                break;
            }
            ctx.input.keys.push(Key::Tab);
            frames(&mut ctx, &mut app, 3);
        }
        let at = button(&ctx).unwrap_or_else(|| panic!("the button comes into view at height {height}"));
        ctx.input.pointer = Some(at);
        frames(&mut ctx, &mut app, 1);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frames(&mut ctx, &mut app, 1);
        (ctx.input.released, ctx.input.down) = (true, false);
        frames(&mut ctx, &mut app, 1);
        ctx.input.pointer = None;
        frames(&mut ctx, &mut app, 4);
        assert_eq!(app.settings_frame().page(), PageId::Ocr, "at height {height}");
    }
}

// ------------------------------------------------------------------------- the "Captions and VR" page

#[test]
fn the_headsets_captions_are_at_the_head_of_the_page_in_vr() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    // A new profile is used in VR and on the desktop: nothing is kept away.
    for (name, on) in [("Show captions (single line)", false), ("Show captions (multiple lines)", false), ("Show a launcher on your wrist", true)] {
        assert_eq!(stage.node(Role::Switch, name).toggled(), Some(if on { Toggled::True } else { Toggled::False }), "{name}");
    }
    // Where SteamVR cannot start the app, or before the core has said, its row is not shown.
    assert!(stage.find(Role::Switch, "Start with SteamVR").is_none());

    // What SteamVR holds, and why it cannot be changed while SteamVR does not run.
    stage.app.captions.set_for_test(true, Some(SteamVr::Available { enabled: true }));
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Start with SteamVR").toggled(), Some(Toggled::True));
    stage.app.captions.set_for_test(true, Some(SteamVr::Unavailable { reason: "steamvr_not_running".into() }));
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Start with SteamVR").toggled(), Some(Toggled::False));
    assert!(stage.says("Start SteamVR to change this."));

    // Showing the translation only and voice typing are behind "More settings".
    assert!(stage.find(Role::Switch, "Voice typing mode").is_none());
    stage.open_more();
    assert_eq!(stage.node(Role::Switch, "Show only translated messages").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::Switch, "Voice typing mode").toggled(), Some(Toggled::False));
    assert!(!stage.says("Not used on the desktop"));
}

#[test]
fn on_the_desktop_alone_the_headsets_settings_are_kept_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    stage.app.config.write(keys::USAGE_ENVIRONMENT, "desktop".to_string()).expect("saved");
    stage.frames(3);
    let single = "Show captions (single line)";
    assert!(stage.find(Role::Switch, single).is_none(), "kept away until asked for");
    stage.open_more();
    assert!(stage.says("VR headset (SteamVR)\nNot used on the desktop"));
    assert!(stage.find(Role::Switch, single).is_some());

    // One of them on brings them back to the head of the page, whatever the use.
    stage.click(Role::Button, "More settings");
    assert!(stage.find(Role::Switch, single).is_none());
    stage.app.config.write(keys::OVERLAY_LARGE_LOG, true).expect("saved");
    stage.frames(3);
    assert!(stage.find(Role::Switch, single).is_some());
    assert_eq!(stage.node(Role::Switch, "Show captions (multiple lines)").toggled(), Some(Toggled::True));

    // A search result leads to them where they are: behind the fold, it opens the fold.
    stage.app.config.write(keys::OVERLAY_LARGE_LOG, false).expect("saved");
    stage.frames(3);
    assert!(stage.find(Role::Switch, single).is_none());
    assert!(stage.app.frame.open_setting("vr.overlay_small_log"));
    stage.frames(4);
    assert!(stage.find(Role::Switch, single).is_some(), "{:?}", stage.labels(Role::Switch));
}

#[test]
fn the_search_leaves_out_start_with_steamvr_where_steamvr_cannot_start_the_app() {
    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    // Before the first frame too, the search leads to no desktop caption row.
    assert!(!app.settings_frame_mut().open_setting("vr.desktop_overlay"));
    let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    // No core has said that SteamVR can start the app, so the row is not drawn: a result
    // would lead nowhere, and there is none. The other rows of the page are found.
    assert!(!app.settings_frame_mut().open_setting("vr.steamvr_auto_launch"));
    // Without the realtime controller nothing can show desktop captions: their rows are not
    // drawn, and the search leads to none of them.
    for id in ["vr.desktop_overlay", "vr.desktop_overlay_position", "vr.desktop_overlay_opacity"] {
        assert!(!app.settings_frame_mut().open_setting(id), "{id}");
    }
    assert!(app.settings_frame_mut().open_setting("vr.launcher"));
    assert!(app.settings_frame_mut().open_setting("vr.overlay_small_log"));
    assert_eq!(app.settings_frame().page(), PageId::Vr);
}

#[test]
fn the_desktop_captions_switch_goes_to_the_realtime_controller_and_their_look_is_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    // Where the PC cannot show desktop captions, none of their rows is drawn.
    assert!(stage.find(Role::Switch, "Show captions on the desktop").is_none());
    stage.open_more();
    assert!(stage.find(Role::Slider, "Caption text size").is_none());
    stage.click(Role::Button, "More settings");

    // Where it can: the switch is at the head of the page while the app is used on the desktop.
    stage.app.desktop = Some(false);
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Show captions on the desktop").toggled(), Some(Toggled::False));
    assert!(stage.says("Clicks go through the caption to the window under it."));
    // Without a core it takes no press: the realtime controller is not asked.
    stage.click(Role::Switch, "Show captions on the desktop");
    assert!(stage.app.desktop_toggles.is_empty());

    // Their look is behind "More settings", with the saved values.
    assert!(stage.find(Role::Slider, "Caption text size").is_none());
    stage.open_more();
    assert!(stage.says("Where the captions appear"));
    assert!(stage.says("28 px"), "the saved size");
    assert!(stage.says("6 seconds"), "the saved display time");
    assert!(stage.says("60%"), "the saved darkness");
    for name in ["Caption text size", "Caption display duration", "Caption background darkness"] {
        assert!(stage.node(Role::Slider, name).is_disabled(), "{name}: no change without a core");
    }
    // Nothing the CPUI captions cannot do is offered.
    assert!(!stage.says("Hold Ctrl"));
    assert!(!stage.says("Reset the caption position and text size"));

    // Used in VR alone and off, the switch is kept behind "More settings" too.
    let mut stage = Stage::on(PageId::Vr);
    stage.app.config.write(keys::USAGE_ENVIRONMENT, "vr".to_string()).expect("saved");
    stage.app.desktop = Some(false);
    stage.frames(3);
    assert!(stage.find(Role::Switch, "Show captions on the desktop").is_none(), "{:?}", stage.labels(Role::Switch));
    stage.open_more();
    assert!(stage.find(Role::Switch, "Show captions on the desktop").is_some());
}

#[test]
fn the_look_of_the_headsets_captions_is_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    assert!(stage.find(Role::Slider, "Opacity").is_none(), "closed until asked for");
    stage.open_more();
    assert!(stage.says("Caption overlay position and look"));
    // The ten numbers of the look, each a slider named for what it sets, with the saved value.
    let sliders = stage.labels(Role::Slider);
    for name in [
        "X-axis (left-right)", "Y-axis (up-down)", "Z-axis (front-back)", "X-axis rotation", "Y-axis rotation", "Z-axis rotation",
        "Opacity", "UI scaling", "Display duration", "Fade-out duration",
    ] {
        assert!(sliders.iter().any(|slider| slider == name), "{name}: {sliders:?}");
    }
    assert!(stage.says("100%"), "the opacity and the size of a new profile");
    assert!(stage.says("5 seconds") && stage.says("2 seconds"));
    assert!(stage.says("0.00"));
    // Without a core nothing can be changed.
    assert!(stage.node(Role::Slider, "Opacity").is_disabled());

    // What is saved for the one-line overlay shows, and the other overlay has values of its own.
    let mut small = stage.app.config.read_json(keys::OVERLAY_SMALL_LOG_SETTINGS);
    small["opacity"] = serde_json::json!(0.35);
    small["y_rotation"] = serde_json::json!(-45.0);
    stage.app.config.write_json(keys::OVERLAY_SMALL_LOG_SETTINGS, small).expect("saved");
    stage.frames(3);
    assert!(stage.says("35%") && stage.says("-45°"));

    // The sample text can be sent only while an overlay is on, and the row says so.
    assert!(stage.says("Turn on the single-line or multi-line caption overlay above to send sample text."));
    let start = "Check how it looks: Send sample text to the caption overlay";
    assert!(stage.node(Role::Button, start).is_disabled());
    stage.app.config.write(keys::OVERLAY_SMALL_LOG, true).expect("saved");
    stage.frames(3);
    assert!(!stage.says("Turn on the single-line or multi-line caption overlay above"));
}

// ------------------------------------------------------------------------- the Updater page

impl Stage {
    /// Draws until the check or the fetch that runs has ended: it runs on a thread of its own.
    fn until_idle(&mut self) {
        for _ in 0..500 {
            self.frames(1);
            if !self.app.updater_page.is_busy() {
                self.frames(2);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the updater did not end");
    }

    /// Draws until the install that runs has ended. Whether it is ready, and the app is to
    /// restart: the page stays on it until the app ends.
    fn until_installed(&mut self) -> bool {
        for _ in 0..500 {
            self.frames(1);
            if self.app.updater_page.take_restart() {
                self.frames(2);
                return true;
            }
            if *self.app.updater_page.status() != UpdateStatus::Installing {
                self.frames(2);
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the install did not end");
    }

    /// Checks, and fetches the version found: its file is verified.
    fn fetch_the_offer(&mut self) {
        self.click(Role::Button, "Check for updates");
        self.until_idle();
        self.click(Role::Button, "Download 9.9.9 and check its signature");
        self.until_idle();
        assert_eq!(*self.app.updater_page.status(), UpdateStatus::Verified);
    }
}

#[test]
fn a_check_offers_the_newer_version_and_a_fetch_says_that_its_signature_holds() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let fetched = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { fetched: Arc::clone(&fetched), ..FakeUpdater::installer() });
    // The version that runs, and what an update does for this copy. Nothing was asked yet.
    assert!(stage.says("ASTAROT 0.8.0"));
    assert!(stage.says("New versions come from GitHub Releases and are installed after their signature is checked. Updating restarts ASTAROT."));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Idle);
    assert!(stage.find(Role::Button, "ASTAROT releases").is_some(), "every release, while no version was found");

    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 is available."));
    // The notes of the version found open in the browser.
    stage.click(Role::Button, "Release notes for 9.9.9");
    assert_eq!(stage.app.urls.opened(), ["https://github.com/kein5/astarot/releases/tag/v9.9.9"]);

    // The fetch starts with its own button, and ends on what it found.
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 was downloaded and its signature was verified."));
    assert!(!stage.says("not available yet"));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);
    // The version on the button is the one asked for.
    assert_eq!(*fetched.lock().unwrap(), ["9.9.9"]);
    assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_none(), "nothing more to fetch");
    // Where the file was kept, to find it.
    assert!(stage.says("Downloaded file:"));
    assert!(stage.says("ASTAROT_setup.exe"));

    // A fetch reads what is out again. When another version is out than the one on the
    // button, nothing is fetched: that version is offered, to be chosen again.
    let mut stage = Stage::on(PageId::Updater);
    let fetched = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { fetch: UpdateFetchResult::Changed { version: "9.9.10".into(), installable: true }, fetched: Arc::clone(&fetched), ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("Version 9.9.10 is out now"), "it says that the version changed");
    // It was asked for the version on the button, and answered that another one is out.
    assert_eq!(*fetched.lock().unwrap(), ["9.9.9"]);
    assert!(!stage.says("signature was verified"));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Available);
    assert!(stage.find(Role::Button, "Download 9.9.10 and check its signature").is_some());
    assert!(stage.find(Role::Button, "Release notes for 9.9.10").is_some());
}

#[test]
fn a_verified_update_is_installed_by_its_own_button_and_the_app_restarts() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let installed = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { installed: Arc::clone(&installed), ..FakeUpdater::installer() });
    // Nothing offers an install before a file was verified.
    assert!(stage.find(Role::Button, "Update to 9.9.9 and restart").is_none());
    stage.fetch_the_offer();
    // A fetch installs nothing by itself.
    assert!(installed.lock().unwrap().is_empty());
    assert!(!stage.app.updater_page.take_restart());

    stage.click(Role::Button, "Update to 9.9.9 and restart");
    assert!(stage.until_installed(), "the install is ready, and the app restarts");
    assert_eq!(*installed.lock().unwrap(), ["9.9.9"]);
    assert!(stage.says("Installing the update. ASTAROT restarts when it is done."));
    // Nothing else starts while the app restarts, and the restart is asked once.
    assert!(stage.node(Role::Button, "Check for updates").is_disabled());
    assert!(stage.find(Role::Button, "Update to 9.9.9 and restart").is_none());
    assert!(!stage.app.updater_page.take_restart());
}

#[test]
fn a_restart_put_off_is_offered_again_without_installing_twice() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let installed = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { installed: Arc::clone(&installed), ..FakeUpdater::installer() });
    let install = "Update to 9.9.9 and restart";
    stage.fetch_the_offer();
    // Nothing to put off yet.
    stage.app.updater_page.put_off_restart();
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);
    stage.click(Role::Button, install);
    assert!(stage.until_installed());
    for _ in 0..2 {
        // The user went back to unsaved edits instead: the page offers the restart again.
        stage.app.updater_page.put_off_restart();
        stage.frames(2);
        assert!(!stage.app.updater_page.take_restart());
        assert!(stage.says("Version 9.9.9 is ready. Restart with the button below to update. Quitting without a restart cancels this update."));
        // Nothing newer is looked for: this version is in place, or goes there at the restart.
        assert!(stage.node(Role::Button, "Check for updates").is_disabled());
        let updater: Arc<dyn UpdateService> = Arc::clone(&stage.app.updater);
        for asked_by_user in [true, false] {
            assert!(!stage.app.updater_page.check(&updater, UpdateChannel::Stable, asked_by_user));
        }
        assert!(!stage.app.updater_page.fetch(&updater, UpdateChannel::Stable));
        assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);
        stage.click(Role::Button, install);
        assert!(stage.until_installed());
    }
    assert_eq!(*installed.lock().unwrap(), ["9.9.9"], "what was put aside is not replaced");
}

/// An AppImage was replaced already: any next start is the new version.
#[test]
fn a_restart_put_off_says_what_quitting_does_to_the_update() {
    let _language = astarot_i18n::testing::use_language("en");
    for (kind, kept) in [("windows_installer", false), ("linux_archive", false), ("appimage", true)] {
        let mut stage = Stage::on(PageId::Updater);
        stage.app.updater = Arc::new(FakeUpdater { kind, ..FakeUpdater::installer() });
        stage.fetch_the_offer();
        stage.click(Role::Button, "Update to 9.9.9 and restart");
        assert!(stage.until_installed());
        stage.app.updater_page.put_off_restart();
        stage.frames(2);
        assert_eq!(stage.says("Version 9.9.9 is ready. The next restart of ASTAROT updates to it."), kept, "{kind}");
        assert_eq!(stage.says("Quitting without a restart cancels this update."), !kept, "{kind}");
    }
}

#[test]
fn nothing_is_fetched_or_installed_while_a_change_of_the_channel_is_being_saved() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let installed = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { installed: Arc::clone(&installed), ..FakeUpdater::installer() });
    let channel = UpdaterPage::CHANNEL_SETTING;
    let install = "Update to 9.9.9 and restart";

    // The stable channel's offer, being fetched while another channel is being saved: no.
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.app.updater_page.writes_for_test().hold_for_test(channel);
    stage.frames(2);
    assert!(stage.node(Role::Button, "Download 9.9.9 and check its signature").is_disabled());
    let updater = Arc::clone(&stage.app.updater);
    assert!(!stage.app.updater_page.fetch(&updater, UpdateChannel::Stable));
    // The change was refused: the stable channel's offer is the one to fetch, as before.
    stage.app.updater_page.writes_for_test().answer_for_test(channel, Some("refused"));
    stage.frames(2);
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);

    // Its file was verified, and another channel is being saved: it is not installed.
    stage.app.updater_page.writes_for_test().hold_for_test(channel);
    stage.frames(2);
    assert!(stage.node(Role::Button, install).is_disabled());
    stage.click(Role::Button, install);
    assert!(!stage.app.updater_page.install(&updater, None));
    stage.frames(2);
    assert!(installed.lock().unwrap().is_empty());
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);

    // Saved: the file is the channel's before, and is no offer of the channel chosen now. The
    // channel chosen now is checked.
    stage.app.updater_page.writes_for_test().answer_for_test(channel, None);
    stage.app.config.write(keys::SELECTED_RELEASE_CHANNEL, "beta".to_owned()).expect("saved");
    stage.frames(2);
    assert!(stage.find(Role::Button, install).is_none());
    stage.until_idle();
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Available);
    assert!(stage.find(Role::Button, install).is_none());
    assert!(installed.lock().unwrap().is_empty());
}

#[test]
fn a_release_without_a_file_this_copy_installs_is_offered_to_get_from_its_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let by_hand = "This version cannot be installed from this screen. Get it from its release page.";
    let fetch = "Download 9.9.9 and check its signature";

    // The check says so: no download, and the release page says where to get it.
    let mut stage = Stage::on(PageId::Updater);
    let fetched = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater {
        check: UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: Some("https://github.com/kein5/astarot/releases/tag/v9.9.9".into()), installable: false },
        fetched: Arc::clone(&fetched),
        ..FakeUpdater::installer()
    });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 is available."));
    assert!(stage.says(by_hand));
    assert!(stage.find(Role::Button, fetch).is_none());
    assert!(stage.find(Role::Button, "Release notes for 9.9.9").is_some());
    let updater = Arc::clone(&stage.app.updater);
    assert!(!stage.app.updater_page.fetch(&updater, UpdateChannel::Stable));
    assert!(fetched.lock().unwrap().is_empty());

    // The fetch finds out (an offer the core's check found): the same, and no failure.
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater { fetch: UpdateFetchResult::Failed { reason: "update_not_installable".into() }, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(!stage.says(by_hand));
    stage.click(Role::Button, fetch);
    stage.until_idle();
    assert!(stage.says(by_hand));
    assert!(stage.find(Role::Button, fetch).is_none());
    assert!(!stage.says("Could not"));

    // A fetch finds that another version is out, which has no file this copy installs: that
    // version is offered, to get by hand.
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater { fetch: UpdateFetchResult::Changed { version: "9.9.10".into(), installable: false }, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.click(Role::Button, fetch);
    stage.until_idle();
    assert!(stage.says("Version 9.9.10 is available."));
    assert!(stage.says(by_hand));
    assert!(stage.find(Role::Button, "Download 9.9.10 and check its signature").is_none());
    assert!(stage.find(Role::Button, "Release notes for 9.9.10").is_some());
}

#[test]
fn an_install_that_ends_while_no_frame_is_drawn_wakes_the_app_and_restarts_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater::installer());
    stage.fetch_the_offer();
    // Started from a frame, as its button does; then no frame is drawn (a minimized window).
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let wake: astarot_ui::updater_page::Wake = {
        let woken = Arc::clone(&woken);
        Arc::new(move || {
            woken.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })
    };
    let updater = Arc::clone(&stage.app.updater);
    assert!(stage.app.updater_page.install(&updater, Some(wake)));
    let until = Instant::now() + Duration::from_secs(10);
    while woken.load(std::sync::atomic::Ordering::SeqCst) == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1, "the install's end wakes the app");
    // What the app does when woken without a frame: it takes the end, and restarts once.
    stage.app.updater_page.poll_install();
    assert!(stage.app.updater_page.take_restart());
    assert!(!stage.app.updater_page.take_restart());
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Installing);
}

#[test]
fn an_install_that_fails_says_why_and_the_running_version_stays() {
    let _language = astarot_i18n::testing::use_language("en");
    for (reason, words, again) in [
        ("update_install_not_writable", "because the folder ASTAROT is in cannot be written to", "Update to 9.9.9 and restart"),
        ("update_install_holds_user_data", "also holds your settings or data", "Update to 9.9.9 and restart"),
        ("update_install_failed", "Could not install the update. The current version keeps working.", "Update to 9.9.9 and restart"),
        ("update_install_not_replaceable", "cannot replace a folder in one step", "Update to 9.9.9 and restart"),
        ("update_install_holds_other_files", "holds files or folders that are not part of the new version", "Update to 9.9.9 and restart"),
        // The file is gone from where the page showed it: it is fetched again.
        ("update_fetched_file_gone", "The downloaded file is no longer there. Download it again.", "Download 9.9.9 and check its signature"),
        // A file changed after its fetch is fetched again.
        ("update_signature_invalid", "The downloaded update's signature could not be verified", "Download 9.9.9 and check its signature"),
    ] {
        let mut stage = Stage::on(PageId::Updater);
        stage.app.updater = Arc::new(FakeUpdater { install: UpdateInstallResult::Failed { reason: reason.into() }, ..FakeUpdater::installer() });
        stage.fetch_the_offer();
        stage.click(Role::Button, "Update to 9.9.9 and restart");
        assert!(!stage.until_installed(), "{reason}: the app does not restart");
        assert!(stage.says(words), "{reason}");
        assert!(!stage.says("ASTAROT restarts when it is done"), "{reason}");
        assert!(stage.find(Role::Button, again).is_some(), "{reason}: it can be tried again");
        assert!(!stage.node(Role::Button, "Check for updates").is_disabled(), "{reason}");
    }
}

/// What only a new start of the app gets past is said for the rest of the run, and the same
/// install, which would fail the same way, is not offered again.
#[test]
fn an_install_that_needs_a_new_start_is_not_offered_again() {
    let _language = astarot_i18n::testing::use_language("en");
    for (reason, words) in [
        ("update_install_started_inside", "was started from a folder inside its own folder that the new version does not have"),
        ("update_install_replaced_meanwhile", "another ASTAROT started from the same place installed a version"),
    ] {
        let mut stage = Stage::on(PageId::Updater);
        stage.app.updater = Arc::new(FakeUpdater { install: UpdateInstallResult::Failed { reason: reason.into() }, ..FakeUpdater::installer() });
        stage.fetch_the_offer();
        stage.click(Role::Button, "Update to 9.9.9 and restart");
        assert!(!stage.until_installed(), "{reason}: the app does not restart");
        assert!(stage.says(words), "{reason}");
        assert!(stage.find(Role::Button, "Update to 9.9.9 and restart").is_none(), "{reason}: the same install is not offered again");
        assert!(!stage.node(Role::Button, "Check for updates").is_disabled(), "{reason}");
        // A check the user asks for meanwhile does not take the reason away, and what it
        // finds is not offered for download: its install would fail the same way.
        stage.click(Role::Button, "Check for updates");
        stage.until_idle();
        assert!(stage.says(words), "{reason}: still said after a check");
        assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_none(), "{reason}: nothing is offered for download");
    }
}

#[test]
fn stopping_a_download_waits_for_the_updater_to_acknowledge_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let (finish, wait) = std::sync::mpsc::channel();
    stage.app.updater = Arc::new(FakeUpdater {
        finish: Some(std::sync::Mutex::new(wait)),
        ..FakeUpdater::installer()
    });
    let fetch = "Download 9.9.9 and check its signature";
    let stop = "Stop the download";
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.click(Role::Button, fetch);
    // The first progress event inserts a line above Stop. Wait for that layout before
    // taking the hit target, otherwise the button can move between press and release.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !stage.app.updater_page.fetch_progress().is_some_and(|p| p.total == Some(100) && p.received == 50) {
        assert!(Instant::now() < deadline, "the fake updater did not report progress");
        stage.frames(1);
        std::thread::yield_now();
    }
    stage.frames(3);
    assert!(!stage.node(Role::Button, stop).is_disabled());
    stage.click(Role::Button, stop);
    assert!(stage.app.updater_page.is_busy());
    assert!(!stage.says("The download was stopped"));
    assert_eq!(stage.nodes().iter().filter(|(_, n)| {
        n.role() == Role::Status && n.label() == Some("Stopping the download…")
    }).count(), 1);
    assert!(stage.node(Role::Button, stop).is_disabled());

    finish.send(()).unwrap();
    stage.until_idle();
    assert!(stage.says("The download was stopped"));
    assert!(!stage.says("Stopping the download…"));
    assert!(!stage.node(Role::Button, fetch).is_disabled());
}

#[test]
fn a_fetch_that_fails_or_is_stopped_says_so_and_offers_the_version_again() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let with_fetch = |fetch: UpdateFetchResult| -> Arc<dyn UpdateService> { Arc::new(FakeUpdater { fetch, ..FakeUpdater::installer() }) };

    stage.app.updater = with_fetch(UpdateFetchResult::Failed { reason: "update_signature_invalid".into() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("The downloaded update's signature could not be verified"));
    assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_some(), "it can be tried again");

    stage.app.updater = with_fetch(UpdateFetchResult::Cancelled);
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("The download was stopped. Nothing was kept."));
    assert!(!stage.says("could not be verified"), "the failure before is no longer said");

    // Nothing newer, and a check that fails: each in its own words.
    stage.app.updater = Arc::new(FakeUpdater { check: UpdateCheckResult::UpToDate, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("You have the latest version."));
    // That nothing is newer is the stable channel's: another channel chosen has not been asked.
    stage.app.config.write(keys::SELECTED_RELEASE_CHANNEL, "beta".to_owned()).expect("saved");
    stage.until_idle();
    assert!(!stage.says("You have the latest version."));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Idle);
    stage.app.config.write(keys::SELECTED_RELEASE_CHANNEL, "stable".to_owned()).expect("saved");
    stage.app.updater = Arc::new(FakeUpdater { check: UpdateCheckResult::Unavailable { reason: "update_check_network".into() }, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Could not check for updates. Check your network connection and try again later."));
}

#[test]
fn a_copy_that_does_not_fetch_its_updates_is_told_what_updates_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    // The ZIP: it looks for updates, and the user gets the new version.
    stage.app.updater = Arc::new(FakeUpdater { mode: UpdateMode::Manual, kind: "windows_portable", ..FakeUpdater::installer() });
    stage.frames(3);
    assert!(stage.says("The ZIP version cannot update itself."));
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 is available."));
    assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_none(), "nothing is fetched for it");
    assert!(stage.says("Update channel") && stage.says("Check for updates at start"));

    // A package manager's copy never looks: no check, and no settings of the check.
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater { mode: UpdateMode::PackageManager("deb".into()), kind: "package_manager", ..FakeUpdater::installer() });
    stage.frames(3);
    assert!(stage.says("installed by a package manager"));
    assert!(stage.find(Role::Button, "Check for updates").is_none());
    assert!(!stage.says("Update channel"));
}

// ------------------------------------------------------------------------- the About page

#[test]
fn the_about_page_says_what_the_app_is_and_opens_its_links() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AboutVrct);
    assert!(stage.says("Speech, Translation, Accessibility, Revoicing & OCR Toolkit"));
    assert!(stage.says("Version 0.8.0"));
    assert!(stage.says("an independent fork of VRCT"));
    assert!(stage.says("Original VRCT") && stage.says("VOICEVOX"));
    use astarot_i18n::keys::config_page::about_vrct as about;
    let credits = about::VOICE_CREDITS.to_string();
    let count = credits.lines().count();
    let summary = astarot_i18n::tr!(about::CREDITS_SUMMARY, count = count).to_string();
    assert!(!stage.says(credits.lines().last().unwrap()));
    stage.click(Role::Button, &summary);
    for credit in credits.lines() {
        assert!(stage.says(credit), "{credit}");
    }
    stage.click(Role::Button, &summary);
    // In English the disclaimer is its own original: no fold repeats it.
    assert!(stage.says("not endorsed by VRChat"));
    assert!(stage.find(Role::Button, "English original").is_none());

    stage.click(Role::Button, "Licenses and notices");
    stage.click(Role::Button, "Original VRCT repository on GitHub");
    assert_eq!(stage.app.urls.opened(), ["https://github.com/kein5/astarot/blob/main/NOTICE.md", "https://github.com/misyaguziya/VRCT"]);
    // Under the link pressed last, its address and a button that copies it: the browser may
    // not have opened even when the system took the request.
    assert!(stage.says("https://github.com/misyaguziya/VRCT"));
    stage.click(Role::Button, "Copy the address");
    assert_eq!(stage.clipboard.as_deref(), Some("https://github.com/misyaguziya/VRCT"));
    assert!(stage.says("Copied."));
}

#[test]
fn in_another_language_the_disclaimer_keeps_its_english_original_under_a_fold() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::on(PageId::AboutVrct);
    assert!(!stage.says("not endorsed by VRChat"), "folded until asked for");
    let original = astarot_i18n::keys::config_page::about_vrct::VRCHAT_DISCLAIMER_ORIGINAL.to_string();
    stage.click(Role::Button, &original);
    assert!(stage.says("not endorsed by VRChat"));
    // The original VRCT's documentation is the Japanese one here.
    let documents = astarot_i18n::keys::config_page::about_vrct::image_links::PROJECT_LINK_DOCUMENTS.to_string();
    stage.click(Role::Button, &documents);
    assert_eq!(stage.app.urls.opened(), ["https://misyaguziya.github.io/VRCT-Docs/ja"]);
}
// ------------------------------------------------------------------------- the advanced page

/// A check of two devices that ran to its end, as the core reports it.
fn finished_check(report_text: &str) -> CheckView {
    let report = serde_json::json!({
        "devices": [{ "device": "cpu", "kind": "cpu", "name": "A CPU" }, { "device": "Vulkan0", "kind": "gpu", "name": "Radeon RX 7800 XT" }],
        "tts": { "runs": [{ "device": "cpu", "ok": true, "rtfx": 3.2 }, { "device": "Vulkan0", "ok": false, "error": "load_failed" }] },
        "asr": { "runs": [{ "device": "cpu", "ok": true, "rtfx": 8.0, "cer_to_cpu": 0.0 }, { "device": "Vulkan0", "ok": true, "rtfx": 20.5, "cer_to_cpu": 0.125 }] },
    });
    CheckView { phase: Phase::Idle, run: 1, step: None, outcome: Some("done".into()), error: None, report: Some(report), text: Some(report_text.to_owned()) }
}

#[test]
fn the_advanced_page_shows_what_is_saved_and_takes_no_change_without_a_core() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    // The message logs and where they go: the default folder while none was chosen.
    assert_eq!(stage.node(Role::Switch, "Auto save message logs").toggled(), Some(Toggled::False));
    let logs: String = stage.app.config.read(keys::PATH_LOGS);
    assert_eq!(stage.node(Role::TextInput, "Conversation log destination").value(), Some(logs.as_str()));
    // Where the settings are kept, as a path to read.
    let settings: String = stage.app.config.read(keys::PATH_CONFIG);
    assert!(stage.says(&settings));
    // Where OSC is sent, and the block length.
    assert_eq!(stage.node(Role::TextInput, "OSC IP address").value(), Some("127.0.0.1"));
    assert_eq!(stage.node(Role::TextInput, "OSC port").value(), Some("9000"));
    assert_eq!(stage.node(Role::Switch, "Use OSCQuery").toggled(), Some(Toggled::True));
    assert!(stage.says("They match VRChat's defaults"), "what the destination is for is said on the page");
    assert_eq!(stage.node(Role::ComboBox, "Conversion block length").value(), Some("Automatic"));
    assert!(stage.find(Role::Button, "Conversion block length: Time GPU again").is_some());
    assert_eq!(stage.node(Role::ComboBox, "Memory to leave for VRChat and the rest of the PC").value(), Some("4 GiB"));

    // Without a core nothing takes a change: the saved values are shown, and nothing is sent.
    for (role, name) in [
        (Role::Switch, "Auto save message logs"),
        (Role::TextInput, "Conversation log destination"),
        (Role::Button, "Conversation log destination: Choose folder"),
        (Role::Button, "Conversation log destination: Reset to default"),
        (Role::Button, "Conversation log destination: Open conversation logs folder"),
        (Role::Button, "Open config file folder"),
        (Role::Button, "Run the check"),
        (Role::TextInput, "OSC IP address"),
        (Role::TextInput, "OSC port"),
        (Role::Switch, "Use OSCQuery"),
        (Role::ComboBox, "Conversion block length"),
        (Role::Button, "Conversion block length: Time GPU again"),
        (Role::ComboBox, "Memory to leave for VRChat and the rest of the PC"),
    ] {
        assert!(stage.node(role, name).is_disabled(), "{name}");
    }
    // What the check is, and that nothing is sent by itself, is said before the press.
    assert!(stage.says("Nothing is sent automatically"));
    assert!(stage.find(Role::Button, "Stop").is_none());
    assert!(stage.find(Role::Button, "Report on GitHub").is_none(), "no result before a check ran");

    // A saved folder and a saved length are shown as they are; a length the core would not
    // keep shows as Automatic.
    stage.app.config.write(keys::CONVERSATION_LOG_DIRECTORY, Some("D:\\logs".to_string())).expect("saved");
    stage.app.config.write(keys::RVC_BLOCK_MS, 60).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::TextInput, "Conversation log destination").value(), Some("D:\\logs"));
    assert_eq!(stage.node(Role::ComboBox, "Conversion block length").value(), Some("60 ms"));
    assert!(stage.find(Role::Button, "Conversion block length: Time GPU again").is_none());

    // The search finds the rows, each on this page.
    for id in ["advanced.auto_export_message_logs", "advanced.message_logs_destination", "advanced.open_config_filepath", "advanced.gpu_check", "advanced.osc_ip_address", "advanced.osc_port", "advanced.osc_query", "advanced.rvc_block_ms"] {
        let entry = SETTINGS.iter().find(|entry| entry.id == id).unwrap_or_else(|| panic!("{id} is not listed"));
        assert_eq!(entry.page, PageId::AdvancedSettings);
    }
}

#[test]
fn a_finished_gpu_check_shows_its_report_and_sends_nothing_by_itself() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    let report = "{\n  \"app_version\": \"0.8.0\"\n}";
    stage.app.advanced.gpu_mut().set_for_test(finished_check(report));
    stage.frames(3);
    // One line for each device, then all that would be sent.
    assert!(stage.says("CPU — Speech: Ran, 3.2× real time, Speech recognition: Ran, 8× real time, 0% different from the CPU"));
    assert!(stage.says("Radeon RX 7800 XT — Speech: Did not run (load_failed), Speech recognition: Ran, 20.5× real time, 13% different from the CPU"));
    assert!(stage.says("What gets sent (all of it)"));
    assert!(stage.says("\"app_version\": \"0.8.0\""));
    assert!(stage.says("with this text filled in"));
    assert!(stage.app.urls.opened().is_empty() && stage.clipboard.is_none(), "showing the result opens and copies nothing");

    // Copy puts the report on the clipboard, and says so.
    stage.click(Role::Button, "Copy");
    assert_eq!(stage.clipboard.as_deref(), Some(report));
    assert!(stage.find(Role::Button, "Copied").is_some());
    assert!(stage.app.urls.opened().is_empty());

    // Report on GitHub copies it too and opens the form with the report filled in.
    stage.clipboard = None;
    stage.click(Role::Button, "Report on GitHub");
    assert_eq!(stage.clipboard.as_deref(), Some(report));
    let opened = stage.app.urls.opened();
    assert_eq!(opened.len(), 1);
    assert!(opened[0].starts_with("https://github.com/kein5/astarot/issues/new?template=gpu_report.yml&title=GPU%20report%3A%20Radeon%20RX%207800%20XT&report=%7B%0A"), "{}", opened[0]);

    // A report too long for an address: the form alone is opened, and the page says to paste.
    let long = "x".repeat(8000);
    stage.app.advanced.gpu_mut().set_for_test(finished_check(&long));
    stage.frames(3);
    assert!(stage.says("paste it from the clipboard"));
    stage.click(Role::Button, "Report on GitHub");
    let opened = stage.app.urls.opened();
    assert_eq!(opened.last().map(String::as_str), Some("https://github.com/kein5/astarot/issues/new?template=gpu_report.yml&title=GPU%20report%3A%20Radeon%20RX%207800%20XT"));
    assert_eq!(stage.clipboard.as_deref(), Some(long.as_str()));

    // A report with a character the app's list of links rules out of an address (a backslash):
    // the form alone is opened, and the page says to paste.
    let with_backslash = "{ \"driver\": \"a\\\\b\" }";
    stage.app.advanced.gpu_mut().set_for_test(finished_check(with_backslash));
    stage.frames(3);
    assert!(stage.says("with this text filled in"));
    stage.click(Role::Button, "Report on GitHub");
    assert_eq!(stage.app.urls.opened().len(), 3);
    assert!(!stage.app.urls.opened()[2].contains("report="));
    assert!(stage.says("paste it from the clipboard"));
    assert!(!stage.says("The browser could not be opened"));

    // A check that was stopped or failed has no report: the page says how it ended.
    stage.app.advanced.gpu_mut().set_for_test(CheckView { outcome: Some("cancelled".into()), ..CheckView::default() });
    stage.frames(3);
    assert!(stage.says("Stopped before the end."));
    assert!(stage.find(Role::Button, "Report on GitHub").is_none());
    stage.app.advanced.gpu_mut().set_for_test(CheckView { outcome: Some("failed".into()), error: Some("gpu_check_no_speech_build".into()), ..CheckView::default() });
    stage.frames(3);
    assert!(stage.says("The bundled speech.cpp was not found. Reinstall the app."));
    // While one runs, its step is said and Stop is offered.
    stage.app.advanced.gpu_mut().set_for_test(CheckView { phase: Phase::Running, run: 2, step: Some("asr".into()), ..CheckView::default() });
    stage.frames(3);
    assert!(stage.says("Trying speech recognition…"));
    assert!(stage.find(Role::Button, "Stop").is_some());
}
#[test]
fn the_websocket_and_obs_rows_show_what_is_saved_and_hide_the_connection_key() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    assert_eq!(stage.node(Role::Switch, "Enable WebSocket server").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::TextInput, "WebSocket host (IPv4)").value(), Some("127.0.0.1"));
    assert_eq!(stage.node(Role::TextInput, "WebSocket port").value(), Some("2231"));
    assert_eq!(stage.node(Role::TextInput, "Certificate file").value().unwrap_or_default(), "");
    assert_eq!(stage.node(Role::Switch, "Enable OBS Browser Source").toggled(), Some(Toggled::False));
    for (name, value) in [("OBS port", "2232"), ("Max messages", "14"), ("Display duration (sec)", "60"), ("Fade-out duration (sec)", "12"), ("Font size (px)", "40"), ("Font color (#RRGGBB)", "#FFFFFF"), ("Outline thickness (px)", "3"), ("Outline color (#RRGGBB)", "#000000")] {
        let field = stage.node(Role::TextInput, name);
        assert_eq!(field.value(), Some(value), "{name}");
        assert!(field.is_disabled(), "{name}: nothing is typed without a core");
    }
    for name in ["Make a new connection key", "Choose file for \"Certificate file\"", "Choose file for \"Private key file\""] {
        assert!(stage.node(Role::Button, name).is_disabled(), "{name}");
    }

    // The URLs carry the connection key; the screen shows dots in its place.
    assert!(stage.says("ws://127.0.0.1:2231/?token=••••••••"));
    assert!(stage.says("http://127.0.0.1:2232/obs?token=••••••••"));
    assert!(!stage.says("test-token"));
    assert!(!stage.says("The OBS URL now includes a key."), "said only while the page is served");
    stage.click(Role::Button, "Copy the OBS URL");
    assert_eq!(stage.clipboard.as_deref(), Some("http://127.0.0.1:2232/obs?token=test-token"));
    assert!(stage.says("Copied"));

    assert_eq!(stage.node(Role::Switch, "Write OBS captions to a text file").toggled(), Some(Toggled::False));
    stage.app.config.write(keys::OBS_TEXT_FILE, true).expect("saved");
    stage.frames(3);
    stage.click(Role::Button, "Copy the caption file path");
    let file = astarot_core::controller::obs_text::path(&stage.app.config.environment().state_dir);
    assert_eq!(stage.clipboard.as_deref(), file.to_str());
    assert!(!stage.app.config.read(keys::OBS_BROWSER_SOURCE));
    assert!(!stage.app.config.read(keys::WEBSOCKET_SERVER));

    // While the OBS page is served the WebSocket server cannot be turned off, and its row says so.
    assert!(!stage.says("Disable OBS Browser Source to change this"));
    stage.app.config.write(keys::OBS_BROWSER_SOURCE, true).expect("saved");
    stage.app.config.write(keys::WEBSOCKET_SERVER, true).expect("saved");
    stage.app.config.write(keys::WEBSOCKET_HOST, "192.168.1.20".to_string()).expect("saved");
    stage.frames(3);
    assert!(stage.says("Disable OBS Browser Source to change this"));
    assert!(stage.says("The OBS URL now includes a key."));
    // Beyond this PC the URLs are the encrypted ones.
    assert!(stage.says("wss://192.168.1.20:2231/?token=••••••••"));
    assert!(stage.says("https://192.168.1.20:2232/obs?token=••••••••"));
}
// ------------------------------------------------------------------------- the Device page

#[cfg(target_os = "linux")]
#[test]
fn a_missing_pipewire_speaker_shows_disconnected_while_same_node_name_stays_connected() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Device);
    let choice = "Speaker device: Device";
    let warning = "Select a speaker again or turn on Auto select.";
    stage.app.device.set_for_test(&["PipeWire"], &[], &[("", "NoDevice")], false, None);
    stage.frames(3);
    assert!(stage.says("No available speaker (automatic selection)"));

    // A legacy beta.1 ephemeral ID matches the stable PipeWire node.name without disconnecting.
    stage.app.config.write(keys::AUTO_SPEAKER_SELECT, false).unwrap();
    stage.app.config.store_json(keys::SELECTED_SPEAKER_DEVICE, serde_json::json!("Headset"));
    stage.app.config.write(keys::SELECTED_SPEAKER_DEVICE_ID, "speaker:PipeWire:7:11:usb".into()).unwrap();
    stage.app.device.set_for_test(&["PipeWire"], &[], &[("pipewire:usb", "Headset")], false, None);
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, choice).value(), Some("Headset"));
    assert!(!stage.says(warning));

    // A genuinely missing manual speaker stays disconnected with guidance until another is picked.
    stage.app.config.write(keys::SELECTED_SPEAKER_DEVICE_ID, "pipewire:gone".into()).unwrap();
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, choice).value(), Some("Disconnected · Headset"));
    assert!(stage.says(warning));
    assert!(!stage.app.device.is_checking(Source::Speaker));
    stage.app.config.write(keys::SELECTED_SPEAKER_DEVICE_ID, "pipewire:usb".into()).unwrap();
    stage.frames(3);
    assert!(!stage.says(warning));
}

#[test]
fn disconnected_manual_microphone_shows_guidance_and_legacy_pipewire_id_matches() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Device);
    let choice = "Microphone device: Device";
    let guidance = "The selected microphone is not connected or could not be identified. Reconnect it, choose another microphone, or turn on Auto select.";
    let solocast = "alsa_input.usb-Kingston_HyperX_SoloCast-00.analog-stereo";
    stage.app.config.write(keys::AUTO_MIC_SELECT, false).unwrap();
    stage.app.config.store_json(keys::SELECTED_MIC_HOST, serde_json::json!("PipeWire"));
    stage.app.config.store_json(keys::SELECTED_MIC_DEVICE, serde_json::json!("HyperX SoloCast Analog Stereo"));

    // Legacy 0.10.0-beta.1 ID with old cookie/serial matches the stable option without disconnecting.
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, format!("mic:PipeWire:3648287801:70:{solocast}")).unwrap();
    stage.app.device.set_for_test(&["PipeWire"], &[(format!("pipewire:{solocast}").as_str(), "HyperX SoloCast Analog Stereo")], &[], false, None);
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, choice).value(), Some("HyperX SoloCast Analog Stereo"));
    assert!(!stage.says(guidance));

    // A genuinely missing manual microphone shows both disconnected status and actionable guidance.
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, "pipewire:alsa_input.gone".into()).unwrap();
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, choice).value(), Some("HyperX SoloCast Analog Stereo · Disconnected"));
    assert!(stage.says(guidance));

    // Japanese guidance also states both what happened and what the user can do next.
    drop(_language);
    let _ja = astarot_i18n::testing::use_language("ja");
    stage.frames(3);
    assert!(stage.says("選んだマイクが切断されているか特定できません。マイクをつなぎ直すか、別のマイクを選ぶか、「自動選択」をオンにしてください。"));
}

#[test]
fn the_device_page_shows_what_is_saved_and_opens_no_device_by_being_shown() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Device);
    // The microphone and the speaker: the core chooses them until that is turned off, and
    // nothing was found on a PC whose lists were not read.
    assert_eq!(stage.node(Role::Switch, "Microphone device: Auto select").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Switch, "Speaker device: Auto select").toggled(), Some(Toggled::True));
    assert!(stage.find(Role::ComboBox, "Microphone device: Device").is_none());
    assert!(stage.find(Role::ComboBox, "Speaker device: Device").is_none());
    assert!(stage.says("No available microphone (automatic selection)"));
    assert!(stage.says("No available speaker (automatic selection)"));
    stage.app.config.write(keys::AUTO_MIC_SELECT, false).unwrap();
    stage.app.config.write(keys::AUTO_SPEAKER_SELECT, false).unwrap();
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Device").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Speaker device: Device").value(), Some("None found"));
    assert!(stage.find(Role::Button, "Realtime captions microphone: Change the microphone").is_none(), "recognition listens to this page's choice");

    // The lists as the core gives them, and a choice that is saved.
    stage.app.device.set_for_test(&["Windows WASAPI"], &[("mic-a", "Mic A"), ("mic-b", "Mic B")], &[("out-a", "Speaker A")], false, None);
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, "mic-b".to_string()).expect("saved");
    stage.frames(3);
    // The saved audio system is none of the list's here: it is shown as it is saved.
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Host/driver").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Device").value(), Some("Mic B"));

    // Raw internal IDs ("NoDevice" / "NoHost") returned by the core are shown as "None found",
    // never exposed as raw English identifiers.
    stage.app.device.set_for_test(&["NoHost"], &[("NoDevice", "NoDevice")], &[("NoDevice", "NoDevice")], false, None);
    stage.app.config.write(keys::SELECTED_MIC_HOST, "NoHost".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, "NoDevice".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_SPEAKER_DEVICE_ID, "NoDevice".to_string()).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Host/driver").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Device").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Speaker device: Device").value(), Some("None found"));
    assert!(!stage.says("NoDevice"), "raw internal ID must not appear on screen");

    // Restore devices for the remaining assertions.
    stage.app.device.set_for_test(&["Windows WASAPI"], &[("mic-a", "Mic A"), ("mic-b", "Mic B")], &[("out-a", "Speaker A")], false, None);
    stage.app.config.write(keys::SELECTED_MIC_HOST, "NoHost".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, "mic-b".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_SPEAKER_DEVICE_ID, "out-a".to_string()).expect("saved");
    stage.frames(3);

    // Behind "More settings": the sensitivity, the volume check and the route.
    assert!(stage.find(Role::Switch, "Microphone sensitivity: Check volume").is_none(), "closed until asked for");
    stage.open_more();
    // By hand, by default: a slider and a field hold the threshold. VAD is no choice while it
    // cannot be used, and the page says what makes it one.
    assert_eq!(stage.node(Role::ComboBox, "Microphone sensitivity mode").value(), Some("Manual"));
    assert!(stage.says("VAD (auto): Needs a speech recognition server (speech.cpp)"));
    assert_eq!(stage.node(Role::TextInput, "Microphone sensitivity").value(), Some("300"));
    assert_eq!(stage.node(Role::Slider, "Speaker sensitivity").numeric_value(), Some(300.0));
    // No check runs: the meters are at nothing, and their switches are off.
    for (switch, meter) in [("Microphone sensitivity: Check volume", "Microphone level"), ("Speaker sensitivity: Check volume", "Speaker level")] {
        assert_eq!(stage.node(Role::Switch, switch).toggled(), Some(Toggled::False));
        assert_eq!(stage.node(Role::Meter, meter).numeric_value(), Some(0.0));
    }
    assert!(!stage.app.device.is_checking(Source::Mic) && !stage.app.device.is_checking(Source::Speaker));

    // Without a core nothing takes a change.
    for (role, name) in [
        (Role::Switch, "Microphone device: Auto select"),
        (Role::ComboBox, "Microphone device: Host/driver"),
        (Role::ComboBox, "Microphone device: Device"),
        (Role::Switch, "Speaker device: Auto select"),
        (Role::ComboBox, "Speaker device: Device"),
        (Role::ComboBox, "Microphone sensitivity mode"),
        (Role::Switch, "Microphone sensitivity: Check volume"),
        (Role::Slider, "Microphone sensitivity"),
        (Role::TextInput, "Microphone sensitivity"),
        (Role::ComboBox, "Speaker sensitivity mode"),
        (Role::Switch, "Speaker sensitivity: Check volume"),
        (Role::ComboBox, "Audio route"),
        (Role::Button, "Mute now"),
        (Role::Button, "Unmute"),
    ] {
        assert!(stage.node(role, name).is_disabled(), "{name}");
    }

    // A check that runs shows its level against the threshold's range.
    stage.app.device.set_check_for_test(Source::Mic, true, 640);
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Microphone sensitivity: Check volume").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Meter, "Microphone level").numeric_value(), Some(640.0));
    assert_eq!(stage.node(Role::Meter, "Speaker level").numeric_value(), Some(0.0));

    // While the core sets the threshold, there is nothing to set here: the word says so.
    stage.app.config.write(keys::MIC_AUTOMATIC_THRESHOLD, true).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Microphone sensitivity mode").value(), Some("Auto"));
    assert!(stage.find(Role::Slider, "Microphone sensitivity").is_none());
    assert!(stage.find(Role::Slider, "Speaker sensitivity").is_some(), "the speaker's is its own");
    // VAD is a choice once it can be used, and a saved VAD switch then counts.
    stage.app.config.write(keys::SPEAKER_ENABLE_VAD, true).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Speaker sensitivity mode").value(), Some("Manual"), "saved, and not usable");
    stage.app.device.set_for_test(&["Windows WASAPI"], &[("mic-a", "Mic A"), ("mic-b", "Mic B")], &[("out-a", "Speaker A")], true, None);
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Speaker sensitivity mode").value(), Some("VAD (auto)"));
    assert!(!stage.says("VAD (auto): Needs a speech recognition server"));

    // The search finds the rows, each on this page.
    for id in ["device.mic_host_device", "device.speaker_device", "device.mic_sensitivity_mode", "device.mic_check_volume", "device.mic_threshold", "device.speaker_sensitivity_mode", "device.speaker_check_volume", "device.speaker_threshold", "device.voice_route", "device.voice_mute"] {
        let entry = SETTINGS.iter().find(|entry| entry.id == id).unwrap_or_else(|| panic!("{id} is not listed"));
        assert_eq!(entry.page, PageId::Device);
    }
}

#[test]
fn the_device_page_says_what_the_route_reports_and_leads_to_the_pages_that_set_the_rest() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Device);
    stage.open_more();
    // The route that is saved, and nothing of its mute before the core has reported it.
    assert_eq!(stage.node(Role::ComboBox, "Audio route").value(), Some("Existing external cable"));
    assert!(stage.says("This route is shared by TTS and direct voice."));
    assert!(!stage.says("Mute state not confirmed") && !stage.says("Muted"));

    // What the route reports: muted and confirmed, on a route that covers the output device.
    let route = serde_json::json!({ "phase": "muted", "observed_muted": true, "covers_direct": true, "managed": false });
    stage.app.device.set_for_test(&[], &[], &[], false, Some(route));
    stage.frames(3);
    assert!(stage.says("Muted"));
    // Windows cannot identify a local-only output, so even speakers use the shared gate.
    let scope = concat!(
        "Mutes speech, the voice changer and Talk AI answers on all Windows outputs. ",
        "Microphone recognition continues. This choice is saved separately from workflows.",
    );
    for button in ["Mute now", "Unmute"] {
        assert_eq!(stage.node(Role::Button, button).description(), Some(scope), "{button}");
    }

    // A failure of the route is said in the words of its code.
    let route = serde_json::json!({ "phase": "faulted", "error": "managed_setup_failed" });
    stage.app.device.set_for_test(&[], &[], &[], false, Some(route));
    stage.frames(3);
    assert!(stage.says("Mute control failed — silence is not confirmed"));

    // The mute sync is set on the VRChat page: the row leads there.
    stage.click(Role::Button, "VRC mic mute sync: Set up mute sync");
    assert_eq!(stage.app.opened, [PageId::Vrchat]);

    // The realtime captions listen to an input of their own: the page says which, and offers its
    // own instead once the core can take the change.
    let mut realtime = stage.app.config.read(keys::REALTIME_ASR_SETTINGS);
    realtime.mic.follow_devices = false;
    realtime.mic.follow_default = true;
    stage.app.config.write(keys::REALTIME_ASR_SETTINGS, realtime).expect("saved");
    stage.frames(3);
    assert!(stage.says("Speech recognition listens to: the system default input"));
    let own_microphone = "Realtime captions microphone: Use this page's microphone";
    assert!(stage.node(Role::Button, own_microphone).is_disabled());
    assert!(stage.find(Role::Button, "Realtime captions listening: Use this page's speaker").is_none(), "the speaker's follows this page");
    // With a cloud engine, Windows records this page's choice: no such row. Linux still runs the
    // realtime recognition, with its own input.
    stage.app.config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("Deepgram".to_string())).expect("saved");
    stage.frames(3);
    assert_eq!(stage.find(Role::Button, own_microphone).is_some(), CorePlatform::current() == CorePlatform::Linux);
}
// ------------------------------------------------------------------------- the Appearance page

#[test]
fn the_appearance_page_shows_the_language_the_theme_and_how_messages_are_sent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Appearance);
    assert!(stage.says("Dark") && stage.says("Light"));
    for name in ["Burgundy", "Forest", "Amber", "Indigo", "Diurnal", "Tabloid", "Papyrus", "Celeste", "Sakura", "Wisteria"] {
        assert_eq!(stage.node(Role::Button, name).toggled(), Some(Toggled::False));
    }
    // The language of the screen and the theme preview cards, as they are saved.
    assert_eq!(stage.node(Role::ComboBox, "UI language").value(), Some("English"));
    assert_eq!(stage.node(Role::Button, "Graphite").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Button, "Nocturnal").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::Button, "Custom").toggled(), Some(Toggled::False));
    assert!(stage.find(Role::TextInput, "Base").is_none(), "the user's own colors are shown with the custom theme only");
    let restart_now = astarot_i18n::keys::config_page::common::restart_offer::RESTART_NOW.to_string();
    assert!(stage.find(Role::Button, &restart_now).is_none(), "the screen is in the saved language");

    // Another language saved: switches at once with no restart offer.
    stage.app.config.write(keys::UI_LANGUAGE, "ja".to_string()).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "UI language").value(), Some("日本語"));
    assert!(stage.find(Role::Button, &restart_now).is_none(), "language switches without a restart");
    assert!(!stage.app.restart);

    // The user's own theme: its two colors, as they are saved.
    stage.app.config.write_json(keys::THEME, serde_json::json!({ "preset": "custom", "custom": { "base": "#14203a", "accent": "#6ea8fe" } })).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::Button, "Custom").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Button, "Graphite").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::TextInput, "Base").value(), Some("#14203a"));
    assert_eq!(stage.node(Role::TextInput, "Accent").value(), Some("#6ea8fe"));
    // The former default, saved as dark_plum, selects Indigo.
    stage.app.config.write_json(keys::THEME, serde_json::json!({ "preset": "dark_plum", "custom": { "base": "#261633", "accent": "#a47af5" } })).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::Button, "Indigo").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Button, "Graphite").toggled(), Some(Toggled::False));
    // A preset this version does not know shows as the default one.
    stage.app.config.write_json(keys::THEME, serde_json::json!({ "preset": "neon", "custom": { "base": "#14203a", "accent": "#6ea8fe" } })).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::Button, "Graphite").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Button, "Custom").toggled(), Some(Toggled::False));

    // Behind "More settings": how the message box sends, and the reading aids.
    assert!(stage.find(Role::ComboBox, "Send message button").is_none(), "closed until asked for");
    stage.open_more();
    assert_eq!(stage.node(Role::ComboBox, "Send message button").value(), Some("Show"));
    assert_eq!(stage.node(Role::Switch, "Show hiragana").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::Switch, "Show romaji").toggled(), Some(Toggled::False));
    // Without a core nothing takes a change.
    for (role, name) in [(Role::ComboBox, "UI language"), (Role::Button, "Graphite"), (Role::Button, "Nocturnal"), (Role::Button, "Custom"), (Role::ComboBox, "Send message button"), (Role::Switch, "Show hiragana"), (Role::Switch, "Show romaji")] {
        assert!(stage.node(role, name).is_disabled(), "{name}");
    }
    for id in ["appearance.ui_language", "appearance.theme", "appearance.theme_base", "appearance.theme_accent", "appearance.send_message_button_type", "appearance.convert_message_to_hiragana", "appearance.convert_message_to_romaji"] {
        let entry = SETTINGS.iter().find(|entry| entry.id == id).unwrap_or_else(|| panic!("{id} is not listed"));
        assert_eq!(entry.page, PageId::Appearance);
    }
}

#[test]
fn the_captions_page_shows_the_font_of_the_captions_and_the_languages_no_font_can_show() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    assert_eq!(stage.node(Role::ComboBox, "Caption font").value(), Some("Automatic (the system's usual fonts)"));
    assert!(stage.node(Role::ComboBox, "Caption font").is_disabled(), "no core, no change");
    assert!(!stage.says("No installed font can show"));
    // A saved family the app does not list keeps its name.
    stage.app.config.write(keys::OVERLAY_FONT_FAMILY, "Noto Sans CJK JP".to_string()).expect("saved");
    stage.app.appearance.set_missing_for_test(&["Korean", "Thai"]);
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Caption font").value(), Some("Noto Sans CJK JP"));
    assert!(stage.says("No installed font can show Korean, Thai."));
    assert_eq!(SETTINGS.iter().find(|entry| entry.id == "vr.overlay_font_family").map(|entry| entry.page), Some(PageId::Vr));
}
#[test]
fn the_hotkeys_page_says_the_saved_keys_and_where_they_do_not_work() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Hotkeys);
    let mut saved = stage.app.config.hotkeys().hotkeys;
    saved.set_keys("toggle_voice_mute", Some(vec!["Ctrl".into(), "Shift".into(), "M".into()]));
    stage.app.config.write(keys::HOTKEYS, saved).expect("hotkeys");
    stage.frames(3);
    assert!(stage.says("Hotkeys pause while this page has focus."));
    assert!(stage.says("Use Stop all"));
    assert!(stage.says("Hotkeys do not work in this session yet. The keys you set here are saved."));
    // The two keys that stop and mute, plus Quick Chat (which carries the default key), are shown
    // directly without opening "More settings".
    let stop = stage.node(Role::Button, "Stop speech: Not set");
    assert!(stop.is_disabled(), "no core: nothing can be changed");
    assert!(stage.find(Role::Button, "Mute or unmute ASTAROT's audio output: Ctrl + Shift + M").is_some());
    // The ✕ stands only where there is a key to clear.
    assert!(stage.find(Role::Button, "Clear shortcut: Stop speech").is_none());
    assert!(stage.find(Role::Button, "Clear shortcut: Mute or unmute ASTAROT's audio output").is_some_and(|clear| clear.is_disabled()));
    assert!(stage.find(Role::Button, "Open quick chat: Not set").is_some());
    assert!(stage.find(Role::Button, "Open input window").is_some());
    // The keys of the window and the switches stay behind "More settings".
    assert!(stage.find(Role::Button, "Toggle Translation: Not set").is_none());
    stage.click(Role::Button, "More settings");
    for name in [
        "Toggle ASTAROT visibility: Not set",
        "Toggle Translation: Not set",
        "Toggle Mic input: Not set",
        "Toggle Listening: Not set",
        "Toggle Text to speech (TTS): Not set",
        "Toggle Voice changer (RVC): Not set",
    ] {
        assert!(stage.find(Role::Button, name).is_some(), "{name}: {:?}", stage.labels(Role::Button));
    }
}
#[test]
fn talk_ai_resume_is_bound_and_shown_only_with_proxy_enabled() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Hotkeys);
    stage.click(Role::Button, "More settings");
    for (talk, proxy) in [(false, true), (true, false), (true, true), (false, true)] {
        let on = talk && proxy;
        stage.app.config.write_json(keys::EXPERIMENTAL_FEATURES, serde_json::json!({"talk_ai_conversation":talk, "talk_ai_proxy":proxy})).unwrap();
        stage.frames(3);
        assert_eq!(astarot_ui::hotkeys_page::served_actions(&stage.app.config).contains(&"talk_ai_stop"), talk);
        assert_eq!(stage.find(Role::Button, "End the Talk AI conversation: Not set").is_some(), talk);
        assert_eq!(astarot_ui::hotkeys_page::served_actions(&stage.app.config).contains(&"talk_ai_resume"), on);
        assert_eq!(stage.find(Role::Button, "Resume the proxy conversation: Not set").is_some(), on);
    }
}

// ------------------------------------------------------------------------- the Chat reading (OCR) page

/// The catalog as the core gives it: the two models chat reading uses, and one of another feature.
fn ocr_catalog() -> serde_json::Value {
    serde_json::json!({
        "catalog_version": "v1",
        "models": [
            { "id": "ppocrv6-small", "name": "PP-OCRv6 small", "target": "ocr", "total_bytes": 20_000_000u64, "license": "Apache-2.0" },
            { "id": "vrct-vox-chatbox", "name": "Chatbox detector", "target": "ocr", "total_bytes": 19_000_000u64, "license": "MIT" },
            { "id": "nllb", "name": "NLLB-200", "target": "translation", "total_bytes": 650_000_000u64, "license": "CC-BY-NC-4.0" },
        ],
    })
}

#[test]
fn the_ocr_page_says_what_keeps_chat_reading_off_and_lists_only_its_own_models() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Ocr);
    // Nothing was read yet: the status and the models say that they are being checked.
    assert!(stage.says("Checking chat reading status…"));
    assert!(stage.says("Recognition models"));
    assert_eq!(stage.node(Role::ComboBox, "Source language").value(), Some("Automatic (Japanese, English, Chinese and Latin scripts)"));
    assert!(stage.node(Role::ComboBox, "Source language").is_disabled(), "no core: nothing can be changed");

    stage.app.ocr.set_for_test(
        Some(serde_json::json!({
            "engine": true, "language_supported": true, "required_models": ["ppocrv6-small"], "missing_models": ["ppocrv6-small"],
            "detector_model": "vrct-vox-chatbox", "detector_installed": false, "capture": "ok", "window_title": "VRChat",
        })),
        Some(serde_json::json!({ "active": false, "state": "stopped", "available_sources": ["window", "vr"] })),
    );
    stage.app.ocr.downloads_mut().set_for_test(&ocr_catalog(), &serde_json::json!({}));
    stage.frames(3);
    assert!(stage.says("Chat reading is off. Download the recognition models below before turning on Chat reading (OCR)."));
    assert!(stage.says("Needed for the current source language"));
    // The model the language needs, with its license and size; not the models of other features.
    assert!(stage.says("PP-OCRv6 small"));
    assert!(!stage.says("NLLB-200"));
    assert!(stage.says("Chatbox detector"), "the detector is beside the required model");
    assert_eq!(stage.labels(Role::Button).iter().filter(|label| *label == "Review download (PP-OCRv6 small)").count(), 1);

    // The review only opens: nothing is downloaded before its consent.
    stage.click(Role::Button, "Review download (PP-OCRv6 small)");
    assert!(stage.says("PP-OCRv6 small") && stage.says("Apache-2.0"));
    assert!(stage.node(Role::Button, "Agree and download").is_disabled());
    stage.click(Role::Button, "Back");
    assert!(stage.find(Role::Button, "Agree and download").is_none());

    stage.open_more();
    // The detector's switch takes no press while its model is not on this PC.
    let detector = stage.node(Role::Switch, "Use the chatbox detector (recommended when installed)");
    assert_eq!(detector.toggled(), Some(Toggled::False));
    assert!(detector.is_disabled());
    assert!(stage.says("Not downloaded. Chat reading works without it"));
    assert!(stage.says("Chatbox detector") && stage.says("MIT"), "its model, with its license and size");
    assert_eq!(stage.labels(Role::Button).iter().filter(|label| label.starts_with("Review download (")).count(), 2);
    // Editing one source leaves the other hidden and unchanged.
    assert!(stage.says("On Windows, chat reading switches automatically"));
    assert_eq!(stage.node(Role::Slider, "Desktop window reading area: Left (%)").value(), Some("0%"));
    assert!(stage.node(Role::Button, "Use the whole window").is_disabled());
    assert!(stage.find(Role::Slider, "SteamVR headset reading area: Width (%)").is_none());
    stage.click(Role::RadioButton, "SteamVR");
    assert!(stage.find(Role::Slider, "Desktop window reading area: Left (%)").is_none());
    assert_eq!(stage.node(Role::Slider, "SteamVR headset reading area: Width (%)").value(), Some("100%"));
    assert!(stage.node(Role::Button, "Use the whole headset view").is_disabled());
    assert_eq!(stage.node(Role::Switch, "Only read chatbox-style text").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::TextInput, "Window name").value(), Some("VRChat"));
    assert_eq!(stage.node(Role::Slider, "Capture interval (ms)").value(), Some("750 ms"));
    assert_eq!(stage.node(Role::Slider, "Minimum confidence").value(), Some("0.85"));
    assert_eq!(stage.node(Role::Slider, "Minimum text length").value(), Some("2"));

    // A running chat reading says what it reads and how it goes.
    stage.app.ocr.set_for_test(
        stage.app.ocr.readiness().cloned(),
        Some(serde_json::json!({ "active": true, "source": "vr", "state": "retrying", "stage": "recognition", "available_sources": ["window"] })),
    );
    stage.frames(3);
    assert!(stage.says("SteamVR headset view (left eye): Text recognition failed."));
    assert!(stage.find(Role::Slider, "SteamVR headset reading area: Width (%)").is_none(), "the headset's area only where it can be read");
}

// ------------------------------------------------------------------------- the Translation page

#[test]
fn the_translation_page_shows_the_model_on_this_pc_and_never_a_saved_key() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Translation);
    // The model in use, and what it may be used for.
    assert!(stage.says("On your PC"));
    assert_eq!(stage.node(Role::ComboBox, "Translation model").value(), Some("M2M100 418M · int8"));
    assert!(stage.says("License: MIT (commercial use allowed)"));
    assert!(stage.node(Role::ComboBox, "Translation model").is_disabled(), "no core: nothing can be changed");

    // Unconfigured keys are folded together. A link to a key must reveal it.
    assert!(stage.find(Role::PasswordInput, "DeepL API key").is_none());
    assert!(stage.app.frame.open_setting("translation.deepl_auth_key"));
    stage.frames(8);
    assert!(stage.says("Press Enter to save API keys"));
    assert!(stage.node(Role::PasswordInput, "DeepL API key").is_disabled());
    assert!(stage.find(Role::Button, "DeepL API key: Delete the key").is_none(), "no key to delete");
    assert!(stage.find(Role::Button, "DeepL API key: Open the API key management page").is_some());
    assert!(!stage.nodes().iter().any(|(_, n)| n.role() == Role::Label && n.value() == Some("Save an API key to choose one.")));
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::ComboBox && n.description().is_some_and(|d| d.contains("Save an API key to choose one."))));

    // A key that is saved is said to be, and is not shown: the field stays empty.
    stage.app.config.update_key(keys::AUTH_KEYS, "Gemini_API", Some("gemini-secret-that-is-never-shown")).unwrap();
    stage.frames(2);
    assert!(stage.says("Saved"));
    assert!(stage.find(Role::Button, "Gemini API key: Delete the key").is_some());
    assert!(!stage.says("gemini-secret"), "the saved key is never on the screen");
    // Also not in its field, where it would be hidden from sight but still read back.
    assert!(stage.node(Role::PasswordInput, "Gemini API key").value().is_none_or(str::is_empty), "the field is empty");

    // A server's model waits for its connection; a check that reached it says so.
    assert!(stage.says("LM Studio connection required"));
    stage.app.translation.set_for_test(None, &[(Server::LmStudio, true), (Server::Ollama, false)]);
    stage.frames(2);
    assert!(stage.says("Connected"));
    assert!(stage.says("Disconnected"));

    // The downloads list the translation models only, each with its review.
    stage.app.translation.downloads_mut().set_for_test(
        &serde_json::json!({
            "catalog_version": "v1",
            "models": [
                { "id": "m2m100-1-2b-onnx-int8", "name": "M2M100 1.2B", "target": "translation", "total_bytes": 1_200_000_000u64, "license": "MIT" },
                { "id": "nllb", "name": "NLLB-200", "target": "translation", "total_bytes": 600_000_000u64, "license": "CC-BY-NC-4.0" },
                { "id": "ppocrv6-small", "name": "PP-OCRv6 small", "target": "ocr", "total_bytes": 20_000_000u64, "license": "Apache-2.0" },
            ],
        }),
        &serde_json::json!({}),
    );
    stage.frames(2);
    assert!(stage.says("M2M100 1.2B"));
    assert!(stage.says("CC-BY-NC-4.0 Non-commercial"));
    assert!(stage.find(Role::Button, "Review download (NLLB-200)").is_some());
    assert!(!stage.says("PP-OCRv6 small"));
    // The temperature is under "More settings".
    assert!(stage.find(Role::TextInput, "Temperature").is_none());
    assert!(stage.app.frame.open_setting("translation.temperature"));
    stage.frames(8);
    assert!(stage.find(Role::TextInput, "Temperature").is_some());
}

// ------------------------------------------------------------------------- the Speech recognition page

/// A catalog with Silero VAD and `count` recognition models, with `state` as the core tells it.
fn recognition_models(stage: &mut Stage, count: usize, state: &serde_json::Value) {
    use serde_json::json;
    let mut models = vec![json!({"id":"silero","name":"Silero VAD","target":"vad","total_bytes":1000,"license":"MIT"})];
    models.extend((0..count).map(|i| json!({"id":format!("asr{i}"),"name":format!("Model {i}"),"target":"asr","total_bytes":1000,"license":"MIT"})));
    stage.app.transcription.downloads_mut().set_for_test(&json!({"catalog_version":"v1","models":models}), state);
    stage.frames(3);
}

#[test]
fn the_recognition_models_are_listed_once_they_are_asked_for() {
    use serde_json::json;
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Transcription);
    recognition_models(&mut stage, 3, &json!({"downloaded":{"asr1":{"model":"one.gguf"}}}));
    let (vad, model) = ("Review download (Silero VAD)", "Review download (Model 0)");
    let heading = "Speech recognition (3 models · 1 downloaded)";
    assert!(stage.find(Role::Button, vad).is_some(), "{:?}", stage.labels(Role::Button));
    // Closed, the list says how many there are. The model that is downloaded is chosen above it.
    assert!(stage.find(Role::Button, model).is_none());
    assert_eq!(stage.node(Role::Button, heading).is_expanded(), Some(false));
    stage.click(Role::Button, heading);
    assert!(stage.find(Role::Button, model).is_some());
    assert!(stage.find(Role::Button, "Grid").is_none());
    for use_for in ["Mic input", "Listening"] {
        assert!(stage.find(Role::Button, &format!("Use for {use_for} (Model 0)")).is_none());
        assert!(stage.find(Role::Button, &format!("Use for {use_for} (Model 1)")).is_some());
    }
    stage.click(Role::Button, heading);
    assert!(stage.find(Role::Button, model).is_none());

    // Whoever is led to the models finds them listed, and can still close the list.
    assert!(stage.app.frame.open_setting("transcription.mic_model"));
    stage.frames(4);
    assert!(stage.find(Role::Button, model).is_none(), "another setting of the same part");
    assert!(stage.app.frame.open_setting("transcription.downloads"));
    stage.frames(4);
    assert!(stage.find(Role::Button, model).is_some());
    stage.key(Key::Tab);
    stage.click(Role::Button, heading);
    assert!(stage.find(Role::Button, model).is_none());
}

#[test]
fn a_download_of_a_recognition_model_opens_the_list_once() {
    use serde_json::json;
    let _language = astarot_i18n::testing::use_language("en");
    let job = |phase: &str| json!({"jobs":{"asr2":{"job_id":"j1","action":"download","phase":phase,"received_bytes":10,"total_bytes":1000}}});
    let heading = "Speech recognition (3 models · 0 downloaded)";
    let cancel = "Cancel download (Model 2)";
    let mut stage = Stage::on(PageId::Transcription);
    recognition_models(&mut stage, 3, &json!({"jobs":{"silero":{"job_id":"j0","action":"download","phase":"downloading"}}}));
    assert_eq!(stage.node(Role::Button, heading).is_expanded(), Some(false), "another group's download");
    // One that was started elsewhere shows its row, with the way to stop it.
    recognition_models(&mut stage, 3, &job("downloading"));
    assert!(stage.find(Role::Button, cancel).is_some(), "{:?}", stage.labels(Role::Button));
    // The user closes it, and it stays closed until something else happens to a model.
    stage.click(Role::Button, heading);
    recognition_models(&mut stage, 3, &job("verifying"));
    assert_eq!(stage.node(Role::Button, heading).is_expanded(), Some(false));
    recognition_models(&mut stage, 3, &json!({"jobs":{}}));
    recognition_models(&mut stage, 3, &job("failed"));
    assert_eq!(stage.node(Role::Button, heading).is_expanded(), Some(true), "one that failed before the page was open");
}

#[test]
fn tab_stops_at_the_bar_of_every_fold_also_where_the_text_is_large() {
    use serde_json::json;
    // The disclaimer has its original under a fold in Japanese only.
    let _language = astarot_i18n::testing::use_language("ja");
    for percent in [100, 200] {
        for (page, folds) in [(PageId::Transcription, 3), (PageId::Tts, 1), (PageId::Vr, 1), (PageId::Vrchat, 1), (PageId::AboutVrct, 1)] {
            let mut stage = Stage::on(page);
            stage.app.theme = stage.app.theme.with_ui_scaling(percent);
            stage.ctx.set_theme(stage.app.theme.to_cpui_theme());
            stage.target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
            if page == PageId::Transcription {
                recognition_models(&mut stage, 3, &json!({}));
            }
            stage.frames(4);
            let bars: Vec<String> = stage.nodes().into_iter()
                .filter(|(_, n)| n.role() == Role::Button && n.is_expanded().is_some() && !n.is_disabled())
                .map(|(_, n)| n.label().unwrap_or_default().to_owned()).collect();
            assert!(bars.len() >= folds, "{page:?} at {percent}%: {bars:?}");
            for back in [false, true] {
                // Once round, from wherever the keyboard is.
                let mut met = Vec::new();
                let mut first = None;
                for _ in 0..200 {
                    stage.ctx.input.shift = back;
                    stage.ctx.input.keys.push(Key::Tab);
                    stage.frames(2);
                    let at = stage.ctx.accessibility().focus;
                    if first == Some(at) {
                        break;
                    }
                    first.get_or_insert(at);
                    met.extend(stage.focused().map(|(_, name)| name));
                }
                stage.ctx.input.shift = false;
                let passed: Vec<_> = bars.iter().filter(|bar| !met.contains(bar)).collect();
                assert!(passed.is_empty(), "{page:?} at {percent}%, back: {back}: passed over {passed:?} in {met:?}");
            }
        }
    }
}

#[test]
fn the_recognition_choices_mark_only_the_recommendation_for_each_input() {
    use serde_json::json;
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::on(PageId::Transcription);
    stage.app.transcription.downloads_mut().set_for_test(
        &json!({"models":[
            {"id":"detect","name":"Detect","target":"asr","speech":{"detects":true},"profile":{"recommended_for":["en","fr"]}},
            {"id":"local","name":"Local","target":"asr","profile":{"recommended_for":["ja"]}}
        ]}),
        &json!({"downloaded":{"local":{"model":"local.gguf"},"detect":{"model":"detect.gguf"}}}),
    );
    for (mic, listening, mic_label, listening_label) in [
        ("local.gguf", "detect.gguf", "Local（推奨）", "Detect（推奨）"),
        ("detect.gguf", "local.gguf", "Detect", "Local"),
        ("custom.gguf", "", "自分のファイル", "マイク入力と同じ"),
        ("", "", "未設定", "マイク入力と同じ"),
    ] {
        stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["asr"]["model"] = json!(mic);
            next["profiles"]["asr"]["listening_model"] = json!(listening);
            next
        });
        let saved = stage.app.config.get("SPEECH_SERVER_SETTINGS");
        stage.frames(2);
        assert_eq!(stage.node(Role::ComboBox, "マイク入力のモデル").value(), Some(mic_label));
        assert_eq!(stage.node(Role::ComboBox, "聞き取りのモデル").value(), Some(listening_label));
        if listening == "detect.gguf" {
            assert!(stage.says("話している言語を自動で判別します。"));
        }
        assert_eq!(stage.app.config.get("SPEECH_SERVER_SETTINGS"), saved);
    }
}

#[test]
fn a_language_the_model_in_use_does_not_take_is_said_at_the_input() {
    use serde_json::json;
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Transcription);
    stage.app.transcription.downloads_mut().set_for_test(
        &json!({"models":[
            {"id":"european","name":"European","target":"asr","speech":{"languages":["de","en"],"detects":true}},
            {"id":"japanese","name":"Japanese only","target":"asr","speech":{"languages":["ja"],"detects":false}},
            {"id":"registered","name":"Registered","target":"asr"}
        ]}),
        &json!({"downloaded":{"european":{"model":"european.gguf"},"japanese":{"model":"japanese.gguf"},"registered":{"model":"registered.gguf"}}}),
    );
    let unrecognized = "European does not recognize Japanese.";
    let undetected = "Japanese only cannot detect the language. Choose the language, or a model that detects it.";
    let not_english = "Japanese only does not recognize English.";
    let (preset, japanese, detected) = (json!({ "follow_preset": true }), json!({ "language": "ja", "follow_preset": false }), json!({ "language": "auto", "follow_preset": false }));
    // The preset has Japanese for the microphone and English for Listening.
    for (server, mic_model, listening_model, mic, speaker, said) in [
        ("bundled", "european.gguf", "", &preset, &preset, vec![unrecognized]),
        ("bundled", "european.gguf", "", &japanese, &detected, vec![unrecognized]),
        ("bundled", "european.gguf", "", &json!({ "language": "de" }), &detected, vec![]),
        ("bundled", "european.gguf", "japanese.gguf", &detected, &detected, vec![undetected]),
        ("bundled", "european.gguf", "japanese.gguf", &detected, &preset, vec![not_english]),
        ("bundled", "japanese.gguf", "", &preset, &japanese, vec![]),
        // What one's own model or a server of one's own recognizes is not known here.
        ("bundled", "registered.gguf", "", &preset, &preset, vec![]),
        ("bundled", "elsewhere.gguf", "", &preset, &preset, vec![]),
        ("external", "european.gguf", "japanese.gguf", &preset, &preset, vec![]),
    ] {
        stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["asr"]["model"] = json!(mic_model);
            next["profiles"]["asr"]["listening_model"] = json!(listening_model);
            next
        });
        stage.app.config.update("REALTIME_ASR_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["server"] = json!(server);
            next["mic"] = mic.clone();
            next["speaker"] = speaker.clone();
            next
        });
        stage.frames(2);
        let warned: Vec<String> = stage.labels(Role::Status).into_iter().filter(|words| words.contains("does not recognize") || words.contains("cannot detect")).collect();
        assert_eq!(warned, said, "{server}, {mic_model}, {listening_model}, {mic}, {speaker}");
    }
}

#[test]
fn the_transcription_page_lists_what_each_engine_needs_and_never_a_saved_key() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Transcription);
    // The engine is chosen among the ones the core can use; the others say what they need.
    assert!(stage.node(Role::ComboBox, "Transcription engine used for speech recognition").is_disabled(), "no core: nothing can be changed");
    assert!(stage.says("Groq Whisper: Register its API key under \"API (cloud or your own server)\" below to choose it."));
    assert!(stage.says("Custom Whisper server: Enter your server's URL under \"API (cloud or your own server)\" below to choose it."));

    assert!(stage.find(Role::PasswordInput, "Groq Whisper API key").is_none());
    assert!(stage.app.frame.open_setting("transcription.groq_whisper_auth_key"));
    stage.frames(8);
    assert!(stage.says("Press Enter to save API keys"));
    assert!(stage.node(Role::PasswordInput, "Groq Whisper API key").is_disabled());
    assert!(stage.find(Role::Button, "Groq Whisper API key: Delete the key").is_none(), "no key to delete");
    assert!(stage.find(Role::Button, "Groq Whisper API key: Open the API key management page").is_some());
    assert!(stage.find(Role::Button, "Custom Whisper server API key: Open the API key management page").is_none(), "one's own server gives no keys");
    assert!(!stage.nodes().iter().any(|(_, n)| n.role() == Role::Label && n.value() == Some("Save an API key to choose one.")));
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::ComboBox && n.description().is_some_and(|d| d.contains("Save an API key to choose one."))));

    // A key that is saved is said to be, and is not shown.
    stage.app.config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, "Deepgram", Some("deepgram-secret-that-is-never-shown")).unwrap();
    stage.frames(2);
    assert!(stage.find(Role::Button, "Deepgram API key: Delete the key").is_some());
    assert!(!stage.says("deepgram-secret"), "the saved key is never on the screen");
    // Also not in its field, where it would be hidden from sight but still read back.
    assert!(stage.node(Role::PasswordInput, "Deepgram API key").value().is_none_or(str::is_empty), "the field is empty");

    // The downloads list the models of speech recognition only.
    stage.app.transcription.downloads_mut().set_for_test(
        &serde_json::json!({
            "catalog_version": "v1",
            "models": [
                { "id": "silero", "name": "Silero VAD", "target": "vad", "total_bytes": 1000, "license": "MIT" },
                { "id": "whisper-small-q8", "name": "Whisper small", "target": "asr", "total_bytes": 260_000_000u64, "license": "MIT" },
                { "id": "ppocrv6-small", "name": "PP-OCRv6 small", "target": "ocr", "total_bytes": 20_000_000u64, "license": "Apache-2.0" },
            ],
        }),
        &serde_json::json!({"downloaded":{"whisper-small-q8":{"model":"asr.gguf"}}}),
    );
    stage.frames(2);
    assert!(stage.says("Silero VAD"));
    assert!(stage.find(Role::Button, "Review download (Silero VAD)").is_some());
    stage.click(Role::Button, "Speech recognition (1 model · 1 downloaded)");
    assert!(stage.find(Role::Button, "Use for Mic input (Whisper small)").is_some());
    assert!(stage.find(Role::Button, "Use for Listening (Whisper small)").is_some());
    assert!(stage.find(Role::ComboBox, "Mic input's model").is_some());
    assert!(stage.says("Whisper small"));
    assert!(!stage.says("PP-OCRv6 small"));

    // The filter of Whisper's results shows while a Whisper engine is chosen.
    assert!(!stage.says("Whisper result filtering"));
    stage.app.config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("Groq_Whisper".to_owned())).unwrap();
    stage.frames(2);
    assert!(stage.says("Whisper result filtering"));
    assert_eq!(stage.node(Role::Slider, "Mic input minimum confidence").value(), Some("-0.80"));
    assert_eq!(stage.node(Role::Slider, "Listening maximum silence").value(), Some("0.60"));

    // How speech becomes messages is under "More settings".
    assert!(stage.find(Role::ComboBox, "Mic input record timeout").is_none());
    stage.open_more();
    assert_eq!(stage.node(Role::ComboBox, "Mic input record timeout").value(), Some("3"));
    assert_eq!(stage.node(Role::ComboBox, "Listening max queued messages").value(), Some("10"));
    assert!(stage.says("No words are registered."));
    assert!(stage.node(Role::Switch, "Check recognized lines before sending").is_disabled());
}

/// The names and the values the page shows now.
fn shown_names(stage: &Stage) -> Vec<String> {
    stage.nodes().into_iter().flat_map(|(_, node)| [node.label().map(str::to_owned), node.value().map(str::to_owned)]).flatten().collect()
}

/// The settings pages that `words` name, in their order, and what they name that is not there.
/// `there` holds the names that a failure can be about, by page.
fn named_places(language: &str, words: &str, there: &[(PageId, Vec<String>)]) -> (Vec<PageId>, Vec<String>) {
    // What the words name: each step of a way ("Settings → Device"), and each quoted name.
    let ways: Vec<&str> = words.split('→').skip(1).map(|rest| rest.trim_start().trim_start_matches(['「', '"'])).collect();
    let quoted: Vec<&str> = match language {
        "ja" => words.split('「').skip(1).filter_map(|rest| rest.split('」').next()).collect(),
        _ => words.split('"').skip(1).step_by(2).collect(),
    };
    let mut pages: Vec<PageId> = PAGES
        .iter()
        .map(|page| page.id)
        .filter(|page| {
            let label = page.label().to_string();
            quoted.contains(&label.as_str()) || ways.iter().any(|way| way.starts_with(&label))
        })
        .collect();
    pages.sort_by_key(|page| words.find(&page.label().to_string()));
    let rows: Vec<&String> = there.iter().filter(|(page, _)| pages.contains(page)).flat_map(|(_, names)| names).filter(|name| name.chars().count() > 1).collect();
    // The name of a row ends where the sentence goes on: "Voice" is not the "Voice route".
    let ends = |rest: &str| !rest.trim_start().starts_with(char::is_alphanumeric);
    let is_page = |name: &str| pages.iter().any(|page| name.starts_with(&page.label().to_string()));
    let mut missing: Vec<String> = ways.iter().filter(|way| !is_page(way) && !rows.iter().any(|row| way.strip_prefix(row.as_str()).is_some_and(ends))).map(|way| format!("→ {way}")).collect();
    // A button is read with the name of its row before its own, and a group of models with
    // their number after it.
    missing.extend(quoted.iter().filter(|name| !is_page(name) && !rows.iter().any(|row| row.starts_with(*name) || row.ends_with(&format!(": {name}")))).map(|name| format!("\"{name}\"")));
    (pages, missing)
}

/// The words of a failure of speech recognition send the user to a settings page, and often to a
/// row of it. The page has to be the one the button beside the words opens, and the row has to be
/// there: the words of 0.8 named tabs and choices the pages no longer have.
#[test]
fn the_words_of_a_recognition_failure_lead_to_a_setting_that_is_there() {
    use serde_json::json;
    for language in ["en", "ja"] {
        let _language = astarot_i18n::testing::use_language(language);
        // Both pages with the rows a failure can be about: the models to download, and the inputs
        // an earlier version set for the captions alone.
        let mut stage = Stage::on(PageId::Transcription);
        stage.app.transcription.downloads_mut().set_for_test(
            &json!({"catalog_version":"v1","models":[
                {"id":"silero","name":"Silero VAD","target":"vad","total_bytes":1000,"license":"MIT"},
                {"id":"whisper","name":"Whisper","target":"asr","total_bytes":1000,"license":"MIT"},
            ]}),
            &json!({}),
        );
        stage.frames(2);
        let mut transcription = shown_names(&stage);
        // The rows of an external server are drawn only beside a running core.
        transcription.push(astarot_i18n::keys::cpui::settings::transcription::CAPTION_MODEL.to_string());

        let mut stage = Stage::on(PageId::Device);
        let mut realtime = stage.app.config.read(keys::REALTIME_ASR_SETTINGS);
        (realtime.mic.follow_devices, realtime.speaker.follow_devices) = (false, false);
        stage.app.config.write(keys::REALTIME_ASR_SETTINGS, realtime).expect("saved");
        stage.frames(2);
        let there = [(PageId::Transcription, transcription), (PageId::Device, shown_names(&stage))];

        let mut wrong = Vec::new();
        let mut led = Vec::new();
        for key in astarot_i18n::Key::all() {
            let code = key.name().strip_prefix("realtime_toggle.");
            if code.is_none() && !key.name().starts_with("main_page.switch_blocked.asr_") {
                continue;
            }
            let words = key.to_string();
            // These two name the settings of Windows.
            if words.contains("Privacy & security") || words.contains("プライバシーとセキュリティ") {
                continue;
            }
            let (pages, missing) = named_places(language, &words, &there);
            wrong.extend(missing.into_iter().map(|name| format!("{}: nothing there is called {name}", key.name())));
            if let Some(code) = code
                && !pages.is_empty()
            {
                // Listening has words of its own for some codes. They lead where the code does.
                let code = code.strip_prefix("listening.").unwrap_or(code);
                led.push(code);
                let opened = astarot_ui::notices::refusal_page(Some(code), None, Some(PageId::Transcription)).expect("a page");
                if !pages.contains(&opened) {
                    wrong.push(format!("{}: names {pages:?}, but the button opens {opened:?}", key.name()));
                }
            }
        }
        assert!(led.contains(&"realtime_endpoint_required") && led.contains(&"speech_server_exited"), "{language}: {led:?}");
        assert!(wrong.is_empty(), "{language}:\n{}", wrong.join("\n"));
    }
}

/// The same of text to speech: what it could not start for, why a message was not read aloud, and
/// what the page says under the engine that reads Japanese.
#[test]
fn the_words_of_a_speech_failure_lead_to_a_setting_that_is_there() {
    use astarot_i18n::keys::{speech_servers, voice};
    use serde_json::json;
    for language in ["en", "ja"] {
        let _language = astarot_i18n::testing::use_language(language);
        let more = astarot_i18n::keys::config_page::common::ADVANCED_SECTION.to_string();
        // The page as each engine that reads Japanese leaves it, with "More settings" open.
        let mut tts = Vec::new();
        for (engine, server) in [("speechcpp", "bundled"), ("speechcpp", "external"), ("voicevox", "bundled"), ("voicevox_core", "bundled")] {
            let mut stage = Stage::on(PageId::Tts);
            stage.app.tts.downloads_mut().set_for_test(
                &json!({"models":[
                    {"id":"irodori-v5-q8","name":"v5","target":"japanese","total_bytes":1,"license":"MIT"},
                    {"id":"multi","name":"multi","target":"multilingual","total_bytes":1,"license":"MIT"},
                    {"id":"voices","name":"voices","target":"voicevox","total_bytes":1,"license":"MIT"},
                ]}),
                &json!({"downloaded":{"irodori-v5-q8":{"model":"v5.gguf"}}}),
            );
            stage.app.tts.runtimes_mut().set_for_test(&json!({"runtimes":[{"id":"voicevox","name":"VOICEVOX","version":"v1","license":"MIT","download_bytes":1,"disk_bytes":1}]}), &json!({}));
            stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
                let mut next = saved.clone();
                next["profiles"]["japanese"]["model"] = json!("v5.gguf");
                next
            });
            stage.app.config.update("VOICE_SETTINGS", |saved| {
                let mut next = saved.clone();
                next["japanese_engine"] = json!(engine);
                next["japanese_server"] = json!(server);
                next["japanese_voice"] = json!("none");
                next
            });
            stage.frames(2);
            stage.click(Role::Button, &more);
            tts.extend(shown_names(&stage));
        }
        // Only the state of the two servers: nothing is downloaded or set up in that row.
        tts.retain(|name| *name != speech_servers::SETUP_TITLE.to_string());
        // The choices of a list are drawn once it is open, and the processor VOICEVOX reads on
        // only on Windows.
        tts.extend([voice::OFF, speech_servers::BUNDLED, speech_servers::EXTERNAL, astarot_i18n::keys::voice_ui::voicevox::DEVICE].map(|name| name.to_string()));
        let mut stage = Stage::on(PageId::Device);
        stage.click(Role::Button, &more);
        let mut device = shown_names(&stage);
        device.push(voice::ROUTING_MANAGED.to_string());
        let there = [(PageId::Tts, tts), (PageId::Device, device)];

        let (mut wrong, mut led) = (Vec::new(), 0);
        for key in astarot_i18n::Key::all() {
            let failure = key.name().starts_with("voice_ui.errors.") || key.name().starts_with("voice_ui.unread.") || key.name().starts_with("main_page.switch_blocked.tts_");
            // What the page itself says names the parts of the same page.
            let on_the_page = key.name().starts_with("voice_ui.engine.description") || (key.name().starts_with("voice_ui.voicevox.voicevox_") && key.name().ends_with("_missing"));
            if !failure && !on_the_page {
                continue;
            }
            let mut words = key.to_string();
            if on_the_page {
                words = format!("Settings → \"{0}\" 「{0}」 {words}", PageId::Tts.label());
            }
            let (pages, missing) = named_places(language, &words, &there);
            wrong.extend(missing.into_iter().map(|name| format!("{}: nothing there is called {name}", key.name())));
            // 0.8 let the user choose what a server runs on. The page has no such choice.
            if key.name().starts_with("voice_ui.errors.speech_server_") {
                let chosen = [speech_servers::DEVICE, speech_servers::CPU].map(|name| name.to_string());
                wrong.extend(chosen.iter().filter(|name| words.to_lowercase().contains(&name.to_lowercase())).map(|name| format!("{}: {name} cannot be chosen", key.name())));
            }
            // Of two ways out, the button opens the one the words name first.
            if let Some(first) = pages.first().filter(|_| key.name().starts_with("voice_ui.errors.")) {
                led += 1;
                let opened = astarot_ui::notices::tts_start_page(*key);
                if *first != opened {
                    wrong.push(format!("{}: names {pages:?}, but the button opens {opened:?}", key.name()));
                }
            }
        }
        assert!(led > 20, "{language}: {led}");
        assert!(wrong.is_empty(), "{language}:\n{}", wrong.join("\n"));
    }
}

// ------------------------------------------------------------------------- the TTS page

#[test]
fn a_recommended_voice_moves_first_without_replacing_the_saved_path() {
    use serde_json::json;
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::on(PageId::Tts);
    stage.app.config.write(keys::CATALOG_LAYOUT, "list".to_owned()).unwrap();
    let catalog = json!({"models":[
        {"id":"old","name":"Old","target":"japanese"},
        {"id":"new","name":"New","target":"japanese","profile":{"recommended_for":["ja"]}}
    ]});
    for (path, label) in [("old.gguf", "Old"), ("", "未設定"), ("custom.gguf", "自分のファイル"), ("new.gguf", "New（推奨）")] {
        stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["japanese"]["model"] = json!(path);
            next
        });
        let saved = stage.app.config.get("SPEECH_SERVER_SETTINGS");
        let mut state = json!({"downloaded":{"old":{"model":"old.gguf"}}});
        stage.app.tts.downloads_mut().set_for_test(&catalog, &state);
        stage.frames(2);
        let before = if path == "new.gguf" { "自分のファイル" } else { label };
        assert_eq!(stage.node(Role::ComboBox, "日本語のモデル").value(), Some(before));
        assert_eq!(stage.app.config.get("SPEECH_SERVER_SETTINGS"), saved);

        state["downloaded"]["new"] = json!({"model":"new.gguf"});
        stage.app.tts.downloads_mut().set_for_test(&catalog, &state);
        stage.frames(2);
        assert_eq!(stage.node(Role::ComboBox, "日本語のモデル").value(), Some(label));
        assert_eq!(stage.app.config.get("SPEECH_SERVER_SETTINGS"), saved);
        if path.is_empty() {
            let top = |name| stage.node(Role::Button, name).bounds().unwrap().y0;
            assert!(top("このモデルを使う（New）") < top("このモデルを使う（Old）"));
        }
    }
}

#[test]
fn tts_model_choices_preserve_spaces_in_saved_paths() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Tts);
    stage.app.tts.downloads_mut().set_for_test(
        &serde_json::json!({"models":[
            {"id":"ja","name":"Japanese voice","target":"japanese","total_bytes":1,"license":"MIT"},
            {"id":"multi","name":"Multilingual voice","target":"multilingual","total_bytes":1,"license":"MIT"}
        ]}),
        &serde_json::json!({"downloaded":{"ja":{"model":"ja.gguf"},"multi":{"model":"multi.gguf"}}}),
    );
    for (ja, multi, ja_label, multi_label) in [
        ("ja.gguf ", " multi.gguf", "A file of your own", "A file of your own"),
        ("ja.gguf", "multi.gguf", "Japanese voice", "Multilingual voice"),
        ("  ", " ", "Not set", "Not set"),
    ] {
        stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["japanese"]["model"] = serde_json::json!(ja);
            next["profiles"]["multilingual"]["model"] = serde_json::json!(multi);
            next
        });
        stage.frames(2);
        assert_eq!(stage.node(Role::ComboBox, "Japanese model").value(), Some(ja_label));
        assert_eq!(stage.node(Role::ComboBox, "Multilingual model").value(), Some(multi_label));
    }
}

#[test]
fn japanese_voice_controls_follow_the_downloaded_model_and_reference_voice() {
    use serde_json::json;
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::on(PageId::Tts);
    stage.target = Offscreen::new(520.0, 3200.0, 1.0).expect("narrow window");
    stage.app.tts.downloads_mut().set_for_test(
        &json!({"models":[
            {"id":"irodori-v5-pdd4-q8","name":"PDD4","target":"japanese","total_bytes":1,"license":"MIT"},
            {"id":"irodori-v5-pdd2-q8","name":"PDD2","target":"japanese","total_bytes":1,"license":"MIT"},
            {"id":"irodori-v5-q8","name":"v5","target":"japanese","total_bytes":1,"license":"MIT"},
            {"id":"irodori-v5-mf-q8","name":"MF","target":"japanese","total_bytes":1,"license":"MIT"}
        ]}),
        &json!({"downloaded":{
            "irodori-v5-pdd4-q8":{"model":"four.gguf"}, "irodori-v5-pdd2-q8":{"model":"two.gguf"},
            "irodori-v5-q8":{"model":"small.gguf"}, "irodori-v5-mf-q8":{"model":"mf.gguf"}
        }}),
    );
    for (path, name, server, decoder, caption) in [
        ("four.gguf", "none", "bundled", true, true),
        ("two.gguf", "recording", "bundled", true, false),
        ("two.gguf", "none", "external", false, false),
        ("small.gguf", "none", "bundled", false, true),
        ("mf.gguf", "none", "bundled", false, false),
        ("other/four.gguf", "none", "bundled", false, false),
        ("two.gguf", "none", "bundled", true, true),
    ] {
        stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["japanese"]["model"] = json!(path);
            next
        });
        stage.app.config.update("VOICE_SETTINGS", |voice| {
            let mut next = voice.clone();
            next["japanese_server"] = json!(server);
            next["japanese_voice"] = json!(name);
            next["japanese_voice_caption"] = json!("落ち着いた低い声");
            next["japanese_codec_decoder"] = json!("w768-48k");
            next
        });
        stage.frames(2);
        for (role, label, visible, saved) in [
            (Role::ComboBox, "Codec Decoder", decoder, "w768-48k（蒸留版）"),
            (Role::TextInput, "Voice Caption", caption, "落ち着いた低い声"),
        ] {
            let row = stage.find(role, label);
            assert_eq!(row.is_some(), visible, "{path} {name} {server} {label}");
            if let Some(row) = row {
                assert!(row.is_disabled(), "no core");
                assert_eq!(row.value(), Some(saved));
                let bounds = row.bounds().unwrap();
                assert!(bounds.x0 >= 0.0 && bounds.x1 <= 520.0 && bounds.x1 > bounds.x0, "{label} {bounds:?}");
            }
        }
    }
}

#[test]
fn the_tts_page_shows_what_is_saved_and_reaches_no_engine_by_being_shown() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Tts);
    // What is read aloud and where it plays: the saved values, and nothing changes without a
    // core.
    assert_eq!(stage.node(Role::ComboBox, "Chat voice").value(), Some("Off / silent send"));
    assert!(stage.node(Role::ComboBox, "Chat voice").is_disabled(), "no core: nothing can be changed");
    assert!(stage.node(Role::ComboBox, "Translation to read aloud").is_disabled());
    assert!(stage.node(Role::ComboBox, "Output device").is_disabled(), "no device was listed");
    assert!(!stage.says("Choose an output device to read aloud."), "nothing is read aloud");

    // speech.cpp reads Japanese: its server and voice, and the multilingual ones.
    assert_eq!(stage.node(Role::ComboBox, "Engine that reads Japanese").value(), Some("AI voice (speech.cpp)"));
    assert_eq!(stage.node(Role::ComboBox, "Japanese server").value(), Some("Bundled server"));
    assert_eq!(stage.node(Role::TextInput, "Japanese voice name").value().unwrap_or_default(), "", "no reference recording is an empty field");
    assert_eq!(stage.node(Role::TextInput, "Multilingual voice name").value(), Some("ryan"));
    assert!(stage.find(Role::ComboBox, "Japanese model").is_some());
    assert!(stage.find(Role::ComboBox, "Multilingual model").is_some());
    assert!(stage.says("Japanese TTS: State not confirmed"));
    assert!(stage.says("Multilingual TTS: State not confirmed"));
    assert!(stage.find(Role::TextInput, "Engine URL").is_none(), "nothing is run apart");
    assert!(stage.find(Role::TextInput, "Multilingual server URL (Qwen3-TTS)").is_none());

    // Something read aloud on the external route needs an output device.
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["mode"] = serde_json::json!("original");
        voice
    });
    stage.frames(2);
    assert!(stage.says("Choose an output device to read aloud."));

    // An installed engine: its address, check, and credit reminder.
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["japanese_engine"] = serde_json::json!("voicevox");
        voice
    });
    stage.frames(2);
    assert_eq!(stage.node(Role::ComboBox, "Engine that reads Japanese").value(), Some("VOICEVOX (external)"));
    assert_eq!(stage.node(Role::TextInput, "Engine URL").value(), Some("http://127.0.0.1:50021"));
    assert!(stage.says("Press \"Check again\" to check the engine and list its voices."));
    assert!(stage.says("In videos or streams, credit the voice as its terms say (for example VOICEVOX:ずんだもん)."));
    assert!(stage.find(Role::ComboBox, "Japanese server").is_none(), "the engine reads Japanese, not speech.cpp");
    assert!(stage.node(Role::Button, "VOICEVOX: Check again").is_disabled());
    stage.click(Role::Button, "VOICEVOX website");
    assert_eq!(stage.app.urls.opened(), ["https://voicevox.hiroshiba.jp/"]);

    // AivisSpeech links to both the model license (ACML) and the engine license.
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["japanese_engine"] = serde_json::json!("aivis");
        voice
    });
    stage.frames(2);
    stage.click(Role::Button, "AivisSpeech: Model license (ACML)");
    stage.click(Role::Button, "AivisSpeech: Engine license");
    assert_eq!(
        stage.app.urls.opened(),
        [
            "https://voicevox.hiroshiba.jp/",
            "https://github.com/Aivis-Project/ACML",
            "https://github.com/Aivis-Project/AivisSpeech-Engine/blob/master/LICENSE",
        ]
    );

    // SHAREVOX links to its official terms of use.
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["japanese_engine"] = serde_json::json!("sharevox");
        voice
    });
    stage.frames(2);
    stage.click(Role::Button, "SHAREVOX: Terms of use");
    assert_eq!(
        stage.app.urls.opened(),
        [
            "https://voicevox.hiroshiba.jp/",
            "https://github.com/Aivis-Project/ACML",
            "https://github.com/Aivis-Project/AivisSpeech-Engine/blob/master/LICENSE",
            "https://www.sharevox.app/terms",
        ]
    );

    assert!(stage.app.frame.open_setting("tts.downloads"));
    stage.app.tts.downloads_mut().set_for_test(&serde_json::json!({"models":[]}), &serde_json::json!({}));
    stage.frames(2);
    assert!(stage.says("No models available."));

    // The models listed are the ones that read aloud.
    stage.app.tts.downloads_mut().set_for_test(
        &serde_json::json!({
            "catalog_version": "v1",
            "models": [
                { "id": "irodori", "name": "Irodori-TTS", "target": "japanese", "total_bytes": 300_000_000u64, "license": "MIT" },
                { "id": "qwen3", "name": "Qwen3-TTS", "target": "multilingual", "total_bytes": 900_000_000u64, "license": "Apache-2.0" },
                { "id": "whisper-small-q8", "name": "Whisper small", "target": "asr", "total_bytes": 260_000_000u64, "license": "MIT" },
            ],
        }),
        &serde_json::json!({}),
    );
    stage.frames(2);
    assert!(stage.says("Irodori-TTS"));
    assert!(stage.says("Qwen3-TTS"));
    assert!(!stage.says("Whisper small"));

    // The voice route is set on the Device page.
    stage.click(Role::Button, "Audio route: Change the audio route");
    assert_eq!(stage.app.opened, [PageId::Device]);

    // The monitor and the microphone's speech are under "More settings".
    assert!(stage.find(Role::ComboBox, "Hear it on my speakers").is_none());
    stage.open_more();
    assert_eq!(stage.node(Role::ComboBox, "Hear it on my speakers").value(), Some("Off"));
    assert!(stage.node(Role::Slider, "Monitor volume").is_disabled(), "the monitor is off");
    assert_eq!(stage.node(Role::Slider, "Monitor volume").value(), Some("100%"));
    assert!(stage.node(Role::ComboBox, "Direct input while speaking").is_disabled(), "the microphone's speech is off");
}
// ------------------------------------------------------------------------- the models of one's own

#[test]
fn the_models_of_ones_own_are_listed_with_their_files_and_the_form_names_the_files_a_use_takes() {
    use astarot_ui::user_models::Use;
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    assert!(stage.says("Models of your own"));
    assert!(stage.says("No models of your own are registered."));
    stage.app.uses = vec![
        Use { target: "japanese".into(), files: vec![("model".into(), ".gguf".into())] },
        Use { target: "rvc".into(), files: vec![("model".into(), ".pth".into()), ("index".into(), ".index".into())] },
    ];
    stage.app.user_models.set_for_test(&serde_json::json!({ "models": [
        { "id": "user-1", "target": "japanese", "name": "My voice", "paths": { "model": "C:\\voices\\mine.gguf" }, "total_bytes": 1073741824u64, "status": "ok" },
        { "id": "user-2", "target": "rvc", "name": "Gone voice", "paths": { "model": "C:\\voices\\gone.pth" }, "total_bytes": 10, "status": "missing" },
    ] }));
    stage.frames(3);
    assert!(stage.says("My voice") && stage.says("Gone voice"));
    assert!(stage.says("Reading Japanese") && stage.says("Your model") && stage.says("Registered"));
    assert!(stage.says("Voice changer voices") && stage.says("File not found"));
    assert!(stage.says("C:\\voices\\mine.gguf"));
    assert!(stage.says("File size: 1.00 GiB"));
    assert!(stage.says("The registered file cannot be found."), "what to do of a file gone");
    // Without a core nothing can be used, removed or registered.
    let use_mine = stage.find(Role::Button, "Use this model (My voice)").expect("its use");
    assert!(use_mine.is_disabled());
    assert!(stage.find(Role::Button, "Remove registration (My voice)").expect("its remove").is_disabled());
    assert!(stage.find(Role::Button, "Remove registration (Gone voice)").expect("gone remove").is_disabled());
    assert!(stage.find(Role::Button, "Register").expect("the form's button").is_disabled());
    // The form names where the use takes its files, and what the app has not checked.
    assert!(stage.says("Model file (.gguf)"));
    assert!(stage.says("This app has not checked where a registered model comes from or its license."));
}
// ------------------------------------------------------------------------- the Experimental page

#[test]
fn every_visible_feature_is_off_until_turned_on_and_says_what_turning_it_on_changes() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        use astarot_i18n::keys::config_page::experimental_features as text;
        let stage = Stage::on(PageId::ExperimentalFeatures);
        assert!(stage.says(&text::NOTICE.to_string()), "{language}");
        assert!(stage.find(Role::Switch, &text::items::talk_ai_codex::LABEL.to_string()).is_none());
        assert!(stage.find(Role::Switch, &text::items::talk_ai_proxy::LABEL.to_string()).is_none());
        assert!(!stage.says(&text::items::talk_ai_proxy::LEAD.to_string()));
        for (label, lead) in [
            (text::items::talk_ai_conversation::LABEL, text::items::talk_ai_conversation::LEAD),
            (text::items::saved_phrases::LABEL, text::items::saved_phrases::LEAD),
            (text::items::avatar_parameters::LABEL, text::items::avatar_parameters::LEAD),
            (text::items::own_voice::LABEL, text::items::own_voice::LEAD),
            (text::items::external_cli_translation::LABEL, text::items::external_cli_translation::LEAD),
            (text::items::sound_events::LABEL, text::items::sound_events::LEAD),
        ] {
            let switch = stage.node(Role::Switch, &label.to_string());
            assert_eq!(switch.toggled(), Some(Toggled::False), "{language}: {label:?}");
            assert!(switch.is_disabled(), "{language}: no core, no press");
            assert!(stage.says(&lead.to_string()), "{language}: {lead:?}");
        }
        // Nothing under the switches while the features are off.
        assert!(stage.find(Role::Switch, &text::items::avatar_parameters::state::LABEL.to_string()).is_none());
        assert!(stage.find(Role::Button, &format!("{}: {}", text::items::saved_phrases::page::LABEL, astarot_i18n::keys::config_page::side_menu_labels::SAVED_PHRASES)).is_none());
    }
}

#[test]
fn the_features_turned_on_show_their_page_and_the_avatar_links_parts_and_names() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::config_page::experimental_features::items::avatar_parameters as avatar;
    let mut stage = Stage::on(PageId::ExperimentalFeatures);
    stage.app.config.set("EXPERIMENTAL_FEATURES", serde_json::json!({ "saved_phrases": true, "avatar_parameters": true })).expect("saved");
    stage.app.config.set("AVATAR_PARAMETERS", serde_json::json!({ "state": true, "controls": false, "proxy": true, "names": { "rvc": "Mine/RVC" } })).expect("saved");
    stage.frames(3);
    // The page Saved phrases adds is led to from here.
    stage.click(Role::Button, "Saved phrases page: Saved phrases");
    assert_eq!(stage.app.opened, [PageId::SavedPhrases]);

    for (label, on) in [(avatar::state::LABEL, true), (avatar::controls::LABEL, false), (avatar::proxy::LABEL, true)] {
        let expected = if on { Toggled::True } else { Toggled::False };
        assert_eq!(stage.node(Role::Switch, &label.to_string()).toggled(), Some(expected), "{label:?}");
    }
    // The names of the parts that are on, with what is saved; the controls' names are hidden.
    let names = stage.labels(Role::TextInput);
    for shown in [avatar::names::speaking::LABEL, avatar::names::rvc::LABEL, avatar::names::proxy::LABEL] {
        assert!(names.contains(&shown.to_string()), "{shown:?}: {names:?}");
    }
    assert!(!names.contains(&avatar::names::toggle_tts::LABEL.to_string()), "{names:?}");
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::TextInput && n.value() == Some("Mine/RVC")));
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::TextInput && n.value() == Some("ASTAROT/Speaking")), "the default where nothing is saved");
}

#[test]
fn the_search_catalog_lists_every_experimental_switch() {
    let ids: Vec<&str> = SETTINGS.iter().filter(|entry| entry.page == PageId::ExperimentalFeatures).map(|entry| entry.id).collect();
    assert_eq!(ids, ["experimental_features.saved_phrases", "experimental_features.talk_ai_conversation", "experimental_features.talk_ai_proxy", "experimental_features.avatar_parameters", "experimental_features.own_voice", "experimental_features.external_cli_translation", "experimental_features.sound_events", "experimental_features.talk_ai_codex"]);
}

#[test]
fn experimental_feature_headings_and_leads_stay_single_line_and_keep_talk_ai_consent_details() {
    use astarot_i18n::keys::config_page::experimental_features as text;
    let theme = SegalTheme::lilac();
    let strategy = segal_cpui::FontStrategy::discover_bundled_in(&[std::path::Path::new("../.."), std::path::Path::new(".")]);
    let font_set = segal_cpui::FontConfig::default().with_strategy(strategy).to_cpui_font_set();
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        // The usual window, and one whose sidebar is a rail of icons.
        for width in [870.0_f32, 660.0] {
            let dir = tempfile::tempdir().expect("tempdir");
            let config = open_config(dir.path());
            config
                .set(
                    "EXPERIMENTAL_FEATURES",
                    serde_json::json!({
                        "saved_phrases": false,
                        "talk_ai_conversation": true,
                        "talk_ai_proxy": false,
                        "avatar_parameters": false,
                        "own_voice": false,
                        "external_cli_translation": false, "sound_events": false
                    }),
                )
                .expect("saved");
            let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-ui-test", true), segal_cpui::FontConfig::default())
                .with_close_config_on_exit(false)
                .with_bench_disabled();
            app.settings_frame_mut().open_page(PageId::ExperimentalFeatures);
            let mut target = Offscreen::with_fonts(width, 654.0, 1.0, &font_set).expect("offscreen");
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let start = Instant::now();
            for step in 1..=4_u64 {
                ctx.input.time = Some(start + Duration::from_millis(step * 16));
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            for (label, lead) in [
                (text::items::saved_phrases::LABEL, text::items::saved_phrases::LEAD),
                (text::items::talk_ai_conversation::LABEL, text::items::talk_ai_conversation::LEAD),
                (text::items::talk_ai_codex::LABEL, text::items::talk_ai_codex::LEAD),
                (text::items::talk_ai_proxy::LABEL, text::items::talk_ai_proxy::LEAD),
                (text::items::avatar_parameters::LABEL, text::items::avatar_parameters::LEAD),
                (text::items::own_voice::LABEL, text::items::own_voice::LEAD),
                (text::items::external_cli_translation::LABEL, text::items::external_cli_translation::LEAD),
                (text::items::sound_events::LABEL, text::items::sound_events::LEAD),
            ] {
                let label_s = label.to_string();
                let lead_s = lead.to_string();
                let heading = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.role() == Role::Label && n.value() == Some(label_s.as_str()))
                    .and_then(|(_, n)| n.bounds())
                    .unwrap_or_else(|| panic!("{language} {width}: missing heading {label_s}"));
                if [text::items::saved_phrases::LABEL, text::items::avatar_parameters::LABEL, text::items::sound_events::LABEL].contains(&label) {
                    assert!(!tree.nodes.iter().any(|(_, n)| n.role() == Role::Label && n.value() == Some(lead_s.as_str())));
                    assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Switch && n.label() == Some(label_s.as_str()) && n.description().is_some_and(|d| d.contains(&lead_s))));
                    continue;
                }
                let sentence = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.role() == Role::Label && n.value() == Some(lead_s.as_str()))
                    .and_then(|(_, n)| n.bounds())
                    .unwrap_or_else(|| panic!("{language} {width}: missing lead {lead_s}"));
                let (_, switch) = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.role() == Role::Switch && n.label() == Some(label_s.as_str()))
                    .unwrap_or_else(|| panic!("{language} {width}: missing switch {label_s}"));
                let switch_bounds = switch.bounds().expect("switch bounds");
                assert!(
                    heading.y1 - heading.y0 <= f64::from(theme.typography.body) * 1.8,
                    "{language} {width}: heading wrapped: {label_s:?} {heading:?}"
                );
                assert!(
                    sentence.y1 - sentence.y0 <= f64::from(theme.typography.description) * 1.9,
                    "{language} {width}: lead wrapped: {lead_s:?} {sentence:?}"
                );
                assert!(
                    switch_bounds.x0 > heading.x1 && switch_bounds.x1 <= f64::from(width),
                    "{language} {width}: switch placement: {switch_bounds:?} vs {heading:?}"
                );
            }
            for (label, lead, names) in [
                (text::items::avatar_parameters::LABEL, text::items::avatar_parameters::LEAD, &["ASTAROT Avatar Link"][..]),
                (text::items::external_cli_translation::LABEL, text::items::external_cli_translation::LEAD, &["Codex CLI", "Claude Code"][..]),
            ] {
                let label = label.to_string();
                let description = tree.nodes.iter()
                    .find(|(_, n)| n.role() == Role::Switch && n.label() == Some(label.as_str()))
                    .and_then(|(_, n)| n.description())
                    .expect("experimental switch description");
                for name in names {
                    assert!(lead.to_string().contains(name), "{language}: missing {name} in {lead}");
                    assert!(description.contains(name), "{language}: missing {name} in {description}");
                }
                if lead == text::items::avatar_parameters::LEAD {
                    assert!(description.contains("Unity") && description.contains("OSCQuery"));
                }
            }
            // Talk AI switch's accessible description keeps service names, screen sharing, charges and no-auto-start.
            let talk_label = text::items::talk_ai_conversation::LABEL.to_string();
            let talk_desc = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Switch && n.label() == Some(talk_label.as_str()))
                .and_then(|(_, n)| n.description())
                .expect("talk ai switch description");
            for needle in ["OpenAI Realtime", "Gemini Live", "vLLM-Omni"] {
                assert!(talk_desc.contains(needle), "{language}: Talk AI description missing {needle}: {talk_desc}");
            }
            let expected_safety = if language == "ja" {
                ["画面", "料金", "確認"]
            } else {
                ["Screen", "charges", "confirm"]
            };
            for needle in expected_safety {
                assert!(talk_desc.contains(needle), "{language}: Talk AI description missing {needle}: {talk_desc}");
            }
        }
    }
}
// ------------------------------------------------------------------------- the Voice changer page

#[test]
fn the_voice_changer_page_says_what_it_does_and_what_start_waits_for() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        use astarot_i18n::keys::{voice, voice_ui};
        let mut stage = Stage::on(PageId::Rvc);
        // Nothing was read: the state is not confirmed, and RVC is chosen by a press of its own.
        assert!(stage.says(&voice::INPUT_UNKNOWN.to_string()), "{language}");
        assert!(stage.find(Role::Button, &voice_ui::SELECT_RVC.to_string()).is_some(), "{language}");
        for name in [voice::VC_RVC_PITCH, voice::VC_RVC_INDEX_RATE, voice::VC_RVC_PROTECT, voice::VC_RVC_FILTER_RADIUS, voice::VC_RVC_RMS_MIX_RATE] {
            assert!(stage.find(Role::TextInput, &name.to_string()).is_none());
        }
        assert!(stage.find(Role::Switch, &voice::VC_RVC_HIGHPASS.to_string()).is_none());
        assert!(stage.app.frame.open_setting("rvc.rvc_pitch"));
        stage.frames(4);
        // The paths, the numbers and the input, each with its name.
        for name in [voice::VC_RVC_RUNTIME, voice::VC_RVC_MODEL, voice::VC_RVC_INDEX, voice::VC_RVC_PITCH, voice::VC_RVC_INDEX_RATE, voice::VC_RVC_PROTECT, voice::VC_RVC_FILTER_RADIUS, voice::VC_RVC_RMS_MIX_RATE] {
            assert!(stage.find(Role::TextInput, &name.to_string()).is_some(), "{language}: {name:?}");
        }
        // Start waits, and says for what: here the virtual microphone, as no route is ready.
        assert!(stage.node(Role::Button, &voice::INPUT_START.to_string()).is_disabled());
        // A converting state, as the core would say it.
        stage.app.rvc.set_for_test(
            serde_json::json!({ "observation_id": "3", "active": true, "mode": "converted", "conversion_verified": true, "output_route": "device", "settings": { "mode": "converted", "engine": "rvc" } }),
            Vec::new(),
        );
        stage.app.config.set("DIRECT_VOICE_SETTINGS", serde_json::json!({ "mode": "converted", "engine": "rvc" })).expect("saved");
        stage.frames(3);
        assert!(stage.says(&voice::VC_ACTIVE.to_string()), "{language}");
        assert!(stage.find(Role::Button, &voice_ui::SELECT_RVC.to_string()).is_none(), "RVC is chosen");
        // The worker shares the open fold with the pitch.
        assert!(stage.find(Role::Switch, &voice::VC_RVC_HIGHPASS.to_string()).is_some());
    }
}

#[test]
fn warning_text_uses_the_failed_state_color() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    stage.open_more();
    let warning = "The core refused this setting.";
    stage.app.vrchat.writes_mut().refuse_for_test("vrchat.notification_vrc_sfx", warning);
    stage.frames(3);
    let bounds = stage.nodes().into_iter().find_map(|(_, node)| {
        (node.label() == Some(warning) || node.value() == Some(warning)).then(|| node.bounds()).flatten()
    }).expect("the refusal has visible text");
    let color = stage.app.theme.palette.state_failed;
    let rgb = [color.r, color.g, color.b].map(|v| (v * 255.0).round() as u32);
    let shot = stage.target.snapshot();
    let ink = (bounds.y0 as usize..bounds.y1 as usize).any(|y| {
        (bounds.x0 as usize..bounds.x1 as usize).any(|x| {
            let pixel = shot.pixels[y * shot.width as usize + x];
            [16, 8, 0].into_iter().zip(rgb).all(|(shift, expected)| ((pixel >> shift) & 255u32).abs_diff(expected) <= 4)
        })
    });
    assert!(ink, "no failed-state text in {bounds:?}");
}

#[test]
fn the_advanced_page_fits_within_default_window_without_horizontal_overflow() {
    use segal_cpui::FontConfig;

    let font_set = FontConfig::default().to_cpui_font_set();
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::Builder::new().prefix(&"a".repeat(120)).tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.write(keys::USAGE_PRESETS, vec!["all".to_owned()]).expect("all uses");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        app.settings_frame_mut().open_page(PageId::AdvancedSettings);
        let mut target = Offscreen::with_fonts(870.0, 654.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let start = Instant::now();
        for i in 1..=4u64 {
            ctx.input.time = Some(start + Duration::from_millis(i * 16));
            let _ = ctx.frame(&mut target, &mut app);
        }
        let logger = astarot_i18n::keys::config_page::others::auto_export_message_logs::LABEL.to_string();
        let mut saw_logger = false;
        for (_, node) in ctx.accessibility().nodes {
            if matches!(node.role(), Role::Button | Role::TextInput | Role::ComboBox | Role::Switch) {
                let Some(b) = node.bounds() else { continue };
                if b.y1 > 0.0 && b.y0 < 654.0 {
                    saw_logger |= node.role() == Role::Switch && node.label() == Some(logger.as_str());
                    assert!(
                        b.x1 <= 870.5,
                        "{language}: {:?} {:?} overflows 870px window: {b:?}",
                        node.role(),
                        node.label()
                    );
                }
            }
        }
        assert!(saw_logger, "{language}: the log switch must be in the viewport");
        config.close();
    }
}

#[test]
fn the_advanced_page_selects_use_combobox_controls() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::on(PageId::AdvancedSettings);
    for label in ["Conversion block length", "Memory to leave for VRChat and the rest of the PC"] {
        assert!(stage.find(Role::ComboBox, label).is_some(), "missing ComboBox {label}");
    }
}

#[test]
fn cpui_wording_on_tts_ocr_saved_phrases_and_experimental_matches_cpui_reality() {
    use astarot_i18n::keys::cpui::settings as cpui_text;
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let tts = Stage::on(PageId::Tts);
        assert!(tts.says(&cpui_text::tts::DESCRIPTION.to_string()), "{language}: TTS page should show CPUI description");
        for stale in ["メイン画面で「テキスト読み上げ", "試聴する", "switch on the main screen", "Play sample"] {
            assert!(!tts.says(stale), "{language}: TTS page still mentions stale wording '{stale}'");
        }
        let ocr = Stage::on(PageId::Ocr);
        assert!(ocr.says(&cpui_text::ocr::SECTION_DESC.to_string()), "{language}: OCR page should show CPUI description");
        for stale in ["メインのメッセージログ", "メイン画面から「チャット読み取り", "main message log", "from the main screen"] {
            assert!(!ocr.says(stale), "{language}: OCR page still mentions stale wording '{stale}'");
        }
        let exp = Stage::on(PageId::ExperimentalFeatures);
        assert!(
            exp.says(&cpui_text::experimental_features::SAVED_PHRASES_DESC.to_string()),
            "{language}: Experimental page should show CPUI saved phrases description"
        );
        for stale in ["六芒星", "hexagram"] {
            assert!(!exp.says(stale), "{language}: Experimental page still mentions stale wording '{stale}'");
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.set("EXPERIMENTAL_FEATURES", serde_json::json!({ "saved_phrases": true })).expect("saved");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), segal_cpui::FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        app.settings_frame_mut().open_page(PageId::SavedPhrases);
        let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let start = Instant::now();
        for i in 1..=4u64 {
            ctx.input.time = Some(start + Duration::from_millis(i * 16));
            let _ = ctx.frame(&mut target, &mut app);
        }
        let texts: Vec<String> = ctx
            .accessibility()
            .nodes
            .into_iter()
            .flat_map(|(_, n)| [n.label().map(str::to_owned), n.value().map(str::to_owned), n.description().map(str::to_owned)])
            .flatten()
            .collect();
        let lead = cpui_text::saved_phrases::LEAD.to_string();
        let unsupported = cpui_text::hotkeys::UNSUPPORTED.to_string();
        assert!(texts.iter().any(|t| t.contains(&unsupported)), "{language}: missing hotkey warning");
        assert!(texts.iter().any(|t| t.contains(&lead)), "{language}: Saved phrases page should show CPUI lead");
        for stale in ["六芒星", "メイン画面から送るとき", "hexagram", "send from the main screen"] {
            assert!(!texts.iter().any(|t| t.contains(stale)), "{language}: Saved phrases page still mentions stale wording '{stale}'");
        }
        config.close();
    }
}

/// The switches, the mute, the translator and the message box are in the control panel. The screen
/// of 0.8.x that had them, the "main screen", is gone.
#[test]
fn no_settings_page_sends_the_user_to_the_main_screen_that_is_gone() {
    let mut said = Vec::new();
    for (language, gone) in [
        ("ja", ["メイン画面で", "メイン画面の", "入力欄はメイン"]),
        ("en", ["on the main screen", "the main screen's", "message box is in the main window"]),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        let more = astarot_i18n::keys::config_page::common::ADVANCED_SECTION.to_string();
        for page in PageId::all() {
            let mut stage = Stage::on(page);
            if stage.find(Role::Button, &more).is_some() {
                stage.click(Role::Button, &more);
            }
            said.extend(gone.into_iter().filter(|words| stage.says(words)).map(|words| (language, page, words)));
        }
    }
    assert!(said.is_empty(), "pages that name a screen that is gone: {said:?}");
}

#[test]
fn in_app_voicevox_shows_voices_credits_terms_restrictions_and_setup_only_when_offered() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Tts);

    // Without the VOICEVOX runtime in the catalog, the in-app setup section is omitted.
    stage.app.tts.runtimes_mut().set_for_test(&serde_json::json!({ "runtimes": [] }), &serde_json::json!({ "jobs": {}, "installed": {} }));
    stage.frames(2);
    assert!(!stage.says("VOICEVOX in the app"));

    // With the worker shipped (runtime catalog includes "voicevox"), the setup section appears
    // alongside its character-annotated voice pack cards.
    stage.app.tts.runtimes_mut().set_for_test(
        &serde_json::json!({
            "runtimes": [{
                "id": "voicevox",
                "name": "VOICEVOX CORE",
                "version": "0.17.1",
                "license": "MIT",
                "licenses": ["https://github.com/VOICEVOX/voicevox_core/blob/0.17.1/LICENSE"],
                "notice": "voicevox",
                "download_bytes": 30_000_000u64,
                "disk_bytes": 120_000_000u64,
                "destination": "vc_runtimes/voicevox"
            }]
        }),
        &serde_json::json!({ "jobs": {}, "installed": { "voicevox": "vc_runtimes/voicevox" } }),
    );
    stage.app.tts.downloads_mut().set_for_test(
        &serde_json::json!({
            "catalog_version": "v1",
            "models": [{
                "id": "voicevox-vvm-15",
                "name": "VOICEVOX 15.vvm",
                "target": "voicevox",
                "total_bytes": 67_000_000u64,
                "license": "VOICEVOX 音声モデル 利用規約",
                "restrictions": ["company_use_needs_permission", "no_audio_works"],
                "voices": [
                    { "name": "ずんだもん", "restrictions": [] },
                    { "name": "もち子さん", "restrictions": ["company_use_needs_permission", "no_audio_works"] }
                ]
            }]
        }),
        &serde_json::json!({ "jobs": {}, "downloaded": {} }),
    );
    stage.app.tts.set_engine_result_for_test(
        "voicevox_core",
        "",
        serde_json::json!({
            "engine": "voicevox_core",
            "connected": true,
            "version": "0.17.1",
            "error_code": null,
            "runtime_ready": true,
            "gpu_route": true,
            "voicevox": { "state": "stopped" },
            "voices": [
                {
                    "id": "10",
                    "speaker": "雨晴はう",
                    "style": "ノーマル",
                    "speaker_uuid": "3474ee95-c274-47f9-aa1a-8322163d96f1",
                    "credit": "VOICEVOX:雨晴はう",
                    "terms": "https://amehau.com/?page_id=225",
                    "restrictions": ["no_voice_conversion"]
                },
                {
                    "id": "23",
                    "speaker": "WhiteCUL",
                    "style": "ノーマル",
                    "speaker_uuid": "67d5d8da-acd7-4207-bb10-b5542d3a663b",
                    "credit": "VOICEVOX:WhiteCUL",
                    "terms": "https://web.archive.org/web/20250116120251/https://www.whitecul.com/guideline",
                    "restrictions": []
                }
            ]
        }),
    );
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["japanese_engine"] = serde_json::json!("voicevox_core");
        voice["engine_voice_id"] = serde_json::json!("10");
        voice["engine_voice_speaker"] = serde_json::json!("雨晴はう");
        voice["engine_voice_style"] = serde_json::json!("ノーマル");
        voice["conversion"] = serde_json::json!("on");
        voice
    });
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Engine that reads Japanese").value(), Some("VOICEVOX (in the app)"));
    assert_eq!(stage.node(Role::ComboBox, "Read on").value(), Some("GPU (DirectML)"));
    assert_eq!(stage.node(Role::ComboBox, "Voice").value(), Some("雨晴はう (ノーマル)"));
    assert!(stage.says("Ready (VOICEVOX CORE 0.17.1)"));
    assert!(stage.says("Credit: VOICEVOX:雨晴はう"));
    assert!(stage.says("雨晴はう's own terms forbid R18 use"));
    assert!(stage.says("\"Speak through voice conversion\" is on, but this voice plays as itself"));
    assert!(stage.says("VOICEVOX in the app"));
    assert!(stage.find(Role::Button, "Review download (VOICEVOX 15.vvm)").is_some());
    assert!(stage.find(Role::Button, "Grid").is_none());
    assert!(stage.says("Voices: ずんだもん, もち子さん"));
    assert!(stage.says("Voices whose terms limit their use: もち子さん"));
    assert!(stage.find(Role::TextInput, "Engine URL").is_none(), "in-app VOICEVOX has no external URL");

    stage.click(Role::Button, "雨晴はう's terms");
    assert_eq!(stage.app.urls.opened(), ["https://amehau.com/?page_id=225"]);

    // Archived terms link (WhiteCUL) names its archive copy date.
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["engine_voice_id"] = serde_json::json!("23");
        voice["engine_voice_speaker"] = serde_json::json!("WhiteCUL");
        voice["engine_voice_style"] = serde_json::json!("ノーマル");
        voice
    });
    stage.frames(2);
    assert!(stage.find(Role::Button, "WhiteCUL's terms (copy of 2025-01-16)").is_some());
}

#[test]
fn speechcpp_voice_uses_dropdown_when_bundled_server_lists_voices() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Tts);
    assert!(stage.find(Role::TextInput, "Multilingual voice name").is_some(), "text field while server is stopped");

    stage.app.tts.set_model_options_for_test(
        "multilingual",
        serde_json::json!({ "multilingual": { "state": "ready", "generation": 2, "base_url": "http://127.0.0.1:18081" } }),
        serde_json::json!({
            "role": "multilingual",
            "server": "bundled",
            "server_generation": 2,
            "base_url": "http://127.0.0.1:18081",
            "options": {
                "voices": [
                    { "name": "ono_anna", "language": "ja" },
                    { "name": "ryan", "language": "en" }
                ]
            }
        }),
    );
    stage.frames(2);
    assert!(stage.find(Role::TextInput, "Multilingual voice name").is_none());
    assert_eq!(stage.node(Role::ComboBox, "Multilingual voice name").value(), Some("ryan · en"));
}

#[test]
fn trailing_controls_align_to_the_right_edge() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::on(PageId::Device);
    let auto_switches: Vec<Rect> = stage
        .nodes()
        .into_iter()
        .map(|(_, node)| node)
        .filter(|node| node.role() == Role::Switch)
        .filter_map(|node| node.bounds())
        .map(|b| Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32))
        .collect();
    assert!(auto_switches.len() >= 2, "expected microphone and speaker auto-select switches");
    // Turn off speaker auto-select so the same settings group renders a full-width ComboBox +
    // trailing refresh button row, giving us the exact trailing edge of the control column.
    stage.app.config.write(keys::AUTO_SPEAKER_SELECT, false).unwrap();
    stage.frames(3);
    let nodes: Vec<_> = stage.nodes().into_iter().map(|(_, node)| node).collect();
    let combo = nodes
        .iter()
        .find(|node| node.role() == Role::ComboBox)
        .and_then(|node| node.bounds())
        .expect("expected speaker device ComboBox when auto-select is off");
    let control_column_right = nodes
        .iter()
        .filter(|node| node.role() == Role::Button)
        .filter_map(|node| node.bounds())
        .filter(|b| (b.y0 - combo.y0).abs() < 20.0 && b.x0 >= combo.x1 - 1.0)
        .map(|b| b.x1 as f32)
        .fold(combo.x1 as f32, f32::max);
    let max_right = auto_switches.iter().map(|r| r.x + r.w).fold(0.0_f32, f32::max);
    for rect in &auto_switches {
        let right = rect.x + rect.w;
        assert!((max_right - right).abs() <= 2.0, "switches should share the trailing edge: {rect:?} vs {max_right}");
        assert!(
            (control_column_right - right).abs() <= 4.0,
            "switch trailing edge {right} should match control column right edge {control_column_right} ({rect:?})"
        );
    }
}

#[test]
fn clicking_trailing_switch_label_toggles_once() {
    use cpui::{App, Context, Offscreen};
    let _language = astarot_i18n::testing::use_language("ja");
    struct SwitchHost {
        theme: SegalTheme,
        on: bool,
        changes: usize,
    }
    impl App for SwitchHost {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let theme = self.theme;
            ui.column().fill().p(16.0).bg(theme.palette.canvas).children(|ui| {
                let mut value = self.on;
                let resp = astarot_ui::setting_rows::labeled_trailing_switch(
                    ui,
                    &theme,
                    &mut value,
                    "自動選択",
                    segal_cpui::SwitchOptions { name: Some("自動選択"), ..Default::default() },
                );
                if resp.changed() {
                    self.on = value;
                    self.changes += 1;
                }
            });
        }
    }
    let theme = SegalTheme::default().with_reduced_motion(true);
    let mut host = SwitchHost { theme, on: false, changes: 0 };
    let mut ctx = Context::new(theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = Offscreen::new(500.0, 120.0, 1.0).unwrap();
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut host);
    }
    let label_bounds = ctx
        .accessibility()
        .nodes
        .into_iter()
        .find_map(|(_, n)| (n.role() == Role::Label && n.value() == Some("自動選択")).then(|| n.bounds()).flatten())
        .expect("label bounds");
    let cx = ((label_bounds.x0 + label_bounds.x1) / 2.0) as f32;
    let cy = ((label_bounds.y0 + label_bounds.y1) / 2.0) as f32;
    ctx.input.pointer = Some((cx, cy));
    let _ = ctx.frame(&mut target, &mut host);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(&mut target, &mut host);
    (ctx.input.released, ctx.input.down) = (true, false);
    let _ = ctx.frame(&mut target, &mut host);
    ctx.input.pointer = None;
    let _ = ctx.frame(&mut target, &mut host);
    assert!(host.on, "clicking the label must toggle the switch on");
    assert_eq!(host.changes, 1, "clicking the label must toggle exactly once");
}

#[test]
fn info_icons_stay_adjacent_to_page_headings_and_preview_title() {
    let _language = astarot_i18n::testing::use_language("en");

    // 1. Page heading info icons on Translation and Transcription stay right beside the title.
    for page in [PageId::Translation, PageId::Transcription] {
        let stage = Stage::on(page);
        let label = page.label().to_string();
        let heading = stage.node(Role::Heading, &label).bounds().expect("heading bounds");
        let info = stage.node(Role::Button, &label).bounds().expect("info icon bounds");
        let gap = info.x0 - heading.x1;
        assert!(
            (-1.0..=24.0).contains(&gap) && (info.y0 - heading.y0).abs() <= 20.0,
            "{label}: info icon must sit beside heading (heading={heading:?}, info={info:?}, gap={gap})"
        );
    }

    // 2. VRChat message format Preview legend toggle sits beside the Preview label.
    let mut stage = Stage::on(PageId::Vrchat);
    stage.open_more();
    let preview_title = astarot_i18n::keys::config_page::others::message_format_common::example_view::TITLE.to_string();
    let preview_legend = astarot_i18n::keys::config_page::others::message_format_common::example_view::LEGEND.to_string();
    let tree = stage.ctx.accessibility();
    let title = tree
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Label && n.value() == Some(preview_title.as_str())).then(|| n.bounds()).flatten())
        .expect("Preview label bounds");
    let toggle = stage.node(Role::Button, &preview_legend).bounds().expect("Preview legend toggle bounds");
    let gap = toggle.x0 - title.x1;
    assert!(
        (-1.0..=24.0).contains(&gap) && (toggle.y0 - title.y0).abs() <= 20.0,
        "Preview legend toggle must sit beside Preview title (title={title:?}, toggle={toggle:?}, gap={gap})"
    );
}
