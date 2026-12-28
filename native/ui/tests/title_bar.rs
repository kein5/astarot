//! The Settings screen inside the Segal title bar: what the window buttons do, and that closing
//! takes one path whoever asks.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform as CorePlatform, keys};
use astarot_platform::{
    ChromeButton, ChromeInput, ChromeMetrics, ChromeWaker, Platform, TrayService, TrayState,
    WindowChrome, WindowRect,
};
use astarot_ui::SettingsApp;
use astarot_ui::settings::{
    PAGE_HEADING, TITLE_BAR_CLOSE, TITLE_BAR_CLOSE_TO_TRAY, TITLE_BAR_MAXIMIZE, TITLE_BAR_MINIMIZE,
};
use cpui::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
use cpui::{App, Color, Context, FrameOutput, Key, Offscreen, Window};
use segal_cpui::{FontConfig, SegalTheme};
use serde_json::json;

fn open_temp_config(dir: &Path) -> Arc<Config> {
    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

/// A window chrome that records what it is asked and plays the OS's pointer.
#[derive(Default)]
struct FakeChrome {
    /// Whether there is an OS window to ask: without one every request is refused.
    attached: bool,
    metrics: Mutex<Option<ChromeMetrics>>,
    input: Mutex<ChromeInput>,
    hidden: AtomicBool,
}

impl FakeChrome {
    fn attached() -> Arc<Self> {
        Arc::new(Self {
            attached: true,
            ..Self::default()
        })
    }

    fn click(&self, button: ChromeButton) {
        self.input.lock().unwrap().clicked.push(button);
    }
}

impl WindowChrome for FakeChrome {
    fn sync(&self, metrics: ChromeMetrics, _waker: &ChromeWaker) -> ChromeInput {
        *self.metrics.lock().unwrap() = Some(metrics);
        let mut input = self.input.lock().unwrap();
        ChromeInput {
            native_pointer: self.attached,
            rounded_corners: input.rounded_corners,
            hovered: input.hovered,
            pressed: input.pressed,
            clicked: std::mem::take(&mut input.clicked),
            moved_to: input.moved_to.take(),
            window_menu: input.window_menu.take(),
        }
    }

    fn hide_window(&self) -> bool {
        if self.attached {
            self.hidden.store(true, Ordering::SeqCst);
        }
        self.attached
    }

    fn show_window(&self) -> bool {
        self.hidden.store(false, Ordering::SeqCst);
        self.attached
    }
}

/// A tray icon that is there.
struct ShownTray;

impl TrayService for ShownTray {
    fn is_available(&self) -> bool {
        true
    }
    fn set_state(&self, _state: TrayState) {}
    fn set_tooltip(&self, _tooltip: &str) {}
    fn set_visible(&self, _visible: bool) {}
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: SettingsApp,
    config: Arc<Config>,
    _dir: tempfile::TempDir,
}

impl Stage {
    fn new(platform: Platform, title_bar: bool) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_temp_config(dir.path());
        let font_config = FontConfig::default();
        let font_set = font_config.to_cpui_font_set();
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut app = SettingsApp::new(Arc::clone(&config), platform, font_config)
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        if title_bar {
            let icon = cpui::Bitmap::from_rgba(1, 1, vec![12, 210, 34, 255]).unwrap();
            app = app
                .with_main_window_options(cpui::Options::default().icon(icon))
                .with_custom_title_bar("ASTAROT");
        }
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut stage = Self {
            ctx,
            target: Offscreen::with_fonts(860.0, 640.0, 1.25, &font_set).expect("offscreen target"),
            app,
            config,
            _dir: dir,
        };
        stage.frame();
        stage.frame();
        stage
    }

    fn frame(&mut self) -> FrameOutput {
        self.ctx.frame(&mut self.target, &mut self.app)
    }

    /// The button named `label`: a text, or a key of the locale files in the language shown.
    fn button(&self, label: impl ToString) -> Option<NodeId> {
        let label = label.to_string();
        let tree = self.ctx.accessibility();
        let mut found =
            tree.nodes.iter().filter(|(_, n)| n.role() == Role::Button && n.label() == Some(label.as_str()));
        let node = found.next().map(|(id, _)| *id);
        assert!(found.next().is_none(), "{label} names one button");
        node
    }

    fn focused_label(&self) -> Option<String> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        tree.nodes.iter().find(|(id, _)| *id == focus).and_then(|(_, n)| n.label().map(str::to_owned))
    }

    /// Presses a button as a screen reader's default action does, and draws the frame.
    fn press(&mut self, label: impl ToString) -> FrameOutput {
        let label = label.to_string();
        let node = self.button(&label).unwrap_or_else(|| panic!("no button named {label}"));
        let request = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: node,
            data: None,
        };
        assert!(self.ctx.accessibility_action(request));
        self.frame()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.config.close();
    }
}

