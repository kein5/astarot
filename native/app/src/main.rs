//! CPUI desktop entry point for ASTAROT (Phase 1 foundation).
//!
//! Disconnected from the shipping Tauri executable (`src-tauri`) per ADR-020 D5.

use std::path::PathBuf;

use astarot_app::{build_environment, build_window_options, open_config, resolve_folders};
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use segal_cpui::FontStrategy;

fn main() -> Result<(), cpui::Error> {
    let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let folders = resolve_folders(&executable);
    let version = env!("CARGO_PKG_VERSION");
    let use_memory_secrets = std::env::var("ASTAROT_CPUI_MEMORY_SECRETS").as_deref() == Ok("1");

    let config = open_config(build_environment(&folders, version), use_memory_secrets);
    let platform = Platform::detect(version);

    let font_strategy = match std::env::var("ASTAROT_CPUI_FONT_FILE") {
        Ok(path) if !path.trim().is_empty() => FontStrategy::FontFile {
            path: PathBuf::from(path),
            fallback_os: true,
        },
        _ => FontStrategy::OsJapanese,
    };

    let (options, _theme, font_config) = build_window_options(&config, &platform, font_strategy);
    let app = SettingsApp::new(config, platform, font_config);
    cpui::run(options, app)
}
