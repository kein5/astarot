//! The frame of the settings, drawn off screen: the menu of the pages, the search, the uses,
//! the folds, the keyboard, and the layout at the window's sizes and the UI's scales.
//!
//! The frame is hosted here by a small app with made-up page content, as any window would host
//! it. `SettingsApp` hosting it with the real settings is covered in `ime_and_config.rs`.
//!
//! `ASTAROT_CPUI_FRAME_SHOTS_DIR=<folder>` makes `the_frame_is_drawn_for_a_look` write PNG
//! pictures of the frame there, drawn with the packaged Noto Sans JP alone.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment as CoreEnvironment, Platform as CorePlatform, keys};
use astarot_i18n::Key as I18nKey;
use astarot_platform::{Platform, UpdateChannel, UpdateCheckResult, UpdateMode, UpdateService};
use astarot_ui::SettingsApp;
use astarot_ui::setting_rows::land;
use astarot_ui::settings_frame::usage::{self, Purpose};
use astarot_ui::settings_frame::{
    FrameContext, MENU, MenuNews, PAGES, PageGroup, PageId, PageUi, SETTINGS, SettingsFrame, is_narrow, sections,
};
use cpui::accesskit::{AriaCurrent, Node, NodeId, Role};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};
use serde_json::{Value, json};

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

/// The sections this host does not draw: the voice route and the virtual microphone, as
/// `SettingsApp` leaves them out without a core, and every section of the pages whose settings
/// came after these tests of the frame were written. The search then finds what these tests
/// name, however many settings the other pages get.
fn absent_sections() -> Vec<&'static str> {
    const KNOWN_PAGES: [PageId; 5] = [PageId::Translation, PageId::Transcription, PageId::Tts, PageId::Appearance, PageId::AdvancedSettings];
    let mut absent = vec![sections::VOICE_ROUTE, sections::VIRTUAL_MIC];
    for entry in astarot_ui::settings_frame::SETTINGS {
        // The advanced page's own rows came later too: their sections are all named dvanced_….
        let later = !KNOWN_PAGES.contains(&entry.page) || entry.section.starts_with("advanced_") || entry.section.starts_with("appearance_") || entry.section.starts_with("translation_") || entry.section.starts_with("transcription_") || entry.section.starts_with("tts_");
        if later && !absent.contains(&entry.section) {
            absent.push(entry.section);
        }
    }
    absent
}

/// Picks "Everything" and turns Talk AI and saved phrases on, so the menu has every page.
fn show_every_page(config: &Config) {
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    config.write_json(keys::EXPERIMENTAL_FEATURES, json!({ "saved_phrases": true, "talk_ai_conversation": true })).expect("features");
}

const FIELD: &str = "made-up field";
const ADVANCED_SWITCH: &str = "made-up advanced switch";
const DISPLAY_BUTTON: &str = "made-up display button";
const EXTRA_FOLD: &str = "made-up fold";
const EXTRA_TEXT: &str = "made-up folded text";
/// The button that opens the menu of a narrow frame, in Japanese.
const MENU_BUTTON: &str = "設定のページ";
/// The mute beside a page's name, in Japanese.
const MUTE: &str = "ASTAROTの音声出力をミュート";

/// Hosts the frame as a window would, with made-up content on two pages.
struct Host {
    frame: SettingsFrame,
    config: Arc<Config>,
    theme: SegalTheme,
    /// The whole frame in one scroll area, as a window too low for it has it.
    in_scroll: bool,
    /// The display button says that it sets the font, so a result leads to it and not to the
    /// head of its section.
    targets_the_control: bool,
    /// The display button takes no press yet, as a row whose value is still being read.
    held: bool,
    /// The lines between the head of the display button's section and the button.
    lines_above: usize,
    field: String,
    advanced_switch: bool,
    /// The pages the frame asked to be drawn, in order, one entry per change.
    drawn: Vec<PageId>,
    absent_sections: Vec<&'static str>,
}

impl Host {
    fn page(&mut self, ui: &mut Ui<'_>, page: &mut PageUi<'_>) {
        if self.drawn.last() != Some(&page.id()) {
            self.drawn.push(page.id());
        }
        match page.id() {
            PageId::Translation => {
                page.section(ui, sections::TRANSLATION, |ui, page| {
                    let field = ui.text_input(&mut self.field).w_fill().aria_label(FIELD).response();
                    page.tab_stop(&field);
                });
                page.advanced(ui, |ui, _| {
                    ui.switch(&mut self.advanced_switch, ADVANCED_SWITCH);
                });
            }
            PageId::Appearance => {
                // Taller than the window, so the page scrolls.
                for line in 0..30 {
                    ui.text(format_args!("line {line}"));
                }
                page.section(ui, sections::DISPLAY, |ui, page| {
                    for line in 0..self.lines_above {
                        ui.text(format_args!("line {line} of the section"));
                    }
                    page.row(ui, "display.font", 0.0, |ui, page| {
                        let button = ui.button(DISPLAY_BUTTON).disabled(self.held).response();
                        if self.targets_the_control {
                            land(ui, page, "display.font", &button, self.held);
                        }
                    });
                });
                page.fold(ui, "extra", EXTRA_FOLD, |ui, _| {
                    ui.text(EXTRA_TEXT);
                });
            }
            PageId::ExperimentalFeatures => page.section(ui, sections::EXPERIMENTAL_FEATURES, |ui, _| {
                ui.text("Talk AI");
            }),
            _ => page.pending(ui),
        }
    }
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let config = Arc::clone(&self.config);
        let absent_sections = self.absent_sections.clone();
        let cx = FrameContext {
            theme: &theme,
            config: &config,
            core: None,
            width: width - 24.0,
            in_scroll: self.in_scroll,
            absent_sections: &absent_sections,
            kept_pages: &[],
        };
        let mut frame = std::mem::take(&mut self.frame);
        let in_scroll = self.in_scroll;
        let mut content = |ui: &mut Ui<'_>| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| self.page(ui, page));
        };
        if in_scroll {
            let (_, area) = ui.scroll().fill().p(12.0).bg(theme.palette.canvas).children_with_response(&mut content);
            frame.end_host_scroll(ui, &area);
        } else {
            ui.column().fill().p(12.0).bg(theme.palette.canvas).children(&mut content);
        }
        self.frame = frame;
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
    _dir: tempfile::TempDir,
}

impl Stage {
    /// The frame in a window of the default size, without motion, with every page in the menu.
    fn new() -> Self {
        Self::with(SegalTheme::lilac().with_reduced_motion(true), 870.0, 654.0, false)
    }

    fn with(theme: SegalTheme, width: f32, height: f32, in_scroll: bool) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        show_every_page(&config);
        let target = Offscreen::new(width, height, 1.0).expect("offscreen");
        Self::on(target, theme, config, dir, in_scroll)
    }

    fn on(target: Offscreen, theme: SegalTheme, config: Arc<Config>, dir: tempfile::TempDir, in_scroll: bool) -> Self {
        let app = Host {
            frame: SettingsFrame::new(),
            config,
            theme,
            in_scroll,
            targets_the_control: false,
            held: false,
            lines_above: 0,
            field: String::new(),
            advanced_switch: false,
            drawn: Vec::new(),
            absent_sections: absent_sections(),
        };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0, _dir: dir };
        stage.frames(3);
        stage
    }

    /// Draws `count` frames, 16 ms apart.
    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.app);
        }
    }

    /// Lets `ms` pass, then draws.
    fn wait(&mut self, ms: u64) {
        self.ms += ms;
        self.frames(2);
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    fn shift_tab(&mut self) {
        self.ctx.input.shift = true;
        self.ctx.input.keys.push(Key::Tab);
        self.frames(1);
        self.ctx.input.shift = false;
        self.frames(2);
    }

    fn type_text(&mut self, text: &str) {
        self.ctx.input.text.push_str(text);
        self.frames(3);
    }

    fn move_to(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frames(3);
    }

    /// Presses and releases at a point, leaving the pointer there.
    fn press_at(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.frames(2);
    }

    /// Presses and releases in the middle of a widget, then takes the pointer away.
    fn click(&mut self, role: Role, label: &str) {
        let r = self.rect(role, label);
        self.press_at(r.x + r.w / 2.0, r.y + r.h / 2.0);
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

    fn rect(&self, role: Role, label: &str) -> Rect {
        rect_of(&self.node(role, label))
    }

    /// The names of the widgets of a role, in the order they are declared.
    fn labels(&self, role: Role) -> Vec<String> {
        self.nodes()
            .into_iter()
            .filter(|(_, n)| n.role() == role)
            .map(|(_, n)| n.label().unwrap_or_default().to_owned())
            .collect()
    }

    /// Every text of the screen.
    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    /// The role and the name of the widget that has the keyboard.
    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    fn is_focused(&self, role: Role, label: &str) -> bool {
        self.focused().is_some_and(|(r, l)| r == role && l == label)
    }

    /// Presses Tab until the widget has the keyboard.
    fn tab_to(&mut self, role: Role, label: &str) {
        for _ in 0..60 {
            if self.is_focused(role, label) {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never reached {role:?} {label}: {:?}", self.focused());
    }

    /// The frame in a window high enough for the whole menu, so a press reaches any of its rows.
    fn tall() -> Self {
        Self::with(SegalTheme::lilac().with_reduced_motion(true), 870.0, 1500.0, false)
    }

    /// Opens a page without the menu.
    fn open(&mut self, page: PageId) {
        self.app.frame.open_page(page);
        self.frames(3);
    }

    fn frame(&self) -> &SettingsFrame {
        &self.app.frame
    }

    fn window(&self) -> (f32, f32) {
        let shot = self.target.snapshot();
        (shot.width as f32, shot.height as f32)
    }
}

fn rect_of(node: &Node) -> Rect {
    let b = node.bounds().expect("bounds");
    Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32)
}

fn label(page: PageId) -> String {
    page.label().to_string()
}

const VISIBLE_PAGES: usize = 18;

/// Every page, in the order of the menu.
fn menu_pages() -> impl Iterator<Item = PageId> {
    MENU.into_iter().flat_map(|(_, pages)| pages.iter().copied())
}

/// The page the settings open on.
const FIRST_PAGE: PageId = PageId::Appearance;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).expect("repository root").to_path_buf()
}

// ---- The pages and the menu ----

#[test]
fn every_page_is_reached_from_the_menu_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::tall();
        // The menu is a navigation landmark, and has every page of the catalog in its own order.
        let menu = astarot_i18n::keys::config_page::SIDE_MENU_LABEL.to_string();
        assert!(stage.find(Role::Navigation, &menu).is_some(), "{language}: the menu is named {menu}");
        let visible: Vec<PageId> = menu_pages().filter(|page| !page.spec().hidden).collect();
        let all: Vec<String> = visible.iter().copied().map(label).collect();
        assert_eq!(stage.labels(Role::Link), all, "{language}");
        assert_eq!(all.len(), VISIBLE_PAGES);
        assert!(stage.find(Role::Link, &label(PageId::TalkAi)).is_some());
        // Its groups carry their names, in their order.
        for (group, pages) in MENU {
            let name = group.label().to_string();
            let node = stage.node(Role::Group, &name);
            // The group's name and its visible pages.
            let count = pages.iter().filter(|page| !page.spec().hidden).count();
            assert_eq!(node.children().len(), 1 + count, "{language}: {name}");
        }

        // The settings open on the first page of the menu.
        assert_eq!(stage.frame().page(), visible[0]);
        assert_eq!(visible[0], FIRST_PAGE);
        for page in visible.into_iter().rev() {
            let name = label(page);
            stage.click(Role::Link, &name);
            assert_eq!(stage.frame().page(), page, "{language}: {name}");
            assert_eq!(stage.node(Role::Link, &name).aria_current(), Some(AriaCurrent::Page), "{language}: {name}");
            let current: Vec<String> = stage
                .nodes()
                .into_iter()
                .filter(|(_, n)| n.role() == Role::Link && n.aria_current().is_some())
                .map(|(_, n)| n.label().unwrap_or_default().to_owned())
                .collect();
            assert_eq!(current, [name.clone()], "{language}: one page is the current one");
            // The page is headed by its own name, the bracket included.
            assert!(stage.find(Role::Heading, &name).is_some(), "{language}: the heading of {name}");
            assert_eq!(stage.app.drawn.last(), Some(&page), "{language}: the host draws {name}");
        }
    }
}

#[test]
fn a_page_without_content_says_that_its_settings_are_not_ready() {
    for (language, words) in [("ja", "このページの設定は、まだ用意できていません。"), ("en", "The settings of this page are not ready yet.")] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::tall();
        stage.open(PageId::Translation);
        // The translation page has content: nothing is said there.
        assert!(!stage.says(words), "{language}");
        assert!(stage.find(Role::TextInput, FIELD).is_some());
        stage.click(Role::Link, &label(PageId::Vrchat));
        assert!(stage.says(words), "{language}: {words}");
        assert!(stage.find(Role::TextInput, FIELD).is_none(), "the page before is gone");
    }
}

