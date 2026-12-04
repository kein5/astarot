//! Talk AI in the tray (#1501, decided on 2026-11-29 in PR #1497 ★1 and ★2).
//!
//! ASTAROT lives in the tray (#1453), so a Talk AI conversation can go on while no window of the app
//! is on screen, and ADR-018 asks that the user can always see that their voice or screen leaves the
//! PC. The main window reports the open conversation with the switches ([`TalkAi`], fixed flags and
//! the service's name, never what was said or heard). The control panel and the tray menu show it and
//! end it, and while neither the main window nor the settings window is on screen a small pill stays
//! above the other windows without taking the focus: what is sent, and a button that ends it.
//!
//! The pill is watched by a thread of its own while a conversation is open: the windows can be hidden
//! (the tray), minimized or closed (the settings window) in many ways, and Tauri says none of them as
//! an event. It looks a few times a second and stops with the conversation.

use super::{hide_window, valid_label, Companion};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow};

pub const PILL: &str = "talk_ai_pill";
const PILL_TITLE: &str = "ASTAROT Talk AI";
/// The pill, in logical px: one line of what is sent, and the button that ends the conversation.
const PILL_SIZE: (f64, f64) = (340.0, 52.0);
/// Its distance from the work area's top right corner, in logical px.
const PILL_MARGIN: f64 = 16.0;
/// How often the windows are looked at while a conversation is open.
const LOOK_EVERY: Duration = Duration::from_millis(400);

/// What the panel, the tray menu and the pill may ask of an open conversation. None starts one: a
/// start always asks for consent on the Talk AI page. `talk_ai_resume` asks a proxy session that
/// holds back to listen again (#1565).
pub(super) const ACTIONS: [&str; 4] = ["talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn", "talk_ai_resume"];

/// What an open proxy session does, by the core's fixed codes (#1565).
const PROXY_STATES: [&str; 6] = ["listening", "thinking", "answering", "yielded", "muted", "rate_limited"];

/// Talk AI's open conversation as the main window reports it: fixed flags and the service's name.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TalkAi {
    /// Connecting or connected.
    pub(super) active: bool,
    /// Connected.
    ready: bool,
    sending_audio: bool,
    sending_screen: bool,
    /// The answer is played into the virtual microphone, where others hear it.
    share_output: bool,
    /// The user ends each turn: "Done speaking" is offered.
    manual_turns: bool,
    provider_name: String,
    /// The session is the proxy conversation, which answers people around the user (#1565).
    proxy: bool,
    /// What the proxy session does, as one of [`PROXY_STATES`]: never what was heard or said.
    proxy_state: Option<String>,
}

/// A report whose service name is too long or more than one line is refused, as the menu's words
/// are, and so is a proxy state that is not one of the fixed codes.
pub(super) fn valid(talk: &TalkAi) -> bool {
    (talk.provider_name.is_empty() || valid_label(&talk.provider_name))
        && talk.proxy_state.as_deref().is_none_or(|state| PROXY_STATES.contains(&state))
}

/// Whether the pill shows: a conversation is open, and neither window that shows the sending band
/// is on screen.
pub(super) fn pill_wanted(active: bool, main_shown: bool, settings_shown: bool) -> bool {
    active && !main_shown && !settings_shown
}

/// Where the pill goes: in the top right corner of `work` (physical px), `margin` in, inside it.
pub(super) fn pill_place(work: super::Rect, size: (u32, u32), margin: i32) -> (i32, i32) {
    let (left, top, width, height) = work;
    let right = left + width as i32;
    let x = (right - size.0 as i32 - margin).max(left);
    let y = (top + margin).min(top + height as i32 - size.1 as i32).max(top);
    (x, y)
}

/// What Talk AI's strip at the top of the control panel adds to its height while a conversation is
/// open, in logical px: its title, what is sent, and its buttons.
const STRIP_HEIGHT: f64 = 104.0;

/// The control panel's extra height for Talk AI's strip, while a conversation is open.
pub(super) fn strip_height<R: tauri::Runtime, M: Manager<R>>(manager: &M) -> f64 {
    let active = manager.try_state::<Companion>().is_some_and(|state| state.lock().is_ok_and(|inner| inner.report.talk_ai.active));
    if active { STRIP_HEIGHT } else { 0.0 }
}

static WATCHING: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(false);

fn active(app: &AppHandle) -> bool {
    app.state::<Companion>().lock().is_ok_and(|inner| inner.report.talk_ai.active)
}

/// A window that shows the sending band is on screen: shown, and not minimized.
fn on_screen(app: &AppHandle, label: &str) -> bool {
    app.get_webview_window(label)
        .is_some_and(|window| window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false))
}

/// The main window reported: while a conversation is open, the windows are watched for the pill.
pub(super) fn follow(app: &AppHandle) {
    if active(app) && WATCHING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        let app = app.clone();
        let started = std::thread::Builder::new().name("astarot-talk-ai-pill".into()).spawn(move || watch(&app));
        if started.is_err() {
            WATCHING.store(false, Ordering::Release);
            crate::startup_log("Talk AI pill: the watch could not start");
        }
    }
    // The pill reads the state back when told: what is sent may have changed.
    let _ = app.emit_to(PILL, "companion-changed", ());
}