fn platform_with(chrome: Arc<dyn WindowChrome>, tray: bool) -> Platform {
    let mut platform = Platform::noop("0.8.0-cpui-test", true);
    platform.chrome = chrome;
    if tray {
        platform.tray = Arc::new(ShownTray);
    }
    platform
}

#[test]
fn title_bar_is_drawn_only_when_asked_and_its_buttons_end_the_tab_order() {
    let _language = astarot_i18n::testing::use_language("ja");
    let plain = Stage::new(Platform::noop("0.8.0-cpui-test", true), false);
    for label in [TITLE_BAR_MINIMIZE, TITLE_BAR_MAXIMIZE, TITLE_BAR_CLOSE] {
        assert_eq!(plain.button(label), None, "the system's decorations need no button of ours");
    }

    let mut stage = Stage::new(Platform::noop("0.8.0-cpui-test", true), true);
    for label in [TITLE_BAR_MINIMIZE, TITLE_BAR_MAXIMIZE, TITLE_BAR_CLOSE] {
        assert!(stage.button(label).is_some(), "{label}");
    }
    // The first Tab stays in the settings; the window buttons are reached backwards at once.
    stage.ctx.input.push_key(Key::Tab);
    stage.frame();
    let first = stage.focused_label().unwrap_or_default();
    let names = [TITLE_BAR_MINIMIZE, TITLE_BAR_MAXIMIZE, TITLE_BAR_CLOSE].map(|key| key.to_string());
    assert!(!names.contains(&first), "Tab starts in the settings, not on a window button: {first}");
    let mut backwards = Vec::new();
    for _ in 0..4 {
        stage.ctx.input.shift = true;
        stage.ctx.input.push_key(Key::Tab);
        stage.frame();
        backwards.push(stage.focused_label().unwrap_or_default());
    }
    stage.ctx.input.shift = false;
    assert_eq!(
        backwards[..3],
        [TITLE_BAR_CLOSE, TITLE_BAR_MAXIMIZE, TITLE_BAR_MINIMIZE].map(|key| key.to_string()),
        "the window buttons are the last three stops"
    );
    assert_ne!(backwards[3], TITLE_BAR_MINIMIZE.to_string(), "before them come the settings");
}

#[test]
fn the_caption_and_the_room_beside_the_search_share_one_backdrop() {
    for custom in [false, true] {
        let stage = Stage::new(Platform::noop("0.8.0-cpui-test", true), custom);
        let shot = stage.target.snapshot();
        let search = stage.app.settings_frame().layout().search;
        assert!(search.h > 0.0);
        // The gutter left of the panes stays clear of text, fields and the window border. It is the
        // ground the panes stand on, with and without a caption of our own.
        let gutter = |y: u32| shot.pixels[(y * shot.width + 6) as usize];
        let by_search = ((search.y + search.h * 0.5) * 1.25) as u32;
        assert!((5..=by_search).all(|y| gutter(y) == gutter(5)));
        let palette = astarot_ui::settings::theme_from_config(&stage.config, true).palette;
        let color = palette.rail;
        let byte = |v: f32| (v * 255.0).round() as u32;
        assert_eq!(gutter(5) & 0x00ff_ffff, (byte(color.r) << 16) | (byte(color.g) << 8) | byte(color.b));
    }
}