#[test]
fn a_feature_shows_its_name_without_the_bracket_and_keeps_the_whole_as_its_name() {
    let _language = astarot_i18n::testing::use_language("ja");
    // AccessKit reports only the visible part of a row. Show all rows at once.
    let stage = Stage::tall();
    // The accessible name is the whole label, with the short name in its bracket; the row shows
    // the name before the bracket (`split_feature_label`).
    assert!(stage.find(Role::Link, "テキスト読み上げ（TTS）").is_some());
    assert!(stage.find(Role::Link, "テキスト読み上げ").is_none());
    // Every visible row of the menu is one height.
    let heights: Vec<f32> = PageId::all()
        .filter(|page| !page.spec().hidden)
        .map(|page| stage.rect(Role::Link, &label(page)).h)
        .collect();
    assert!(heights[0] > 0. && heights.windows(2).all(|pair| pair[0] == pair[1]), "{heights:?}");
}

fn settings_contract() -> Value {
    serde_json::from_str(include_str!("../../../tests/contracts/ui.json")).unwrap()
}

#[test]
fn the_pages_keep_their_order_groups_and_visibility() {
    let contract = settings_contract();
    assert_eq!(contract["groups"], json!(PageGroup::ALL.map(|group| group.id())));
    let pages: Vec<_> = PAGES.iter().map(|page| {
        json!([page.id.id(), page.group.id(), page.always, page.tucked, page.feature])
    }).collect();
    assert_eq!(contract["pages"], json!(pages));
}

#[test]
fn the_pages_of_each_use_match_the_saved_presets() {
    let contract = settings_contract();
    let mut found = Vec::new();
    for purpose in Purpose::ALL {
        found.push(purpose.id());
        let pages: Vec<_> = purpose.pages().iter().map(|page| page.id().to_owned()).collect();
        assert_eq!(contract["presets"][purpose.id()], json!(pages), "{}", purpose.id());
        if purpose == Purpose::All {
            assert_eq!(purpose.pages(), PageId::all().collect::<Vec<_>>());
        }
    }
    // The ids are the ones the core saves, in the same order.
    assert_eq!(found, astarot_core::config::schema::USAGE_PRESET_IDS);
    assert_eq!(usage::Environment::ALL.map(|environment| environment.id()), astarot_core::config::schema::USAGE_ENVIRONMENT_IDS);
}

// ---- The search ----

#[test]
fn speech_search_groups_the_first_eight_results_in_the_default_panel() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new();
    stage.app.absent_sections.clear();
    stage.click(Role::TextInput, "設定を検索");
    stage.type_text("音声");
    let panel = stage.rect(Role::ListBox, "一致する設定");
    let rows = stage.ctx.accessibility().nodes.into_iter()
        .filter(|(_, n)| n.role() == Role::ListBoxOption)
        .filter_map(|(_, n)| n.bounds()).collect::<Vec<_>>();
    assert!(rows.iter().filter(|b| b.y0 >= panel.y as f64 && b.y1 <= (panel.y + panel.h) as f64 + 0.5).count() >= 8, "{panel:?} {rows:?}");
    assert!(stage.says("マイク") && stage.says("スピーカー"));
}

#[test]
fn the_search_narrows_the_settings_and_a_result_opens_its_page() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new();
    let search = "設定を検索";
    // The field stands in a search landmark and is named.
    assert!(stage.find(Role::Search, search).is_some());
    stage.click(Role::TextInput, search);
    assert!(stage.is_focused(Role::TextInput, search));
    assert!(stage.find(Role::ListBox, "一致する設定").is_none(), "nothing is listed for an empty field");

    stage.type_text("フォント");
    assert_eq!(stage.labels(Role::ListBoxOption), ["使用フォント"]);
    // The result names its page.
    assert!(stage.says("デザイン"));

    // Words that are in no setting: the list gives way to a line that says so.
    stage.key(Key::Backspace);
    stage.type_text("ないことば");
    assert!(stage.find(Role::ListBox, "一致する設定").is_none());
    assert!(stage.find(Role::Status, "一致する設定が見つかりませんでした").is_some());

    // Several results: Down and Up move through them and wrap, Enter opens the marked one.
    for _ in 0..8 {
        stage.key(Key::Backspace);
    }
    assert_eq!(stage.frame().query(), "");
    stage.type_text("文字");
    // The results come in the order of the menu's pages: the two of the display are the last.
    let results = stage.labels(Role::ListBoxOption);
    assert_eq!(results[results.len().saturating_sub(2)..], ["使用フォント", "UIサイズ"], "{results:?}");
    for _ in 0..=results.len() {
        stage.key(Key::Down);
    }
    stage.key(Key::Up);
    // One Down more than there are results wrapped to the first; Up wrapped to the last,
    // announced via Status.
    assert!(stage.find(Role::Status, "UIサイズ").is_some());
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), PageId::Appearance);
    assert_eq!(stage.frame().revealed_setting().map(|entry| entry.id), Some("display.scaling"));
    // The field is emptied and the list is gone.
    assert_eq!(stage.frame().query(), "");
    assert!(stage.find(Role::ListBox, "一致する設定").is_none());
    // The keyboard is at the head of the setting's section, which reads the setting's name, and
    // the next Tab reaches the section's first control.
    assert!(stage.is_focused(Role::Group, "UIサイズ"), "{:?}", stage.focused());
    // The section is in view, though the page is taller than the window.
    let button = stage.rect(Role::Button, DISPLAY_BUTTON);
    let (_, height) = stage.window();
    assert!(button.y >= 0.0 && button.y + button.h <= height, "{button:?}");
    stage.key(Key::Tab);
    assert!(stage.is_focused(Role::Button, DISPLAY_BUTTON), "{:?}", stage.focused());
    // The place the keyboard landed on is gone once it has left, and the mark after a moment.
    stage.frames(2);
    assert!(stage.find(Role::Group, "UIサイズ").is_none());
    stage.wait(3000);
    assert!(stage.frame().revealed_setting().is_none());
}

#[test]
fn enter_opens_the_first_result_and_a_press_opens_the_one_pressed() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    let search = "Search settings";
    stage.click(Role::TextInput, search);
    stage.type_text("text");
    assert_eq!(stage.labels(Role::ListBoxOption), ["Font family", "UI size"]);
    stage.key(Key::Enter);
    assert_eq!(stage.frame().revealed_setting().map(|entry| entry.id), Some("display.font"), "none marked: the first");
    assert_eq!(stage.frame().page(), PageId::Appearance);

    // From another page, by the pointer.
    stage.click(Role::Link, &label(PageId::Translation));
    stage.click(Role::TextInput, search);
    stage.type_text("text");
    let option = stage.rect(Role::ListBoxOption, "UI size");
    stage.press_at(option.x + option.w / 2.0, option.y + option.h / 2.0);
    assert_eq!(stage.frame().revealed_setting().map(|entry| entry.id), Some("display.scaling"));
    assert_eq!(stage.frame().page(), PageId::Appearance);
    assert_eq!(stage.frame().query(), "");
}

#[test]
fn a_result_leads_to_the_control_that_names_its_setting() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    stage.app.targets_the_control = true;
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("font");
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), PageId::Appearance);
    // The control took the keyboard itself: no landing place is left before its section.
    assert!(stage.is_focused(Role::Button, DISPLAY_BUTTON), "{:?}", stage.focused());
    assert!(stage.find(Role::Group, "Font family").is_none());
    // The same from outside the search, as a row that names another page's setting opens it.
    stage.click(Role::Link, &label(PageId::Translation));
    assert!(stage.app.frame.open_setting("display.font"));
    stage.frames(3);
    assert_eq!(stage.frame().page(), PageId::Appearance);
    assert!(stage.is_focused(Role::Button, DISPLAY_BUTTON), "{:?}", stage.focused());
    assert!(!stage.app.frame.open_setting("no.such.setting"));
    // Once the previous reveal expires, an absent section is rejected and leaves no stuck reveal.
    stage.wait(3000);
    assert!(stage.frame().revealed_setting().is_none());
    let before = stage.frame().page();
    assert!(!stage.app.frame.open_setting("voice_route.microphone"));
    assert_eq!(stage.frame().page(), before);
    assert!(stage.frame().revealed_setting().is_none());
}

/// A row takes no keyboard while its value is read, or while another setting rules it out. The
/// result still shows it, however far it is from the head of its section.
#[test]
fn a_result_shows_a_row_that_cannot_be_changed_yet_and_gives_it_the_keyboard_once_it_can() {
    let _language = astarot_i18n::testing::use_language("en");
    for moved_on in [false, true] {
        let mut stage = Stage::new();
        (stage.app.targets_the_control, stage.app.held, stage.app.lines_above) = (true, true, 60);
        assert!(stage.app.frame.open_setting("display.font"));
        stage.frames(4);
        assert!(stage.is_focused(Role::Group, "Font family"), "a place that says the setting's name: {:?}", stage.focused());
        let page = stage.frame().layout().page;
        for shown in [stage.rect(Role::Button, DISPLAY_BUTTON), stage.rect(Role::Group, "Font family")] {
            assert!(shown.y >= page.y && shown.y + shown.h <= page.y + page.h, "{shown:?} in {page:?}");
        }
        if moved_on {
            stage.key(Key::Tab);
            assert!(stage.is_focused(Role::Button, EXTRA_FOLD), "Tab goes on from the row: {:?}", stage.focused());
        }
        let before = stage.focused();
        stage.app.held = false;
        stage.frames(3);
        if moved_on {
            assert_eq!(stage.focused(), before, "the keyboard stays where the user took it");
        } else {
            assert!(stage.is_focused(Role::Button, DISPLAY_BUTTON), "{:?}", stage.focused());
        }
    }
}

#[test]
fn escape_puts_the_results_away_and_stays_in_the_field() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    let search = "Search settings";
    stage.click(Role::TextInput, search);
    stage.type_text("text");
    assert_eq!(stage.labels(Role::ListBoxOption).len(), 2);
    stage.key(Key::Escape);
    assert!(stage.labels(Role::ListBoxOption).is_empty(), "the results are away");
    assert!(stage.is_focused(Role::TextInput, search), "{:?}", stage.focused());
    assert_eq!(stage.frame().query(), "text", "the words stay");
    assert_eq!(stage.frame().page(), FIRST_PAGE);
    // Typing brings the results back.
    stage.type_text(" on");
    assert_eq!(stage.labels(Role::ListBoxOption), ["Font family"]);
    // Leaving the field by Tab puts them away too.
    stage.key(Key::Tab);
    assert!(stage.labels(Role::ListBoxOption).is_empty());
    assert!(!stage.is_focused(Role::TextInput, search));
}

#[test]
fn a_section_the_host_does_not_draw_is_not_found() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    stage.click(Role::TextInput, "Search settings");
    // The host of this test leaves the voice route out, as `SettingsApp` does without a core.
    stage.type_text("microphone device");
    assert!(stage.labels(Role::ListBoxOption).is_empty());
    assert!(stage.find(Role::Status, "No matching settings found").is_some());
}

// ---- The uses ----

#[test]
fn the_uses_choose_the_pages_of_the_menu_and_change_no_other_setting() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::tall();
    stage.open(PageId::Translation);
    let config = Arc::clone(&stage.app.config);
    let uses = "Used for: VR and desktop · Everything. Choose the features the main page and this menu show";
    assert_eq!(stage.labels(Role::Link).len(), VISIBLE_PAGES);
    assert!(stage.find(Role::CheckBox, "Translation").is_none(), "the lists are closed at first");
    assert!(stage.find(Role::Button, uses).is_none(), "the name must not promise to filter the panel");
    let uses = "Used for: VR and desktop · Everything. Choose which settings to show";
    let others = |config: &Config| -> Vec<(String, Value)> {
        config.values().into_iter().filter(|(key, _)| key != "USAGE_PRESETS" && key != "USAGE_ENVIRONMENT").collect()
    };
    let before = others(&config);

    stage.click(Role::Button, uses);
    assert!(stage.find(Role::RadioGroup, "Where").is_some());
    assert!(stage.find(Role::Group, "What for").is_some());
    assert_eq!(stage.labels(Role::RadioButton), ["VR", "Desktop", "VR and desktop"]);
    assert_eq!(
        stage.labels(Role::CheckBox),
        ["Translation", "Silent (text and TTS)", "Voice changer (RVC)", "Captions and reading support", "Everything"]
    );
    // "Everything" is the only use picked: it cannot be unpicked.
    assert!(stage.node(Role::CheckBox, "Everything").is_disabled());

    // Press the words beside the checkbox. A specific use replaces "Everything".
    let check = stage.rect(Role::CheckBox, "Voice changer (RVC)");
    stage.press_at(check.x + check.w + 18.0, check.y + check.h / 2.0);
    assert_eq!(config.read(keys::USAGE_PRESETS), ["voice_changer"]);
    let pages = |stage: &Stage| -> Vec<String> { stage.labels(Role::Link) };
    let expected = |ids: &[PageId]| -> Vec<String> {
        menu_pages().filter(|page| *page == PageId::TalkAi || ids.contains(page)).map(label).collect()
    };
    use PageId::{AboutVrct, AdvancedSettings, Appearance, Device, ExperimentalFeatures, Hotkeys, Plugins, Resources, Rvc, SavedPhrases, Translation, Updater};
    // The page open now stays in the menu, though the use does not show it. So does
    // Experimental, which holds a feature the user turned on (the saved phrases).
    assert_eq!(
        pages(&stage),
        expected(&[Translation, SavedPhrases, Rvc, Device, Appearance, Hotkeys, Updater, Resources, Plugins, ExperimentalFeatures, AboutVrct])
    );
    stage.click(Role::Link, &label(Rvc));
    let without_more = expected(&[SavedPhrases, Rvc, Device, Appearance, Hotkeys, Updater, Resources, Plugins, ExperimentalFeatures, AboutVrct]);
    assert_eq!(pages(&stage), without_more);
    // The group's name, the devices and the voice changer are left in this group.
    assert_eq!(stage.node(Role::Group, "Voice and reading").children().len(), 3);

    // Advanced waits behind "More pages", which shows it in its group.
    let more = "More pages (1)";
    stage.click(Role::Button, more);
    assert!(stage.frame().shows_more_pages());
    assert_eq!(
        pages(&stage),
        expected(&[SavedPhrases, Rvc, Device, Appearance, Hotkeys, Updater, Resources, Plugins, AdvancedSettings, ExperimentalFeatures, AboutVrct])
    );
    stage.click(Role::Button, "Hide more pages");
    assert_eq!(pages(&stage), without_more);

    // Several uses: what any of them shows.
    stage.click(Role::CheckBox, "Translation");
    assert_eq!(config.read(keys::USAGE_PRESETS), ["translation", "voice_changer"]);
    assert!(pages(&stage).contains(&label(Translation)));
    // Where the app is used is saved too, and chooses no page of the menu.
    let shown = pages(&stage);
    stage.click(Role::RadioButton, "Desktop");
    assert_eq!(config.read(keys::USAGE_ENVIRONMENT), "desktop");
    assert_eq!(pages(&stage), shown);
    assert!(stage.find(Role::Button, "Used for: Desktop · Translation, Voice changer (RVC). Choose which settings to show").is_some());

    // "Everything" clears the specific uses and shows every available page again.
    stage.click(Role::CheckBox, "Everything");
    assert_eq!(config.read(keys::USAGE_PRESETS), ["all"]);
    assert_eq!(pages(&stage).len(), VISIBLE_PAGES);
    assert!(stage.find(Role::Button, more).is_none(), "nothing waits behind it");

    // Picking a use changed what is shown and nothing else.
    assert_eq!(others(&config), before);
}