fn watch(app: &AppHandle) {
    loop {
        if !active(app) {
            WATCHING.store(false, Ordering::Release);
            hide(app);
            // A conversation that opened meanwhile, which saw this watch still running: watched on.
            if active(app) && WATCHING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                continue;
            }
            return;
        }
        let wanted = pill_wanted(true, on_screen(app, "main"), on_screen(app, crate::settings_window::LABEL));
        if wanted != SHOWN.load(Ordering::Acquire) {
            if wanted { show(app) } else { hide(app) }
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

fn build_pill(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    crate::webview_environment::window(app, PILL, WebviewUrl::App("talk-ai-pill.html".into()))
        .title(PILL_TITLE)
        .inner_size(PILL_SIZE.0, PILL_SIZE.1)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        // Pressed, never focused: the game keeps the keyboard, as with the hexagram.
        .focusable(false)
        .visible(false)
        .build()
}

/// Shows the pill at the primary monitor's top right corner, on the main thread, without the focus.
fn show(app: &AppHandle) {
    SHOWN.store(true, Ordering::Release);
    let target = app.clone();
    let asked = app.run_on_main_thread(move || {
        // A hide asked for after this show was: the pill stays hidden.
        if !SHOWN.load(Ordering::Acquire) {
            return;
        }
        let pill = match target.get_webview_window(PILL) {
            Some(pill) => pill,
            None => match build_pill(&target) {
                Ok(pill) => pill,
                Err(error) => {
                    crate::startup_log(&format!("Talk AI pill could not be made: {error}"));
                    return;
                }
            },
        };
        if let Ok(Some(monitor)) = target.primary_monitor() {
            let work = monitor.work_area();
            let scale = monitor.scale_factor();
            let size = ((PILL_SIZE.0 * scale).round() as u32, (PILL_SIZE.1 * scale).round() as u32);
            let rect = (work.position.x, work.position.y, work.size.width, work.size.height);
            let (x, y) = pill_place(rect, size, (PILL_MARGIN * scale).round() as i32);
            let _ = pill.set_position(PhysicalPosition::new(x, y));
            let _ = pill.set_size(PhysicalSize::new(size.0, size.1));
            let _ = pill.set_position(PhysicalPosition::new(x, y));
        }
        let _ = pill.set_always_on_top(true);
        let _ = pill.emit("companion-changed", ());
        if let Err(error) = crate::caption_overlay::show_now_without_focus(&pill) {
            crate::startup_log(&format!("Talk AI pill could not show: {error}"));
        }
    });
    if let Err(error) = asked {
        crate::startup_log(&format!("Talk AI pill could not show: {error}"));
    }
}

fn hide(app: &AppHandle) {
    if !SHOWN.swap(false, Ordering::AcqRel) {
        return;
    }
    let target = app.clone();
    let asked = app.run_on_main_thread(move || {
        if SHOWN.load(Ordering::Acquire) {
            return;
        }
        if let Some(pill) = target.get_webview_window(PILL) {
            hide_window(&pill);
        }
    });
    if let Err(error) = asked {
        crate::startup_log(&format!("Talk AI pill could not hide: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pill_shows_only_while_a_conversation_is_open_and_no_window_shows_the_band() {
        assert!(pill_wanted(true, false, false));
        assert!(!pill_wanted(true, true, false), "the main window shows the band");
        assert!(!pill_wanted(true, false, true), "the settings window shows the band");
        assert!(!pill_wanted(false, false, false), "nothing is sent");
    }

    #[test]
    fn the_pill_sits_in_the_top_right_corner_inside_the_work_area() {
        // A 1920x1080 monitor with a 48 px taskbar at the bottom.
        assert_eq!(pill_place((0, 0, 1920, 1032), (340, 52), 16), (1920 - 340 - 16, 16));
        // A monitor left of the primary one has a negative origin.
        assert_eq!(pill_place((-1920, 0, 1920, 1080), (340, 52), 16), (-340 - 16, 16));
        // A work area narrower than the pill keeps its left edge on it.
        assert_eq!(pill_place((100, 50, 200, 40), (340, 52), 16), (100, 50));
    }

    /// The control panel makes room for the strip only while a conversation is open.
    #[cfg(not(windows))]
    #[test]
    fn the_panel_makes_room_for_the_strip_only_while_a_conversation_is_open() {
        let app = crate::ui_state::mock::app("{}");
        assert_eq!(strip_height(&app), 0.0, "no companion");
        app.manage(Companion::default());
        assert_eq!(strip_height(&app), 0.0);
        app.state::<Companion>().lock().unwrap().report.talk_ai.active = true;
        assert_eq!(strip_height(app.handle()), STRIP_HEIGHT);
    }

    #[test]
    fn a_report_says_only_fixed_flags_and_a_name_of_one_line() {
        let read: TalkAi = serde_json::from_value(serde_json::json!({ "active": true, "provider_name": "vLLM-Omni" })).unwrap();
        assert!(read.active && !read.sending_audio, "a flag not said is false");
        assert!(valid(&read));
        assert!(valid(&TalkAi::default()));
        let long = TalkAi { provider_name: "a".repeat(super::super::MAX_LABEL + 1), ..TalkAi::default() };
        assert!(!valid(&long));
        assert!(!valid(&TalkAi { provider_name: "a\nb".into(), ..TalkAi::default() }));
        // #1565: a proxy session's state is one of the fixed codes, never words of its own.
        let proxy: TalkAi = serde_json::from_value(serde_json::json!({ "active": true, "proxy": true, "proxy_state": "yielded" })).unwrap();
        assert!(proxy.proxy && valid(&proxy));
        assert!(!valid(&TalkAi { proxy_state: Some("Kei is away".into()), ..TalkAi::default() }));
        let mut fields: Vec<String> = serde_json::to_value(TalkAi::default()).unwrap().as_object().unwrap().keys().cloned().collect();
        fields.sort();
        assert_eq!(fields, ["active", "manual_turns", "provider_name", "proxy", "proxy_state", "ready", "sending_audio", "sending_screen", "share_output"]);
    }
}
