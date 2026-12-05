//! Bootstrap helpers for the CPUI ASTAROT desktop application (`astarot-app`).
//!
//! Resolves the application's configuration folders using `astarot-app-identity`, opens
//! `astarot-core`'s settings store directly in-process, configures Segal for CPUI with explicit
//! Japanese fonts via [`cpui::Options::fonts`], and builds the main window options.

pub mod single_instance;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use astarot_core::config::secrets::{MemoryStore, SECRET_SETTINGS};
use astarot_core::config::{Config, Environment, Platform as CorePlatform};
use astarot_platform::Platform;
use cpui::{Appearance, Options};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};
use serde_json::{Map, Value};

/// Main window title (shared with single-instance window activation on Windows).
pub const MAIN_WINDOW_TITLE: &str = "ASTAROT — 設定（CPUI）";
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

/// Reads `state_dir/config.json` (best-effort) so that opening an existing profile without
/// initializing ONNX Runtime preserves any previously saved GPU compute device instead of
/// resetting `SELECTED_TRANSLATION_COMPUTE_DEVICE` back to CPU on startup.
pub fn preserved_compute_devices(state_dir: &Path) -> Vec<Value> {
    let mut devices = vec![Environment::cpu_device()];
    let Some(saved) = read_saved_config_object(state_dir) else {
        return devices;
    };

    let saved_compute_type = saved
        .get("SELECTED_TRANSLATION_COMPUTE_TYPE")
        .and_then(Value::as_str);

    let mut push_device = |candidate: &Value| {
        let Some(obj) = candidate.as_object() else {
            return;
        };
        let (Some(dev), Some(idx), Some(name)) = (
            obj.get("device").and_then(Value::as_str),
            obj.get("device_index").and_then(Value::as_i64),
            obj.get("device_name").and_then(Value::as_str),
        ) else {
            return;
        };
        let already_present = devices.iter().any(|existing| {
            existing.get("device").and_then(Value::as_str) == Some(dev)
                && existing.get("device_index").and_then(Value::as_i64) == Some(idx)
                && existing.get("device_name").and_then(Value::as_str) == Some(name)
        });
        if already_present {
            return;
        }
        let mut entry = obj.clone();
        if !entry.get("compute_types").is_some_and(Value::is_array) {
            let mut types = vec![Value::String("auto".to_string())];
            if let Some(ct) = saved_compute_type
                && !ct.is_empty()
                && ct != "auto"
            {
                types.push(Value::String(ct.to_string()));
            }
            entry.insert("compute_types".to_string(), Value::Array(types));
        }
        devices.push(Value::Object(entry));
    };

    if let Some(list) = saved
        .get("SELECTABLE_COMPUTE_DEVICE_LIST")
        .and_then(Value::as_array)
    {
        for item in list {
            push_device(item);
        }
    }
    if let Some(selected) = saved.get("SELECTED_TRANSLATION_COMPUTE_DEVICE") {
        push_device(selected);
    }
    devices
}

/// Returns `true` when `state_dir/config.json` still contains non-empty legacy inline values
/// for any key in [`SECRET_SETTINGS`].
///
/// Using [`MemoryStore`] on such a profile could let core migrate the inline credential into
/// volatile memory and strip it from `config.json` on startup save, causing data loss on exit.
pub fn has_legacy_inline_secrets(state_dir: &Path) -> bool {
    let Some(saved) = read_saved_config_object(state_dir) else {
        return false;
    };
    SECRET_SETTINGS.iter().any(|&key| {
        saved.get(key).is_some_and(value_has_non_empty_secret)
    })
}

fn value_has_non_empty_secret(value: &Value) -> bool {
    match value {
        Value::String(s) => !s.trim().is_empty(),
        Value::Object(map) => map.values().any(value_has_non_empty_secret),
        _ => false,
    }
}