#[test]
fn a_page_with_a_setting_the_user_changed_stays_in_the_menu() {
    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    config.write(keys::USAGE_PRESETS, vec!["voice_changer".to_string()]).expect("uses");
    config.write(keys::OSC_PORT, 9100).expect("port");
    let target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    let mut stage = Stage::on(target, SegalTheme::lilac().with_reduced_motion(true), config, dir, false);
    let pages = stage.labels(Role::Link);
    // VRChat's port was changed on Advanced: the page stays, and one page waits behind "More pages".
    assert!(pages.contains(&label(PageId::AdvancedSettings)), "{pages:?}");
    assert!(!pages.contains(&label(PageId::ExperimentalFeatures)));
    assert!(stage.find(Role::Button, "More pages (1)").is_some());
    // The saved phrases' page exists only while their feature is on.
    assert!(!pages.contains(&label(PageId::SavedPhrases)));
    stage.app.frame.open_page(PageId::SavedPhrases);
    stage.frames(3);
    assert_eq!(stage.frame().page(), PageId::ExperimentalFeatures, "the page with the feature's switch opens instead");
}

// ---- The folds ----

#[test]
fn the_folds_open_and_close_and_keep_their_state() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::tall();
    stage.open(PageId::Translation);
    let more = "詳細設定";
    // Closed at first: its content is not on the page.
    assert_eq!(stage.node(Role::Button, more).is_expanded(), Some(false));
    assert!(stage.find(Role::Switch, ADVANCED_SWITCH).is_none());
    stage.click(Role::Button, more);
    assert_eq!(stage.node(Role::Button, more).is_expanded(), Some(true));
    assert!(stage.find(Role::Switch, ADVANCED_SWITCH).is_some());
    assert!(stage.frame().is_advanced_open(PageId::Translation));

    // The keyboard opens and closes a fold as a press does.
    stage.click(Role::Link, &label(PageId::Appearance));
    assert!(stage.find(Role::Button, more).is_none(), "this page keeps nothing for later");
    stage.tab_to(Role::Button, EXTRA_FOLD);
    assert_eq!(stage.node(Role::Button, EXTRA_FOLD).is_expanded(), Some(false));
    stage.key(Key::Enter);
    assert_eq!(stage.node(Role::Button, EXTRA_FOLD).is_expanded(), Some(true));
    assert!(stage.says(EXTRA_TEXT));
    stage.key(Key::Space);
    assert_eq!(stage.node(Role::Button, EXTRA_FOLD).is_expanded(), Some(false));
    assert!(!stage.says(EXTRA_TEXT));
    stage.key(Key::Space);
    assert!(stage.frame().is_fold_open(PageId::Appearance, "extra"));

    // Each page keeps its folds while another page is open.
    stage.click(Role::Link, &label(PageId::Translation));
    assert_eq!(stage.node(Role::Button, more).is_expanded(), Some(true));
    assert!(stage.find(Role::Switch, ADVANCED_SWITCH).is_some());
    stage.click(Role::Button, more);
    assert!(!stage.frame().is_advanced_open(PageId::Translation));
    stage.click(Role::Link, &label(PageId::Appearance));
    assert_eq!(stage.node(Role::Button, EXTRA_FOLD).is_expanded(), Some(true));
    stage.click(Role::Link, &label(PageId::Translation));
    assert_eq!(stage.node(Role::Button, more).is_expanded(), Some(false));
}

#[test]
fn the_open_settings_row_uses_the_selected_color() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut theme = SegalTheme::lilac().with_reduced_motion(true);
    // A distinct color keeps this independent of the contrast of any particular preset.
    theme.palette.selected = cpui::Color::hex(0x00ff00);
    let mut stage = Stage::with(theme, 1100., 1000., false);
    stage.wait(500);
    let page = stage.frame().page();
    let row = stage.rect(Role::Link, &label(page));
    let picture = stage.target.snapshot();
    let y = (row.y + row.h / 2.) as usize;
    let pixel = picture.pixels[y * picture.width as usize + row.x as usize + 5];
    assert_eq!(pixel & 0xffffff, 0x00ff00);
}

#[test]
fn pointer_selection_does_not_flash_a_keyboard_highlight() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::with(SegalTheme::lilac(), 1100., 1000., false);
    stage.wait(500);
    let page = PageId::ExperimentalFeatures;
    let row = stage.rect(Role::Link, &label(page));
    stage.press_at(row.x + row.w / 2., row.y + row.h / 2.);
    assert_eq!(stage.frame().page(), page);
    let shot = |stage: &Stage, name: &str| {
        let picture = stage.target.snapshot();
        if let Some(folder) = std::env::var_os("ASTAROT_CPUI_FRAME_SHOTS_DIR") {
            let file = std::path::PathBuf::from(folder).join(format!("{name}.png"));
            std::fs::write(file, common::png(picture.width, picture.height, &picture.pixels)).unwrap();
        }
    };
    // Sample the middle of the left edge, clear of icons and text. Compare with the
    // row's own fill because the lilac selection itself is brighter than the rail.
    let outlined = |stage: &Stage, rect: Rect| {
        let picture = stage.target.snapshot();
        let y = (rect.y + rect.h / 2.) as usize;
        let start = y * picture.width as usize + rect.x as usize;
        let fill = picture.pixels[start + 5] & 0xff;
        picture.pixels[start - 3..start + 3].iter().any(|pixel| pixel & 0xff > fill + 10)
    };
    shot(&stage, "release");
    stage.frames(4);
    shot(&stage, "click");
    assert!(!outlined(&stage, row), "pointer selection drew a temporary outline");
    stage.frames(20);
    shot(&stage, "selected");
    stage.ctx.input.pointer = None;
    stage.ctx.input.keys.push(Key::Tab);
    stage.frames(10);
    shot(&stage, "keyboard");
    let next = label(PageId::AboutVrct);
    assert!(stage.is_focused(Role::Link, &next));
    assert!(outlined(&stage, stage.rect(Role::Link, &next)), "Tab should show the focus ring");
}

#[test]
fn a_fold_opens_at_once_under_reduced_motion_and_over_some_frames_without_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let more = "More settings";
    let opened_after_one_frame = |reduced: bool| -> (bool, bool) {
        let theme = SegalTheme::lilac().with_reduced_motion(reduced);
        let mut stage = Stage::with(theme, 870.0, 654.0, false);
        stage.open(PageId::Translation);
        let r = stage.rect(Role::Button, more);
        stage.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        stage.frames(1);
        (stage.ctx.input.pressed, stage.ctx.input.down) = (true, true);
        stage.frames(1);
        (stage.ctx.input.released, stage.ctx.input.down) = (true, false);
        // The frame that takes the press, and the next one.
        stage.frames(2);
        stage.ctx.input.pointer = None;
        stage.frames(1);
        let early = stage.target.snapshot().pixels.clone();
        let drawn = stage.find(Role::Switch, ADVANCED_SWITCH).is_some();
        stage.frames(60);
        // Whether the picture was already the one it stays, and whether the content was there.
        (early == stage.target.snapshot().pixels, drawn)
    };
    let (still, drawn) = opened_after_one_frame(true);
    assert!(drawn && still, "under reduced motion the fold is open at once");
    // With motion its content is still on its way two frames after the press.
    let (still, _) = opened_after_one_frame(false);
    assert!(!still, "with motion the fold opens over some frames");
}

// ---- The keyboard ----

#[test]
fn tab_goes_through_the_search_the_uses_the_menu_and_the_page_and_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    // Only three pages in the menu beside the ones always shown, to keep the round short.
    stage.app.config.write(keys::USAGE_PRESETS, vec!["voice_changer".to_string()]).expect("uses");
    stage.open(PageId::Translation);
    // Start from nothing focused: a press on the page's ground.
    let (width, height) = stage.window();
    stage.press_at(width - 4.0, height - 4.0);
    stage.ctx.input.pointer = None;
    stage.frames(2);

    let unscrolled = stage.rect(Role::Link, "Device").y;
    let mut round = Vec::new();
    for _ in 0..40 {
        stage.key(Key::Tab);
        let at = stage.focused().expect("Tab focuses something");
        if round.first() == Some(&at) {
            break;
        }
        round.push(at);
    }
    let names: Vec<&str> = round.iter().map(|(_, name)| name.as_str()).collect();
    let uses = "Used for: VR and desktop · Voice changer (RVC). Choose which settings to show";
    let expected = vec![
        "Search settings",
        "Appearance",
        "Hotkeys",
        "Updater",
        "Resources",
        "Plugins",
        // An experimental feature is on, so its page stays in the menu.
        "Experimental",
        "About ASTAROT",
        // The uses choose the pages under them.
        uses,
        // The page open now, though the use picked does not show it.
        "Translation",
        "Talk AI",
        "Saved phrases",
        "Device",
        "Voice changer (RVC)",
        "More pages (1)",
        "First-run setup",
        "Translation", // The page heading’s save hint.
        FIELD,
        "More settings",
    ];
    assert_eq!(
        names, expected,
        "the search, the menu (every page, though the menu scrolls) with the uses in it, then the page and its fold"
    );
    assert_eq!(round[0].0, Role::TextInput);
    assert_eq!(round[1].0, Role::Link);
    // The menu is higher than its place in this window: it scrolled to bring its foot into view.
    assert!(stage.rect(Role::Link, "Device").y < unscrolled);

    // Shift+Tab goes the same way back.
    stage.tab_to(Role::TextInput, FIELD);
    stage.shift_tab();
    assert!(stage.is_focused(Role::Button, "Translation"));
    stage.shift_tab();
    assert!(stage.is_focused(Role::Button, "First-run setup"), "{:?}", stage.focused());
    stage.shift_tab();
    assert!(stage.is_focused(Role::Button, "More pages (1)"), "{:?}", stage.focused());
    stage.tab_to(Role::Link, "About ASTAROT");
    // Tab only moves the keyboard: the page open stays, and Enter opens the page focused.
    assert_eq!(stage.frame().page(), PageId::Translation);
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), PageId::AboutVrct);
    assert!(stage.is_focused(Role::Link, "About ASTAROT"), "the keyboard stays on the page's row");

    // Pressing the permanent sidebar entry requests opening First-run setup.
    assert!(!stage.app.frame.take_open_first_run());
    stage.click(Role::Button, "First-run setup");
    assert!(stage.app.frame.take_open_first_run());
    assert!(!stage.app.frame.take_open_first_run());
}

#[test]
fn the_host_can_start_the_keyboard_from_the_row_of_the_page_open() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    assert_eq!(stage.focused(), None);
    // A page far down the menu, opened from outside it: its row comes into view.
    stage.open(PageId::AboutVrct);
    let (menu, row) = (stage.frame().layout().menu, stage.rect(Role::Link, "About ASTAROT"));
    assert!(row.y >= menu.y && row.y + row.h <= menu.y + menu.h + 0.5, "{row:?} in {menu:?}");
    assert_eq!(stage.focused(), None, "opening a page does not move the keyboard");
    stage.app.frame.focus_open_page();
    stage.frames(3);
    assert!(stage.is_focused(Role::Link, "About ASTAROT"), "{:?}", stage.focused());
}

