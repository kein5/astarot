//! The few settings read from `config.json` before the core has opened the settings.
//!
//! The app needs a saved setting before it starts the core, and the core needs one before it opens
//! them: where the main window goes before it is first shown (`native/app/src/window_geometry.rs`),
//! and the device the local translation runs on, which picks the ONNX Runtime build the process
//! loads ([`crate::shipped_libraries`]).
//!
//! The other values were read by the Tauri shell of 0.8.x (`src-tauri/src/` in v0.8.0), and nothing
//! in the app asks for them: where the settings window went, the theme a window painted first
//! (`startup_theme.rs`), and the typed slices its windows showed until a run of the core gave them
//! (`ui_state.rs`, #1352).
//!
//! [`Config`](super::Config) is not used here: it reads the key store, takes the file's lock,
//! writes the file back and starts the saver, none of which a pre-start reader may do. This reader
//! only reads. Anything it cannot read (no file, a file that is not UTF-8 or not JSON, a value of
//! the wrong shape) gives the value the app starts without a saved one, so a broken file never
//! stops the app from starting. Each value keeps the rule its reader has always had; the checks
//! of [`schema`](super::schema) run once the core opens the settings.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// The settings file, in the settings folder.
pub const FILE: &str = "config.json";

/// A window that keeps a place of its own in `config.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedWindow {
    /// The main window (`MAIN_WINDOW_GEOMETRY`).
    Main,
    /// The settings window (`SETTINGS_WINDOW_GEOMETRY`, #1236).
    Settings,
}

impl SavedWindow {
    /// The setting the window's geometry is saved under.
    pub const fn key(self) -> &'static str {
        match self {
            SavedWindow::Main => "MAIN_WINDOW_GEOMETRY",
            SavedWindow::Settings => "SETTINGS_WINDOW_GEOMETRY",
        }
    }
}

/// A window's place and size as saved: a position in physical pixels, and a size in physical
/// pixels, or in CSS pixels while it is still [`BUILT_IN_GEOMETRY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The geometry a window has until it is moved or resized: the default of both windows'
/// settings in [`schema`](super::schema).
pub const BUILT_IN_GEOMETRY: WindowGeometry = WindowGeometry { x: 0, y: 0, width: 870, height: 654 };

/// The app's theme (#965) as the shell gives it to a page before it loads (#1259), and as the
/// main window reports it to the other windows: a preset's name and two colours.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Theme {
    pub preset: String,
    pub custom: ThemeColors,
}

/// The colours of a [`Theme`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ThemeColors {
    pub base: String,
    pub accent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<ThemeBackground>,
}

/// A local reference, never the contents of the user's image.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeBackground {
    pub path: String,
    pub opacity: u8,
}

impl ThemeBackground {
    pub(crate) fn valid(&self) -> bool {
        self.opacity <= 100 && std::path::Path::new(&self.path).is_absolute() && !self.path.contains('\0')
    }
}

fn is_hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

impl Theme {
    /// Keep old settings readable after Segal retired these preset IDs.
    pub fn preset_id(id: &str) -> &str {
        match id {
            "paper" => "diurnal",
            "lilac" => "indigo",
            "lagoon" => "burgundy",
            "midnight" => "nocturnal",
            "rose" => "amber",
            _ => id,
        }
    }

    /// The theme a saved `THEME` holds, when it is one [`Theme::is_valid`] allows.
    pub(crate) fn saved(value: &Value) -> Option<Theme> {
        let mut theme = Theme::deserialize(value).ok().filter(Theme::is_valid)?;
        theme.preset = Self::preset_id(&theme.preset).to_owned();
        Some(theme)
    }

    /// A preset's name of up to 64 letters, digits, `_` and `-`, and two `#rrggbb` colours. Its
    /// JSON is then a plain JavaScript literal, which a page's start-up script may carry.
    pub fn is_valid(&self) -> bool {
        !self.preset.is_empty()
            && self.preset.len() <= 64
            && self.preset.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            && is_hex_color(&self.custom.base)
            && is_hex_color(&self.custom.accent)
            && self.custom.background.as_ref().is_none_or(ThemeBackground::valid)
    }
}

/// What `config.json` held of the pre-start settings when it was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BootstrapConfig {
    main_window: Option<WindowGeometry>,
    settings_window: Option<WindowGeometry>,
    theme: Option<Theme>,
    translation_compute_device: Option<String>,
}