#[test]
fn title_bar_shows_the_main_window_icon_without_announcing_it_twice() {
    let stage = Stage::new(Platform::noop("0.8.0-cpui-test", true), true);
    // At 125% the workspace starts at row 60. The icon has equal space above and below.
    let shot = stage.target.snapshot();
    let search = stage.app.settings_frame().layout().search;
    assert_eq!((search.y * 1.25).round(), 80.0, "the search field stays in place");
    let mut icon = (0..60).filter(|y| shot.pixels[(y * shot.width + 33) as usize] & 0x00ff_ffff == 0x0cd222);
    let top = icon.next().expect("top of the icon");
    let bottom = icon.next_back().expect("bottom of the icon");
    assert!(top.abs_diff(59 - bottom) <= 1, "icon spans rows {top} to {bottom}");
    let tree = stage.ctx.accessibility();
    assert!(tree.nodes.iter().all(|(_, node)| node.role() != Role::Image || node.label() != Some("ASTAROT")));
}

#[test]
fn border_bends_where_the_os_rounds_the_window() {
    let _language = astarot_i18n::testing::use_language("ja");
    let chrome = FakeChrome::attached();
    let mut stage = Stage::new(platform_with(chrome.clone(), false), true);
    let corner = |stage: &Stage| stage.target.snapshot().pixels[0] & 0x00ff_ffff;
    let side = |stage: &Stage| {
        let shot = stage.target.snapshot();
        shot.pixels[(300 * shot.width) as usize] & 0x00ff_ffff
    };
    assert_eq!(corner(&stage), side(&stage), "square window: the border reaches the corner");
    chrome.input.lock().unwrap().rounded_corners = true;
    stage.frame();
    stage.frame();
    assert_ne!(corner(&stage), side(&stage), "rounded window: the corner pixel is outside the border");
}

#[test]
fn heading_names_the_page_and_leaves_the_app_name_to_the_title_bar() {
    let _language = astarot_i18n::testing::use_language("ja");
    let stage = Stage::new(Platform::noop("0.8.0-cpui-test", true), true);
    let tree = stage.ctx.accessibility();
    let texts: Vec<String> = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| n.value().or(n.label()).map(str::to_owned))
        .collect();
    let heading = PAGE_HEADING.to_string();
    assert!(texts.contains(&heading), "the heading: {heading}");
    assert!(!heading.contains("ASTAROT"));
    assert_eq!(texts.iter().filter(|t| t.as_str() == "ASTAROT").count(), 1, "the app is named once, in the title bar");
    assert!(texts.iter().all(|t| !t.starts_with("ASTAROT 設定")), "and not again in the heading");
}

#[test]
fn chrome_learns_where_the_title_bar_is() {
    let _language = astarot_i18n::testing::use_language("ja");
    let chrome = FakeChrome::attached();
    let mut stage = Stage::new(platform_with(chrome.clone(), false), true);
    let metrics = chrome.metrics.lock().unwrap().expect("synced each frame");
    // At 125% each size is a whole number of physical pixels: border 1, bar 43 + 15 of workspace padding, button 55.
    let physical = |logical: f32| logical * metrics.scale_factor;
    assert_eq!(metrics.scale_factor, 1.25);
    assert_eq!(
        (physical(metrics.frame_inset), physical(metrics.bar_bottom), physical(metrics.button_width)),
        (1.0, 59.0, 55.0)
    );
    let palette = SegalTheme::default().palette;
    let rgb = |color: Color| {
        let byte = |v: f32| (v * 255.0).round() as u32;
        (byte(color.r) << 16) | (byte(color.g) << 8) | byte(color.b)
    };
    assert_eq!(metrics.frame_color, rgb(palette.border));
    stage.ctx.set_window_maximized(true);
    stage.frame();
    let metrics = chrome.metrics.lock().unwrap().expect("synced each frame");
    assert_eq!((metrics.bar_bottom * 1.25, metrics.frame_inset), (58.0, 0.0), "no border when maximized");
    stage.ctx.set_window_focused(false);
    stage.frame();
    let metrics = chrome.metrics.lock().unwrap().expect("synced each frame");
    assert_eq!(metrics.frame_color, rgb(palette.surface), "the quieter border of a window that is not active");
}

