//! Puts the main window where it was last saved before it is first shown.
//!
//! The main window is made hidden (tauri.conf.json, `visible: false`). The saved geometry
//! (`MAIN_WINDOW_GEOMETRY` in config.json) used to reach the window only once the backend had
//! started, through the UI: the window showed centred, then jumped to the saved place, or to the
//! top left on a first launch. Here it is applied before the window is shown, so the window
//! appears once, where it stays. It is read where every window's settings are read (`ui_state`,
//! #1352): from the saved settings at launch, from the core while a run goes. Where it goes is the
//! core's rule (`astarot_core::config::window_placement`), shared with the CPUI app.
//!
//! The settings window (#1236) keeps a place of its own (`SETTINGS_WINDOW_GEOMETRY`) and goes there
//! by the same rules each time it is made; its first time, it is centred on the main window's
//! monitor.

use astarot_core::config::bootstrap::SavedWindow;
#[cfg(test)]
use astarot_core::config::bootstrap::BootstrapConfig;
#[cfg(test)]
use std::path::Path;

/// A window's place and size, read from the saved settings by the core's pre-start reader
/// ([`BootstrapConfig`](astarot_core::config::bootstrap::BootstrapConfig)).
pub use astarot_core::config::bootstrap::WindowGeometry as Geometry;

/// The geometry the backend has until the window is moved or resized (MAIN_WINDOW_GEOMETRY's
/// default in `native/core/src/config/schema.rs`; `BUILT_IN_GEOMETRY` in `windowGeometry.ts`).
/// Its size is meant in CSS pixels; a saved one is in physical pixels.
pub const BUILT_IN: Geometry = astarot_core::config::bootstrap::BUILT_IN_GEOMETRY;

/// Where a window goes among the monitors: the rule the CPUI app follows too, so it is the
/// core's, with its tests.
pub use astarot_core::config::window_placement::{Monitor, Rect, place};

/// The geometry `window` was saved with in `config.json` in `state_dir`, read now, or `None` when
/// there is none to read ([`BootstrapConfig::window_geometry`]).
#[cfg(test)]
fn saved(state_dir: &Path, window: SavedWindow) -> Option<Geometry> {
    BootstrapConfig::load(state_dir).window_geometry(window)
}

/// The geometry `window` was last saved with, as the windows read the settings (`ui_state`).
pub fn saved_now<R: tauri::Runtime, M: tauri::Manager<R>>(manager: &M, window: SavedWindow) -> Option<Geometry> {
    crate::ui_state::slices(manager).windows.of(window)
}

fn monitor(m: &tauri::Monitor) -> Monitor {
    let rect = |position: &tauri::PhysicalPosition<i32>, size: &tauri::PhysicalSize<u32>| Rect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    let work = m.work_area();
    Monitor { bounds: rect(m.position(), m.size()), work_area: rect(&work.position, &work.size), scale: m.scale_factor() }
}

/// Moves and sizes the hidden main window to its saved place. Failures are logged; the window
/// then shows where it was made (centred).
pub fn apply(window: &tauri::WebviewWindow) {
    apply_saved(window, saved_now(window, SavedWindow::Main), window);
}

/// Moves and sizes the hidden `window` to `saved`. `near` is the window whose monitor it goes to
/// when it has no place yet or its place is on no monitor: itself for the main window, the main
/// window for the settings window.
pub fn apply_saved(window: &tauri::WebviewWindow, saved: Option<Geometry>, near: &tauri::WebviewWindow) {
    let label = window.label();
    let monitors: Vec<Monitor> = window.available_monitors().unwrap_or_default().iter().map(monitor).collect();
    let fallback = near.current_monitor().ok().flatten().or_else(|| window.primary_monitor().ok().flatten());
    let Some(target) = place(saved, &monitors, fallback.as_ref().map(monitor)) else {
        crate::startup_log(&format!("Window placement ({label}): no monitor found; it opens centred"));
        return;
    };
    if let Err(error) = window.set_size(tauri::PhysicalSize::new(target.width, target.height)) {
        crate::startup_log(&format!("Window size ({label}) failed: {error}"));
    }
    if let Err(error) = window.set_position(tauri::PhysicalPosition::new(target.x, target.y)) {
        crate::startup_log(&format!("Window position ({label}) failed: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn g(x: i32, y: i32, width: u32, height: u32) -> Geometry {
        Geometry { x, y, width, height }
    }

    #[test]
    fn the_built_in_geometry_is_the_backends_default() {
        // The core's reader checks it against both windows' default settings.
        assert_eq!(BUILT_IN, g(0, 0, 870, 654));
    }

    #[test]
    fn each_window_reads_its_own_saved_geometry() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(saved(dir.path(), SavedWindow::Main), None, "no config.json");
        std::fs::write(dir.path().join("config.json"), r#"{"MAIN_WINDOW_GEOMETRY":{"x_pos":5,"y_pos":6,"width":700,"height":500},
            "SETTINGS_WINDOW_GEOMETRY":{"x_pos":50,"y_pos":60,"width":800,"height":600}}"#).unwrap();
        assert_eq!(saved(dir.path(), SavedWindow::Main), Some(g(5, 6, 700, 500)));
        assert_eq!(saved(dir.path(), SavedWindow::Settings), Some(g(50, 60, 800, 600)));
        std::fs::write(dir.path().join("config.json"), "not json").unwrap();
        assert_eq!(saved(dir.path(), SavedWindow::Main), None);
    }

    /// Each window goes where the shell holds its place now: the saved one at launch, then the one
    /// the run sends. The settings window keeps a place of its own (#1236).
    #[cfg(not(windows))]
    #[test]
    fn each_window_goes_where_the_shell_holds_its_place_now() {
        let app = crate::ui_state::mock::app(r#"{"MAIN_WINDOW_GEOMETRY":{"x_pos":5,"y_pos":6,"width":700,"height":500}}"#);
        assert_eq!(saved_now(&app, SavedWindow::Main), Some(g(5, 6, 700, 500)));
        assert_eq!(saved_now(&app, SavedWindow::Settings), None, "never saved");
        let mut live = crate::ui_state::slices(&app);
        live.windows.settings = Some(g(50, 60, 800, 600));
        crate::ui_state::mock::run_sends(&app, &live);
        assert_eq!(saved_now(app.handle(), SavedWindow::Settings), Some(g(50, 60, 800, 600)));
        assert_eq!(saved_now(&app, SavedWindow::Main), Some(g(5, 6, 700, 500)));
    }
}
