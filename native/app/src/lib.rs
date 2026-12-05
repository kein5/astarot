//! Bootstrap helpers for the CPUI ASTAROT desktop application (`astarot-app`).
//!
//! Resolves the application's configuration folders using `astarot-app-identity`, opens
//! `astarot-core`'s settings store directly in-process, configures Segal for CPUI with explicit
//! Japanese fonts via [`cpui::Options::fonts`], and builds the main window options.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform as CorePlatform};
use astarot_platform::Platform;
use cpui::{Appearance, Options};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};

/// Default window size matching the UI framework PoC prototype (860×640 logical px).
pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (860.0, 640.0);
/// Minimum usable window size (covers narrow stacking below 700 logical px).
pub const MIN_WINDOW_SIZE: (f32, f32) = (400.0, 300.0);

/// Resolved directories used by [`astarot_core::config::Config`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppFolders {
    pub state_dir: PathBuf,
    pub app_dir: PathBuf,
    pub data_dir: PathBuf,
}

/// Resolves `state_dir`, `app_dir`, and `data_dir` following the same environment variable
/// precedence (`ASTAROT_CONFIG_DIR` / `VRCT_CONFIG_DIR`, `ASTAROT_DATA_DIR` / `VRCT_DATA_DIR`)
/// as the shipping Tauri host.
pub fn resolve_folders(executable: &Path) -> AppFolders {
    use astarot_app_identity::env::{CONFIG_DIR, DATA_DIR};
    let app_dir = executable
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let state_dir = CONFIG_DIR
        .value_os()
        .map_or_else(|| app_dir.clone(), PathBuf::from);
    let data_dir = DATA_DIR
        .value_os()
        .map_or_else(|| app_dir.clone(), PathBuf::from);
    AppFolders {
        state_dir,
        app_dir,
        data_dir,
    }
}

/// Builds a lightweight [`Environment`] for opening `Config` directly in-process without starting
/// ONNX Runtime or audio devices.
pub fn build_environment(folders: &AppFolders, version: impl Into<String>) -> Environment {
    Environment {
        version: version.into(),
        state_dir: folders.state_dir.clone(),
        app_dir: folders.app_dir.clone(),
        data_dir: folders.data_dir.clone(),
        platform: CorePlatform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    }
}

/// Opens `astarot_core::config::Config` directly in-process.
///
/// When `use_memory_secrets` is `true` (used by tests and isolated benchmarks), API secrets use
/// an in-memory store instead of touching the OS credential manager.
pub fn open_config(env: Environment, use_memory_secrets: bool) -> Arc<Config> {
    if use_memory_secrets {
        Config::open_with(env, MemoryStore::new())
    } else {
        Config::open(env)
    }
}

/// Resolves the active [`FontStrategy`] for the bundled-font policy:
///
/// 1. Explicit override from `ASTAROT_CPUI_FONT_FILE` (when non-empty).
/// 2. Bundled Japanese typeface discovered under `<app_dir>/fonts/` or `<data_dir>/fonts/`.
/// 3. OS Japanese font stack fallback (`FontStrategy::OsJapanese`) when no bundled asset is
///    packaged yet.
pub fn resolve_font_strategy(folders: &AppFolders) -> FontStrategy {
    let env_override = std::env::var("ASTAROT_CPUI_FONT_FILE").ok();
    resolve_font_strategy_with_override(folders, env_override.as_deref())
}

/// Deterministic helper behind [`resolve_font_strategy`].
pub fn resolve_font_strategy_with_override(
    folders: &AppFolders,
    override_path: Option<&str>,
) -> FontStrategy {
    if let Some(path) = override_path {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return FontStrategy::FontFile {
                path: PathBuf::from(trimmed),
                fallback_os: true,
            };
        }
    }
    FontStrategy::discover_bundled_in(&[folders.app_dir.as_path(), folders.data_dir.as_path()])
}

/// Builds CPUI [`Options`] configured with ASTAROT Dark Studio and explicit Japanese fonts.
pub fn build_window_options(
    config: &Config,
    platform: &Platform,
    font_strategy: FontStrategy,
) -> (Options, SegalTheme, FontConfig) {
    let appearance = config.appearance();
    let font_config = FontConfig::from_user_family(&appearance.font_family).with_strategy(font_strategy);
    let theme = SegalTheme::dark_studio()
        .with_ui_scaling(appearance.ui_scaling)
        .with_reduced_motion(platform.accessibility.prefers_reduced_motion());
    let cpui_theme = theme.to_cpui_theme();

    let options = Options::new("ASTAROT — 設定（CPUI）")
        .size(DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
        .min_size(MIN_WINDOW_SIZE.0, MIN_WINDOW_SIZE.1)
        .always_on_top(appearance.foreground)
        .appearance(Appearance::Dark)
        .themes(cpui_theme, cpui_theme)
        .fonts(font_config.to_cpui_font_set());

    (options, theme, font_config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::config::keys;

    #[test]
    fn build_window_options_reads_real_config_and_sets_japanese_fonts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let env = build_environment(&folders, "0.8.0-cpui");
        let config = open_config(env, true);
        config
            .write(keys::FONT_FAMILY, "BIZ UDGothic".to_string())
            .expect("write font");
        config.write(keys::UI_SCALING, 120).expect("write scaling");
        config.write(keys::ENABLE_FOREGROUND, true).expect("write foreground");

        let platform = Platform::noop("0.8.0-cpui", true);
        let (options, theme, font_config) =
            build_window_options(&config, &platform, FontStrategy::OsJapanese);

        assert_eq!(options.size, DEFAULT_WINDOW_SIZE);
        assert_eq!(options.min_size, Some(MIN_WINDOW_SIZE));
        assert_eq!(options.appearance, Appearance::Dark);
        assert!(options.always_on_top);
        assert_eq!(theme.ui_scaling_percent, 120);
        assert_eq!(options.themes.1.motion, 0.0);
        let first_debug = format!("{:?}", options.fonts.ui.first()).to_ascii_lowercase();
        assert!(
            first_debug.contains("biz udgothic") || first_debug.contains("biz-udgothicr.ttc"),
            "unexpected first font: {first_debug}"
        );
        assert_eq!(font_config.user_family.as_deref(), Some("BIZ UDGothic"));

        config.close();
    }

    #[test]
    fn resolve_font_strategy_discovers_bundled_font_under_app_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let fonts_dir = dir.path().join("fonts");
        std::fs::create_dir_all(&fonts_dir).expect("create fonts dir");
        let bundled = fonts_dir.join("IBMPlexSansJP-Regular.ttf");
        std::fs::write(&bundled, b"dummy").expect("write dummy font");

        let strategy = resolve_font_strategy_with_override(&folders, None);
        assert_eq!(
            strategy,
            FontStrategy::FontFile {
                path: bundled,
                fallback_os: true,
            }
        );

        let overridden = resolve_font_strategy_with_override(&folders, Some("/custom/font.ttf"));
        assert_eq!(
            overridden,
            FontStrategy::FontFile {
                path: PathBuf::from("/custom/font.ttf"),
                fallback_os: true,
            }
        );
    }
}