#[test]
fn os_clicks_on_the_window_buttons_minimize_and_maximize() {
    let _language = astarot_i18n::testing::use_language("ja");
    let chrome = FakeChrome::attached();
    let mut stage = Stage::new(platform_with(chrome.clone(), false), true);
    chrome.click(ChromeButton::Minimize);
    let output = stage.frame();
    assert!(output.minimize_window);
    assert_eq!(output.window_maximized, None);

    chrome.click(ChromeButton::Maximize);
    let output = stage.frame();
    assert_eq!(output.window_maximized, Some(true));
    stage.ctx.set_window_maximized(true);
    stage.frame();
    chrome.click(ChromeButton::Maximize);
    let output = stage.frame();
    assert_eq!(output.window_maximized, Some(false), "the same button restores");

    let output = stage.frame();
    assert!(!output.minimize_window && output.window_maximized.is_none(), "a click acts once");

    // Two clicks before one frame toggle twice: the window stays as it is.
    chrome.click(ChromeButton::Maximize);
    chrome.click(ChromeButton::Maximize);
    let output = stage.frame();
    assert_eq!(output.window_maximized, None, "maximize and restore cancel out");
    for _ in 0..3 {
        chrome.click(ChromeButton::Maximize);
    }
    let output = stage.frame();
    assert_eq!(output.window_maximized, Some(false), "three clicks are one toggle");
}

#[test]
fn keyboard_and_screen_reader_reach_the_same_actions() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(Platform::noop("0.8.0-cpui-test", true), true);
    let output = stage.press(TITLE_BAR_MINIMIZE);
    assert!(output.minimize_window);
    let output = stage.press(TITLE_BAR_MAXIMIZE);
    assert_eq!(output.window_maximized, Some(true));

    // Shift+Tab from nowhere lands on the close button's neighbor chain; Space presses.
    for _ in 0..3 {
        stage.ctx.input.shift = true;
        stage.ctx.input.push_key(Key::Tab);
        stage.frame();
    }
    stage.ctx.input.shift = false;
    assert_eq!(stage.focused_label(), Some(TITLE_BAR_MINIMIZE.to_string()));
    stage.ctx.input.push_key(Key::Space);
    let output = stage.frame();
    assert!(output.minimize_window, "Space on the focused minimize button minimizes");
}

#[test]
fn window_moved_by_the_user_is_saved_as_the_tauri_app_saves_it() {
    let _language = astarot_i18n::testing::use_language("ja");
    let chrome = FakeChrome::attached();
    let mut stage = Stage::new(platform_with(chrome.clone(), false), true);
    let built_in = astarot_core::config::SavedWindowGeometry { x_pos: 0, y_pos: 0, width: 870, height: 654 };
    assert_eq!(stage.config.read(keys::MAIN_WINDOW_GEOMETRY), built_in, "frames alone save no place");

    // The outer rectangle in physical pixels, under the names the setting has.
    chrome.input.lock().unwrap().moved_to = Some(WindowRect { x: -1200, y: 48, width: 1088, height: 818 });
    stage.frame();
    let saved = astarot_core::config::SavedWindowGeometry { x_pos: -1200, y_pos: 48, width: 1088, height: 818 };
    // Saved by a thread of its own, so that the frame does not wait for the file.
    let saved_soon = |config: &Config, wanted: &astarot_core::config::SavedWindowGeometry| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while config.read(keys::MAIN_WINDOW_GEOMETRY) != *wanted && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        config.read(keys::MAIN_WINDOW_GEOMETRY)
    };
    assert_eq!(saved_soon(&stage.config, &saved), saved);
    assert_eq!(stage.app.snapshot().last_error, None);

    // Reported once: later frames leave the setting alone.
    stage.frame();
    assert_eq!(stage.config.read(keys::MAIN_WINDOW_GEOMETRY), saved);

    // Several moves between two saves: the last one is what stays, and closing waits for it.
    for x in [10, 20, 30] {
        chrome.input.lock().unwrap().moved_to = Some(WindowRect { x, y: 48, width: 1088, height: 818 });
        stage.frame();
    }
    assert!(stage.app.close_requested(Window::MAIN), "no tray: closing quits");
    let last = astarot_core::config::SavedWindowGeometry { x_pos: 30, y_pos: 48, width: 1088, height: 818 };
    assert_eq!(stage.config.read(keys::MAIN_WINDOW_GEOMETRY), last, "saved by the time closing returns");
}

