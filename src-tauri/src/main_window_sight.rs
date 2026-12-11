//! Whether the main window is in sight: shown, and not minimized (decision set 311, decision 2 (a)).
//!
//! The readout of what the app uses of the PC (#1924) and the forecast of its switches (#1925) are
//! read every 2 s only while the main window is in sight. The page's own visibility cannot say it
//! on Windows: WebView2 keeps the page visible while the window is put away in the tray or
//! minimized. The window's state can, so the shell tells the main window's page of it: at once when
//! the page asks ([`main_window_in_sight`]), and each time it changes ([`EVENT`]).
//!
//! Nothing tells the shell that it hid or showed a window, so each place that shows or hides the
//! main window calls [`follow`] after it. Minimizing and restoring, by the shell, the page or the
//! desktop, reach it as the window's events ([`on_window_event`]): Windows and X11 resize a window
//! they minimize or restore. Native Wayland never tells a window that it is minimized, so a
//! minimized main window still counts as in sight there.

use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow, Window, WindowEvent};

use crate::code::Code;

/// The event that tells the main window's page whether its window is in sight: `true` or `false`,
/// sent only when that changes.
pub(crate) const EVENT: &str = "main-window-sight";
const MAIN: &str = "main";

/// What the main window's page was last told, so that it is told only of a change.
#[derive(Default)]
pub(crate) struct Told(Mutex<Option<bool>>);

/// In sight unless the window says it is hidden or minimized. A state the window cannot give (it is
/// closing) counts as in sight: the readout is then read as often as when the window shows it, never
/// left without a reading.
pub(crate) fn in_sight(visible: Option<bool>, minimized: Option<bool>) -> bool {
    visible.unwrap_or(true) && !minimized.unwrap_or(false)
}

/// Whether `now` is news to a page that was last told `told`, which it then holds.
fn news(told: &mut Option<bool>, now: bool) -> bool {
    let changed = *told != Some(now);
    *told = Some(now);
    changed
}

fn window_in_sight<R: Runtime>(window: &WebviewWindow<R>) -> bool {
    in_sight(window.is_visible().ok(), window.is_minimized().ok())
}

/// Tells the main window's page whether its window is in sight, if that changed. Worked out on the
/// main thread, where the window's events come and the window shows and hides, so the page is told
/// in the order the window changed. Safe to call from any thread and as often as wanted.
pub(crate) fn follow<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || tell(&handle)) {
        crate::startup_log(&format!("Main window sight could not be followed: {error}"));
    }
}

fn tell<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN) else { return };
    let now = window_in_sight(&window);
    // A state left by a panic is told anyway: one message too many, never one too few.
    let changed = app.try_state::<Told>().is_none_or(|told| told.0.lock().map_or(true, |mut told| news(&mut told, now)));
    if changed {
        let _ = app.emit_to(MAIN, EVENT, now);
    }
}

/// The main window's events that come with a change of whether it is in sight: it resizes when it
/// is minimized or restored (Windows, X11), and its focus moves when it is hidden or shown.
pub(crate) fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() == MAIN && matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
        follow(window.app_handle());
    }
}

/// Whether the main window is in sight now, for its page when it starts. Only the main window asks.
#[tauri::command]
pub fn main_window_in_sight<R: Runtime>(window: WebviewWindow<R>) -> Result<bool, Code> {
    if window.label() != MAIN {
        return Err(Code::MainWindowForbidden);
    }
    Ok(window_in_sight(&window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_window_is_in_sight_only_while_it_is_shown_and_not_minimized() {
        assert!(in_sight(Some(true), Some(false)));
        // Put away in the tray.
        assert!(!in_sight(Some(false), Some(false)));
        // Minimized: Windows keeps a minimized window visible.
        assert!(!in_sight(Some(true), Some(true)));
        assert!(!in_sight(Some(false), Some(true)));
        // A state the window cannot give counts as in sight; what it does give still counts.
        assert!(in_sight(None, None));
        assert!(in_sight(Some(true), None));
        assert!(in_sight(None, Some(false)));
        assert!(!in_sight(Some(false), None));
        assert!(!in_sight(None, Some(true)));
    }

    #[test]
    fn the_page_is_told_the_first_time_and_then_only_of_a_change() {
        let mut told = None;
        assert!(news(&mut told, true));
        assert!(!news(&mut told, true));
        assert!(news(&mut told, false));
        assert!(!news(&mut told, false));
        assert!(news(&mut told, true));
        assert_eq!(told, Some(true));
        // A page told nothing yet hears the first answer, in sight or not.
        let mut fresh = None;
        assert!(news(&mut fresh, false));
    }

    // The mock runtime's windows are always shown and never minimized: these check who may ask and
    // that the page hears the first answer once, not how a window hides.
    #[cfg(not(windows))]
    #[test]
    fn only_the_main_window_asks_and_its_page_hears_once_until_the_sight_changes() {
        use std::sync::Arc;
        use tauri::{Listener, WebviewUrl};

        let app = tauri::test::mock_app();
        app.manage(Told::default());
        let main = crate::webview_environment::window(&app, MAIN, WebviewUrl::default()).build().unwrap();
        let settings = crate::webview_environment::window(&app, crate::settings_window::LABEL, WebviewUrl::default()).build().unwrap();
        assert_eq!(main_window_in_sight(main.clone()), Ok(true));
        assert_eq!(main_window_in_sight(settings), Err(Code::MainWindowForbidden));

        let heard = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&heard);
        main.listen(EVENT, move |event| sink.lock().unwrap().push(event.payload().to_owned()));
        follow(app.handle());
        follow(app.handle());
        assert_eq!(*heard.lock().unwrap(), ["true"]);
        // What the page was told last is what the shell compares with: told otherwise, it hears again.
        *app.state::<Told>().0.lock().unwrap() = Some(false);
        follow(app.handle());
        assert_eq!(*heard.lock().unwrap(), ["true", "true"]);
    }
}
