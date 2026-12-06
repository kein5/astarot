//! The settings window (#1236): the settings in a window of their own, beside the main window.
//!
//! - There is at most one. Opening it when it is open brings it to the front instead; opening it
//!   at a page or a setting then sends it there (`settings-navigate`).
//! - The main window opens it (its settings button and every link to a setting), and so do the
//!   tray menu and the tray's control panel.
//! - It shows what the core holds (#1325): when its page opens it reads the core's snapshot
//!   ([`settings_view_open`]), and from then on the shell sends it, numbered, the lines of the main
//!   window's run that change what it shows and those that answer its own requests (`ui_state`). It
//!   writes its requests to that run (`backend_host::backend_write`). The main window keeps the
//!   run and every other line.
//! - Closing it destroys it; the settings save by themselves (#1111), so nothing asks first. It
//!   has no "Go back": the main window is beside it. The main window hears whether it is open
//!   (`settings-window-changed`); nothing pauses while it is (decided on 2026-11-26).
//! - When the run ends it stays, and is told when the main window starts the next one.
//! - It remembers its own place and size, as the main window does (`SETTINGS_WINDOW_GEOMETRY`,
//!   saved by the page; `window_placement`). The first time, it is centred on the main window's
//!   monitor, at the main window's first size.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow};

use crate::code::{Code, failed};

pub const LABEL: &str = "settings";
/// What the main window hears when the settings window opens (true) or goes away (false).
pub const CHANGED_EVENT: &str = "settings-window-changed";
/// What an open settings window hears when it is asked to show a page or a setting.
pub const NAVIGATE_EVENT: &str = "settings-navigate";

// Its size before it goes to its place: the main window's own default (tauri.conf.json).
const DEFAULT_SIZE: (f64, f64) = (870.0, 654.0);
const MIN_SIZE: (f64, f64) = (400.0, 200.0);
// A page's id ("translation") and a setting's id or label are short words; anything else is not
// passed on to the page.
const MAX_PAGE: usize = 64;
const MAX_TARGET: usize = 256;
/// Where the settings window fails, in the app's log.
const ORIGIN: &str = "app.settings_window";

/// Whether a command the settings pages use may come from this window: the main window, which
/// showed the settings until #1236, or the settings window.
pub fn main_or_settings(label: &str) -> bool {
    label == "main" || label == LABEL
}

/// Where the settings window is asked to go: a page, and a setting on it to show.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Navigation {
    pub page: Option<String>,
    pub target: Option<String>,
}

impl Navigation {
    pub fn is_empty(&self) -> bool {
        self.page.is_none() && self.target.is_none()
    }
}

/// The navigation a new window takes when its page is ready.
#[derive(Default)]
pub struct SettingsWindowState {
    pending: Mutex<Option<Navigation>>,
}

/// A page and a setting as a request gives them, checked: a page id of lower-case letters, digits
/// and `_`, and a setting of plain text.
pub fn checked(page: Option<String>, target: Option<String>) -> Result<Navigation, Code> {
    let page = page.filter(|page| !page.is_empty());
    let target = target.filter(|target| !target.trim().is_empty());
    let page_ok = page.as_deref().is_none_or(|page| {
        page.len() <= MAX_PAGE && page.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    });
    let target_ok = target.as_deref().is_none_or(|target| target.chars().count() <= MAX_TARGET && !target.chars().any(char::is_control));
    if page_ok && target_ok { Ok(Navigation { page, target }) } else { Err(Code::SettingsWindowInvalid) }
}

/// Opens the settings window, or brings it to the front, and sends it to `navigation`.
/// `focus` false leaves the focus where it is (the VR panel's settings open it so).
pub fn open(app: &AppHandle, navigation: Navigation, focus: bool) -> Result<(), Code> {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        if focus {
            let _ = window.set_focus();
        }
        if !navigation.is_empty() {
            app.emit_to(LABEL, NAVIGATE_EVENT, navigation).map_err(failed(Code::SettingsWindowUnavailable, ORIGIN, "navigate"))?;
        }
        return Ok(());
    }
    *app.state::<SettingsWindowState>().pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
        (!navigation.is_empty()).then_some(navigation);
    let main = app.get_webview_window("main");
    let window = crate::webview_environment::window(app, LABEL, WebviewUrl::App("settings.html".into()))
        .title("ASTAROT")
        .inner_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1)
        .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
        .decorations(false)
        .transparent(main_is_transparent(app))
        .shadow(false)
        .focused(focus)
        .visible(false)
        .build()
        .map_err(failed(Code::SettingsWindowUnavailable, ORIGIN, "create_window"))?;
    let saved = crate::window_placement::saved_now(app, astarot_core::config::bootstrap::SavedWindow::Settings);
    crate::window_placement::apply_saved(&window, saved, main.as_ref().unwrap_or(&window));
    window.show().map_err(failed(Code::SettingsWindowUnavailable, ORIGIN, "show"))?;
    if focus {
        let _ = window.set_focus();
    }
    let _ = app.emit_to("main", CHANGED_EVENT, true);
    Ok(())
}