#[test]
fn a_page_opens_from_its_top() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::tall();
    stage.target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    stage.open(PageId::Appearance);
    let name = stage.rect(Role::Heading, &label(PageId::Appearance)).y;
    let content = |stage: &Stage| stage.rect(Role::Button, DISPLAY_BUTTON).y;
    let top = content(&stage);
    // A setting at the page's end is opened, which scrolls the page. Its name stays in place.
    assert!(stage.app.frame.open_setting("display.font"));
    stage.frames(3);
    assert!(content(&stage) < top, "the page is scrolled");
    assert_eq!(stage.rect(Role::Heading, &label(PageId::Appearance)).y, name, "the page's name does not scroll away");
    stage.open(PageId::Translation);
    assert_eq!(stage.rect(Role::Heading, &label(PageId::Translation)).y, name);
    stage.open(PageId::Appearance);
    assert_eq!(content(&stage), top, "and from its top again");
}

// ---- Narrow windows and UI scales ----

/// Whether the host of `SettingsApp` puts everything in one scroll area, by its own rule.
fn too_low(height: f32, scale: f32) -> bool {
    height < (360.0 * scale).max(400.0)
}

#[test]
fn the_menu_and_the_page_stay_inside_the_window_at_every_size_and_scale() {
    let _language = astarot_i18n::testing::use_language("ja");
    // The smallest window, the default one and a large one; a low wide one and a narrow tall one.
    let sizes = [(400.0, 200.0), (870.0, 654.0), (1280.0, 900.0), (1280.0, 300.0), (400.0, 900.0), (640.0, 480.0)];
    for percent in [40, 70, 100, 150, 200] {
        for (width, height) in sizes {
            let theme = SegalTheme::lilac().with_ui_scaling(percent).with_reduced_motion(true);
            let scale = percent as f32 / 100.0;
            let in_scroll = too_low(height, scale);
            let mut stage = Stage::with(theme, width, height, in_scroll);
            stage.open(PageId::Translation);
            let layout = stage.frame().layout();
            let at = format!("{width}x{height} at {percent}%: {layout:?}");

            let narrow = is_narrow(&theme, width - 24.0);
            assert_eq!(layout.narrow, narrow, "{at}");
            assert!(layout.pane.x >= 0.0 && layout.pane.x + layout.pane.w <= width + 0.5, "{at}");
            assert!(layout.page.x + layout.page.w <= layout.pane.x + layout.pane.w + 0.5, "{at}");
            assert!(layout.page.w >= 100.0, "{at}: the page keeps a usable width");
            assert!(layout.search.w > 0.0 && layout.search.x + layout.search.w <= layout.pane.x + layout.pane.w + 0.5, "{at}");
            if narrow {
                // The page has the whole width until the button opens the menu over it.
                assert_eq!((layout.menu.w, layout.page.w), (0.0, layout.pane.w), "{at}");
                assert_eq!(stage.labels(Role::Link).len(), 0, "{at}");
                // The outer scroll view can start with the button above the viewport.
                stage.tab_to(Role::Button, MENU_BUTTON);
                stage.click(Role::Button, MENU_BUTTON);
            } else {
                // Side by side, neither over the other.
                assert!(layout.page.x >= layout.menu.x + layout.menu.w, "{at}");
            }
            let layout = stage.frame().layout();
            let at = format!("{at}, then {layout:?}");
            assert!(layout.menu.x >= layout.pane.x && layout.menu.x + layout.menu.w <= layout.pane.x + layout.pane.w + 0.5, "{at}");
            // Neither is ever without height.
            assert!(layout.page.h > 0.0 && layout.menu.h > 0.0, "{at}");
            if !in_scroll {
                assert!(layout.page.y + layout.page.h <= height + 0.5, "{at}");
                assert!(narrow || layout.menu.y + layout.menu.h <= height + 0.5, "{at}");
                assert!(layout.page.h >= 100.0, "{at}: the page keeps a usable height");
            }
            // Every available page is in the menu, each named in full, at any width.
            assert_eq!(stage.labels(Role::Link).len(), VISIBLE_PAGES, "{at}");
            for page in PageId::all().filter(|page| !page.spec().hidden) {
                let row = stage.rect(Role::Link, &label(page));
                assert!(row.x >= layout.menu.x && row.x + row.w <= layout.menu.x + layout.menu.w + 0.5, "{at}: {row:?}");
            }
        }
    }
}

#[test]
fn a_narrow_frame_opens_its_menu_from_a_button_and_closes_it_on_the_page_picked() {
    let _language = astarot_i18n::testing::use_language("ja");
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    let mut stage = Stage::with(theme, 640.0, 654.0, false);
    stage.open(PageId::Appearance);
    let content = |stage: &Stage| stage.rect(Role::Button, DISPLAY_BUTTON).y;
    let (rest, first) = (stage.frame().layout(), content(&stage));
    assert!(rest.narrow && rest.menu.w == 0.0, "{rest:?}");

    // The pointer opens it. The page is still drawn, under the menu.
    stage.click(Role::Button, MENU_BUTTON);
    let open = stage.frame().layout();
    assert!(open.menu.w > 0.0 && open.menu.y >= open.search.y + open.search.h, "{open:?}");
    assert!(content(&stage) >= open.menu.y + open.menu.h, "the page begins under the menu");
    // The pages of the app stand beside those the uses choose.
    let (theme_row, translation) = (stage.rect(Role::Link, &label(PageId::Appearance)), stage.rect(Role::Link, &label(PageId::Translation)));
    assert!(translation.x >= theme_row.x + theme_row.w, "{theme_row:?} {translation:?}");
    // A press on a page opens it and puts the menu away, also on the page that is open.
    for page in [PageId::Hotkeys, PageId::Hotkeys, PageId::Appearance] {
        if stage.frame().layout().menu.w == 0.0 {
            stage.click(Role::Button, MENU_BUTTON);
        }
        stage.click(Role::Link, &label(page));
        assert_eq!((stage.frame().page(), stage.frame().layout().menu.w), (page, 0.0));
    }
    assert_eq!(content(&stage), first, "the page is where it was before the menu");
    // The button puts it away too.
    stage.click(Role::Button, MENU_BUTTON);
    stage.click(Role::Button, MENU_BUTTON);
    assert_eq!(stage.frame().layout().menu.w, 0.0);
}

#[test]
fn the_keyboard_goes_into_the_menu_of_a_narrow_frame_and_back_to_its_button() {
    let _language = astarot_i18n::testing::use_language("ja");
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    let mut stage = Stage::with(theme, 640.0, 654.0, false);
    stage.open(PageId::Hotkeys);
    stage.tab_to(Role::Button, MENU_BUTTON);
    stage.key(Key::Enter);
    assert!(stage.is_focused(Role::Link, &label(PageId::Hotkeys)), "it starts from the page open: {:?}", stage.focused());
    // Escape puts the menu away and changes no page.
    stage.key(Key::Escape);
    assert_eq!((stage.frame().page(), stage.frame().layout().menu.w), (PageId::Hotkeys, 0.0));
    assert!(stage.is_focused(Role::Button, MENU_BUTTON), "{:?}", stage.focused());
    // Escape on the button itself does the same.
    stage.key(Key::Enter);
    stage.tab_to(Role::Button, MENU_BUTTON);
    assert!(stage.frame().layout().menu.w > 0.0, "moving the keyboard out leaves the menu open");
    stage.key(Key::Escape);
    assert_eq!(stage.frame().layout().menu.w, 0.0);
    // Enter on another page opens it. The keyboard waits before the page.
    stage.key(Key::Enter);
    stage.tab_to(Role::Link, &label(PageId::Vrchat));
    stage.key(Key::Enter);
    assert_eq!((stage.frame().page(), stage.frame().layout().menu.w), (PageId::Vrchat, 0.0));
    assert!(stage.is_focused(Role::Button, MENU_BUTTON), "{:?}", stage.focused());
    // With the menu away, the host's keyboard starts from its button.
    stage.tab_to(Role::TextInput, "設定を検索");
    stage.app.frame.focus_open_page();
    stage.frames(3);
    assert!(stage.is_focused(Role::Button, MENU_BUTTON), "{:?}", stage.focused());
}

#[test]
fn the_keyboard_stays_in_its_field_while_the_window_changes_its_layout() {
    let _language = astarot_i18n::testing::use_language("ja");
    for name in ["設定を検索", FIELD] {
        let mut stage = Stage::new();
        stage.open(PageId::Translation);
        stage.click(Role::TextInput, name);
        stage.type_text("a");
        // Narrow, then too low for the frame to scroll on its own, wide again, and high again.
        for (typed, width, height) in [("b", 500.0, 654.0), ("c", 500.0, 380.0), ("d", 870.0, 380.0), ("e", 870.0, 654.0)] {
            stage.target = Offscreen::new(width, height, 1.0).expect("offscreen");
            stage.app.in_scroll = too_low(height, 1.0);
            stage.frames(3);
            assert!(stage.is_focused(Role::TextInput, name), "{name} at {width}×{height}: {:?}", stage.focused());
            let place = stage.rect(Role::TextInput, name);
            assert!(place.y >= 0.0 && place.y + place.h <= height, "{name} at {width}×{height} is in view: {place:?}");
            stage.type_text(typed);
        }
        let written = if name == FIELD { stage.app.field.as_str() } else { stage.frame().query() };
        assert_eq!(written, "abcde", "{name}: the words go on where they were");
    }
}

#[test]
fn a_menu_left_open_goes_away_with_the_width_and_with_a_result() {
    let _language = astarot_i18n::testing::use_language("en");
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    let mut stage = Stage::with(theme, 640.0, 654.0, false);
    stage.click(Role::Button, "Settings pages");
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("ui");
    let option = stage.rect(Role::ListBoxOption, "UI size");
    let menu = stage.frame().layout().menu;
    // The list lies over the open menu: a press there opens the result, not the page under it.
    let low = option.y + option.h - 4.0;
    assert!(low > menu.y && low < menu.y + menu.h, "{option:?} {menu:?}");
    stage.press_at(option.x + option.w / 2.0, low);
    assert_eq!(stage.frame().revealed_setting().map(|entry| entry.id), Some("display.scaling"));
    assert_eq!((stage.frame().page(), stage.frame().layout().menu.w), (PageId::Appearance, 0.0));

    stage.click(Role::Button, "Settings pages");
    stage.target = Offscreen::new(1000.0, 654.0, 1.0).expect("offscreen");
    stage.frames(3);
    let wide = stage.frame().layout();
    assert!(!wide.narrow && wide.page.x >= wide.menu.x + wide.menu.w, "{wide:?}");
    stage.target = Offscreen::new(640.0, 654.0, 1.0).expect("offscreen");
    stage.frames(3);
    assert_eq!(stage.frame().layout().menu.w, 0.0, "the page is what the user was looking at");
}

#[test]
fn a_row_of_the_menu_says_what_its_page_is_set_to_now() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::tall();
    let said = |stage: &Stage, page: PageId| stage.node(Role::Link, &label(page)).description().unwrap_or_default().to_owned();
    assert_eq!(said(&stage, PageId::Appearance), "Graphite, English, 100%");
    assert_eq!(stage.rect(Role::Link, &label(PageId::Appearance)).h, 36.0);
    stage.app.config.write(keys::UI_SCALING, 125).expect("scaling");
    stage.frames(2);
    assert_eq!(said(&stage, PageId::Appearance), "Graphite, English, 125%");

    // What the host knows takes the place of the setting, and moves no row.
    let before = stage.rect(Role::Link, &label(PageId::Resources));
    assert_eq!(said(&stage, PageId::Updater), "Stable, checked at start");
    stage.app.frame.set_news(MenuNews { update: Some("9.9.9".into()), ..MenuNews::default() });
    stage.frames(2);
    assert_eq!(said(&stage, PageId::Updater), "9.9.9 is out");
    assert_eq!(stage.rect(Role::Link, &label(PageId::Resources)), before);
}

#[test]
fn a_row_whose_words_do_not_fit_has_them_all_in_its_tooltip() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::tall();
    let tip = |stage: &Stage| stage.nodes().iter().any(|(_, n)| n.role() == Role::Tooltip);
    let rest = |stage: &mut Stage, page: PageId| {
        let row = stage.rect(Role::Link, &label(page));
        stage.move_to(row.x + 60.0, row.y + row.h / 2.0);
        stage.wait(1500);
    };
    rest(&mut stage, PageId::Resources);
    assert!(!tip(&stage), "everything is on the row: {:?}", stage.labels(Role::Tooltip));
    assert_eq!(stage.node(Role::Link, &label(PageId::Resources)).description(), Some("Safe mode on"));
    stage.app.config.write(keys::SAFE_MODE, false).expect("safe mode");
    stage.frames(2);
    rest(&mut stage, PageId::Resources);
    assert_eq!(stage.node(Role::Link, &label(PageId::Resources)).description(), Some("Safe mode off"));
    assert!(!tip(&stage), "the updated value also fits");
    let title = "A window with a name that is far longer than the menu is wide";
    stage.app.config.write(keys::OCR_WINDOW_TITLE, title.to_string()).expect("title");
    stage.frames(2);
    rest(&mut stage, PageId::Ocr);
    // The link's accessible description alone must not satisfy this check.
    let nodes = stage.nodes();
    let (_, bubble) = nodes.iter().find(|(_, node)| node.role() == Role::Tooltip).expect("truncated window title");
    let words = bubble.value().or_else(|| {
        nodes.iter().filter(|(id, _)| bubble.children().contains(id)).find_map(|(_, node)| node.value())
    }).expect("tooltip text");
    let name = label(PageId::Ocr);
    let link = stage.node(Role::Link, &name);
    let value = link.description().expect("window summary");
    assert!(value.contains(title));
    assert_eq!(words, format!("{name}\n{value}"));
}

