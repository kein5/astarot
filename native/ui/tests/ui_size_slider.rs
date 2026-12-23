//! The UI size slider of the Settings screen: when it saves, and the way back to 100%.

use std::path::Path;
use std::sync::Arc;

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform as CorePlatform, keys};
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use astarot_ui::settings_frame::PageId;
use cpui::{Context, Offscreen};
use segal_cpui::FontConfig;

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

#[test]
fn tab_reaches_restart_between_the_font_and_size_in_both_directions() {
    // At 300 px the select and Restart cannot fit together. At 340 px they
    // fit once the newly added button has its first layout.
    for height in [300.0, 340.0] {
        check_restart_order(height);
    }
}

fn check_restart_order(height: f32) {
    use cpui::Key;

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().unwrap();
    let config = open_temp_config(dir.path());
    config.write(keys::UI_SCALING, 200).unwrap();
    let platform = Platform::noop("test", true);
    let commands = Arc::clone(&platform.commands);
    let fonts = FontConfig::default();
    let mut target = Offscreen::with_fonts(400.0, height, 1.0, &fonts.to_cpui_font_set()).unwrap();
    let mut app = SettingsApp::new(config, platform, fonts).with_bench_disabled();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    assert!(app.settings_frame_mut().open_setting("display.font"));
    for _ in 0..4 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    ctx.input.push_key(Key::Down);
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    assert!(app.font_waits_for_restart());
    for (back, expected) in [(false, "今すぐ再起動"), (false, "UIサイズ"), (true, "今すぐ再起動"), (true, "使用フォント")] {
        ctx.input.shift = back;
        ctx.input.push_key(Key::Tab);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let tree = ctx.accessibility();
        let node = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
        assert_eq!(node.label(), Some(expected));
        let bounds = node.bounds().unwrap();
        assert!(bounds.y0 >= 0.0 && bounds.y1 <= f64::from(height), "{expected}: {bounds:?}");
    }
    assert!(commands.drain().is_empty(), "moving focus must not restart the app");
}

/// Each step of the size draws the settings anew, and some of them in another layout.
#[test]
fn the_keyboard_sets_the_ui_size_from_end_to_end() {
    use cpui::Key;

    let _language = astarot_i18n::testing::use_language("ja");
    // The default window, and one that is wide at 100% and narrow at 200%.
    for (width, height) in [(870.0, 654.0), (1280.0, 720.0)] {
        let dir = tempfile::tempdir().unwrap();
        let config = open_temp_config(dir.path());
        let fonts = FontConfig::default();
        let mut target = Offscreen::with_fonts(width, height, 1.0, &fonts.to_cpui_font_set()).unwrap();
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("test", true), fonts).with_bench_disabled();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut press = |ctx: &mut Context, app: &mut SettingsApp, key: Key| {
            ctx.input.push_key(key);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, app);
            }
            let tree = ctx.accessibility();
            tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, node)| node.label().map(str::to_owned))
        };
        app.settings_frame_mut().open_page(PageId::Appearance);
        assert!((0..80).any(|_| press(&mut ctx, &mut app, Key::Tab).as_deref() == Some("UIサイズ")));
        for (key, end) in [(Key::Right, 200), (Key::Left, 40), (Key::Right, 100)] {
            while config.read(keys::UI_SCALING) != end {
                let before = config.read(keys::UI_SCALING);
                let focused = press(&mut ctx, &mut app, key);
                let now = config.read(keys::UI_SCALING);
                assert_eq!(focused.as_deref(), Some("UIサイズ"), "{width}×{height}, from {before}% to {now}%");
                assert_ne!(now, before, "{width}×{height}: the key changes the size");
            }
        }
    }
}