/// The settings window went away: its view is sent nothing more, and the main window hears it.
pub fn closed(app: &AppHandle) {
    app.state::<crate::ui_state::UiState>().close_view();
    *app.state::<SettingsWindowState>().pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    let _ = app.emit_to("main", CHANGED_EVENT, false);
}

/// The main window's look (tauri.conf.json): the app draws its own title bar and corners on a
/// transparent window, made opaque where transparency fails (lib.rs). The settings window follows.
fn main_is_transparent(app: &AppHandle) -> bool {
    app.config().app.windows.iter().find(|window| window.label == "main").is_none_or(|window| window.transparent)
}

/// The main window opens the settings window at a page or a setting, or brings it to the front.
/// Async: a window made from a command that is not async can hang Windows.
#[tauri::command]
pub async fn settings_window_open(
    window: WebviewWindow,
    app: AppHandle,
    page: Option<String>,
    target: Option<String>,
    focus: Option<bool>,
) -> Result<(), Code> {
    if window.label() != "main" {
        return Err(Code::SettingsWindowForbidden);
    }
    let navigation = checked(page, target)?;
    open(&app, navigation, focus.unwrap_or(true))
}

fn take_navigation(label: &str, state: &SettingsWindowState) -> Result<Option<Navigation>, Code> {
    if label != LABEL {
        return Err(Code::SettingsWindowForbidden);
    }
    Ok(state.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take())
}

/// The settings window takes where it was asked to go when it was made, once.
#[tauri::command]
pub fn settings_window_take_navigation<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: tauri::State<'_, SettingsWindowState>,
) -> Result<Option<Navigation>, Code> {
    take_navigation(window.label(), &state)
}

/// Whether the settings window is open: the main window asks when it starts again (a reload).
#[tauri::command]
pub fn settings_window_is_open(window: WebviewWindow, app: AppHandle) -> Result<bool, Code> {
    if window.label() != "main" {
        return Err(Code::SettingsWindowForbidden);
    }
    Ok(app.get_webview_window(LABEL).is_some())
}

/// The main window closes the settings window: the VR panel's settings, which opened it, closed.
#[tauri::command]
pub async fn settings_window_close(window: WebviewWindow, app: AppHandle) -> Result<(), Code> {
    if window.label() != "main" {
        return Err(Code::SettingsWindowForbidden);
    }
    if let Some(settings) = app.get_webview_window(LABEL) {
        settings.destroy().map_err(failed(Code::SettingsWindowUnavailable, ORIGIN, "destroy"))?;
    }
    Ok(())
}

/// What the settings window reads when its page opens (#1325): the session of the main window's run,
/// which its requests name, and the core's snapshot with every read its pages show. Both are `None`
/// before the main window has started a run; the snapshot has no reads until the core is ready.
#[derive(Debug, Serialize)]
pub struct ViewOpened {
    session: Option<String>,
    snapshot: Option<astarot_core::ui_snapshot::UiSnapshot>,
}

/// The settings window's page opens its view of the core: from now on `updates` is sent, numbered,
/// what changes what it shows (`ui_state::ViewMessage`), in place of a view opened before. Answers
/// the snapshot, read after the view was opened, so no change between the two is missed: a change
/// up to the snapshot's generation is in it already. Async, so that the reads are made off the
/// main thread.
#[tauri::command]
pub async fn settings_view_open(
    window: WebviewWindow,
    app: AppHandle,
    updates: Channel<crate::ui_state::ViewMessage>,
) -> Result<ViewOpened, Code> {
    if window.label() != LABEL {
        return Err(Code::SettingsWindowForbidden);
    }
    let session = app.state::<crate::ui_state::UiState>().open_view(Box::new(move |message| {
        let _ = updates.send(message);
    }));
    let target = app.clone();
    let read = tauri::async_runtime::spawn_blocking(move || target.state::<crate::backend_host::BackendHost>().snapshot(true))
        .await
        .map_err(failed(Code::SettingsWindowUnavailable, ORIGIN, "read_snapshot"))?;
    Ok(match read {
        Some((run, snapshot)) => ViewOpened { session: Some(run), snapshot: Some(snapshot) },
        None => ViewOpened { session, snapshot: None },
    })
}

