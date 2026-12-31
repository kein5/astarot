use astarot_ui::fonts::{discover_ui_font, for_ui_language};
use segal_cpui::FontStrategy;
use std::path::Path;

#[test]
fn discover_bundled_in_finds_repository_noto_sans_jp_variable_font() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repository root");
    let strategy = FontStrategy::discover_bundled_in(&[repo_root]);
    let expected = repo_root.join("fonts").join("NotoSansJP[wght].ttf");
    assert_eq!(
        strategy,
        FontStrategy::FontFile {
            path: expected.clone(),
            fallback_os: true,
        }
    );
    assert_eq!(strategy.font_file_path(), Some(expected.as_path()));
}

#[test]
fn only_korean_prefers_pretendard_in_a_checkout_or_package() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let korean = root.join("fonts/PretendardVariable.ttf");
    assert_eq!(discover_ui_font("ko", &[&root]).font_file_path(), Some(korean.as_path()));
    let config = segal_cpui::FontConfig::from_user_family("Meiryo")
        .with_strategy(discover_ui_font("ko", &[&root]));
    let fonts = for_ui_language(config, "ko-KR").to_cpui_font_set();
    assert_eq!(fonts.cjk_language.as_deref(), Some("ko"));
    assert_eq!(fonts.ui.get(1), Some(&cpui::FontSpec::Path(korean)));
    for language in ["en", "ja", "zh", "zh-Hant", "unknown"] {
        let config = for_ui_language(segal_cpui::FontConfig::default(), language);
        assert_eq!(config.to_cpui_font_set().cjk_language.as_deref(), Some("ja"));
        assert_eq!(discover_ui_font(language, &[&root]), FontStrategy::discover_bundled_in(&[&root]));
    }

    let package = tempfile::tempdir().unwrap();
    let fonts = package.path().join("_internal/fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    let roots = &[package.path()];
    assert_eq!(discover_ui_font("ko", roots), FontStrategy::OsJapanese);
    let noto = fonts.join("NotoSansJP[wght].ttf");
    std::fs::write(&noto, b"noto").unwrap();
    assert_eq!(discover_ui_font("ko", roots).font_file_path(), Some(noto.as_path()));
    let file = fonts.join("PretendardVariable.ttf");
    std::fs::write(&file, b"pretendard").unwrap();
    assert_eq!(discover_ui_font("ko-KR", roots), FontStrategy::FontFile { path: file, fallback_os: true });
}
