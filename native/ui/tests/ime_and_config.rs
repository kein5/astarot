//! Mechanical verification of Japanese IME handling and real `astarot-core` config persistence
//! for the CPUI Settings screen.
//!
//! Matches the mechanical verification scope from the Windows UI framework PoC report:
//! 1. Focus moves to the Japanese text input (`output.ime == true`, `output.ime_area.is_some()`).
//! 2. Preedit (`"にほんごにゅうりょく"`) draws inline without leaking into `Config`.
//! 3. Clause conversion (`"日本語入力"` with target clause `"日本語"`) updates pixels and keeps a
//!    valid `ime_area` without leaking into `Config`.
//! 4. Commit (`"日本語入力"`) updates the field, writes directly to `astarot-core::config::Config`,
//!    advances `ime_area.x` by the committed text width, and persists to `config.json`.

use std::path::Path;
use std::sync::Arc;

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform as CorePlatform, keys};
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use cpui::{Context, Key, Offscreen};
use segal_cpui::{FontConfig, SegalTheme};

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

fn pixel_diff_count(a: &[u32], b: &[u32]) -> usize {
    a.iter().zip(b.iter()).filter(|(x, y)| x != y).count()
}

fn maybe_dump_ppm(name: &str, target: &Offscreen) {
    let Ok(dir) = std::env::var("ASTAROT_CPUI_IME_SHOTS_DIR") else {
        return;
    };
    let snap = target.snapshot();
    if snap.width == 0 || snap.height == 0 {
        return;
    }
    let out_dir = Path::new(&dir);
    let _ = std::fs::create_dir_all(out_dir);
    let path = out_dir.join(format!("{name}.ppm"));
    let mut bytes = format!("P6\n{} {}\n255\n", snap.width, snap.height).into_bytes();
    bytes.reserve((snap.width * snap.height * 3) as usize);
    for &argb in &snap.pixels {
        bytes.push(((argb >> 16) & 0xff) as u8);
        bytes.push(((argb >> 8) & 0xff) as u8);
        bytes.push((argb & 0xff) as u8);
    }
    let _ = std::fs::write(path, bytes);
}

#[test]
fn ime_preedit_clause_commit_and_ime_area_work_with_real_core_config() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let platform = Platform::noop("0.8.0-cpui-test", true);
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);

    let mut target =
        Offscreen::with_fonts(860.0, 640.0, 1.25, &font_set).expect("offscreen target");
    let mut ctx = Context::new(theme.to_cpui_theme());
    let mut app = SettingsApp::new(Arc::clone(&config), platform, font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    // Frame 1: initial render (no focus yet).
    let out_initial = ctx.frame(&mut target, &mut app);
    assert!(out_initial.drawn);
    assert!(!out_initial.ime);
    maybe_dump_ppm("ime_01_initial", &target);

    // Frame 2: Tab moves focus to the first interactive widget (Japanese IME TextInput).
    ctx.input.push_key(Key::Tab);
    let out_focused = ctx.frame(&mut target, &mut app);
    assert!(out_focused.ime, "focusing the text input must enable IME");
    let area_empty = out_focused
        .ime_area
        .expect("focused text input must report ime_area");
    assert!(area_empty.x > 0.0 && area_empty.y > 0.0 && area_empty.h > 0.0);
    let pixels_focused = target.snapshot().pixels.clone();
    maybe_dump_ppm("ime_02_focused", &target);

    // Frame 3: Preedit (uncommitted hiragana) draws inline and does not leak into Config.
    ctx.input.preedit = "にほんごにゅうりょく".to_string();
    ctx.input.preedit_cursor = None;
    let out_preedit = ctx.frame(&mut target, &mut app);
    assert!(out_preedit.ime);
    let area_preedit = out_preedit
        .ime_area
        .expect("ime_area must remain present during preedit");
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "",
        "uncommitted preedit must not be written to core Config"
    );
    let pixels_preedit = target.snapshot().pixels.clone();
    assert!(
        pixel_diff_count(&pixels_focused, &pixels_preedit) > 100,
        "preedit text and underline must render inside the text input"
    );
    maybe_dump_ppm("ime_03_preedit", &target);

    // Frame 4: Clause conversion — target clause "日本語" gets thick underline, "入力" thin underline.
    ctx.input.preedit = "日本語入力".to_string();
    ctx.input.preedit_cursor = Some((0, "日本語".len()));
    let out_clause = ctx.frame(&mut target, &mut app);
    assert!(out_clause.ime);
    let area_clause = out_clause
        .ime_area
        .expect("ime_area must remain present during clause conversion");
    assert!(area_clause.x > 0.0 && area_clause.y > 0.0 && area_clause.h > 0.0);
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "",
        "uncommitted clause conversion must not be written to core Config"
    );
    let pixels_clause = target.snapshot().pixels.clone();
    assert!(
        pixel_diff_count(&pixels_preedit, &pixels_clause) > 50,
        "clause conversion must update rendered glyphs/underlines"
    );
    maybe_dump_ppm("ime_04_clause", &target);

    // Frame 5: Commit "日本語入力" -> writes to Config and advances ime_area.x.
    ctx.input.preedit.clear();
    ctx.input.preedit_cursor = None;
    ctx.input.text = "日本語入力".to_string();
    let out_commit = ctx.frame(&mut target, &mut app);
    assert!(out_commit.ime);
    let area_commit = out_commit
        .ime_area
        .expect("ime_area must remain present after commit");
    assert_eq!(app.snapshot().llm_instructions, "日本語入力");
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "日本語入力",
        "committed Japanese text must be written to astarot-core Config"
    );
    assert!(
        area_commit.x > area_empty.x + 20.0,
        "ime_area.x should advance right after commit: before={}, after={}",
        area_empty.x,
        area_commit.x
    );
    let pixels_commit = target.snapshot().pixels.clone();
    assert!(
        pixel_diff_count(&pixels_clause, &pixels_commit) > 50,
        "commit must clear composition underline and settle text"
    );
    maybe_dump_ppm("ime_05_commit", &target);

    if let Ok(shot_dir) = std::env::var("ASTAROT_CPUI_IME_SHOTS_DIR") {
        let report = format!(
            concat!(
                "{{\n",
                "  \"window\": [860.0, 640.0],\n",
                "  \"scale\": 1.25,\n",
                "  \"ime_area_empty\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"ime_area_preedit\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"ime_area_clause\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"ime_area_commit\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"committed_value_in_config\": \"{}\"\n",
                "}}\n"
            ),
            area_empty.x,
            area_empty.y,
            area_empty.w,
            area_empty.h,
            area_preedit.x,
            area_preedit.y,
            area_preedit.w,
            area_preedit.h,
            area_clause.x,
            area_clause.y,
            area_clause.w,
            area_clause.h,
            area_commit.x,
            area_commit.y,
            area_commit.w,
            area_commit.h,
            config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        );
        let _ = std::fs::write(Path::new(&shot_dir).join("ime_mechanical_report.json"), report);
    }

    // Persist to disk and verify a fresh Config instance reloads the value from config.json.
    config.save_now();
    config.close();

    let reloaded = open_temp_config(dir.path());
    assert_eq!(reloaded.read(keys::LLM_TRANSLATION_INSTRUCTIONS), "日本語入力");
    reloaded.close();
}