/// The UI size slider saves when it is let go (`DESIGN.md`): while the pointer holds it, the
/// number follows the pointer and neither the setting nor the screen's size changes.
#[test]
fn ui_size_slider_saves_when_it_is_let_go_and_can_go_back_to_100_percent() {
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    app.settings_frame_mut().open_page(PageId::Appearance);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(config.read(keys::UI_SCALING), 100);

    let slider = |ctx: &mut Context| {
        let nodes = ctx.accessibility().nodes;
        let (_, node) = nodes.iter().find(|(_, n)| n.role() == Role::Slider).expect("the UI size slider");
        (node.bounds().expect("the slider's place"), node.numeric_value().expect("the slider's value"))
    };
    let reset_button = |ctx: &mut Context| {
        let nodes = ctx.accessibility().nodes;
        let (id, node) = nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some("100%に戻す"))
            .expect("the button back to 100%");
        (*id, node.is_disabled())
    };
    assert!(reset_button(&mut ctx).1, "at 100% there is nothing to go back from");

    // Press the slider near its right end and hold: 100% to somewhere above 150%.
    let (track, _) = slider(&mut ctx);
    let y = ((track.y0 + track.y1) / 2.0) as f32;
    let x_at = |fraction: f64| (track.x0 + (track.x1 - track.x0) * fraction) as f32;
    ctx.input.pointer = Some((x_at(0.8), y));
    ctx.input.pressed = true;
    ctx.input.down = true;
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.pressed = false;
    let _ = ctx.frame(&mut target, &mut app);
    let (_, held_at) = slider(&mut ctx);
    assert!(held_at > 150.0, "the slider follows the pointer: {held_at}");
    assert_eq!(config.read(keys::UI_SCALING), 100, "nothing is saved while the slider is held");
    assert_eq!(app.theme().ui_scaling_percent, 100, "the screen keeps its size while the slider is held");
    assert_eq!(app.snapshot().save_count, 0);
    // The number beside the slider is the size it will give, not a saved size that was refused.
    let said = |ctx: &mut Context, needle: &str| {
        ctx.accessibility().nodes.iter().any(|(_, n)| n.value().is_some_and(|value| value == needle))
    };
    assert!(said(&mut ctx, &format!("{held_at}%")), "the number beside the slider says {held_at}%");

    // Drag on, still held: the last place counts, and still nothing is saved.
    ctx.input.pointer = Some((x_at(0.3), y));
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    let (_, dragged_to) = slider(&mut ctx);
    assert!(dragged_to < 100.0 && dragged_to % 10.0 == 0.0, "on a step below 100%: {dragged_to}");
    assert_eq!(config.read(keys::UI_SCALING), 100);
    assert_eq!(app.theme().ui_scaling_percent, 100);

    // Let go: now the size is saved and the screen takes it.
    ctx.input.down = false;
    ctx.input.released = true;
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.released = false;
    let _ = ctx.frame(&mut target, &mut app);
    let saved: i64 = config.read(keys::UI_SCALING);
    assert_eq!(saved as f64, dragged_to, "saved once the slider is let go");
    assert_eq!(app.theme().ui_scaling_percent, saved);

    // Back to 100% with the button, which then has nothing left to do.
    ctx.input.pointer = None;
    let _ = ctx.frame(&mut target, &mut app);
    let (button, disabled) = reset_button(&mut ctx);
    assert!(!disabled);
    assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
        action: cpui::accesskit::Action::Click,
        target_tree: cpui::accesskit::TreeId::ROOT,
        target_node: button,
        data: None,
    }));
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(config.read(keys::UI_SCALING), 100);
    assert_eq!(app.theme().ui_scaling_percent, 100);
    assert_eq!(slider(&mut ctx).1, 100.0);
    assert!(reset_button(&mut ctx).1);

    // In English too.
    drop(_language);
    let _language = astarot_i18n::testing::use_language("en");
    let _ = ctx.frame(&mut target, &mut app);
    let nodes = ctx.accessibility().nodes;
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some("Back to 100%")));

    // Leaving Appearance while still dragging the slider finishes the drag and saves the value.
    let (track, _) = slider(&mut ctx);
    let y = ((track.y0 + track.y1) / 2.0) as f32;
    let x_at = |fraction: f64| (track.x0 + (track.x1 - track.x0) * fraction) as f32;
    ctx.input.pointer = Some((x_at(0.8), y));
    ctx.input.pressed = true;
    ctx.input.down = true;
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.pressed = false;
    let _ = ctx.frame(&mut target, &mut app);
    let (_, dragged_before_leave) = slider(&mut ctx);
    assert!(dragged_before_leave > 150.0, "dragged value: {dragged_before_leave}");
    assert_eq!(config.read(keys::UI_SCALING), 100, "not saved yet while held on Appearance");
    app.settings_frame_mut().open_page(PageId::Translation);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    let saved_after_leave: i64 = config.read(keys::UI_SCALING);
    assert_eq!(saved_after_leave as f64, dragged_before_leave, "leaving Appearance must commit the dragged size");
    assert_eq!(app.theme().ui_scaling_percent, saved_after_leave);
    config.close();
}