#[test]
fn double_scale_results_leave_the_query_visible() {
    let _language = astarot_i18n::testing::use_language("ja");
    for width in [700., 920.] {
        let theme = SegalTheme::lilac().with_ui_scaling(200).with_reduced_motion(true);
        let mut stage = Stage::with(theme, width, 660., true);
        stage.open(PageId::Appearance);
        stage.click(Role::TextInput, "設定を検索");
        stage.type_text("文字");
        let field = stage.frame().layout().search;
        let results = stage.rect(Role::ListBox, "一致する設定");
        assert!(results.y >= field.y + field.h || results.y + results.h <= field.y, "{field:?} {results:?}");
    }
}

#[test]
fn narrow_settings_stack_the_page_and_search_at_double_scale() {
    let _language = astarot_i18n::testing::use_language("ja");
    let theme = SegalTheme::lilac().with_ui_scaling(200).with_reduced_motion(true);
    let mut stage = Stage::with(theme, 400., 654., true);
    stage.open(PageId::Appearance);
    let field = stage.rect(Role::Button, MENU_BUTTON);
    let search = stage.frame().layout().search;
    assert!(search.y >= field.y + field.h && search.w >= 300., "{field:?} {search:?}");
}

#[test]
fn the_field_of_a_narrow_frame_shows_the_page_open() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::with(SegalTheme::lilac().with_reduced_motion(true), 640.0, 654.0, false);
    let shown = |stage: &Stage| stage.node(Role::Button, "Settings pages").value().unwrap_or_default().to_owned();
    for page in [PageId::Hotkeys, PageId::Tts] {
        stage.open(page);
        assert_eq!(shown(&stage), label(page));
    }
    // The field and the search share the row in halves.
    let (field, search) = (stage.rect(Role::Button, "Settings pages"), stage.frame().layout().search);
    assert!((field.w - search.w).abs() < 1.0 && (field.y - search.y).abs() < 1.0, "{field:?} {search:?}");
}

#[test]
fn long_japanese_names_stay_on_one_line_inside_the_menu() {
    let _language = astarot_i18n::testing::use_language("ja");
    for percent in [100, 200] {
        let theme = SegalTheme::lilac().with_ui_scaling(percent).with_reduced_motion(true);
        let scale = percent as f32 / 100.0;
        let mut stage = Stage::with(theme, 1000.0 * scale, 1500.0 * scale, false);
        let menu = stage.frame().layout().menu;
        let first = stage.rect(Role::Link, &label(PageId::Translation));
        assert!(first.h > 0.);
        // The longest names of the menu: one row high, inside the rail.
        for page in [PageId::Rvc, PageId::Tts, PageId::Ocr, PageId::ExperimentalFeatures] {
            let row = stage.rect(Role::Link, &label(page));
            assert_eq!(row.h, first.h, "{percent}%: {} is one line", label(page));
            assert!(row.x + row.w <= menu.x + menu.w + 0.5, "{percent}%: {row:?} in {menu:?}");
        }
        // The uses' button names several long uses and still fits the rail.
        stage.app.config.write(keys::USAGE_PRESETS, vec!["nonverbal".into(), "voice_changer".into(), "accessibility".into()]).expect("uses");
        stage.frames(3);
        let button = stage
            .nodes()
            .into_iter()
            .find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|name| name.starts_with("用途：")))
            .map(|(_, n)| rect_of(&n))
            .expect("the uses' button");
        assert!(button.x + button.w <= menu.x + menu.w + 0.5, "{percent}%: {button:?} in {menu:?}");
    }
}

// ---- `SettingsApp`, the frame's host ----

#[test]
fn the_settings_window_keeps_its_groups_on_the_pages_of_the_tauri_ui() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    show_every_page(&config);
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let mut draw = |app: &mut SettingsApp, page: PageId| -> Vec<String> {
        app.settings_frame_mut().open_page(page);
        let _ = ctx.frame(&mut target, app);
        let _ = ctx.frame(&mut target, app);
        let tree = ctx.accessibility();
        // Changes apply immediately by default, so no permanent "applies immediately" lead is shown.
        let hint = "変更はすぐに反映されます";
        assert!(!tree.nodes.iter().any(|(_, n)| n.value() == Some(hint)), "{}", page.id());
        // The hotkey page still lists the command even with an idle queue.
        assert!(!tree.nodes.iter().any(|(_, n)| {
            n.role() == Role::Button && n.label() == Some("読み上げを停止")
        }), "idle stop button on {}", page.id());
        tree.nodes.iter().flat_map(|(_, n)| [n.value(), n.label()])
            .flatten()
            .map(str::to_owned)
            .collect()
    };
    let pending = "このページの設定は、まだ用意できていません。";
    for page in PageId::all().filter(|page| !page.spec().hidden) {
        let texts = draw(&mut app, page);
        let has = |words: &str| texts.iter().any(|text| text == words);
        // The translation group on Translation, the display group on Appearance, the models
        // offered for download on Advanced. The speech recognition page has its engine and models
        // also without a running voice route.
        assert!(!has("追加の指示"), "instructions start folded on {}", page.id());
        assert_eq!(has("AI翻訳の処理デバイス"), page == PageId::Translation, "{}", page.id());
        assert_eq!(has("UIサイズ"), page == PageId::Appearance, "{}", page.id());
        // The usage data setting is on Advanced.
        assert_eq!(has("利用状況を送信する"), page == PageId::AdvancedSettings, "{}: {texts:?}", page.id());
        assert_eq!(has("既定モデルのダウンロード"), page == PageId::AdvancedSettings, "{}: {texts:?}", page.id());
        // The VRChat page has its switches whether or not a core runs.
        assert_eq!(has("VRChatにメッセージを送信する"), page == PageId::Vrchat, "{}: {texts:?}", page.id());
        assert!(!has(pending), "{}: no unimplemented stub page is reachable", page.id());
        // An idle top bar keeps Mute and hides Stop speech, and shows the immediate-apply
        // hint on headings except About and credential pages; the diagnostic status footer stays hidden in normal mode.
        assert_eq!(has("読み上げを停止"), page == PageId::Hotkeys, "{}: {texts:?}", page.id());
        assert!(has("ASTAROTの音声出力をミュート"), "{}: {texts:?}", page.id());
        assert!(!has("APIキーはEnterで保存します。ほかの変更は自動で保存します。"), "{}", page.id());
        assert!(!has("このページの変更はすぐに反映されます"));
        assert!(!texts.iter().any(|text| text.starts_with("設定を読み込みました")), "{}: {texts:?}", page.id());
    }
}

#[test]
fn the_settings_window_never_leaves_its_page_without_height() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    for percent in [40, 100, 200] {
        for (width, height) in [(400.0, 200.0), (870.0, 654.0), (1280.0, 300.0)] {
            config.write(keys::UI_SCALING, percent).expect("scaling");
            let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
                .with_close_config_on_exit(false)
                .with_bench_disabled();
            let mut target = Offscreen::new(width, height, 1.0).expect("offscreen");
            let mut ctx = Context::new(app.theme().to_cpui_theme());
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let at = format!("{width}x{height} at {percent}%");
            let layout = app.last_layout().unwrap_or_else(|| panic!("{at}: a settled layout"));
            assert_eq!(layout.unified_scroll, too_low(height, percent as f32 / 100.0), "{at}");
            assert!(layout.body_rect.h > 0.0, "{at}: {layout:?}");
            let frame = app.settings_frame().layout();
            assert!(frame.page.h > 0.0 && frame.page.w >= 100.0 && (frame.narrow || frame.menu.h > 0.0), "{at}: {frame:?}");
            assert!(frame.page.x + frame.page.w <= width + 0.5, "{at}: {frame:?}");
        }
    }
    config.close();
}

/// A row of a page may take two lines once it knows its width, a pass after the page was opened,
/// and push what the search led to down.
#[test]
fn a_setting_opened_from_the_search_is_in_view_once_its_page_has_settled() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    show_every_page(&config);
    // 120% is the size "Larger text" of First-run setup gives.
    for percent in [100, 120] {
        config.write(keys::UI_SCALING, percent).expect("scaling");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut sections = std::collections::HashSet::new();
        let mut opened = 0;
        // The catalog of models comes into view once a core has answered with it.
        for entry in SETTINGS.iter().filter(|entry| entry.id != "models.catalog" && sections.insert((entry.page, entry.section))) {
            // From another page, so that the page of the setting is laid out anew.
            app.settings_frame_mut().open_page(if entry.page == PageId::Hotkeys { PageId::Translation } else { PageId::Hotkeys });
            let _ = ctx.frame(&mut target, &mut app);
            if !app.settings_frame_mut().open_setting(entry.id) {
                continue;
            }
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let at = tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, node)| rect_of(node)).expect("the keyboard's place");
            let body = app.last_layout().expect("a settled layout").body_rect;
            assert!(at.y >= body.y && at.y + at.h <= body.y + body.h, "{} at {percent}%: {at:?} in {body:?}", entry.id);
            opened += 1;
        }
        assert!(opened > 20, "the settings that opened: {opened}");
    }
    config.close();
}

/// The rows of a page take their width from the frame before, so a page that asks for more than
/// its pane could hold the pane wide, or widen it on every frame.
#[test]
fn a_page_settles_inside_the_window_at_every_scale() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    show_every_page(&config);
    for percent in [40, 100, 150, 200] {
        config.write(keys::UI_SCALING, percent).expect("scaling");
        for page in PageId::all().filter(|page| !page.spec().hidden) {
            let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
                .with_close_config_on_exit(false)
                .with_bench_disabled();
            app.settings_frame_mut().open_page(page);
            let mut ctx = Context::new(app.theme().to_cpui_theme());
            for width in [1280.0, 870.0, 640.0, 400.0] {
                let mut target = Offscreen::new(width, 720.0, 1.0).expect("offscreen");
                let mut widths = Vec::new();
                for _ in 0..6 {
                    let _ = ctx.frame(&mut target, &mut app);
                    let layout = app.settings_frame().layout();
                    widths.push(layout.page.x + layout.page.w);
                }
                let at = format!("{} at {width} and {percent}%", page.id());
                assert!(widths[2..].iter().all(|right| *right <= width + 0.5), "{at}: {widths:?}");
                let tree = ctx.accessibility();
                let right = |node: &cpui::accesskit::Node| node.bounds().map_or(0.0, |bounds| bounds.x1);
                let mute = tree.nodes.iter().find(|(_, node)| node.label() == Some(MUTE)).map(|(_, node)| right(node));
                assert!(mute.is_some_and(|right| right <= f64::from(width) + 0.5), "{at}: the mute ends at {mute:?}");
                if percent <= 100 {
                    let out = tree.nodes.iter().find(|(_, node)| right(node) > f64::from(width) + 0.5);
                    assert!(out.is_none(), "{at}: {out:?}");
                }
            }
        }
    }
    config.close();
}

// ---- Pictures for a look ----

