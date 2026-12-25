//! The mark and the restart button of a setting whose change waits for the app to start again.

use std::sync::Arc;

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform as CorePlatform, keys};
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use astarot_ui::settings_frame::PageId;
use cpui::{Context, Key, Offscreen};
use segal_cpui::FontConfig;

/// A change that waits for a restart is marked on its own row, for as long as it waits: the
/// badge 「再起動が必要」 with the button 「今すぐ再起動」 under it (`DESIGN.md`). The button asks
/// for the restart; nothing restarts by itself.
#[test]
fn a_change_that_waits_for_a_restart_is_marked_on_its_row_and_offers_the_restart() {
    use astarot_platform::AppCommand;
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let gpu = serde_json::json!({
        "device": "directml",
        "device_index": 0,
        "device_name": "DirectML GPU 0",
        "compute_types": ["auto", "float16", "int8"],
        "restart_required": true
    });
    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![Environment::cpu_device(), gpu],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    let config = Config::open_with(env, MemoryStore::new());
    let platform = Platform::noop("0.8.0-cpui-test", true);
    let commands = Arc::clone(&platform.commands);
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), platform, font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    let _ = ctx.frame(&mut target, &mut app);

    // Where the badges and the restart buttons are, top to bottom, and the selects by name.
    struct Shown {
        badges: Vec<f64>,
        buttons: Vec<(cpui::accesskit::NodeId, f64)>,
        selects: Vec<(String, f64, f64)>,
    }
    let shown = |ctx: &mut Context| {
        let nodes = ctx.accessibility().nodes;
        let top = |n: &cpui::accesskit::Node| n.bounds().map_or(0.0, |b| b.y0);
        let mut found = Shown { badges: Vec::new(), buttons: Vec::new(), selects: Vec::new() };
        for (id, node) in &nodes {
            if node.role() == Role::Status && node.label() == Some("再起動が必要") {
                found.badges.push(top(node));
            }
            if node.role() == Role::Button && node.label() == Some("今すぐ再起動") {
                found.buttons.push((*id, top(node)));
            }
            if node.role() == Role::ComboBox {
                let bottom = node.bounds().map_or(0.0, |b| b.y1);
                found.selects.push((node.label().unwrap_or_default().to_owned(), top(node), bottom));
            }
        }
        found
    };
    // The mark of the row named `row` stands under that row's select and above the next row.
    let assert_marked = |found: &Shown, row: &str, next_row: Option<&str>, index: usize| {
        let (_, _, select_bottom) = found.selects.iter().find(|(name, ..)| name == row).expect("the row's select");
        let badge = found.badges[index];
        let (_, button) = found.buttons[index];
        assert!(badge >= *select_bottom, "{row}: the badge is under the control: {badge} vs {select_bottom}");
        assert!(button > badge, "{row}: the button is under the badge: {button} vs {badge}");
        if let Some(next_row) = next_row {
            let (_, next_top, _) = found.selects.iter().find(|(name, ..)| name == next_row).expect("the next select");
            assert!(button < *next_top, "{row}: the mark belongs to its own row: {button} vs {next_top}");
        }
    };

    // The note on the page's heading: what it says about when changes apply.
    let heading_says = |ctx: &mut Context, words: &str| {
        ctx.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    };
    const APPLIES_NOW: &str = "APIキーはEnterで保存します。ほかの変更は自動で保存します。";
    const WAITS: &str = "再起動を待つ変更があります。ほかの変更はすぐに反映されます";

    // The saved language is the one the screen is in, as in a run of the app: no restart waits for it.
    config.write(keys::UI_LANGUAGE, "ja".to_string()).expect("language");
    app.settings_frame_mut().open_page(PageId::Translation);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    let at_start = shown(&mut ctx);
    assert!(at_start.badges.is_empty() && at_start.buttons.is_empty(), "nothing waits at the start");
    assert!(heading_says(&mut ctx, APPLIES_NOW) && !heading_says(&mut ctx, WAITS));
    assert!(!app.font_waits_for_restart() && !app.compute_device_waits_for_restart());

    // Another font (on the appearance page): Tab to the font select and take the next choice.
    let open_page = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, page: PageId| {
        app.settings_frame_mut().open_page(page);
        let _ = ctx.frame(target, app);
        let _ = ctx.frame(target, app);
    };
    open_page(&mut ctx, &mut target, &mut app, PageId::Appearance);
    for _ in 0..40 {
        ctx.input.push_key(Key::Tab);
        let _ = ctx.frame(&mut target, &mut app);
        let tree = ctx.accessibility();
        if tree.nodes.iter().find(|(nid, _)| *nid == tree.focus).and_then(|(_, n)| n.label()) == Some("使用フォント") {
            break;
        }
    }
    ctx.input.push_key(Key::Down);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    let chosen: String = config.read(keys::FONT_FAMILY);
    assert!(!chosen.is_empty(), "another font is saved: {chosen:?}");
    assert!(app.font_waits_for_restart());
    let with_font = shown(&mut ctx);
    assert_eq!((with_font.badges.len(), with_font.buttons.len()), (1, 1), "the font's row is marked");
    assert!(heading_says(&mut ctx, WAITS) && !heading_says(&mut ctx, APPLIES_NOW), "the heading says a change waits");
    assert_marked(&with_font, "使用フォント", None, 0);

    // The mark stays while other settings change: it is not a passing line of status.
    // (The restart button is the next stop after its select, then the UI size slider.)
    for _ in 0..2 {
        ctx.input.push_key(Key::Tab);
        let _ = ctx.frame(&mut target, &mut app);
    }
    ctx.input.push_key(Key::Right);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(config.read(keys::UI_SCALING), 110, "the next setting changed");
    assert_eq!(shown(&mut ctx).badges.len(), 1, "the mark outlasts the next change");

    // A device that works after a restart (on the translation page): its row is marked too,
    // and each page keeps its own row's mark.
    assert!(app.select_compute_device("directml", 0));
    open_page(&mut ctx, &mut target, &mut app, PageId::Translation);
    assert!(app.compute_device_waits_for_restart());
    let with_device = shown(&mut ctx);
    assert_eq!((with_device.badges.len(), with_device.buttons.len()), (1, 1));
    assert_marked(&with_device, "AI翻訳の処理デバイス", Some("処理タイプ"), 0);

    // Back on the processor: nothing of the device's waits any more, and its mark goes,
    // while the font's mark stays on the appearance page.
    assert!(app.select_compute_device("cpu", 0));
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert!(shown(&mut ctx).badges.is_empty());
    open_page(&mut ctx, &mut target, &mut app, PageId::Appearance);
    let font_only = shown(&mut ctx);
    assert_eq!(font_only.badges.len(), 1);

    // The button asks for the restart and does nothing else: the app is asked through the
    // same inbox as the tray, and only once pressed.
    assert!(commands.drain().is_empty(), "nothing restarts by itself");
    assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
        action: cpui::accesskit::Action::Click,
        target_tree: cpui::accesskit::TreeId::ROOT,
        target_node: font_only.buttons[0].0,
        data: None,
    }));
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(commands.drain(), [AppCommand::Restart]);
    assert!(!commands.restart_marked(), "the mark of the new run is set as the app quits for the command");

    // In English.
    drop(_language);
    let _language = astarot_i18n::testing::use_language("en");
    let _ = ctx.frame(&mut target, &mut app);
    let nodes = ctx.accessibility().nodes;
    assert!(nodes.iter().any(|(_, n)| n.value() == Some("Restart needed")));
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some("Restart now")));
    config.close();
}
