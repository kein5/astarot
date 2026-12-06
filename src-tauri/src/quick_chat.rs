//! One authenticated handoff to the main window's existing send hook.
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindow};

use crate::code::{Code, failed};

#[derive(Clone, Deserialize, Serialize)]
pub struct Request {
    id: String,
    message: String,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reply {
    id: String,
    accepted: bool,
}
/// The app's theme, checked by the same rule as the saved one the windows start with
/// (`startup_theme`).
pub use astarot_core::config::bootstrap::{Theme as ThemeSetting, ThemeColors};
/// The languages the Quick Chat page has words in; another one shows in English.
const LANGUAGES: [&str; 5] = ["en", "ja", "ko", "zh-Hans", "zh-Hant"];
/// Where Quick Chat fails, in the app's log.
const ORIGIN: &str = "app.quick_chat";
/// What the Quick Chat page reads: whether the core is ready, how it sends, and how every window
/// looks. From the core's snapshot (`ui_state`, #1352); the main window reported it before.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Context {
    ready: bool,
    language: String,
    enter_to_send: bool,
    clear_on_send: bool,
    ui_scaling: u16,
    font_family: String,
    theme: Option<ThemeSetting>,
}
impl Context {
    fn of(slices: &astarot_core::ui_snapshot::Slices) -> Self {
        let appearance = &slices.appearance;
        let language = if LANGUAGES.contains(&appearance.language.as_str()) { appearance.language.clone() } else { "en".into() };
        Self {
            ready: slices.status.ready,
            language,
            enter_to_send: slices.quick_chat.enter_to_send,
            clear_on_send: slices.quick_chat.clear_on_send,
            // The snapshot keeps it to 40..=200.
            ui_scaling: u16::try_from(appearance.ui_scaling).unwrap_or(100),
            font_family: appearance.font_family.clone(),
            theme: appearance.theme.clone(),
        }
    }
}
/// The core's settings changed what the Quick Chat page reads: it reads them again.
pub(crate) fn context_changed(app: &tauri::AppHandle) {
    let _ = app.emit_to("quick_chat", "quick-chat-context-changed", ());
}
#[derive(Default)]
struct Mailbox {
    pending: Option<(Request, bool)>,
    completed: VecDeque<Reply>,
}
#[derive(Default)]
pub struct QuickChatState(Mutex<Mailbox>);
fn sender(label: &str, expected: &str) -> Result<(), Code> {
    if label == expected {
        Ok(())
    } else {
        Err(Code::QuickChatForbidden)
    }
}
fn validate(label: &str, request: &Request) -> Result<(), Code> {
    sender(label, "quick_chat")?;
    if request.id.is_empty()
        || request.id.len() > 64
        || !request
            .id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    {
        return Err(Code::QuickChatInvalidRequest);
    }
    if request.message.trim().is_empty() {
        return Err(Code::QuickChatEmpty);
    }
    Ok(())
}
impl Mailbox {
    /// `ready`: the core is ready, so the main window can send.
    fn submit(&mut self, request: Request, ready: bool) -> Result<Option<Reply>, Code> {
        if let Some(reply) = self.completed.iter().find(|r| r.id == request.id) {
            return Ok(Some(reply.clone()));
        }
        if let Some((pending, _)) = &self.pending {
            return if pending.id == request.id && pending.message == request.message {
                Ok(None)
            } else {
                Err(Code::QuickChatBusy)
            };
        }
        if !ready {
            return Err(Code::QuickChatNotReady);
        }
        self.pending = Some((request, false));
        Ok(None)
    }
    fn take(&mut self) -> Option<Request> {
        let (request, taken) = self.pending.as_mut()?;
        if *taken {
            return None;
        }
        *taken = true;
        Some(request.clone())
    }
    fn finish(&mut self, id: &str, accepted: bool) -> Result<Reply, Code> {
        if !self
            .pending
            .as_ref()
            .is_some_and(|(r, taken)| r.id == id && *taken)
        {
            return Err(Code::QuickChatInvalidRequest);
        }
        self.pending = None;
        let reply = Reply {
            id: id.into(),
            accepted,
        };
        self.completed.push_back(reply.clone());
        if self.completed.len() > 64 {
            self.completed.pop_front();
        }
        Ok(reply)
    }
}
#[tauri::command]
pub fn quick_chat_context<R: tauri::Runtime>(window: WebviewWindow<R>) -> Result<Context, Code> {
    sender(window.label(), "quick_chat")?;
    Ok(Context::of(&crate::ui_state::slices(window.app_handle())))
}
#[tauri::command]
pub fn quick_chat_submit<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<QuickChatState>,
    request: Request,
) -> Result<Option<Reply>, Code> {
    validate(window.label(), &request)?;
    let ready = crate::ui_state::slices(window.app_handle()).status.ready;
    let reply = state
        .0
        .lock()
        .map_err(|_| Code::QuickChatUnavailable)?
        .submit(request, ready)?;
    if reply.is_none() {
        window
            .app_handle()
            .emit_to("main", "quick-chat-requested", ())
            .map_err(failed(Code::QuickChatUnavailable, ORIGIN, "tell_main"))?;
    }
    Ok(reply)
}
#[tauri::command]
pub fn quick_chat_take<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<QuickChatState>,
) -> Result<Option<Request>, Code> {
    sender(window.label(), "main")?;
    Ok(state.0.lock().map_err(|_| Code::QuickChatUnavailable)?.take())
}
#[tauri::command]
pub fn quick_chat_finish<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<QuickChatState>,
    id: String,
    accepted: bool,
) -> Result<(), Code> {
    sender(window.label(), "main")?;
    let reply = state
        .0
        .lock()
        .map_err(|_| Code::QuickChatUnavailable)?
        .finish(&id, accepted)?;
    window
        .app_handle()
        .emit_to("quick_chat", "quick-chat-result", reply)
        .map_err(failed(Code::QuickChatUnavailable, ORIGIN, "tell_result"))
}
#[tauri::command]
pub fn quick_chat_hide(window: WebviewWindow) -> Result<(), Code> {
    sender(window.label(), "quick_chat")?;
    window.hide().map_err(failed(Code::QuickChatUnavailable, ORIGIN, "hide"))
}