/// Writes pictures of the frame in `SettingsApp` at the default window size when
/// `ASTAROT_CPUI_FRAME_SHOTS_DIR` names a folder. The text is drawn with the packaged
/// `fonts/NotoSansJP[wght].ttf` alone (no system font behind it), so the pictures are the same on
/// every PC.
#[test]
#[ignore = "requires ASTAROT_CPUI_FRAME_SHOTS_DIR"]
fn the_frame_is_drawn_for_a_look() {
    let folder = std::env::var("ASTAROT_CPUI_FRAME_SHOTS_DIR").expect("set ASTAROT_CPUI_FRAME_SHOTS_DIR");
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("the folder for the pictures");
    let font = repo_root().join("fonts").join("NotoSansJP[wght].ttf");
    assert!(font.is_file(), "the packaged font: {}", font.display());
    let (width, height) = (870.0, 654.0);

    let shot_on = |name: &str, language: &str, platform: fn() -> Platform, setup: &dyn Fn(&mut Context, &mut Offscreen, &mut SettingsApp)| {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        show_every_page(&config);
        let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile { path: font.clone(), fallback_os: false });
        let font_set = font_config.to_cpui_font_set();
        let mut target = Offscreen::with_fonts(width, height, 1.0, &font_set).expect("offscreen");
        let mut app = SettingsApp::new(Arc::clone(&config), platform(), font_config)
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        setup(&mut ctx, &mut target, &mut app);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let picture = target.snapshot();
        let path = folder.join(format!("{name}.png"));
        std::fs::write(&path, common::png(picture.width, picture.height, &picture.pixels)).expect("the picture");
        println!("wrote {}", path.display());
        config.close();
    };
    let shot = |name: &str, language: &str, setup: &dyn Fn(&mut Context, &mut Offscreen, &mut SettingsApp)| {
        shot_on(name, language, || Platform::noop("0.8.0-cpui-test", true), setup);
    };

    shot("frame-ja-translation", "ja", &|_, _, _| {});
    shot("frame-en-appearance", "en", &|_, _, app| app.settings_frame_mut().open_page(PageId::Appearance));
    shot("frame-ja-hotkeys-pending", "ja", &|_, _, app| app.settings_frame_mut().open_page(PageId::Hotkeys));
    let tab_to = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, role: Role, label: &str| {
        for _ in 0..60 {
            let tree = ctx.accessibility();
            if tree.nodes.iter().any(|(id, node)| {
                *id == tree.focus && node.role() == role && node.label() == Some(label)
            }) {
                return;
            }
            ctx.input.keys.push(Key::Tab);
            let _ = ctx.frame(target, app);
        }
        panic!("Tab never reached {role:?} {label}");
    };
    shot("frame-ja-search", "ja", &|ctx, target, app| {
        tab_to(ctx, target, app, Role::TextInput, "設定を検索");
        ctx.input.text.push_str("ui");
        let _ = ctx.frame(target, app);
    });
    shot("frame-en-uses", "en", &|ctx, target, app| {
        tab_to(ctx, target, app, Role::Button, "Settings pages");
        ctx.input.keys.push(Key::Enter);
        let _ = ctx.frame(target, app);
        let uses = "Used for: VR and desktop · Everything. Choose which settings to show";
        tab_to(ctx, target, app, Role::Button, uses);
        ctx.input.keys.push(Key::Enter);
        let _ = ctx.frame(target, app);
    });
    // A row opened from the search, and the hint after its sentence with the pointer resting on it.
    let open = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, setting: &str| {
        assert!(app.settings_frame_mut().open_setting(setting), "{setting}");
        for _ in 0..4 {
            let _ = ctx.frame(target, app);
        }
    };
    let rest_on = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, words: &str| {
        let sentence = ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.role() == Role::Label && node.value() == Some(words))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("the sentence: {words}"));
        ctx.input.pointer = Some((((sentence.x0 + sentence.x1) / 2.0) as f32, ((sentence.y0 + sentence.y1) / 2.0) as f32));
        let start = Instant::now();
        for ms in (16..=480).step_by(16) {
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let _ = ctx.frame(target, app);
        }
    };
    use astarot_i18n::keys::app_update;
    use astarot_i18n::keys::config_page::advanced_settings::telemetry;
    use astarot_i18n::keys::config_page::experimental_features::items::saved_phrases;
    shot("frame-ja-usage-data", "ja", &|ctx, target, app| open(ctx, target, app, "usage_data.send"));
    for (name, language) in [("frame-ja-usage-data-hint", "ja"), ("frame-en-usage-data-hint", "en")] {
        shot(name, language, &|ctx, target, app| {
            open(ctx, target, app, "usage_data.send");
            rest_on(ctx, target, app, &telemetry::LEAD.to_string());
        });
    }
    // The experimental features, with the hint after the first one's sentence.
    shot("frame-ja-experimental", "ja", &|ctx, target, app| open(ctx, target, app, "experimental_features.saved_phrases"));
    for (name, language) in [("frame-ja-experimental-hint", "ja"), ("frame-en-experimental-hint", "en")] {
        shot(name, language, &|ctx, target, app| {
            open(ctx, target, app, "experimental_features.saved_phrases");
            rest_on(ctx, target, app, &saved_phrases::LEAD.to_string());
        });
    }
    // The check at start, on a copy of the app that looks for updates.
    shot_on("frame-ja-updater", "ja", platform_that_looks_for_updates, &|ctx, target, app| open(ctx, target, app, "updater.check_at_start"));
    for (name, language) in [("frame-ja-updater-hint", "ja"), ("frame-en-updater-hint", "en")] {
        shot_on(name, language, platform_that_looks_for_updates, &|ctx, target, app| {
            open(ctx, target, app, "updater.check_at_start");
            rest_on(ctx, target, app, &app_update::CHECK_AT_START_LEAD.to_string());
        });
    }
}

/// Writes pictures of VRChat, Appearance, and other settings pages across maximized, normal,
/// narrow, and VR-panel widths when `ASTAROT_CPUI_LAYOUT_SHOTS_DIR` names a folder. Drawn with
/// the packaged `fonts/NotoSansJP[wght].ttf` alone (no OS fallback) at 1.0 DPI.
#[test]
#[ignore = "requires ASTAROT_CPUI_LAYOUT_SHOTS_DIR"]
fn the_settings_layout_is_drawn_for_a_look() {
    let folder = std::env::var("ASTAROT_CPUI_LAYOUT_SHOTS_DIR").expect("set ASTAROT_CPUI_LAYOUT_SHOTS_DIR");
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("the folder for the pictures");
    let font = repo_root().join("fonts").join("NotoSansJP[wght].ttf");
    assert!(font.is_file(), "the packaged font: {}", font.display());

    let shot = |name: &str, language: &str, width: f32, height: f32, setup: &dyn Fn(&mut Context, &mut Offscreen, &mut SettingsApp)| {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        show_every_page(&config);
        if name.ends_with("-200") { config.write(keys::UI_SCALING, 200).unwrap(); }
        let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile { path: font.clone(), fallback_os: false });
        let font_set = font_config.to_cpui_font_set();
        let mut target = Offscreen::with_fonts(width, height, 1.0, &font_set).expect("offscreen");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-cpui-test", true), font_config)
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        setup(&mut ctx, &mut target, &mut app);
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        if name == "row-hover" {
            let b = ctx.accessibility().nodes.iter().find_map(|(_, n)|
                (n.role() == Role::Switch && n.label()?.contains("通知音")).then(|| n.bounds()).flatten()).unwrap();
            ctx.input.pointer = Some(((b.x0 + b.x1) as f32 / 2., (b.y0 + b.y1) as f32 / 2.));
            let now = Instant::now();
            for i in 0..8 {
                ctx.input.time = Some(now + Duration::from_millis(30 * i));
                let _ = ctx.frame(&mut target, &mut app);
            }
        }
        let picture = target.snapshot();
        let path = folder.join(format!("{name}.png"));
        std::fs::write(&path, common::png(picture.width, picture.height, &picture.pixels)).expect("the picture");
        println!("wrote {}", path.display());
        config.close();
    };

    let open_vrchat_more = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp| {
        assert!(app.settings_frame_mut().open_setting("vrchat.notification_vrc_sfx"));
        for _ in 0..4 {
            let _ = ctx.frame(target, app);
        }
    };
    let open_vrchat_format = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp| {
        assert!(app.settings_frame_mut().open_setting("vrchat.send_message_format"));
        for _ in 0..4 {
            let _ = ctx.frame(target, app);
        }
    };

    for name in ["row-hover", "row-focus", "settings-200"] {
        shot(name, "ja", 1280., 720., &open_vrchat_more);
    }
    for (name, w, h) in [("theme",1280.,720.),("theme-200",1280.,720.),("theme-short",860.,400.)] {
        shot(name, "ja", w, h, &|_,_,app| app.settings_frame_mut().open_page(PageId::Appearance));
    }
    for (tag, w, h) in [
        ("maximized", 1920.0_f32, 1080.0_f32),
        ("normal", 1080.0, 760.0),
        ("narrow", 640.0, 720.0),
        ("vr", 960.0, 560.0),
    ] {
        shot(&format!("vrchat-ja-{tag}"), "ja", w, h, &open_vrchat_more);
        shot(&format!("vrchat-format-ja-{tag}"), "ja", w, h, &open_vrchat_format);
        shot(&format!("appearance-ja-{tag}"), "ja", w, h, &|_, _, app| app.settings_frame_mut().open_page(PageId::Appearance));
    }
    shot("vrchat-en-maximized", "en", 1920.0, 1080.0, &open_vrchat_more);
    shot("vrchat-format-en-maximized", "en", 1920.0, 1080.0, &open_vrchat_format);
    shot("appearance-en-maximized", "en", 1920.0, 1080.0, &|_, _, app| app.settings_frame_mut().open_page(PageId::Appearance));
    shot("ocr-ja-maximized", "ja", 1920.0, 1080.0, &|_, _, app| app.settings_frame_mut().open_page(PageId::Ocr));
    shot("ocr-en-maximized", "en", 1920.0, 1080.0, &|_, _, app| app.settings_frame_mut().open_page(PageId::Ocr));
    shot("hotkeys-ja-maximized", "ja", 1920.0, 1080.0, &|_, _, app| app.settings_frame_mut().open_page(PageId::Hotkeys));
    shot("hotkeys-en-maximized", "en", 1920.0, 1080.0, &|_, _, app| app.settings_frame_mut().open_page(PageId::Hotkeys));

    // Message format with non-empty affixes & separators so color-coded original/translation/affix
    // tokens are all visible in one frame.
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    show_every_page(&config);
    let mut custom = config.read(keys::SEND_MESSAGE_FORMAT_PARTS);
    custom.message.prefix = "「".into();
    custom.message.suffix = "」".into();
    custom.separator = "\n".into();
    custom.translation.prefix = "(".into();
    custom.translation.separator = " / ".into();
    custom.translation.suffix = ")".into();
    config.write(keys::SEND_MESSAGE_FORMAT_PARTS, custom).expect("saved custom format");
    let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile { path: font.clone(), fallback_os: false });
    let font_set = font_config.to_cpui_font_set();
    let mut target = Offscreen::with_fonts(1920.0, 1080.0, 1.0, &font_set).expect("offscreen");
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-cpui-test", true), font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    assert!(app.settings_frame_mut().open_setting("vrchat.send_message_format"));
    for _ in 0..5 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    let picture = target.snapshot();
    let path = folder.join("vrchat-format-custom-ja-maximized.png");
    std::fs::write(&path, common::png(picture.width, picture.height, &picture.pixels)).expect("the picture");
    println!("wrote {}", path.display());
    config.close();
    drop(_language);

    // Appearance page with Custom theme selected (shows the current theme and Base/Accent inputs)
    // and UI size at 120% (shows live Display preview at scaled typography).
    {
        let _language = astarot_i18n::testing::use_language("ja");
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        show_every_page(&config);
        config
            .write_json(keys::THEME, json!({ "preset": "custom", "custom": { "base": "#142736", "accent": "#4fd1c5" } }))
            .expect("custom theme");
        config.write(keys::UI_SCALING, 120).expect("scaling");
        let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile { path: font.clone(), fallback_os: false });
        let font_set = font_config.to_cpui_font_set();
        let mut target = Offscreen::with_fonts(1920.0, 1080.0, 1.0, &font_set).expect("offscreen");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-cpui-test", true), font_config)
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        app.settings_frame_mut().open_page(PageId::Appearance);
        for _ in 0..5 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let picture = target.snapshot();
        let path = folder.join("appearance-custom-scaled-ja-maximized.png");
        std::fs::write(&path, common::png(picture.width, picture.height, &picture.pixels)).expect("the picture");
        println!("wrote {}", path.display());
        config.close();
    }
}

#[test]
fn appearance_display_preview_shows_font_and_live_scaling_percentage() {
    for (language, expected_sample) in [
        ("ja", "12:34　こんにちは。噴水の前で会いませんか？"),
        ("en", "12:34  Hello! Shall we meet by the fountain?"),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        show_every_page(&config);
        config.write(keys::UI_SCALING, 130).expect("scaling");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut target = Offscreen::new(1080.0, 900.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        app.settings_frame_mut().open_page(PageId::Appearance);
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let tree = ctx.accessibility();
        assert!(
            tree.nodes.iter().any(|(_, n)| n.value() == Some(expected_sample)),
            "{language}: preview sample text is rendered",
        );
        assert!(
            tree.nodes.iter().any(|(_, n)| n.value().is_some_and(|v| v.contains("130%"))),
            "{language}: preview meta shows 130%",
        );
        config.close();
    }
}

#[test]
fn settings_content_caps_width_on_wide_windows_and_keeps_long_switch_labels_on_one_line() {
    let font = repo_root().join("fonts").join("NotoSansJP[wght].ttf");
    assert!(font.is_file(), "the packaged font: {}", font.display());
    for (language, label) in [
        ("ja", "チャット送信時にチャットボックスの通知音を鳴らす"),
        ("en", "Enable notification sound when sending chat"),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        for (tag, width, height) in [
            ("maximized", 1920.0_f32, 1080.0_f32),
            ("normal", 1080.0, 760.0),
            ("vr", 960.0, 560.0),
            ("narrow", 640.0, 720.0),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let config = open_config(dir.path());
            show_every_page(&config);
            let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile { path: font.clone(), fallback_os: false });
            let font_set = font_config.to_cpui_font_set();
            let mut target = Offscreen::with_fonts(width, height, 1.0, &font_set).expect("offscreen");
            let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-cpui-test", true), font_config)
                .with_close_config_on_exit(false)
                .with_bench_disabled();
            let mut ctx = Context::new(app.theme().to_cpui_theme());
            ctx.set_window_focused(true);
            assert!(app.settings_frame_mut().open_setting("vrchat.notification_vrc_sfx"));
            for _ in 0..5 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let label_bounds = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Label && n.value() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("{language} {tag}: missing label {label}"));
            let switch_bounds = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Switch && n.label() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("{language} {tag}: missing switch {label}"));
            // Single line: height must stay under 1.6x body font size (14px -> < 22.4px).
            let label_h = label_bounds.y1 - label_bounds.y0;
            assert!(
                label_h < f64::from(app.theme().typography.body) * 1.6,
                "{language} {tag}: label wrapped onto multiple lines: h={label_h:.1} bounds={label_bounds:?}"
            );
            // Switch stays on the same horizontal row and never flies across a 1920px void.
            assert!(
                (label_bounds.y0 - switch_bounds.y0).abs() < 24.0,
                "{language} {tag}: switch stacked away from label: label={label_bounds:?} switch={switch_bounds:?}"
            );
            assert!(
                switch_bounds.x1 <= f64::from(width),
                "{language} {tag}: switch overflowed viewport: {switch_bounds:?}"
            );
            if width >= 1200.0 {
                let row_span = switch_bounds.x1 - label_bounds.x0;
                assert!(
                    row_span <= f64::from(segal_cpui::setting_content_max_width(app.theme())),
                    "{language} {tag}: row stretched past max content width: span={row_span:.1}"
                );
            }
            config.close();
        }
    }
}