#[test]
fn the_slider_and_reset_fit_after_narrowing_at_double_size() {
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().unwrap();
    let config = open_temp_config(dir.path());
    config.write(keys::UI_SCALING, 200).unwrap();
    let fonts = FontConfig::default();
    let set = fonts.to_cpui_font_set();
    let mut app = SettingsApp::new(config, Platform::noop("test", true), fonts).with_bench_disabled();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    app.settings_frame_mut().open_page(PageId::Appearance);
    for width in [400.0, 870.0, 400.0] {
        let mut target = Offscreen::with_fonts(width, 510.0, 1.0, &set).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let nodes = ctx.accessibility().nodes;
        let slider = nodes.iter().find(|(_, n)| n.role() == Role::Slider).unwrap().1.bounds().unwrap();
        let reset = nodes.iter().find(|(_, n)| n.label() == Some("100%に戻す")).unwrap().1.bounds().unwrap();
        assert!(slider.width() >= 80.0 && slider.x1 <= width as f64, "{slider:?}");
        assert!(reset.x1 <= width as f64 && reset.width() > 0.0, "{reset:?}");
        assert!(nodes.iter().any(|(_, n)| n.value() == Some("200%")));
    }
}

/// A new size lays the page out again, with the rows over the slider taller or shorter. The
/// slider and the way back to 100% stay where the user can go on with them, also in a window that
/// is too low for the page to scroll on its own at the new size.
#[test]
fn the_slider_and_reset_stay_in_view_when_the_size_changes() {
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("ja");
    // With a smaller size the slider is further down than the lower window is high.
    for (from, to, height) in [(100, 150, 654.0), (100, 200, 654.0), (200, 120, 480.0)] {
        let dir = tempfile::tempdir().unwrap();
        let config = open_temp_config(dir.path());
        config.write(keys::UI_SCALING, from).unwrap();
        let fonts = FontConfig::default();
        let mut target = Offscreen::with_fonts(870.0, height, 1.0, &fonts.to_cpui_font_set()).unwrap();
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("test", true), fonts).with_bench_disabled();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        assert!(app.settings_frame_mut().open_setting("display.scaling"));
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let place = |ctx: &Context, role: Role| {
            let nodes = ctx.accessibility().nodes;
            let label = if role == Role::Slider { "UIサイズ" } else { "100%に戻す" };
            nodes.iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).unwrap().1.bounds().unwrap()
        };
        // The thumb is 16 px wide and stays inside the track.
        let track = place(&ctx, Role::Slider);
        let x = track.x0 + 8.0 + (track.width() - 16.0) * f64::from(to - 40) / 160.0;
        ctx.input.pointer = Some((x as f32, ((track.y0 + track.y1) / 2.0) as f32));
        for (pressed, down, released) in [(true, true, false), (false, false, true), (false, false, false)] {
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (pressed, down, released);
            let _ = ctx.frame(&mut target, &mut app);
        }
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let saved: i64 = config.read(keys::UI_SCALING);
        assert_eq!(saved, i64::from(to));
        let body = app.last_layout().unwrap().body_rect;
        for role in [Role::Slider, Role::Button] {
            let at = place(&ctx, role);
            let (top, bottom) = (f64::from(body.y), f64::from(body.y + body.h));
            assert!(at.y0 >= top && at.y1 <= bottom, "{from}% to {to}%: {role:?} at {at:?} in {body:?}");
        }
        // Only the change brings it into view: the page scrolls on from there.
        let kept = place(&ctx, Role::Slider);
        ctx.input.pointer = Some((body.x + 8.0, body.y + body.h / 2.0));
        ctx.input.scroll = -2000.0;
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let scrolled = place(&ctx, Role::Slider);
        assert!(scrolled.y0 > kept.y0 + 1.0, "{from}% to {to}%: the wheel moves {kept:?} to {scrolled:?}");
        config.close();
    }
}
