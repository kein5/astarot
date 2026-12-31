use std::path::Path;
use std::sync::Arc;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment as CoreEnvironment, Platform as CorePlatform, keys};
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use astarot_ui::settings_frame::PageId;
use astarot_ui::font_downloads::{strategy, configure, font_set, installed};
use cpui::accesskit::Role;
use cpui::{Context, Key, Offscreen};
use segal_cpui::{FontConfig, FontStrategy};
use serde_json::json;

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
fn show_every_page(config: &Config) {
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    config.write_json(keys::EXPERIMENTAL_FEATURES, json!({ "saved_phrases": true, "talk_ai_conversation": true })).expect("features");
}

#[test]
fn only_an_explicit_family_or_a_verified_download_precedes_system_fonts() {
    let dir = tempfile::tempdir().unwrap();
    for (language, tag) in [("en", "en"), ("ja", "ja"), ("ko-KR", "ko"), ("zh-Hans", "zh-cn"), ("zh-Hant", "zh-tw")] {
        let config = configure(FontConfig::default().with_strategy(strategy(dir.path(), language, None)), language);
        let fonts = font_set(&config);
        let expected: Vec<_> = installed(tag).into_iter().map(|name| cpui::FontSpec::Name(name.into())).collect();
        assert_eq!(fonts.ui, expected);
        assert_eq!(fonts.cjk_language.as_deref(), Some(tag));
    }
    let file = strategy(dir.path(), "ko", Some(" custom.ttf "));
    let config = FontConfig::from_user_family("Meiryo").with_strategy(file);
    assert_eq!(font_set(&config).ui.get(1), Some(&cpui::FontSpec::Path("custom.ttf".into())));
    assert_eq!(strategy(dir.path(), "ko", Some(" ")), FontStrategy::OsJapanese);
}

#[test]
fn keyboard_opens_the_review_without_downloading() {
    let _turn = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().unwrap();
    let config = open_config(dir.path());
    show_every_page(&config);
    let fonts = configure(FontConfig::default(), "en");
    let mut target = Offscreen::with_fonts(1000., 800., 1., &font_set(&fonts)).unwrap();
    let mut app = SettingsApp::new(config.clone(), Platform::noop("test", true), fonts)
        .with_close_config_on_exit(false).with_bench_disabled();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    app.settings_frame_mut().open_page(PageId::Appearance);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut app); }
    if !cfg!(target_os = "linux") && astarot_ops::downloads::fonts::FONTS.iter().all(|font| installed(font.tag).is_some()) {
        assert!(!ctx.accessibility().nodes.iter().any(|(_, node)| node.label() == Some("Download UI fonts")));
        config.close();
        return;
    }
    for _ in 0..80 {
        let tree = ctx.accessibility();
        if tree.nodes.iter().any(|(id, node)| *id == tree.focus && node.role() == Role::Button && node.label() == Some("Download UI fonts")) {
            ctx.input.keys.push(Key::Enter);
            for _ in 0..4 { let _ = ctx.frame(&mut target, &mut app); }
            let tree = ctx.accessibility();
            let labels = tree.nodes.iter().flat_map(|(_, n)| [n.label(), n.value()]).flatten().collect::<Vec<_>>();
            assert!(labels.iter().any(|s| s.contains("SIL Open Font License 1.1")), "{labels:?}");
            assert!(labels.contains(&"Details"));
            assert!(!labels.iter().any(|s| s.contains("Copyright") || s.contains("https://") || s.contains("ui-fonts") || s.contains(" bytes")));
            for _ in 0..15 {
                let tree = ctx.accessibility();
                if tree.nodes.iter().any(|(id, node)| *id == tree.focus && node.label() == Some("Details")) {
                    ctx.input.keys.push(Key::Enter);
                    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut app); }
                    break;
                }
                ctx.input.keys.push(Key::Tab);
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let expanded = tree.nodes.iter().flat_map(|(_, n)| [n.label(), n.value()]).flatten().collect::<Vec<_>>();
            assert!(expanded.contains(&"Hide details"), "{expanded:?}");
            assert!(expanded.iter().any(|s| s.contains("Copyright")), "{expanded:?}");
            assert!(!dir.path().join("ui-fonts").exists());
            config.close();
            return;
        }
        ctx.input.keys.push(Key::Tab);
        let _ = ctx.frame(&mut target, &mut app);
    }
    panic!("font review was unreachable");
}

#[test]
fn font_review_links_are_allowed() {
    let scope = astarot_platform::UrlScope::app();
    for font in &astarot_ops::downloads::fonts::FONTS {
        let entry = font.entry();
        assert!(scope.allows(&entry.licenses[0]));
        assert!(scope.allows(&format!("https://github.com/{}/tree/{}", entry.repo, entry.revision)));
    }
}