/// What the settings window may hand to the main window, which runs Quick Chat and the hotkeys:
/// Quick Chat to open (the Hotkeys page's button), and the hotkeys to pause while the Hotkeys page
/// is shown and to resume after it, so a key pressed to record it does not act.
pub const HAND_OVER_EVENT: &str = "settings-hand-over";
const HAND_OVER: [&str; 3] = ["open_quick_chat", "pause_hotkeys", "resume_hotkeys"];

#[tauri::command]
pub async fn settings_window_hand_over(window: WebviewWindow, app: AppHandle, action: String) -> Result<(), Code> {
    if window.label() != LABEL {
        return Err(Code::SettingsWindowForbidden);
    }
    if !HAND_OVER.contains(&action.as_str()) {
        return Err(Code::SettingsWindowInvalid);
    }
    app.emit_to("main", HAND_OVER_EVENT, action).map_err(failed(Code::SettingsWindowUnavailable, ORIGIN, "hand_over"))
}

#[cfg(test)]
mod tests {
    use super::{Code, LABEL, Navigation, SettingsWindowState, checked, main_or_settings, take_navigation};

    /// The commands of the settings pages answer the main window, which showed the settings until
    /// #1236, and the settings window; no other window, which may show a page of its own.
    #[test]
    fn only_the_main_window_and_the_settings_window_use_the_settings_pages_commands() {
        assert!(main_or_settings("main"));
        assert!(main_or_settings(LABEL));
        for label in ["vr_panel", "quick_chat", "caption_overlay", crate::companion::PANEL, crate::companion::HANDLE, "Main", "settings ", ""] {
            assert!(!main_or_settings(label), "{label:?}");
        }
    }

    #[test]
    fn a_page_is_an_id_and_a_setting_plain_text() {
        assert_eq!(checked(None, None), Ok(Navigation::default()));
        assert_eq!(checked(Some("transcription".into()), Some("speechcpp_section".into())),
            Ok(Navigation { page: Some("transcription".into()), target: Some("speechcpp_section".into()) }));
        // A setting may be found by its label, in any language.
        assert_eq!(checked(None, Some("音声認識の言語".into())), Ok(Navigation { page: None, target: Some("音声認識の言語".into()) }));
        // Empty parts are no part.
        assert_eq!(checked(Some(String::new()), Some("  ".into())), Ok(Navigation::default()));
        for (page, target) in [
            (Some("Translation".into()), None),
            (Some("../vr".into()), None),
            (Some("a".repeat(65)), None),
            (None, Some("line\\nbreak".replace("\\n", "\n"))),
            (None, Some("x".repeat(257))),
        ] {
            assert_eq!(checked(page.clone(), target.clone()), Err(Code::SettingsWindowInvalid), "{page:?} {target:?}");
        }
        assert!(Navigation::default().is_empty());
        assert!(!Navigation { page: Some("vr".into()), target: None }.is_empty());
    }

    #[test]
    fn pending_navigation_is_taken_once_and_only_by_the_settings_window() {
        let state = SettingsWindowState::default();
        let wanted = Navigation { page: Some("translation".into()), target: Some("model".into()) };
        *state.pending.lock().unwrap() = Some(wanted.clone());

        assert_eq!(take_navigation("main", &state), Err(Code::SettingsWindowForbidden));
        assert_eq!(take_navigation("quick_chat", &state), Err(Code::SettingsWindowForbidden));
        // Refused callers do not consume the pending navigation.
        assert_eq!(take_navigation(LABEL, &state), Ok(Some(wanted)));
        assert_eq!(take_navigation(LABEL, &state), Ok(None));
    }

    #[cfg(not(windows))]
    #[test]
    fn settings_window_take_navigation_command_enforces_the_window_label() {
        use super::settings_window_take_navigation;
        use tauri::Manager;

        let app = crate::ui_state::mock::app("{}");
        let state = SettingsWindowState::default();
        let wanted = Navigation { page: Some("hotkeys".into()), target: None };
        *state.pending.lock().unwrap() = Some(wanted.clone());
        app.manage(state);

        let main = crate::webview_environment::window(&app, "main", tauri::WebviewUrl::default()).build().unwrap();
        let settings = crate::webview_environment::window(&app, LABEL, tauri::WebviewUrl::default()).build().unwrap();

        assert_eq!(settings_window_take_navigation(main, app.state::<SettingsWindowState>()), Err(Code::SettingsWindowForbidden));
        assert_eq!(settings_window_take_navigation(settings.clone(), app.state::<SettingsWindowState>()), Ok(Some(wanted)));
        assert_eq!(settings_window_take_navigation(settings, app.state::<SettingsWindowState>()), Ok(None));
    }
}