#[cfg(target_os = "linux")]
async fn present_chat(
    chat: &WebviewWindow,
    activation_token: Option<String>,
) -> Result<(), Code> {
    use gtk::prelude::*;

    let (tx, mut rx) = tauri::async_runtime::channel(1);
    let target = chat.clone();
    chat.run_on_main_thread(move || {
        let result = (|| {
            let window = target.gtk_window().map_err(failed(Code::QuickChatUnavailable, ORIGIN, "gtk_window"))?;
            window.realize();
            // Global shortcuts arrive outside GTK. CURRENT_TIME would reuse
            // GTK's previous input time, which KWin can reject as stale.
            let timestamp = window
                .window()
                .and_then(|native| native.downcast::<gdkx11::X11Window>().ok())
                .map(|native| {
                    // Required by get_server_time's property-notify roundtrip.
                    let gdk_window = native.upcast_ref::<gtk::gdk::Window>();
                    gdk_window.set_events(
                        gdk_window.events() | gtk::gdk::EventMask::PROPERTY_CHANGE_MASK,
                    );
                    gdkx11::functions::x11_get_server_time(&native)
                })
                .unwrap_or(gtk::gdk::ffi::GDK_CURRENT_TIME as u32);
            // A portal shortcut's xdg-activation token lets a native Wayland
            // compositor focus the window instead of only flagging it.
            if let Some(token) = activation_token.as_deref() {
                window.set_startup_id(token);
            }
            window.set_keep_above(true);
            window.show_all();
            window.deiconify();
            window.present_with_time(timestamp);
            Ok(())
        })();
        let _ = tx.try_send(result);
    })
    .map_err(failed(Code::QuickChatUnavailable, ORIGIN, "present"))?;
    rx.recv().await.ok_or(Code::QuickChatUnavailable)?
}