#[test]
fn close_button_asks_cpui_so_that_one_guard_decides() {
    let _language = astarot_i18n::testing::use_language("ja");
    let chrome = FakeChrome::attached();
    let mut stage = Stage::new(platform_with(chrome.clone(), false), true);
    chrome.click(ChromeButton::Close);
    let output = stage.frame();
    assert!(output.request_close, "CPUI asks close_requested, as for Alt+F4 and the window menu");
    assert!(!output.close_window && !output.quit, "the window waits for close_requested");

    // What CPUI then asks.
    assert!(stage.app.close_requested(Window::MAIN), "no tray: closing quits");
    assert!(!chrome.hidden.load(Ordering::SeqCst));
}

#[test]
fn close_button_without_an_os_window_asks_cpui_too() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(Platform::noop("0.8.0-cpui-test", true), true);
    let output = stage.press(TITLE_BAR_CLOSE);
    assert!(output.request_close && !output.close_window, "close_requested decides");
}

#[test]
fn a_right_click_on_the_caption_opens_the_window_menu_there() {
    let _language = astarot_i18n::testing::use_language("ja");
    let chrome = FakeChrome::attached();
    let mut stage = Stage::new(platform_with(chrome.clone(), false), true);
    chrome.input.lock().unwrap().window_menu = Some((300.0, 12.0));
    assert_eq!(stage.frame().window_menu, Some((300.0, 12.0)));
    assert_eq!(stage.frame().window_menu, None, "once");
}

#[test]
fn with_a_tray_icon_closing_hides_the_window_and_says_so_beforehand() {
    let _language = astarot_i18n::testing::use_language("ja");
    let chrome = FakeChrome::attached();
    let mut stage = Stage::new(platform_with(chrome.clone(), true), true);
    assert!(stage.app.close_hides_to_tray());
    assert!(stage.button(TITLE_BAR_CLOSE_TO_TRAY).is_some(), "the name tells what closing does");
    assert_eq!(stage.button(TITLE_BAR_CLOSE), None);

    assert!(!stage.app.close_requested(Window::MAIN), "the app keeps running");
    assert!(chrome.hidden.load(Ordering::SeqCst), "and the window is hidden, not destroyed");
}

#[test]
fn a_tray_icon_without_a_way_to_hide_the_window_still_lets_it_close() {
    let _language = astarot_i18n::testing::use_language("ja");
    // Linux today: the system's decorations, and no chrome to hide the window with.
    let mut stage = Stage::new(platform_with(Arc::new(astarot_platform::NoopWindowChrome), true), false);
    assert!(stage.app.close_requested(Window::MAIN), "never a window that cannot be closed");
}

#[test]
fn button_names_are_the_words_of_the_japanese_locale_file() {
    let _language = astarot_i18n::testing::use_language("ja");
    let locale = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales/ja.yml");
    let text = std::fs::read_to_string(&locale).expect("locales/ja.yml");
    let studio = text.split("\n  studio:").nth(1).or_else(|| text.split("\nstudio:").nth(1));
    let studio = studio.expect("the studio section");
    let value = |key: &str| {
        let line = studio
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{key}:")))
            .unwrap_or_else(|| panic!("studio.{key}"));
        line.split_once(':').unwrap().1.trim().trim_matches('"').to_owned()
    };
    assert_eq!(value("minimize"), TITLE_BAR_MINIMIZE.to_string());
    assert_eq!(value("maximize"), TITLE_BAR_MAXIMIZE.to_string());
    assert_eq!(value("close"), TITLE_BAR_CLOSE.to_string());
    assert_eq!(value("close_to_tray"), TITLE_BAR_CLOSE_TO_TRAY.to_string());
}

#[test]
fn window_buttons_and_the_heading_are_in_english_when_the_ui_language_is_english() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::new(platform_with(FakeChrome::attached(), true), true);
    for name in ["Minimize window", "Maximize or restore window", "Close (keeps running in the tray)"] {
        assert!(stage.button(name).is_some(), "{name}");
    }
    assert_eq!(PAGE_HEADING.to_string(), "Settings");

    let mut plain = Stage::new(Platform::noop("0.8.0-cpui-test", true), true);
    assert!(plain.button("Close application").is_some(), "without a tray icon the button quits");
    let output = plain.press("Minimize window");
    assert!(output.minimize_window);
}