#[test]
fn settings_screen_reads_and_renders_real_persisted_values_including_narrow_layout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    config
        .write(keys::FONT_FAMILY, "BIZ UDGothic".to_string())
        .expect("font");
    config.write(keys::UI_SCALING, 115).expect("scaling");
    config.write(keys::TTS_OUTPUT_VOLUME, 200).expect("volume");
    config.write(keys::ENABLE_FOREGROUND, true).expect("foreground");
    config
        .write(keys::AUTO_CLEAR_MESSAGE_BOX, false)
        .expect("auto clear");

    let platform = Platform::noop("0.8.0-cpui-test", true);
    let font_config = FontConfig::from_user_family("BIZ UDGothic");
    let mut app = SettingsApp::new(Arc::clone(&config), platform, font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    let snap = app.snapshot();
    assert_eq!(snap.font_family, "BIZ UDGothic");
    assert_eq!(snap.ui_scaling, 115);
    assert_eq!(snap.tts_output_volume, 200);
    assert!(snap.foreground);
    assert!(!snap.auto_clear_message_box);

    // Narrow layout (< 700 logical px) stacks labels above controls cleanly.
    let mut narrow_target = Offscreen::new(500.0, 640.0, 1.0).expect("narrow offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let out = ctx.frame(&mut narrow_target, &mut app);
    assert!(out.drawn);

    // Minimum window size (400×300) keeps the scrollable form and pinned Save/Reload footer intact.
    let font_set = FontConfig::default().to_cpui_font_set();
    let mut min_target =
        Offscreen::with_fonts(400.0, 300.0, 1.0, &font_set).expect("min-size offscreen");
    let out_min = ctx.frame(&mut min_target, &mut app);
    assert!(out_min.drawn);
    maybe_dump_ppm("ime_06_min_400x300", &min_target);

    config.close();
}

#[test]
fn secret_keys_including_papago_client_id_are_redacted_and_high_ui_scaling_is_preserved() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    config
        .write(keys::PAPAGO_CLIENT_ID, "secret-papago-client-id-xyz".to_string())
        .expect("write papago id");
    config.write(keys::UI_SCALING, 175).expect("write ui_scaling=175");

    let platform = Platform::noop("0.8.0-cpui-test", true);
    let mut app = SettingsApp::new(Arc::clone(&config), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    // Every core secret setting (including PAPAGO_CLIENT_ID) and UI sensitive token must be redacted.
    for key in [
        "PAPAGO_CLIENT_ID",
        "AUTH_KEYS",
        "TRANSCRIPTION_AUTH_KEYS",
        "WEBSOCKET_AUTH_TOKEN",
        "OCR_PORTAL_RESTORE_TOKEN",
    ] {
        if let Some(display) = app.config_row_display(key) {
            assert_eq!(
                display,
                format!("{key} = <redacted>"),
                "sensitive key {key} must be redacted in settings inventory"
            );
        }
    }
    assert_eq!(
        app.config_row_display("PAPAGO_CLIENT_ID"),
        Some("PAPAGO_CLIENT_ID = <redacted>")
    );

    // Saved UI_SCALING=175 must stay 175 in state, theme, and persisted Config after rendering frames.
    assert_eq!(app.snapshot().ui_scaling, 175);
    assert_eq!(app.theme().ui_scaling_percent, 175);

    let mut target = Offscreen::new(860.0, 640.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    assert_eq!(app.snapshot().ui_scaling, 175);
    assert_eq!(app.theme().ui_scaling_percent, 175);
    assert_eq!(config.read(keys::UI_SCALING), 175);

    config.close();
}