#[tauri::command]
pub async fn quick_chat_show(
    window: WebviewWindow,
    app: tauri::AppHandle,
    activation_token: Option<String>,
) -> Result<(), Code> {
    sender(window.label(), "main")?;
    let chat = if let Some(chat) = app.get_webview_window("quick_chat") {
        chat
    } else {
        crate::webview_environment::window(
            &app,
            "quick_chat",
            WebviewUrl::App("quick-chat.html".into()),
        )
        .title(TITLE)
        .inner_size(480.0, 160.0)
        .min_inner_size(320.0, 120.0)
        .center()
        .skip_taskbar(true)
        .visible(false)
        .build()
        .map_err(failed(Code::QuickChatUnavailable, ORIGIN, "create_window"))?
    };
    #[cfg(target_os = "linux")]
    {
        let token = activation_token.is_some();
        present_chat(&chat, activation_token).await?;
        // KDE's portal gives no activation token, so a window behind a game
        // would stay there; KWin can still raise it on the user's behalf.
        if native_wayland() && !token {
            crate::portal_shortcuts::raise_with_kwin(TITLE);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Only Linux portal shortcuts supply an activation token.
        let _ = activation_token;
        // Focus alone can leave the input behind a fullscreen/topmost game.
        // Apply this on every open, including reused hidden/minimized windows.
        chat.set_always_on_top(true).map_err(failed(Code::QuickChatUnavailable, ORIGIN, "set_always_on_top"))?;
        chat.show().map_err(failed(Code::QuickChatUnavailable, ORIGIN, "show"))?;
        chat.unminimize().map_err(failed(Code::QuickChatUnavailable, ORIGIN, "unminimize"))?;
        chat.set_focus().map_err(failed(Code::QuickChatUnavailable, ORIGIN, "set_focus"))?;
    }
    chat.emit("quick-chat-opened", ())
        .map_err(failed(Code::QuickChatUnavailable, ORIGIN, "tell_opened"))
}
const TITLE: &str = "ASTAROT Quick Chat";

fn is_wayland_session(is_linux: bool, wayland_display: bool, xdg_session_type: Option<&str>) -> bool {
    is_linux && (wayland_display || xdg_session_type == Some("wayland"))
}

fn is_native_wayland(wayland: bool, gdk_backend: Option<&str>) -> bool {
    wayland && gdk_backend != Some("x11")
}

fn shortcut_platform(wayland: bool, native: bool) -> &'static str {
    if native {
        "wayland"
    } else if wayland {
        "xwayland"
    } else {
        "native"
    }
}

pub(crate) fn wayland_session() -> bool {
    is_wayland_session(
        cfg!(target_os = "linux"),
        std::env::var_os("WAYLAND_DISPLAY").is_some(),
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
    )
}

pub(crate) fn native_wayland() -> bool {
    is_native_wayland(wayland_session(), std::env::var("GDK_BACKEND").ok().as_deref())
}