#[test]
fn resting_the_pointer_over_a_result_does_not_pull_keyboard_selection_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("text");
    assert_eq!(stage.labels(Role::ListBoxOption), ["Font family", "UI size"]);
    let first = stage.rect(Role::ListBoxOption, "Font family");
    stage.move_to(first.x + first.w / 2.0, first.y + first.h / 2.0);
    // With the pointer resting on row 0, Down selects row 1 and Enter opens row 1.
    stage.key(Key::Down);
    assert!(stage.find(Role::Status, "UI size").is_some());
    stage.key(Key::Enter);
    assert_eq!(stage.frame().revealed_setting().map(|entry| entry.id), Some("display.scaling"));
    assert_eq!(stage.frame().page(), PageId::Appearance);
}

#[test]
fn narrow_short_window_can_still_open_and_change_the_uses() {
    let _language = astarot_i18n::testing::use_language("en");
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    // Narrow and inside the host's scroll area, as in the smallest window.
    let mut stage = Stage::with(theme, 400.0, 300.0, true);
    stage.click(Role::Button, "Settings pages");
    let uses = "Used for: VR and desktop · Everything. Choose which settings to show";
    // Its button is under the pages of the app: the keyboard brings it into view.
    stage.tab_to(Role::Button, uses);
    stage.click(Role::Button, uses);
    assert!(stage.find(Role::RadioGroup, "Where").is_some(), "uses radio group opens");
    let (_, height) = stage.window();
    let first = stage.rect(Role::RadioButton, "VR");
    assert!(first.y >= 0.0 && first.y + first.h <= height, "the lists come into view: {first:?}");
    assert!(stage.find(Role::Group, "What for").is_some(), "uses purpose group opens");
    stage.click(Role::RadioButton, "Desktop");
    assert_eq!(stage.app.config.read(keys::USAGE_ENVIRONMENT), "desktop");
    // Clicking the uses button again closes the panel (its label now names Desktop).
    let uses = "Used for: Desktop · Everything. Choose which settings to show";
    stage.tab_to(Role::Button, uses);
    stage.click(Role::Button, uses);
    assert!(stage.find(Role::RadioGroup, "Where").is_none());
}

#[test]
fn open_setting_after_open_page_still_scrolls_the_setting_into_view() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    stage.app.frame.open_page(PageId::Appearance);
    assert!(stage.app.frame.open_setting("display.scaling"));
    stage.frames(4);
    let button = stage.rect(Role::Button, DISPLAY_BUTTON);
    let (_, height) = stage.window();
    assert!(button.y >= 0.0 && button.y + button.h <= height, "target section must be scrolled into view: {button:?}");
}

#[test]
fn tab_closes_search_results_even_while_the_pointer_rests_over_them() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    let search = "Search settings";
    stage.click(Role::TextInput, search);
    stage.type_text("text");
    assert_eq!(stage.labels(Role::ListBoxOption), ["Font family", "UI size"]);
    let first = stage.rect(Role::ListBoxOption, "Font family");
    stage.move_to(first.x + first.w / 2.0, first.y + first.h / 2.0);
    stage.key(Key::Tab);
    assert!(!stage.is_focused(Role::TextInput, search));
    assert!(stage.labels(Role::ListBoxOption).is_empty(), "Tab must close results even with pointer over them");
}

#[test]
fn enter_does_not_open_another_setting_when_the_selected_result_disappears() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new();
    stage.app.absent_sections.clear();
    stage.frames(2);
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("start");
    let before = stage.labels(Role::ListBoxOption);
    assert!(before.first().map(String::as_str) == Some("Start or stop speech recognition"), "{before:?}");
    assert!(before.len() >= 2, "{before:?}");
    // Explicitly select the first result (voice_route.start_stop).
    stage.key(Key::Down);
    assert!(stage.find(Role::Status, "Start or stop speech recognition").is_some());
    // Now the host removes the voice section before the user presses Enter.
    stage.app.absent_sections = vec![sections::VOICE_ROUTE];
    stage.frames(2);
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), FIRST_PAGE, "must not open a different setting on stale selection");
    assert!(stage.frame().revealed_setting().is_none());
    assert_eq!(stage.frame().query(), "start");
    let remaining = stage.labels(Role::ListBoxOption);
    stage.key(Key::Down);
    assert!(stage.find(Role::Status, &remaining[0]).is_some(), "{remaining:?}");
    stage.key(Key::Enter);
    assert_eq!(stage.frame().query(), "");
}

#[test]
fn changing_usage_environment_refreshes_the_developer_settings_list() {
    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    show_every_page(&config);
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled()
        .with_developer_tools(true);
    let mut target = Offscreen::new(870.0, 900.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    assert_eq!(app.config_row_display("USAGE_ENVIRONMENT"), Some("USAGE_ENVIRONMENT = \"both\""));
    let click = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, role: Role, label: &str| {
        let r = ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == role && n.label() == Some(label))
            .map(|(_, n)| rect_of(&n))
            .unwrap_or_else(|| panic!("no {role:?} named {label}"));
        ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        let _ = ctx.frame(target, app);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        let _ = ctx.frame(target, app);
        (ctx.input.pressed, ctx.input.released, ctx.input.down) = (false, true, false);
        let _ = ctx.frame(target, app);
        ctx.input.released = false;
        ctx.input.pointer = None;
        for _ in 0..3 {
            let _ = ctx.frame(target, app);
        }
    };
    let uses = "Used for: VR and desktop · Everything. Choose which settings to show";
    click(&mut ctx, &mut target, &mut app, Role::Button, "Settings pages");
    click(&mut ctx, &mut target, &mut app, Role::Button, uses);
    click(&mut ctx, &mut target, &mut app, Role::RadioButton, "Desktop");
    assert_eq!(config.read(keys::USAGE_ENVIRONMENT), "desktop");
    assert_eq!(app.config_row_display("USAGE_ENVIRONMENT"), Some("USAGE_ENVIRONMENT = \"desktop\""));
    config.close();
}

#[test]
fn a_search_result_puts_the_keyboard_on_the_settings_own_control() {
    use astarot_ui::settings_frame::SETTINGS;
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        show_every_page(&config);
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        // Low enough that the later rows of a page start out of view.
        let mut target = Offscreen::new(870.0, 420.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut landed = 0;
        // The rows the core keeps (the language, the theme and the like) take no keyboard
        // without a core: this window has none, so they are left out here. Their own tests
        // reach them over a running core.
        let kept_by_core = |entry: &&astarot_ui::settings_frame::SettingEntry| entry.section.starts_with("appearance_") || (entry.section.starts_with("translation_") && entry.id != "translation.llm_translation_instructions") || entry.section.starts_with("transcription_") || entry.section.starts_with("tts_");
        for entry in SETTINGS.iter().filter(|entry| matches!(entry.page, PageId::Translation | PageId::Appearance)).filter(|entry| !kept_by_core(entry)) {
            assert!(app.settings_frame_mut().open_setting(entry.id), "{language}: {}", entry.id);
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).expect("something has the keyboard");
            // The row's own control, named as the row, and not the head of its section.
            assert_ne!(node.role(), Role::Group, "{language}: {} landed on the section's head", entry.id);
            assert_eq!(node.label(), Some(entry.label.to_string().as_str()), "{language}: {}", entry.id);
            let bounds = node.bounds().expect("bounds");
            assert!(bounds.y0 >= 0.0 && bounds.y1 <= 420.5, "{language}: {} is in view: {bounds:?}", entry.id);
            landed += 1;
        }
        assert_eq!(landed, 8, "{language}: every setting of the two pages");
    }
}
#[test]
fn tab_goes_through_every_control_of_a_page_that_scrolls() {
    let _language = astarot_i18n::testing::use_language("en");
    // The Appearance page has six rows. At twice the UI size the page scrolls inside the frame;
    // in a low window the whole frame scrolls in the window. Either way some rows start out of
    // view.
    for (height, scaling) in [(760.0_f32, 200), (300.0, 100)] {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    show_every_page(&config);
    config.write(keys::UI_SCALING, scaling).expect("scaling");
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::new(870.0, height, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    // Start on the page's first control, as a search result leads there.
    assert!(app.settings_frame_mut().open_setting("display.font"));
    for _ in 0..4 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    let focused = |ctx: &Context| {
        let tree = ctx.accessibility();
        let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).expect("something has the keyboard");
        let bounds = node.bounds().expect("bounds");
        (node.label().unwrap_or_default().to_owned(), bounds.y0, bounds.y1)
    };
    let mut reached = vec![focused(&ctx).0];
    for _ in 0..8 {
        ctx.input.keys.push(Key::Tab);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let (name, top, bottom) = focused(&ctx);
        assert!(top >= 0.0 && bottom <= f64::from(height) + 0.5, "{name} has the keyboard and is in view: {top}..{bottom}");
        reached.push(name);
    }
    // Every row of the page, in its order: none is passed over for being out of view.
    let rows: Vec<String> = astarot_ui::settings_frame::SETTINGS
        .iter()
        // The rows the core keeps take no keyboard without a core, which this window has not.
        .filter(|entry| entry.page == PageId::Appearance && entry.section == sections::DISPLAY)
        .map(|entry| entry.label.to_string())
        .collect();
    let mut at = 0;
    for row in &rows {
        let found = reached[at..].iter().position(|name| name == row);
        assert!(found.is_some(), "{height} at {scaling}%: Tab never reached {row} after {:?}: {reached:?}", &reached[..at]);
        at += found.unwrap();
    }
    }
}

#[test]
fn a_rows_description_is_told_by_its_control_and_not_by_its_mark() {
    use astarot_ui::settings_frame::SETTINGS;
    // The rows that say another description than the one the search knows: the chosen mode's,
    // the route's own for an output device, or the Windows-only screen-sharing note on Talk AI.
    let says_its_own = ["device.mic_sensitivity_mode", "device.speaker_sensitivity_mode", "device.voice_route", astarot_ui::talk_ai_page::rows::LOCAL_VISION];
    // The list of models says its help in the page once the core has listed them: this window
    // has no core.
    let said_once_listed = ["models.catalog"];
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        show_every_page(&config);
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut target = Offscreen::new(870.0, 420.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut told = 0;
        let mut landed = 0;
        for entry in SETTINGS.iter().filter(|entry| !says_its_own.contains(&entry.id) && !said_once_listed.contains(&entry.id)) {
            let Some(description) = entry.description else { continue };
            // A page that needs the core is not drawn in this window, which has none.
            if !app.settings_frame_mut().open_setting(entry.id) {
                continue;
            }
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let label = entry.label.to_string();
            let said = |node: &Node, words: &str| node.role() == Role::Label && node.value() == Some(words);
            // A row drawn only in some states, such as a custom theme's colors.
            if !tree.nodes.iter().any(|(_, node)| said(node, &label)) {
                continue;
            }
            // Its row fills a placeholder: the words before it.
            let whole = description.to_string();
            let words = whole.split('{').next().unwrap_or_default().trim_end();
            // Said in the page, under a section's heading: read as the page is.
            if tree.nodes.iter().any(|(_, node)| node.role() == Role::Label && node.value().is_some_and(|value| value.starts_with(words))) {
                continue;
            }
            // A switch with a sentence under it says the sentence first.
            let holders: Vec<Role> = tree.nodes.iter().filter(|(_, node)| node.description().is_some_and(|told| told.contains(words))).map(|(_, node)| node.role()).collect();
            let control = |role: &Role| matches!(role, Role::Button | Role::Switch | Role::ComboBox | Role::TextInput | Role::MultilineTextInput | Role::PasswordInput | Role::Slider);
            assert!(!holders.is_empty() && holders.iter().all(control), "{language}: {} is told by {holders:?}", entry.id);
            told += 1;
            // The control the result put the keyboard on tells it. A row whose controls take no
            // change in this window puts the keyboard on the section's landing place instead.
            let (_, focused) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).expect("something has the keyboard");
            if control(&focused.role()) {
                assert!(focused.description().is_some_and(|told| told.contains(words)), "{language}: {} lands on {:?} {:?}", entry.id, focused.role(), focused.label());
                landed += 1;
            }
        }
        // Most rows: a row that stops telling its description is not left out unseen.
        assert!(told >= 70, "{language}: {told} rows");
        // Rows that put the keyboard on their control in this window, where the core is not.
        assert!(landed >= 6, "{language}: {landed} rows");
    }
}