fn read_saved_config_object(state_dir: &Path) -> Option<Map<String, Value>> {
    let raw = std::fs::read_to_string(state_dir.join("config.json")).ok()?;
    serde_json::from_str::<Value>(&raw).ok()?.as_object().cloned()
}

/// Builds a lightweight [`Environment`] for opening `Config` directly in-process without starting
/// ONNX Runtime or audio devices, while preserving any saved GPU compute device from an existing
/// `config.json`.
pub fn build_environment(folders: &AppFolders, version: impl Into<String>) -> Environment {
    let compute_devices = preserved_compute_devices(&folders.state_dir);
    Environment {
        version: version.into(),
        state_dir: folders.state_dir.clone(),
        app_dir: folders.app_dir.clone(),
        data_dir: folders.data_dir.clone(),
        platform: CorePlatform::current(),
        compute_devices,
        devices: None,
        websocket_token: None,
    }
}

/// Opens `astarot_core::config::Config` directly in-process.
///
/// When `use_memory_secrets` is `true` (used by tests and isolated benchmarks), API secrets use
/// an in-memory store instead of touching the OS credential manager — unless `state_dir/config.json`
/// contains legacy inline credentials, in which case the OS store is used so credentials are never
/// migrated into volatile memory and removed from disk.
pub fn open_config(env: Environment, use_memory_secrets: bool) -> Arc<Config> {
    if use_memory_secrets && !has_legacy_inline_secrets(&env.state_dir) {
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

    let options = Options::new(MAIN_WINDOW_TITLE)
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

    #[test]
    fn opening_existing_profile_preserves_saved_gpu_compute_device() {
        let dir = tempfile::tempdir().expect("tempdir");
        let gpu_device = serde_json::json!({
            "device": "cuda",
            "device_index": 0,
            "device_name": "NVIDIA GeForce RTX 3060 Ti",
            "compute_types": ["auto", "float16", "int8"]
        });
        let initial_config = serde_json::json!({
            "SELECTED_TRANSLATION_COMPUTE_DEVICE": gpu_device,
            "SELECTED_TRANSLATION_COMPUTE_TYPE": "float16"
        });
        std::fs::write(
            dir.path().join("config.json"),
            serde_json::to_string_pretty(&initial_config).unwrap(),
        )
        .expect("write initial config");

        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let env = build_environment(&folders, "0.8.0-cpui");
        assert!(env.compute_devices.iter().any(|d| d["device"] == "cuda"));

        let config = open_config(env, true);
        let stored_device = config.read(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE);
        assert_eq!(stored_device.device, "cuda");
        assert_eq!(stored_device.device_name, "NVIDIA GeForce RTX 3060 Ti");
        assert_eq!(
            config.read(keys::SELECTED_TRANSLATION_COMPUTE_TYPE),
            "float16"
        );

        config.save_now();
        config.close();

        let disk: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("config.json")).expect("read config"),
        )
        .expect("parse config");
        assert_eq!(
            disk["SELECTED_TRANSLATION_COMPUTE_DEVICE"]["device"],
            Value::String("cuda".into())
        );
        assert_eq!(
            disk["SELECTED_TRANSLATION_COMPUTE_TYPE"],
            Value::String("float16".into())
        );
    }

    #[test]
    fn has_legacy_inline_secrets_detects_inline_keys_in_config_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!has_legacy_inline_secrets(dir.path()));

        std::fs::write(
            dir.path().join("config.json"),
            r#"{"PAPAGO_CLIENT_ID": "legacy-id-123"}"#,
        )
        .expect("write legacy config");
        assert!(has_legacy_inline_secrets(dir.path()));

        std::fs::write(
            dir.path().join("config.json"),
            r#"{"AUTH_KEYS": {"DeepL_API": ""}, "PAPAGO_CLIENT_ID": ""}"#,
        )
        .expect("write empty secrets config");
        assert!(!has_legacy_inline_secrets(dir.path()));
    }
}