#[tauri::command]
pub fn quick_chat_shortcut_platform<R: tauri::Runtime>(window: WebviewWindow<R>) -> Result<&'static str, Code> {
    // The Hotkeys page asks, in the settings window since #1236.
    if !crate::settings_window::main_or_settings(window.label()) {
        return Err(Code::QuickChatForbidden);
    }
    Ok(shortcut_platform(wayland_session(), native_wayland()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_page_reads_the_cores_settings_and_a_language_it_has_words_in() {
        use astarot_core::config::bootstrap::BootstrapConfig;
        let saved = BootstrapConfig::parse(r##"{"UI_LANGUAGE": "ja", "UI_SCALING": 150, "FONT_FAMILY": "日本語のローカルフォント \"Quoted\"",
            "THEME": {"preset": "forest", "custom": {"base": "#15261c", "accent": "#62c98c"}},
            "SEND_MESSAGE_BUTTON_TYPE": "show_and_disable_enter_key", "AUTO_CLEAR_MESSAGE_BOX": false}"##);
        let mut slices = saved.ui_slices().clone();
        let context = Context::of(&slices);
        assert_eq!(context, Context {
            ready: false,
            language: "ja".into(),
            enter_to_send: false,
            clear_on_send: false,
            ui_scaling: 150,
            font_family: "日本語のローカルフォント \"Quoted\"".into(),
            theme: Some(ThemeSetting { preset: "forest".into(), custom: ThemeColors { base: "#15261c".into(), accent: "#62c98c".into() } }),
        });
        slices.status.ready = true;
        slices.appearance.language = "fr".into();
        let context = Context::of(&slices);
        assert!(context.ready);
        assert_eq!(context.language, "en", "a language without words shows in English");
        // A first start: the defaults, not ready.
        let first = Context::of(BootstrapConfig::default().ui_slices());
        assert_eq!((first.ready, first.ui_scaling, first.font_family.as_str(), first.theme), (false, 100, "Yu Gothic UI", None));
    }
    fn request() -> Request {
        Request {
            id: "test-1".into(),
            message: "こんにちは".into(),
        }
    }
    #[test]
    fn authenticated_input() {
        assert!(validate("main", &request()).is_err());
        assert!(validate("vr_panel", &request()).is_err());
        assert!(validate("quick_chat", &request()).is_ok());
        let mut r = request();
        r.message = " ".into();
        assert!(validate("quick_chat", &r).is_err());
        r.message = "長い文章".repeat(600);
        assert!(validate("quick_chat", &r).is_ok());
    }
    /// A request's id names it in the retries and the acknowledgements: up to 64 ASCII letters,
    /// digits and hyphens, as a UUID. Any other id is refused before its message is looked at.
    #[test]
    fn a_request_is_named_by_a_short_plain_id() {
        let named = |id: &str| Request { id: id.into(), message: "こんにちは".into() };
        let (longest, too_long) = ("x".repeat(64), "x".repeat(65));
        for id in ["0f8b6c1e-2d3a-4b5c-8d9e-0a1b2c3d4e5f", "a", longest.as_str()] {
            assert_eq!(validate("quick_chat", &named(id)), Ok(()), "{id}");
        }
        for id in ["", too_long.as_str(), "a b", "a_b", "../a", "ｉｄ", "a\n"] {
            assert_eq!(validate("quick_chat", &named(id)), Err(Code::QuickChatInvalidRequest), "{id:?}");
            let empty = Request { id: id.into(), message: " ".into() };
            assert_eq!(validate("quick_chat", &empty), Err(Code::QuickChatInvalidRequest), "{id:?}");
        }
    }
    /// The acknowledgements of the last 64 requests are kept for their retries; a retry of an
    /// older one is a new request.
    #[test]
    fn the_last_64_acknowledgements_are_kept_for_retries() {
        let mut queue = Mailbox::default();
        let sent = |id: usize| Request { id: format!("q-{id}"), message: "こんにちは".into() };
        for id in 0..=64 {
            assert_eq!(queue.submit(sent(id), true), Ok(None));
            assert!(queue.take().is_some());
            assert!(queue.finish(&format!("q-{id}"), true).unwrap().accepted);
        }
        assert_eq!(queue.completed.len(), 64);
        assert_eq!(queue.submit(sent(1), true), Ok(Some(Reply { id: "q-1".into(), accepted: true })));
        assert_eq!(queue.submit(sent(64), true), Ok(Some(Reply { id: "q-64".into(), accepted: true })));
        assert_eq!(queue.submit(sent(0), true), Ok(None), "forgotten, so taken as new");
        assert_eq!(queue.take().map(|request| request.id), Some("q-0".to_string()));
    }
    #[test]
    fn retries_deliver_once_and_replay_acknowledgement() {
        let mut queue = Mailbox::default();
        assert_eq!(queue.submit(request(), false), Err(Code::QuickChatNotReady));
        assert!(queue.submit(request(), true).unwrap().is_none());
        assert!(queue.submit(request(), true).unwrap().is_none());
        assert!(queue.take().is_some());
        assert!(queue.take().is_none());
        let mut other = request();
        other.id = "other".into();
        assert!(queue.submit(other, true).is_err());
        assert!(queue.finish("spoof", true).is_err());
        assert!(queue.finish("test-1", true).unwrap().accepted);
        assert!(queue.submit(request(), true).unwrap().unwrap().accepted);
        assert!(queue.take().is_none());
    }

    #[test]
    fn wayland_and_shortcut_platform_detection_handles_each_session_kind() {
        // Non-Linux is never a Wayland session regardless of env variables.
        assert!(!is_wayland_session(false, true, Some("wayland")));
        assert!(!is_wayland_session(false, false, None));

        // On Linux, either WAYLAND_DISPLAY or XDG_SESSION_TYPE=wayland marks a Wayland session.
        assert!(is_wayland_session(true, true, None));
        assert!(is_wayland_session(true, false, Some("wayland")));
        assert!(!is_wayland_session(true, false, Some("x11")));
        assert!(!is_wayland_session(true, false, None));

        // GDK_BACKEND=x11 forces XWayland; anything else on Wayland is native Wayland.
        assert!(is_native_wayland(true, None));
        assert!(is_native_wayland(true, Some("wayland")));
        assert!(!is_native_wayland(true, Some("x11")));
        assert!(!is_native_wayland(false, None));

        assert_eq!(shortcut_platform(true, true), "wayland");
        assert_eq!(shortcut_platform(true, false), "xwayland");
        assert_eq!(shortcut_platform(false, false), "native");
    }

    #[cfg(not(windows))]
    #[test]
    fn quick_chat_commands_enforce_callers_and_drive_the_full_handoff() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use std::sync::{Arc, Mutex as StdMutex};
        use tauri::Listener;

        let app = crate::ui_state::mock::app(r#"{"UI_LANGUAGE": "ja"}"#);
        app.manage(QuickChatState::default());
        let main = crate::webview_environment::window(&app, "main", WebviewUrl::default()).build().unwrap();
        let chat = crate::webview_environment::window(&app, "quick_chat", WebviewUrl::default()).build().unwrap();
        let settings = crate::webview_environment::window(&app, crate::settings_window::LABEL, WebviewUrl::default()).build().unwrap();

        let requested = Arc::new(AtomicUsize::new(0));
        let req_count = Arc::clone(&requested);
        main.listen("quick-chat-requested", move |_| {
            req_count.fetch_add(1, SeqCst);
        });
        let results: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
        let res_sink = Arc::clone(&results);
        chat.listen("quick-chat-result", move |event| {
            res_sink.lock().unwrap().push(event.payload().to_owned());
        });

        // Context is only answered to the quick_chat window.
        assert_eq!(quick_chat_context(main.clone()), Err(Code::QuickChatForbidden));
        let ctx = quick_chat_context(chat.clone()).unwrap();
        assert!(!ctx.ready);
        assert_eq!(ctx.language, "ja");

        // Before the core is ready, submit refuses with QuickChatNotReady and emits nothing.
        assert_eq!(quick_chat_submit(main.clone(), app.state::<QuickChatState>(), request()), Err(Code::QuickChatForbidden));
        assert_eq!(quick_chat_submit(chat.clone(), app.state::<QuickChatState>(), request()), Err(Code::QuickChatNotReady));
        assert_eq!(requested.load(SeqCst), 0);

        // Once the core is ready: submit queues and notifies main; main takes and finishes, which
        // notifies quick_chat; retrying the completed id replays the reply without notifying main again.
        let mut live = crate::ui_state::slices(&app);
        live.status.ready = true;
        crate::ui_state::mock::run_sends(&app, &live);

        assert_eq!(quick_chat_submit(chat.clone(), app.state::<QuickChatState>(), request()), Ok(None));
        assert_eq!(requested.load(SeqCst), 1);

        assert!(matches!(quick_chat_take(chat.clone(), app.state::<QuickChatState>()), Err(Code::QuickChatForbidden)));
        let taken = quick_chat_take(main.clone(), app.state::<QuickChatState>()).unwrap().unwrap();
        assert_eq!(taken.id, "test-1");
        assert!(quick_chat_take(main.clone(), app.state::<QuickChatState>()).unwrap().is_none());

        assert_eq!(quick_chat_finish(chat.clone(), app.state::<QuickChatState>(), "test-1".into(), true), Err(Code::QuickChatForbidden));
        assert_eq!(quick_chat_finish(main.clone(), app.state::<QuickChatState>(), "other".into(), true), Err(Code::QuickChatInvalidRequest));
        assert_eq!(quick_chat_finish(main.clone(), app.state::<QuickChatState>(), "test-1".into(), true), Ok(()));
        assert_eq!(results.lock().unwrap().len(), 1);
        let payload: serde_json::Value = serde_json::from_str(&results.lock().unwrap()[0]).unwrap();
        assert_eq!(payload, serde_json::json!({ "id": "test-1", "accepted": true }));

        assert_eq!(
            quick_chat_submit(chat.clone(), app.state::<QuickChatState>(), request()),
            Ok(Some(Reply { id: "test-1".into(), accepted: true }))
        );
        assert_eq!(requested.load(SeqCst), 1, "completed replay does not re-notify main");

        // Shortcut platform is answered to main and settings, refused to quick_chat.
        assert_eq!(quick_chat_shortcut_platform(chat.clone()), Err(Code::QuickChatForbidden));
        let expected_platform = shortcut_platform(wayland_session(), native_wayland());
        assert_eq!(quick_chat_shortcut_platform(main.clone()), Ok(expected_platform));
        assert_eq!(quick_chat_shortcut_platform(settings), Ok(expected_platform));

        // A poisoned QuickChatState returns QuickChatUnavailable across submit, take and finish.
        let handle = app.handle().clone();
        assert!(
            std::thread::spawn(move || {
                let state = handle.state::<QuickChatState>();
                let _held = state.0.lock().unwrap();
                panic!("poison quick chat state");
            })
            .join()
            .is_err()
        );
        assert_eq!(quick_chat_submit(chat, app.state::<QuickChatState>(), Request { id: "q-poison".into(), message: "hi".into() }), Err(Code::QuickChatUnavailable));
        assert!(matches!(quick_chat_take(main.clone(), app.state::<QuickChatState>()), Err(Code::QuickChatUnavailable)));
        assert_eq!(quick_chat_finish(main, app.state::<QuickChatState>(), "q-poison".into(), false), Err(Code::QuickChatUnavailable));
    }
}