impl BootstrapConfig {
    /// Reads `config.json` in `state_dir` now. A file that cannot be read gives what a missing
    /// one gives.
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read_to_string(state_dir.join(FILE)).map(|text| Self::parse(&text)).unwrap_or_default()
    }

    /// What the text of a settings file holds. Text that is not a JSON object gives what a missing
    /// file gives.
    pub fn parse(text: &str) -> Self {
        let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(text) else { return Self::default() };
        let place = |window: SavedWindow| saved.get(window.key()).and_then(geometry);
        Self {
            main_window: place(SavedWindow::Main),
            settings_window: place(SavedWindow::Settings),
            theme: saved.get("THEME").and_then(Theme::saved),
            translation_compute_device: saved
                .get("SELECTED_TRANSLATION_COMPUTE_DEVICE")
                .and_then(|device| device.get("device"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        }
    }

    /// The saved place of `window`; `None` when there is none to read. A saved geometry that is an
    /// object keeps [`BUILT_IN_GEOMETRY`]'s value for each field that is not a whole number (or a
    /// string of one), and for a size that is not above zero, as the core's own check keeps the
    /// value it had.
    pub fn window_geometry(&self, window: SavedWindow) -> Option<WindowGeometry> {
        match window {
            SavedWindow::Main => self.main_window,
            SavedWindow::Settings => self.settings_window,
        }
    }

    /// The saved theme, when it is one [`Theme::is_valid`] allows.
    pub fn theme(&self) -> Option<&Theme> {
        self.theme.as_ref()
    }

    /// The device the saved settings run the local translation on (`cpu`, `cuda`, `directml`),
    /// as the file names it. It is checked later, against the devices of the library loaded.
    pub fn translation_compute_device(&self) -> Option<&str> {
        self.translation_compute_device.as_deref()
    }
}

/// A saved window geometry, by the rule of [`BootstrapConfig::window_geometry`].
pub(crate) fn geometry(value: &Value) -> Option<WindowGeometry> {
    let object = value.as_object()?;
    let number = |key: &str| -> Option<i64> {
        match object.get(key)? {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    };
    let size = |key: &str, default: u32| number(key).and_then(|v| u32::try_from(v).ok()).filter(|v| *v > 0).unwrap_or(default);
    Some(WindowGeometry {
        x: number("x_pos").and_then(|v| i32::try_from(v).ok()).unwrap_or(BUILT_IN_GEOMETRY.x),
        y: number("y_pos").and_then(|v| i32::try_from(v).ok()).unwrap_or(BUILT_IN_GEOMETRY.y),
        width: size("width", BUILT_IN_GEOMETRY.width),
        height: size("height", BUILT_IN_GEOMETRY.height),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Environment, Platform, schema};
    use serde_json::json;

    const fn g(x: i32, y: i32, width: u32, height: u32) -> WindowGeometry {
        WindowGeometry { x, y, width, height }
    }

    fn theme_of(preset: &str, base: &str, accent: &str) -> Theme {
        Theme { preset: preset.into(), custom: ThemeColors { base: base.into(), accent: accent.into(), background: None } }
    }

    #[test]
    fn a_missing_or_unreadable_file_gives_what_a_first_start_has() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(BootstrapConfig::load(dir.path()), BootstrapConfig::default());
        for text in ["not json", "", "[1, 2]", "null", "\u{feff}{}"] {
            std::fs::write(dir.path().join(FILE), text).unwrap();
            assert_eq!(BootstrapConfig::load(dir.path()), BootstrapConfig::default(), "{text:?}");
        }
        // Not UTF-8.
        std::fs::write(dir.path().join(FILE), b"{\"THEME\": \"\xff\"}").unwrap();
        assert_eq!(BootstrapConfig::load(dir.path()), BootstrapConfig::default());
        let first = BootstrapConfig::default();
        assert_eq!(first.window_geometry(SavedWindow::Main), None);
        assert_eq!(first.window_geometry(SavedWindow::Settings), None);
        assert_eq!(first.theme(), None);
        assert_eq!(first.translation_compute_device(), None);
    }

    #[test]
    fn each_window_reads_its_own_geometry_as_the_core_keeps_it() {
        let saved = BootstrapConfig::parse(
            r#"{"MAIN_WINDOW_GEOMETRY": {"x_pos": 5, "y_pos": 6, "width": 700, "height": 500},
                "SETTINGS_WINDOW_GEOMETRY": {"x_pos": 50, "y_pos": 60, "width": 800, "height": 600}}"#,
        );
        assert_eq!(saved.window_geometry(SavedWindow::Main), Some(g(5, 6, 700, 500)));
        assert_eq!(saved.window_geometry(SavedWindow::Settings), Some(g(50, 60, 800, 600)));
        let read = |value: Value| BootstrapConfig::parse(&json!({ "MAIN_WINDOW_GEOMETRY": value }).to_string()).window_geometry(SavedWindow::Main);
        assert_eq!(read(json!({ "x_pos": 40, "y_pos": -20, "width": 900, "height": 700 })), Some(g(40, -20, 900, 700)));
        assert_eq!(read(json!({ "x_pos": "40", "y_pos": " 30 ", "width": "900", "height": "700" })), Some(g(40, 30, 900, 700)));
        // A field that is not a whole number above zero keeps the built-in one.
        assert_eq!(read(json!({ "x_pos": 1.5, "y_pos": null, "width": 0, "height": "x" })), Some(BUILT_IN_GEOMETRY));
        assert_eq!(read(json!({ "x_pos": 3_000_000_000_i64, "width": -5 })), Some(BUILT_IN_GEOMETRY));
        assert_eq!(read(json!({})), Some(BUILT_IN_GEOMETRY));
        // Not an object: nothing saved.
        assert_eq!(read(json!([1, 2])), None);
        assert_eq!(read(json!(null)), None);
        assert_eq!(BootstrapConfig::parse("{}").window_geometry(SavedWindow::Settings), None);
    }

    #[test]
    fn the_built_in_geometry_is_both_windows_default_setting() {
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: std::env::temp_dir(),
            app_dir: std::env::temp_dir(),
            data_dir: std::env::temp_dir(),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("token".into()),
        };
        let defaults = schema::defaults(&env, &[]);
        for window in [SavedWindow::Main, SavedWindow::Settings] {
            let default = BootstrapConfig::parse(&json!({ window.key(): defaults[window.key()] }).to_string());
            assert_eq!(default.window_geometry(window), Some(BUILT_IN_GEOMETRY), "{window:?}");
        }
    }

    #[test]
    fn the_saved_theme_is_read_when_it_is_valid() {
        let read = |text: &str| BootstrapConfig::parse(text).theme().cloned();
        for (saved, current) in [
            ("paper", "diurnal"),
            ("lilac", "indigo"),
            ("lagoon", "burgundy"),
            ("midnight", "nocturnal"),
            ("rose", "amber"),
        ] {
            let theme = theme_of(saved, "#14203a", "#6ea8fe");
            let text = serde_json::json!({ "THEME": theme }).to_string();
            assert_eq!(read(&text), Some(theme_of(current, "#14203a", "#6ea8fe")));
        }
        // A user's own colours, and fields a later version may add.
        assert_eq!(read(r##"{"THEME": {"preset": "custom", "custom": {"base": "#102030", "accent": "#ABCDEF", "glow": 1}, "v": 2}}"##),
            Some(theme_of("custom", "#102030", "#ABCDEF")));
        for text in [
            "{}",
            r#"{"THEME": null}"#,
            r#"{"THEME": "midnight"}"#,
            r##"{"THEME": {"preset": "midnight"}}"##,
            r##"{"THEME": {"preset": "", "custom": {"base": "#14203a", "accent": "#6ea8fe"}}}"##,
            r##"{"THEME": {"preset": "midnight", "custom": {"base": "red", "accent": "#6ea8fe"}}}"##,
            r##"{"THEME": {"preset": "a\"; alert(1); \"", "custom": {"base": "#14203a", "accent": "#6ea8fe"}}}"##,
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        let long = "a".repeat(65);
        assert!(!theme_of(&long, "#000000", "#ffffff").is_valid());
        assert!(theme_of(&long[..64], "#000000", "#ffffff").is_valid());
        assert!(theme_of("Dark-2_x", "#000000", "#ffffff").is_valid());
    }

    #[test]
    fn the_translation_device_is_the_name_the_file_gives() {
        let read = |text: &str| BootstrapConfig::parse(text).translation_compute_device().map(str::to_owned);
        assert_eq!(read(r#"{"SELECTED_TRANSLATION_COMPUTE_DEVICE": {"device": "cuda", "device_index": 0, "device_name": "cuda"}}"#).as_deref(), Some("cuda"));
        // Not checked here: the device list of the library loaded checks it later.
        assert_eq!(read(r#"{"SELECTED_TRANSLATION_COMPUTE_DEVICE": {"device": "anything"}}"#).as_deref(), Some("anything"));
        for text in [r#"{"SELECTED_TRANSLATION_COMPUTE_DEVICE": "cuda"}"#, r#"{"SELECTED_TRANSLATION_COMPUTE_DEVICE": {"device": 1}}"#, "{}"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