/// A copy of the app that looks for updates, so that the Updater page draws the settings of the
/// check. Nothing asks it here: no check is pressed, and no channel is changed.
struct LooksForUpdates;

impl UpdateService for LooksForUpdates {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        UpdateCheckResult::Unavailable { reason: "update_check_network".to_owned() }
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Install
    }
    fn install_kind(&self) -> &str {
        "windows_installer"
    }
}

/// The platform of these windows, with a copy of the app that looks for updates.
fn platform_that_looks_for_updates() -> Platform {
    Platform { updater: Arc::new(LooksForUpdates), ..Platform::noop("0.8.0-cpui-test", true) }
}

/// A row whose name is followed by a sentence that stays on screen: its id among the settings the
/// search finds, its name, the sentence, and the details.
type LeadRow = (&'static str, I18nKey, I18nKey, I18nKey);

/// Opens `row` from the search in `language` and checks that its sentence stays on screen under
/// the row's name, that its details are the hint after that sentence, opening clear of it, and that
/// the switch is described by the sentence, then the details (DESIGN.md: what leaves the PC, and
/// what a switch changes beyond itself).
fn check_lead_and_hint(language: &str, height: f32, (setting, name, lead, details): LeadRow) {
    let _language = astarot_i18n::testing::use_language(language);
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    show_every_page(&config);
    let font_set = FontConfig::default().to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), platform_that_looks_for_updates(), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::with_fonts(870.0, height, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let start = Instant::now();
    let mut ms = 0;
    let mut frames = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, count: u64| {
        for _ in 0..count {
            ms += 16;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let _ = ctx.frame(target, app);
        }
    };
    assert!(app.settings_frame_mut().open_setting(setting), "{language}: {setting}");
    frames(&mut ctx, &mut target, &mut app, 4);

    let (name, lead, details) = (name.to_string(), lead.to_string(), details.to_string());
    let shown = |ctx: &Context, words: &str| {
        ctx.accessibility().nodes.into_iter().find(|(_, node)| node.role() == Role::Label && node.value() == Some(words)).and_then(|(_, node)| node.bounds())
    };
    let label = shown(&ctx, &name).unwrap_or_else(|| panic!("{language}: {setting}: the row's name is not shown"));
    if matches!(setting, "experimental_features.saved_phrases" | "experimental_features.sound_events" | "experimental_features.avatar_parameters") {
        assert!(shown(&ctx, &lead).is_none());
        assert!(shown(&ctx, &details).is_none());
        let combined = format!("{lead}\n\n{details}");
        assert!(ctx.accessibility().nodes.iter().any(|(_, node)| node.role() == Role::Switch && node.label() == Some(name.as_str()) && node.description() == Some(combined.as_str())), "{language}: {setting}");
        return;
    }
    let sentence = shown(&ctx, &lead).unwrap_or_else(|| panic!("{language}: {setting}: the sentence is not on screen"));
    assert!(sentence.y0 >= label.y1 - 0.5, "{language}: {setting}: the sentence is under the row's name: {sentence:?} {label:?}");
    assert!(sentence.x0 < label.x0 + 0.5, "{language}: {setting}: the sentence is in the column of the row's name: {sentence:?} {label:?}");
    assert!(shown(&ctx, &details).is_none(), "{language}: {setting}: the details are the sentence's hint, not on screen");
    let tree = ctx.accessibility();
    let (_, switch) = tree.nodes.iter().find(|(_, node)| node.role() == Role::Switch && node.label() == Some(name.as_str())).expect("the switch");
    assert_eq!(switch.description(), Some(format!("{lead} {details}").as_str()), "{language}: {setting}: the sentence, then the details");
    // The row's info mark is not read: the switch tells the words.
    let holders: Vec<Role> = tree.nodes.iter().filter(|(_, node)| node.description().is_some_and(|told| told.contains(&details))).map(|(_, node)| node.role()).collect();
    assert_eq!(holders, [Role::Switch], "{language}: {setting}");

    // The pointer on the sentence opens the details without covering the sentence.
    let tooltip = |ctx: &Context| {
        let nodes = ctx.accessibility().nodes;
        let (_, tip) = nodes.iter().find(|(_, node)| node.role() == Role::Tooltip)?;
        let words = tip.value().map(str::to_owned).or_else(|| {
            nodes.iter().filter(|(id, _)| tip.children().contains(id)).find_map(|(_, node)| node.value()).map(str::to_owned)
        })?;
        Some((words, tip.bounds()?))
    };
    assert!(tooltip(&ctx).is_none(), "{language}: {setting}: no bubble before the pointer rests");
    ctx.input.pointer = Some((((sentence.x0 + sentence.x1) / 2.0) as f32, ((sentence.y0 + sentence.y1) / 2.0) as f32));
    frames(&mut ctx, &mut target, &mut app, 20);
    let (words, bubble) = tooltip(&ctx).unwrap_or_else(|| panic!("{language}: {setting}: the pointer on the sentence opens no bubble"));
    assert_eq!(words, details, "{language}: {setting}");
    assert!(
        bubble.x0 >= 0.0 && bubble.x1 <= 870.0 && bubble.y0 >= 0.0 && bubble.y1 <= f64::from(height),
        "{language}: {setting}: the whole hint fits in the window: {bubble:?}",
    );
    let clear = bubble.y0 >= sentence.y1 - 0.5 || bubble.y1 <= sentence.y0 + 0.5;
    assert!(clear, "{language}: {setting}: the bubble opens clear of the sentence: {bubble:?} {sentence:?}");

    config.close();
}

/// The usage data row says what it sends in a sentence that stays on screen under the row's name,
/// and its details are the hint after that sentence, opening clear of it (DESIGN.md: what leaves the
/// PC). The switch is described by the sentence, then the details.
#[test]
fn the_usage_data_hint_and_sentence_stay_visible_in_short_and_tall_windows() {
    use astarot_i18n::keys::config_page::advanced_settings::telemetry as text;
    for language in ["ja", "en"] {
        for height in [654.0, 900.0] {
            check_lead_and_hint(language, height, ("usage_data.send", text::LABEL, text::LEAD, text::DESC));
        }
    }
}

/// Each experimental feature says what turning it on changes beyond it in a sentence under its
/// name, with what it does as the hint after that sentence (DESIGN.md: what a switch changes
/// beyond itself), and the check at start says that it asks at each start, with what it asks and
/// sends as that hint (DESIGN.md: what leaves the PC).
#[test]
fn external_features_and_update_checks_keep_their_leads_while_local_features_use_hints() {
    use astarot_i18n::keys::app_update;
    use astarot_i18n::keys::config_page::experimental_features::items;
    use astarot_i18n::keys::cpui::settings::experimental_features as cpui_experimental;
    let rows: [LeadRow; 8] = [
        ("experimental_features.talk_ai_conversation", items::talk_ai_conversation::LABEL, items::talk_ai_conversation::LEAD, items::talk_ai_conversation::DESC),
        ("experimental_features.talk_ai_codex", items::talk_ai_codex::LABEL, items::talk_ai_codex::LEAD, items::talk_ai_codex::DESC),
        ("experimental_features.talk_ai_proxy", items::talk_ai_proxy::LABEL, items::talk_ai_proxy::LEAD, items::talk_ai_proxy::DESC),
        ("experimental_features.saved_phrases", items::saved_phrases::LABEL, items::saved_phrases::LEAD, cpui_experimental::SAVED_PHRASES_DESC),
        ("experimental_features.avatar_parameters", items::avatar_parameters::LABEL, items::avatar_parameters::LEAD, items::avatar_parameters::DESC),
        ("experimental_features.external_cli_translation", items::external_cli_translation::LABEL, items::external_cli_translation::LEAD, items::external_cli_translation::DESC),
        ("experimental_features.sound_events", items::sound_events::LABEL, items::sound_events::LEAD, items::sound_events::DESC),
        ("updater.check_at_start", app_update::CHECK_AT_START, app_update::CHECK_AT_START_LEAD, app_update::CHECK_AT_START_DESC),
    ];
    for language in ["ja", "en"] {
        for row in rows {
            check_lead_and_hint(language, 1040.0, row);
        }
    }
}

#[test]
fn codex_search_leads_to_the_first_missing_switch_without_enabling_it() {
    let _language = astarot_i18n::testing::use_language("en");
    for (talk, target) in [(false, "experimental_features.talk_ai_conversation"), (true, "experimental_features.talk_ai_codex")] {
        let mut stage = Stage::new();
        stage.app.absent_sections.clear();
        stage.app.config.write_json(keys::EXPERIMENTAL_FEATURES, json!({"talk_ai_conversation":talk,"talk_ai_codex":false})).unwrap();
        let saved = stage.app.config.read_json(keys::EXPERIMENTAL_FEATURES);
        stage.frames(3);
        stage.click(Role::TextInput, "Search settings");
        stage.type_text("Codex");
        stage.click(Role::ListBoxOption, "Codex in Talk AI");
        assert_eq!(stage.frame().revealed_setting().unwrap().id, target);
        assert_eq!(stage.app.config.read_json(keys::EXPERIMENTAL_FEATURES), saved);
    }
}

#[test]
fn a_locked_proxy_result_leads_to_its_switch_without_enabling_it() {
    let _language = astarot_i18n::testing::use_language("en");
    for mouse in [false, true] {
        let mut stage = Stage::new();
        stage.app.absent_sections.clear();
        stage.app.config.write_json(keys::EXPERIMENTAL_FEATURES, json!({"talk_ai_conversation":false,"talk_ai_proxy":false})).unwrap();
        let saved = stage.app.config.read_json(keys::EXPERIMENTAL_FEATURES);
        stage.frames(3);
        stage.click(Role::TextInput, "Search settings");
        stage.type_text("Talk AI proxy conversation");
        stage.key(Key::Down);
        assert!(stage.labels(Role::Status).iter().any(|s| s.contains("Talk AI proxy conversation") && s.contains("Requires")), "{:?}", stage.labels(Role::Status));
        if mouse {
            stage.click(Role::ListBoxOption, "Talk AI proxy conversation");
        } else {
            stage.key(Key::Enter);
        }
        assert_eq!(stage.frame().revealed_setting().unwrap().id, "experimental_features.talk_ai_conversation");
        assert_eq!(stage.app.config.read_json(keys::EXPERIMENTAL_FEATURES), saved);
    }
}

#[test]
fn talk_ai_and_experimental_items_follow_their_prerequisites_in_search() {
    let _language = astarot_i18n::testing::use_language("en");

    // 1. With Talk AI off, searching "ai service" lists "AI service" as locked and leads to the toggle.
    let mut stage = Stage::new();
    stage.app.absent_sections.clear();
    stage.app.config.write_json(keys::EXPERIMENTAL_FEATURES, json!({"talk_ai_conversation": false, "talk_ai_proxy": false, "external_cli_translation": false})).unwrap();
    let saved = stage.app.config.read_json(keys::EXPERIMENTAL_FEATURES);
    stage.frames(3);
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("ai service");
    assert_eq!(stage.labels(Role::ListBoxOption), ["AI service"]);
    stage.key(Key::Down);
    assert!(stage.labels(Role::Status).iter().any(|s| s.contains("AI service") && s.contains("Requires")), "{:?}", stage.labels(Role::Status));
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), PageId::ExperimentalFeatures);
    assert_eq!(stage.frame().revealed_setting().unwrap().id, "experimental_features.talk_ai_conversation");
    assert_eq!(stage.app.config.read_json(keys::EXPERIMENTAL_FEATURES), saved);

    // 2. With Talk AI on and proxy off, "ai service" opens Talk AI directly, while "call names"
    //    leads to the proxy feature toggle without turning it on.
    stage.app.config.write_json(keys::EXPERIMENTAL_FEATURES, json!({"talk_ai_conversation": true, "talk_ai_proxy": false, "external_cli_translation": false})).unwrap();
    stage.frames(3);
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("ai service");
    assert_eq!(stage.labels(Role::ListBoxOption), ["AI service"]);
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), PageId::TalkAi);

    stage.click(Role::TextInput, "Search settings");
    stage.type_text("call names");
    assert_eq!(stage.labels(Role::ListBoxOption), ["Call names"]);
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), PageId::ExperimentalFeatures);
    assert_eq!(stage.frame().revealed_setting().unwrap().id, "experimental_features.talk_ai_proxy");

    // 3. With External CLI translation off, "cli preset" leads to its experimental toggle.
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("cli preset");
    assert_eq!(stage.labels(Role::ListBoxOption), ["CLI preset"]);
    stage.key(Key::Enter);
    assert_eq!(stage.frame().page(), PageId::ExperimentalFeatures);
    assert_eq!(stage.frame().revealed_setting().unwrap().id, "experimental_features.external_cli_translation");
}
