//! Global shortcuts on native Wayland through the XDG GlobalShortcuts portal.
//!
//! Wayland gives no client a global key grab, so the X11 shortcut plugin only
//! sees keys while an XWayland window has focus. The portal asks the desktop
//! (KWin, GNOME Shell) to bind the keys and reports each press as a signal,
//! which is forwarded to the main window as `portal-shortcut`.
//!
//! One worker thread owns a dedicated session-bus connection: the host app
//! registry requires `Register` before any other portal call on a connection.
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use crate::code::{Code, failed, report};
use astarot_error_codes::DiagnosticCause;
use zbus::{Connection, MatchRule, MessageStream, Proxy};
// zbus is pinned; its macro support re-export avoids adding a new dependency.
use zbus::export::futures_core::Stream;
#[path = "portal_shortcut_worker.rs"]
pub(crate) mod worker;
use worker::{Backend, Mailbox, Operation, Processed, Restore, Worker};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

/// Must match a desktop file the portal can find; see `ensure_desktop_file`.
pub(crate) const APP_ID: &str = astarot_app_identity::APP_ID.current();
pub(crate) const DESTINATION: &str = "org.freedesktop.portal.Desktop";
pub(crate) const DESKTOP: &str = "/org/freedesktop/portal/desktop";
/// Where the global shortcuts and the desktop file fail, in the app's log.
const ORIGIN: &str = "app.portal";
const INTERFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
/// The desktop's own portal processes (`...desktop.kde`, `...desktop.gnome`). They hold the
/// dialog and the key grabs; the frontend keeps its name and our session when one restarts.
pub(crate) const BACKENDS: &str = "org.freedesktop.impl.portal.desktop";
/// The desktop may show a confirmation dialog while binding.
const BIND_TIMEOUT: Duration = Duration::from_secs(180);
/// The actions the main window binds, and what the desktop's dialog says each does. The saved
/// phrases' slots (#445) are SAVED_PHRASE_IDS in native/core/src/config/schema.rs.
const ACTIONS: [(&str, &str); 21] = [
    ("open_quick_chat", "Open the quick chat window"),
    ("toggle_vrct_visibility", "Minimize or restore ASTAROT"),
    ("toggle_translation", "Turn translation on or off"),
    ("toggle_transcription_send", "Turn microphone input on or off"),
    ("toggle_transcription_receive", "Turn listening on or off"),
    ("stop_voice", "Stop speech and clear the queue"),
    ("toggle_voice_mute", "Mute or unmute ASTAROT's audio output"),
    ("toggle_tts", "Turn TTS on or off"),
    ("toggle_rvc", "Turn RVC on or off"),
    // Talk AI's (TALK_AI_HOTKEYS in native/core/src/config/schema.rs, #1501). None starts a
    // conversation.
    ("talk_ai_stop", "End the Talk AI conversation"),
    ("talk_ai_interrupt", "Stop the Talk AI answer"),
    ("talk_ai_end_turn", "Tell Talk AI you are done speaking"),
    ("talk_ai_resume", "Resume the proxy conversation"),
    ("saved_phrase_1", "Send saved phrase 1"),
    ("saved_phrase_2", "Send saved phrase 2"),
    ("saved_phrase_3", "Send saved phrase 3"),
    ("saved_phrase_4", "Send saved phrase 4"),
    ("saved_phrase_5", "Send saved phrase 5"),
    ("saved_phrase_6", "Send saved phrase 6"),
    ("saved_phrase_7", "Send saved phrase 7"),
    ("saved_phrase_8", "Send saved phrase 8"),
];

/// (action id, portal trigger, Qt key code for KDE when representable)
type Binding = Vec<(String, String, Option<i32>)>;
type Jobs = Mailbox<Binding, HashMap<String, Assigned>>;

/// The key the desktop actually uses for one action. `applied` is false when
/// the desktop kept another key (for example one taken by another app), and
/// unknown on desktops whose assignment cannot be read back.
#[derive(Clone, Serialize)]
pub struct Assigned {
    shown: String,
    applied: Option<bool>,
}

#[derive(Default)]
pub struct PortalShortcuts(Mutex<Option<Arc<Jobs>>>);

#[derive(Clone, Serialize)]
struct Activation {
    id: String,
    activation_token: Option<String>,
}

/// Answers a failed D-Bus call with `code`, and writes why it failed to the app's log: where
/// (`origin`), the step (`reason`) and, when the bus itself failed, the I/O error's number. Never
/// the error's text (#1796).
pub(crate) fn failure(code: Code, origin: &'static str, reason: &'static str) -> impl FnOnce(zbus::Error) -> Code {
    crate::code::failed(code, origin, reason)
}

impl crate::code::Cause for zbus::Error {
    fn cause(&self, origin: &'static str, reason: &'static str) -> DiagnosticCause {
        match self {
            zbus::Error::InputOutput(error) => DiagnosticCause::io(origin, reason, error),
            _ => DiagnosticCause::new(origin, reason),
        }
    }
}

/// The symbol keys the UI records (a US layout's keys without Shift), with their XKB keysym names
/// as the shortcuts specification names keys. Qt names each by its ASCII value.
const SYMBOL_KEYS: [(char, &str); 11] = [
    ('`', "grave"), ('-', "minus"), ('=', "equal"), ('[', "bracketleft"), (']', "bracketright"),
    ('\\', "backslash"), (';', "semicolon"), ('\'', "apostrophe"), (',', "comma"), ('.', "period"), ('/', "slash"),
];

/// The keys the UI records by the browser's name (`KeyboardEvent.key`) that xkbcommon names
/// otherwise. The shortcuts specification takes the names of xkbcommon-keysyms.h without
/// `XKB_KEY_`, and these browser names are not among them. Each becomes the keysym WebKitGTK reads
/// as that name, under the name the header lists first for it; the header calls `Page_Up` and
/// `Page_Down` deprecated aliases of `Prior` and `Next`. `Escape`, `Tab`, `Home`, `End`, `Insert`,
/// `Delete`, `Pause` and the F keys have the same name in both.
const KEYSYM_NAMES: [(&str, &str); 8] = [
    ("PageUp", "Prior"), ("PageDown", "Next"), ("Backspace", "BackSpace"), ("PrintScreen", "Print"),
    ("ScrollLock", "Scroll_Lock"), ("NumLock", "Num_Lock"), ("CapsLock", "Caps_Lock"), ("ContextMenu", "Menu"),
];

/// What Shift types on a US layout, and the key. Shortcuts saved before the UI recorded the key
/// (digits before 2026-11-07, symbols before 2026-11-18) hold the typed character ("Shift+?").
const SHIFTED_KEYS: [(char, char); 21] = [
    ('~', '`'), ('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('^', '6'), ('&', '7'), ('*', '8'),
    ('(', '9'), (')', '0'), ('_', '-'), ('+', '='), ('{', '['), ('}', ']'), ('|', '\\'), (':', ';'), ('"', '\''),
    ('<', ','), ('>', '.'), ('?', '/'),
];

/// The key a one-character name stands for: with Shift in the shortcut, a character Shift types
/// is read as its key, as the UI records it now.
fn key_char(c: char, shifted: bool) -> char {
    if shifted {
        if let Some((_, key)) = SHIFTED_KEYS.iter().find(|(typed, _)| *typed == c) {
            return *key;
        }
    }
    c
}

fn shifted(keys: &[String]) -> bool {
    keys.iter().any(|name| name == "Shift")
}

/// VRCT stores keys as shown in the UI ("Ctrl", "Shift", "Q"); the portal
/// takes the shortcuts specification's names ("CTRL+SHIFT+q").
fn trigger(keys: &[String]) -> Option<String> {
    let mut parts = Vec::new();
    let mut key = None;
    let shifted = shifted(keys);
    for name in keys {
        match name.as_str() {
            "Ctrl" => parts.push("CTRL".to_owned()),
            "Shift" => parts.push("SHIFT".to_owned()),
            "Alt" => parts.push("ALT".to_owned()),
            "Super" | "Meta" => parts.push("LOGO".to_owned()),
            other if key.is_none() => {
                let mut chars = other.chars();
                key = Some(match (chars.next(), chars.next()) {
                    (Some(' '), None) => "space".to_owned(),
                    (Some(c), None) => match key_char(c, shifted) {
                        c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase().to_string(),
                        c => SYMBOL_KEYS.iter().find(|(symbol, _)| *symbol == c)?.1.to_owned(),
                    },
                    _ => match other {
                        "Space" => "space".to_owned(),
                        "Enter" => "Return".to_owned(),
                        "ArrowUp" => "Up".to_owned(),
                        "ArrowDown" => "Down".to_owned(),
                        "ArrowLeft" => "Left".to_owned(),
                        "ArrowRight" => "Right".to_owned(),
                        _ if other.chars().all(|c| c.is_ascii_alphanumeric()) => KEYSYM_NAMES.iter()
                            .find(|(browser, _)| *browser == other).map_or(other, |(_, keysym)| *keysym).to_owned(),
                        _ => return None,
                    },
                });
            }
            _ => return None,
        }
    }
    parts.push(key?);
    Some(parts.join("+"))
}

const QT_SHIFT: i32 = 0x0200_0000;
const QT_CTRL: i32 = 0x0400_0000;
const QT_ALT: i32 = 0x0800_0000;
const QT_META: i32 = 0x1000_0000;
const QT_NAMED: [(&str, i32); 15] = [
    ("Escape", 0x0100_0000), ("Tab", 0x0100_0001), ("Backspace", 0x0100_0003), ("Enter", 0x0100_0004),
    ("Insert", 0x0100_0006), ("Delete", 0x0100_0007), ("Home", 0x0100_0010), ("End", 0x0100_0011),
    ("ArrowLeft", 0x0100_0012), ("ArrowUp", 0x0100_0013), ("ArrowRight", 0x0100_0014),
    ("ArrowDown", 0x0100_0015), ("PageUp", 0x0100_0016), ("PageDown", 0x0100_0017), ("Space", 0x20),
];

/// KDE stores shortcuts as Qt key combinations (`QKeyCombination::toCombined`).
fn qt_key(keys: &[String]) -> Option<i32> {
    let mut combined = 0;
    let mut key = None;
    let shifted = shifted(keys);
    for name in keys {
        match name.as_str() {
            "Ctrl" => combined |= QT_CTRL,
            "Shift" => combined |= QT_SHIFT,
            "Alt" => combined |= QT_ALT,
            "Super" | "Meta" => combined |= QT_META,
            other if key.is_none() => {
                let mut chars = other.chars();
                key = Some(match (chars.next(), chars.next()) {
                    (Some(' '), None) => 0x20,
                    (Some(c), None) => match key_char(c, shifted) {
                        c if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as i32,
                        c if SYMBOL_KEYS.iter().any(|(symbol, _)| *symbol == c) => c as i32,
                        _ => return None,
                    },
                    _ => match other.strip_prefix('F').and_then(|n| n.parse::<i32>().ok()) {
                        Some(n @ 1..=35) => 0x0100_0030 + n - 1,
                        _ => QT_NAMED.iter().find(|(named, _)| *named == other)?.1,
                    },
                });
            }
            _ => return None,
        }
    }
    Some(combined | key?)
}

fn qt_text(combined: i32) -> String {
    let mut text = String::new();
    for (bit, name) in [(QT_META, "Meta+"), (QT_CTRL, "Ctrl+"), (QT_ALT, "Alt+"), (QT_SHIFT, "Shift+")] {
        if combined & bit != 0 {
            text.push_str(name);
        }
    }
    let key = combined & 0x01FF_FFFF;
    match key {
        0x21..=0x7E => text.push(key as u8 as char),
        0x0100_0030..=0x0100_0052 => text.push_str(&format!("F{}", key - 0x0100_0030 + 1)),
        _ => text.push_str(QT_NAMED.iter().find(|(_, code)| *code == key).map_or("?", |(name, _)| *name)),
    }
    text
}

fn quote(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The line that marks a desktop file as this app's: only such a file is rewritten.
fn desktop_marker() -> String {
    format!("{}=true", astarot_app_identity::DESKTOP_FILE_MARKER.current())
}

/// Whether `content` is a desktop file an earlier version wrote under the old app ID: it carries
/// that version's marker line (ADR-014, 2.6).
fn written_by_an_earlier_version(content: &str) -> bool {
    let marker = format!("{}=true", astarot_app_identity::DESKTOP_FILE_MARKER.legacy);
    content.lines().any(|line| line.trim() == marker)
}

/// The desktop file for the portals, starting `executable`.
fn desktop_entry(executable: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=ASTAROT\n\
         Comment=Speech, voice conversion and translated chat\nExec={}\nIcon={}\n\
         Terminal=false\nCategories=AudioVideo;Audio;Network;\nStartupWMClass={}\n{}\n",
        quote(executable),
        astarot_app_identity::LINUX_PACKAGE.current(),
        astarot_app_identity::EXECUTABLE.current(),
        desktop_marker(),
    )
}

/// The portal identifies a host app only by an installed desktop file. Write
/// one for this executable unless a packager or the user already provides it.
pub(crate) fn ensure_desktop_file() -> Result<(), Code> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or_else(|| report(Code::PortalDesktopFileFailed, &DiagnosticCause::new(ORIGIN, "data_folder_unknown")))?;
    let current = std::env::current_exe().map_err(failed(Code::PortalDesktopFileFailed, ORIGIN, "current_exe"))?;
    // APPIMAGE is inherited by children of any AppImage; trust it only when
    // this executable runs from that image's own mount (APPDIR).
    let mounted = std::env::var_os("APPDIR").is_some_and(|directory| current.starts_with(directory));
    let executable = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| mounted && path.is_absolute())
        .unwrap_or(current);
    let executable = executable
        .to_str()
        .ok_or_else(|| report(Code::PortalDesktopFileFailed, &DiagnosticCause::new(ORIGIN, "executable_path_not_utf8")))?;
    write_desktop_file(&data.join("applications"), executable)
}

/// Writes the desktop file into `directory` (`$XDG_DATA_HOME/applications`), then removes the one
/// an earlier version wrote under the old app ID. A file without that version's marker is the
/// user's or a packager's and stays. Removing is tidying only: a failure there is not one of the
/// portal's.
fn write_desktop_file(directory: &Path, executable: &str) -> Result<(), Code> {
    write_current_desktop_file(directory, executable)?;
    let old = directory.join(format!("{}.desktop", astarot_app_identity::APP_ID.legacy));
    if std::fs::read_to_string(&old).is_ok_and(|content| written_by_an_earlier_version(&content)) {
        let _ = std::fs::remove_file(&old);
    }
    Ok(())
}

fn write_current_desktop_file(directory: &Path, executable: &str) -> Result<(), Code> {
    let path = directory.join(format!("{APP_ID}.desktop"));
    let (content, marker) = (desktop_entry(executable), desktop_marker());
    match std::fs::read_to_string(&path) {
        Ok(existing) if existing == content || !existing.contains(&marker) => return Ok(()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(failed(Code::PortalDesktopFileFailed, ORIGIN, "read_desktop_file")(error)),
    }
    std::fs::create_dir_all(directory).map_err(failed(Code::PortalDesktopFileFailed, ORIGIN, "create_folder"))?;
    let temporary = directory.join(format!(".{APP_ID}.desktop.tmp"));
    std::fs::write(&temporary, content)
        .map_err(|error| ("write_desktop_file", error))
        .and_then(|()| std::fs::rename(&temporary, &path).map_err(|error| ("rename_desktop_file", error)))
        .map_err(|(reason, error)| {
            let _ = std::fs::remove_file(&temporary);
            failed(Code::PortalDesktopFileFailed, ORIGIN, reason)(error)
        })
}

struct Portal {
    connection: Connection,
    destination: String,
    sender: String,
    counter: u32,
    request_path: Option<String>,
    session: Arc<Mutex<Option<OwnedObjectPath>>>,
    /// The backends that serve GlobalShortcuts, read once a bind succeeds (see portal_owner_lost).
    holders: Arc<Mutex<Vec<String>>>,
    alive: Arc<AtomicBool>,
    listener: Option<std::thread::JoinHandle<()>>,
    retired: bool,
}
const IMPL_INTERFACE: &str = "org.freedesktop.impl.portal.GlobalShortcuts";

pub(crate) async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    poll_fn(|context| Pin::new(&mut *stream).poll_next(context)).await
}

impl Portal {
    fn open(app: AppHandle, operation: &Operation) -> Result<Self, Code> {
        operation.check()?;
        ensure_desktop_file()?;
        let connection = operation.wait(Connection::session())?.map_err(failure(Code::PortalUnavailable, ORIGIN, "session_bus"))?;
        // Build the owner before any fallible setup, so failure closes the connection.
        let mut portal = Self {
            connection, destination: DESTINATION.into(), sender: String::new(), counter: 0,
            request_path: None, session: Arc::new(Mutex::new(None)), holders: Arc::new(Mutex::new(Vec::new())),
            alive: Arc::new(AtomicBool::new(true)), listener: None, retired: false,
        };
        portal.initialize(app, operation)?;
        Ok(portal)
    }

    fn check(&self, operation: &Operation) -> Result<(), Code> {
        operation.check()?;
        if self.alive.load(Ordering::Acquire) { Ok(()) } else { Err(Code::PortalUnavailable) }
    }

    fn wait<F: Future>(&self, operation: &Operation, future: F) -> Result<F::Output, Code> {
        worker::wait_until(operation.deadline, || self.check(operation), future)
    }

    fn initialize(&mut self, app: AppHandle, operation: &Operation) -> Result<(), Code> {
        self.wait(operation, self.connection.call_method(
            Some(DESTINATION), DESKTOP, Some("org.freedesktop.host.portal.Registry"), "Register",
            &(APP_ID, HashMap::<&str, Variant>::new()),
        ))?.map_err(failure(Code::PortalAppIdUnavailable, ORIGIN, "register_app_id"))?;
        // Watch owner changes before resolving the owner, including replacement.
        let owner_rule = MatchRule::builder().msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")
            .interface("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .add_arg(DESTINATION).build().map_err(failure(Code::PortalUnavailable, ORIGIN, "owner_rule"))?;
        let owners = self.wait(operation, MessageStream::for_match_rule(owner_rule, &self.connection, NonZeroUsize::new(8)))?
            .map_err(failure(Code::PortalUnavailable, ORIGIN, "owner_stream"))?;
        let backend_rule = MatchRule::builder().msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")
            .interface("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .arg0ns(BACKENDS).build().map_err(failure(Code::PortalUnavailable, ORIGIN, "backend_rule"))?;
        let backends = self.wait(operation, MessageStream::for_match_rule(backend_rule, &self.connection, NonZeroUsize::new(8)))?
            .map_err(failure(Code::PortalUnavailable, ORIGIN, "backend_stream"))?;
        let reply = self.wait(operation, self.connection.call_method(
            Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"),
            "GetNameOwner", &(DESTINATION,),
        ))?.map_err(failure(Code::PortalUnavailable, ORIGIN, "name_owner"))?;
        self.destination = reply.body().deserialize().map_err(failure(Code::PortalUnavailable, ORIGIN, "name_owner_answer"))?;
        let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal)
            .sender(self.destination.as_str()).build().map_err(failure(Code::PortalUnavailable, ORIGIN, "signal_rule"))?;
        let signals = self.wait(operation, MessageStream::for_match_rule(rule, &self.connection, NonZeroUsize::new(64)))?
            .map_err(failure(Code::PortalUnavailable, ORIGIN, "signal_stream"))?;
        let (connection, session, alive) = (self.connection.clone(), self.session.clone(), self.alive.clone());
        let holders = self.holders.clone();
        self.listener = Some(std::thread::Builder::new().name("astarot-portal-signals".into())
            .spawn(move || listen(connection, signals, owners, backends, session, holders, alive, app))
            .map_err(failed(Code::PortalUnavailable, ORIGIN, "signal_thread"))?);
        let version: u32 = self.wait(operation, async {
            Proxy::new(&self.connection, self.destination.as_str(), DESKTOP, INTERFACE).await?
                .get_property("version").await
        })?.map_err(failure(Code::PortalShortcutsUnsupported, ORIGIN, "version"))?;
        if version < 1 { return Err(Code::PortalShortcutsUnsupported); }
        self.sender = self.connection.unique_name().ok_or(Code::PortalUnavailable)?
            .trim_start_matches(':').replace('.', "_");
        Ok(())
    }

    fn token(&mut self) -> String {
        self.counter += 1;
        format!("astarot_{}_{}", std::process::id(), self.counter)
    }

    /// Calls a request-returning method and waits for its `Response`,
    /// subscribing first so a fast response cannot be missed.
    fn request<B>(&mut self, operation: &Operation, method: &str, token: &str, body: &B) -> Result<HashMap<String, OwnedVariant>, Code>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.check(operation)?;
        let path = format!("{DESKTOP}/request/{}/{token}", self.sender);
        self.request_path = Some(path.clone());
        let results: Result<HashMap<String, OwnedVariant>, Code> = self.wait(operation, async {
            let request = Proxy::new(&self.connection, self.destination.as_str(), path.as_str(), "org.freedesktop.portal.Request")
                .await.map_err(failure(Code::PortalUnavailable, ORIGIN, "request_proxy"))?;
            let mut responses = request.receive_signal("Response").await.map_err(failure(Code::PortalUnavailable, ORIGIN, "response_signal"))?;
            let portal = Proxy::new(&self.connection, self.destination.as_str(), DESKTOP, INTERFACE)
                .await.map_err(failure(Code::PortalUnavailable, ORIGIN, "portal_proxy"))?;
            self.check(operation)?;
            let _: OwnedObjectPath = portal.call(method, body).await.map_err(failure(Code::PortalRequestFailed, ORIGIN, "request_call"))?;
            self.check(operation)?;
            let message = next(&mut responses).await.ok_or(Code::PortalRequestFailed)?;
            self.check(operation)?;
            let (code, results): (u32, HashMap<String, OwnedVariant>) =
                message.body().deserialize().map_err(failure(Code::PortalRequestFailed, ORIGIN, "response_body"))?;
            match code {
                0 => Ok(results),
                1 => Err(Code::PortalCancelled),
                _ => Err(Code::PortalRequestFailed),
            }
        })?;
        let results = results?;
        self.request_path = None;
        Ok(results)
    }

    fn create_session(&mut self, operation: &Operation) -> Result<OwnedObjectPath, Code> {
        let token = self.token();
        let session_token = self.token();
        // Record the predictable handle before sending CreateSession, so timeout
        // cleanup also covers a session whose Response has not arrived yet.
        let expected = OwnedObjectPath::try_from(format!("{DESKTOP}/session/{}/{session_token}", self.sender))
            .map_err(|_| Code::PortalRequestFailed)?;
        *self.session.lock().unwrap() = Some(expected);
        let options = HashMap::from([
            ("handle_token", Variant::from(token.as_str())),
            ("session_handle_token", Variant::from(session_token.as_str())),
        ]);
        let results = self.request(operation, "CreateSession", &token, &(options,))?;
        let handle = match results.get("session_handle").map(|value| &**value) {
            Some(Variant::Str(path)) => path.as_str().to_owned(),
            Some(Variant::ObjectPath(path)) => path.as_str().to_owned(),
            _ => return Err(Code::PortalRequestFailed),
        };
        let handle = OwnedObjectPath::try_from(handle).map_err(|_| Code::PortalRequestFailed)?;
        *self.session.lock().unwrap() = Some(handle.clone());
        Ok(handle)
    }

    fn bind_session(&mut self, session: &OwnedObjectPath, binding: &Binding, operation: &Operation) -> Result<HashMap<String, Assigned>, Code> {
        let token = self.token();
        let shortcuts: Vec<(&str, HashMap<&str, Variant>)> = binding
            .iter()
            .map(|(id, preferred, _)| {
                let description = ACTIONS.iter().find(|(action, _)| action == id).map_or("", |(_, text)| *text);
                (
                    id.as_str(),
                    HashMap::from([
                        ("description", Variant::from(description)),
                        ("preferred_trigger", Variant::from(preferred.as_str())),
                    ]),
                )
            })
            .collect();
        let options = HashMap::from([("handle_token", Variant::from(token.as_str()))]);
        let results = self.request(operation, "BindShortcuts", &token, &(session, shortcuts, "", options))?;
        // Best effort: the desktop's own description of each assigned key.
        let described: HashMap<String, String> = results
            .get("shortcuts")
            .and_then(|value| value.try_clone().ok())
            .and_then(|value| Vec::<(String, HashMap<String, OwnedVariant>)>::try_from(value).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|(id, properties)| {
                let shown = properties
                    .get("trigger_description")
                    .and_then(|value| value.try_clone().ok())
                    .and_then(|value| String::try_from(value).ok())
                    .unwrap_or_default();
                (id, shown)
            })
            .collect();
        let mut assigned = HashMap::new();
        for (id, _, qt) in binding {
            self.check(operation)?;
            let row = if let Some(key) = qt { self.apply_on_kde(id, *key, operation)? } else { None };
            self.check(operation)?;
            assigned.insert(id.clone(), row.unwrap_or_else(|| Assigned {
                shown: described.get(id).cloned().unwrap_or_default(), applied: None,
            }));
        }
        Ok(assigned)
    }

    /// A portal's preferred trigger only seeds a new shortcut: KDE keeps the
    /// key chosen in its first dialog even after VRCT changes. Make VRCT's
    /// setting authoritative the way System Settings edits a shortcut, then
    /// read back what KDE kept (it refuses keys taken by other components).
    fn apply_on_kde(&self, id: &str, key: i32, operation: &Operation) -> Result<Option<Assigned>, Code> {
        let description = ACTIONS.iter().find(|(action, _)| *action == id).map_or("", |(_, text)| *text);
        // The first two entries identify the shortcut to KDE; the last two are only shown.
        let action = [APP_ID, id, "ASTAROT", description];
        self.wait(operation, async {
            let accel = Proxy::new(&self.connection, "org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel").await.ok()?;
            // The same shortcut, registered by 0.6.x and earlier under the old app ID, would keep
            // the key: KDE refuses a key another component holds (ADR-014, 2.6). Taking it out of
            // the old component is all this does; there is nothing to do when it is not there.
            let _: zbus::Result<bool> = accel.call("unregister", &(astarot_app_identity::APP_ID.legacy, id)).await;
            self.check(operation).ok()?;
            let first = |keys: Vec<(Vec<i32>,)>| keys.into_iter().next().and_then(|(codes,)| codes.into_iter().next());
            let mut current = first(accel.call("shortcutKeys", &(action.as_slice(),)).await.ok()?);
            // In particular, an expired portal Response must never change KDE's keys.
            self.check(operation).ok()?;
            if current != Some(key) {
                let _: () = accel.call("setForeignShortcutKeys", &(action.as_slice(), vec![(vec![key, 0, 0, 0],)]))
                    .await.ok()?;
                self.check(operation).ok()?;
                current = first(accel.call("shortcutKeys", &(action.as_slice(),)).await.ok()?);
            }
            Some(Assigned {
                shown: current.filter(|code| *code != 0).map(qt_text).unwrap_or_default(),
                applied: Some(current == Some(key)),
            })
        })
    }

    fn close_path(&self, path: &str, interface: &str) -> Result<(), Code> {
        // Cleanup has its own short budget: the original operation is already
        // cancelled. Closing the connection below is the fallback on failure.
        worker::wait_until(Instant::now() + Duration::from_secs(1), || Ok(()),
            self.connection.call_method(Some(self.destination.as_str()), path, Some(interface), "Close", &()))?
            .map_err(failure(Code::PortalUnavailable, ORIGIN, "close"))?;
        Ok(())
    }

    fn close_session(&mut self) -> Result<(), Code> {
        let old = self.session.lock().unwrap().take();
        if let Some(old) = old { self.close_path(old.as_str(), "org.freedesktop.portal.Session")?; }
        Ok(())
    }
}

impl Backend for Portal {
    type Binding = Binding;
    type Assigned = HashMap<String, Assigned>;
    fn alive(&self) -> bool { self.alive.load(Ordering::Acquire) }
    fn bind(&mut self, binding: &Binding, operation: &Operation) -> Result<Self::Assigned, Code> {
        self.close_session()?;
        self.check(operation)?;
        if binding.is_empty() { return Ok(HashMap::new()); }
        let handle = self.create_session(operation)?;
        let assigned = self.bind_session(&handle, binding, operation)?;
        // The backend that bound the keys is running now; a short budget of its own, so a slow
        // answer never fails the bind (every backend then counts, as before).
        let holders = worker::wait_until(Instant::now() + HOLDERS_TIMEOUT, || Ok(()),
            backends_with(&self.connection, IMPL_INTERFACE)).unwrap_or_default();
        if let Ok(mut current) = self.holders.lock() {
            *current = holders;
        }
        Ok(assigned)
    }
    fn close(&mut self) {
        if self.retired { return; }
        self.retired = true;
        self.alive.store(false, Ordering::Release);
        if let Some(path) = self.request_path.take() { let _ = self.close_path(&path, "org.freedesktop.portal.Request"); }
        let _ = self.close_session();
        let _ = worker::wait_until(Instant::now() + Duration::from_secs(1), || Ok(()), self.connection.clone().close());
        if let Some(listener) = self.listener.take() { let _ = listener.join(); }
    }
}
impl Drop for Portal {
    fn drop(&mut self) { self.close(); }
}

/// Whether a `NameOwnerChanged` means the portal that holds our session went away or was
/// replaced. A name that only appears (no old owner) took nothing with it. Of the desktop's
/// backends only `holders`, those that serve the session's portal, count: another one (the GTK
/// backend next to GNOME's, say) restarting takes nothing with it (Issue #425). With no holders
/// known, every backend counts.
pub(crate) fn portal_owner_lost(name: &str, old_owner: &str, holders: &[String]) -> bool {
    let backend = is_backend(name) && (holders.is_empty() || holders.iter().any(|holder| holder == name));
    (name == DESTINATION || backend) && !old_owner.is_empty()
}

fn is_backend(name: &str) -> bool {
    name.strip_prefix(BACKENDS).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The running backends that implement `interface` (`org.freedesktop.impl.portal.<name>`), read
/// from their introspection data. Empty when nothing could be read.
pub(crate) async fn backends_with(connection: &Connection, interface: &str) -> Vec<String> {
    let names = connection.call_method(
        Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &(),
    ).await.ok().and_then(|reply| reply.body().deserialize::<Vec<String>>().ok()).unwrap_or_default();
    let declared = format!("<interface name=\"{interface}\"");
    let mut holders = Vec::new();
    for name in names.into_iter().filter(|name| is_backend(name)) {
        let data = connection.call_method(
            Some(name.as_str()), DESKTOP, Some("org.freedesktop.DBus.Introspectable"), "Introspect", &(),
        ).await.ok().and_then(|reply| reply.body().deserialize::<String>().ok());
        if data.is_some_and(|data| data.contains(&declared)) {
            holders.push(name);
        }
    }
    holders
}

/// How long the backends may take to say what they implement. Past it, every backend counts.
pub(crate) const HOLDERS_TIMEOUT: Duration = Duration::from_secs(2);

#[allow(clippy::too_many_arguments)]
fn listen(connection: Connection, mut signals: MessageStream, mut owners: MessageStream, mut backends: MessageStream,
    session: Arc<Mutex<Option<OwnedObjectPath>>>, holders: Arc<Mutex<Vec<String>>>, alive: Arc<AtomicBool>, app: AppHandle) {
    struct InvalidateOnDrop(Arc<AtomicBool>);
    impl Drop for InvalidateOnDrop {
        fn drop(&mut self) { self.0.store(false, Ordering::Release); }
    }
    let _invalidate = InvalidateOnDrop(alive.clone());
    let closed = connection.closed();
    let mut closed = std::pin::pin!(closed);
    while alive.load(Ordering::Acquire) {
        let message = worker::wait_until(Instant::now() + Duration::from_secs(1), || {
            if alive.load(Ordering::Acquire) { Ok(()) } else { Err(Code::PortalUnavailable) }
        }, poll_fn(|context| {
            if closed.as_mut().poll(context).is_ready() { return Poll::Ready(None); }
            if let Poll::Ready(message) = Pin::new(&mut owners).poll_next(context) { return Poll::Ready(message); }
            if let Poll::Ready(message) = Pin::new(&mut backends).poll_next(context) { return Poll::Ready(message); }
            Pin::new(&mut signals).poll_next(context)
        }));
        let message = match message {
            Err(Code::PortalTimeout) => continue,
            Ok(Some(Ok(message))) => message,
            _ => break,
        };
        let header = message.header();
        let interface = header.interface().map(|name| name.as_str());
        let member = header.member().map(|name| name.as_str());
        if interface == Some("org.freedesktop.DBus") && member == Some("NameOwnerChanged") {
            if let Ok((name, old, _new)) = message.body().deserialize::<(String, String, String)>() {
                let holders = holders.lock().map(|holders| holders.clone()).unwrap_or_default();
                if portal_owner_lost(&name, &old, &holders) { break; }
            }
        } else if interface == Some("org.freedesktop.portal.Session") && member == Some("Closed") {
            if session.lock().is_ok_and(|current| current.as_ref().is_some_and(|path| Some(path.as_str()) == header.path().map(|path| path.as_str()))) {
                break;
            }
        } else if interface == Some(INTERFACE) && member == Some("Activated") {
            let Ok((handle, id, _time, options)) = message.body()
                .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>)>() else { continue };
            if session.lock().map_or(true, |current| current.as_ref() != Some(&handle)) { continue; }
            let activation_token = options.get("activation_token")
                .and_then(|value| value.try_clone().ok()).and_then(|value| String::try_from(value).ok());
            let _ = app.emit_to("main", "portal-shortcut", Activation { id, activation_token });
        }
    }
    // Closed, owner loss, connection loss, and stream failure all invalidate cache.
    // `close` clears `alive` before it waits for this thread, so a flag still set here means the
    // desktop ended the session or the portal went away: the keys no longer work. The main
    // window is told, so it can say so and bind again (the next bind opens a new connection).
    if alive.swap(false, Ordering::AcqRel) {
        let _ = app.emit_to("main", PORTAL_LOST_EVENT, ());
    }
}

/// Sent to the main window when the portal session that holds the shortcuts ends without the
/// app asking for it. It carries nothing: the main window binds again through the command.
pub(crate) const PORTAL_LOST_EVENT: &str = "portal-shortcuts-lost";

/// Sent to the main window when a bind failed and the keys in force before it could not be
/// bound again either: no key works until the next bind (Issue #561). It carries nothing.
pub(crate) const PORTAL_NOT_RESTORED_EVENT: &str = "portal-shortcuts-not-restored";

fn run(app: AppHandle, jobs: Arc<Jobs>) {
    let mut worker = Worker::<Portal>::default();
    loop {
        let job = jobs.next();
        if let Processed::Failed(Restore::Failed(_)) = worker.process(job, |operation| Portal::open(app.clone(), operation)) {
            let _ = app.emit_to("main", PORTAL_NOT_RESTORED_EVENT, ());
        }
    }
}

/// Raises and focuses this process's window titled `caption` through KWin.
///
/// KDE's portal reports shortcut presses without an xdg-activation token, and
/// the token GTK then requests for itself is refused while another app (a
/// game) is active, so an already-open window would only demand attention.
/// KWin scripts may activate windows; the script matches our own PID only.
/// Best effort: other desktops have no KWin and keep the normal behaviour.
pub fn raise_with_kwin(caption: &'static str) {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    std::thread::spawn(move || {
        let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|path| path.is_absolute())
        else {
            return;
        };
        let pid = std::process::id();
        let name = format!(
            "astarot_raise_{pid}_{}",
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = runtime.join(format!("{name}.js"));
        let script = format!(
            "for (const w of workspace.windowList()) {{\n\
             \x20   if (w.pid === {pid} && w.caption === {caption:?}) {{ w.minimized = false; workspace.activeWindow = w; }}\n\
             }}\n"
        );
        let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).open(&path) else { return };
        if std::io::Write::write_all(&mut file, script.as_bytes()).is_err() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        drop(file);
        // zbus 6 has no blocking API: this thread waits on its own calls.
        let run = async {
            let connection = Connection::session().await?;
            let scripting = Proxy::new(&connection, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting").await?;
            let id: i32 = scripting.call("loadScript", &(path.to_string_lossy().as_ref(), name.as_str())).await?;
            let loaded = match Proxy::new(&connection, "org.kde.KWin", format!("/Scripting/Script{id}"), "org.kde.kwin.Script").await {
                Ok(script) => script.call::<_, _, ()>("run", &()).await,
                Err(error) => Err(error),
            };
            // KWin evaluates the script asynchronously after run(). Nothing else waits on this
            // thread's connection meanwhile.
            std::thread::sleep(Duration::from_millis(500));
            let _: zbus::Result<bool> = scripting.call("unloadScript", &(name.as_str(),)).await;
            loaded
        };
        let _: zbus::Result<()> = zbus::block_on(run);
        let _ = std::fs::remove_file(&path);
    });
}

/// Binds exactly the given shortcuts (action id -> VRCT key list) and returns
/// the key the desktop assigned to each, which the user may have changed.
#[tauri::command]
pub async fn portal_shortcuts_bind(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, PortalShortcuts>,
    shortcuts: HashMap<String, Vec<String>>,
) -> Result<HashMap<String, Assigned>, Code> {
    if window.label() != "main" {
        return Err(Code::PortalForbidden);
    }
    let mut binding = Binding::new();
    for (id, keys) in &shortcuts {
        if !ACTIONS.iter().any(|(action, _)| action == id) {
            return Err(Code::PortalShortcutUnknown);
        }
        binding.push((id.clone(), trigger(keys).ok_or(Code::PortalShortcutInvalid)?, qt_key(keys)));
    }
    binding.sort();
    let jobs = {
        let mut worker = state.0.lock().map_err(|_| Code::PortalUnavailable)?;
        if worker.is_none() {
            let jobs = Arc::new(Jobs::default());
            let (app, receiver) = (app.clone(), jobs.clone());
            std::thread::Builder::new().name("astarot-portal-shortcuts".into())
                .spawn(move || run(app, receiver)).map_err(failed(Code::PortalUnavailable, ORIGIN, "worker_thread"))?;
            *worker = Some(jobs);
        }
        worker.as_ref().unwrap().clone()
    };
    let ticket = jobs.submit(binding, BIND_TIMEOUT);
    // Keep a cancellation guard in the command future, not in the detached
    // spawn_blocking task, so dropping the caller also abandons the operation.
    struct CancelOnDrop(Operation);
    impl Drop for CancelOnDrop { fn drop(&mut self) { self.0.cancel(); } }
    let _cancel = CancelOnDrop(ticket.operation.clone());
    tauri::async_runtime::spawn_blocking(move || ticket.receive()).await.map_err(failed(Code::PortalUnavailable, ORIGIN, "wait_bind"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_bus_call_keeps_the_step_and_an_io_errors_number_only() {
        use crate::code::Cause;
        let denied = zbus::Error::InputOutput(Arc::new(std::io::Error::from_raw_os_error(13)));
        assert_eq!(denied.cause(ORIGIN, "session_bus").to_string(), "app.portal: session_bus (os error 13)");
        // Another failure of the bus keeps the step only, never its text.
        let refused = zbus::Error::Failure("/home/taro/.local/share was refused".into());
        assert_eq!(refused.cause(ORIGIN, "request_call").to_string(), "app.portal: request_call");
    }

    fn keys(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// The file for the new app ID (ADR-014, 2.6). The window class follows the executable and
    /// the icon the Linux package's (2.7), both astarot from 0.7.0.
    #[test]
    fn the_desktop_file_is_named_and_marked_for_astarot() {
        assert_eq!(APP_ID, "io.github.kein5.astarot");
        assert_eq!(
            desktop_entry("/opt/astarot/astarot"),
            "[Desktop Entry]\nType=Application\nName=ASTAROT\n\
             Comment=Speech, voice conversion and translated chat\nExec=\"/opt/astarot/astarot\"\nIcon=astarot\n\
             Terminal=false\nCategories=AudioVideo;Audio;Network;\nStartupWMClass=astarot\nX-ASTAROT-Generated=true\n"
        );
        assert_eq!(desktop_marker(), "X-ASTAROT-Generated=true");
    }

    /// The file 0.6.x and earlier wrote under the old app ID.
    const EARLIER: &str = "[Desktop Entry]\nType=Application\nName=ASTAROT\n\
        Comment=Speech, voice conversion and translated chat\nExec=\"/opt/vrct-vox/vrct-vox\"\nIcon=vrct-vox\n\
        Terminal=false\nCategories=AudioVideo;Audio;Network;\nStartupWMClass=vrct-vox\nX-VRCT-VOX-Generated=true\n";

    fn applications() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    // CT-03 (docs/spec/contracts.md): the desktop file of the old app ID moves to the new one.
    #[test]
    fn the_file_an_earlier_version_wrote_goes_once_the_new_one_is_there() {
        let directory = applications();
        let (old, new) = (directory.path().join("io.github.kein5.vrct-vox.desktop"), directory.path().join("io.github.kein5.astarot.desktop"));
        std::fs::write(&old, EARLIER).unwrap();
        write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
        assert_eq!(std::fs::read_to_string(&new).unwrap(), desktop_entry("/opt/astarot/astarot"));
        assert!(!old.exists(), "the old app ID's file is gone");
        // Nothing else is left behind, and running again changes nothing.
        write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
        let names: Vec<_> = std::fs::read_dir(directory.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["io.github.kein5.astarot.desktop"]);
    }

    // CT-03 (docs/spec/contracts.md): the move takes only the file ASTAROT wrote under the old app ID.
    #[test]
    fn a_file_under_the_old_app_id_without_the_marker_is_left_alone() {
        // A packager's or the user's own file: no marker, or the marker only as part of a line.
        for content in [
            "[Desktop Entry]\nType=Application\nName=ASTAROT\nExec=vrct-vox\n".to_owned(),
            EARLIER.replace("X-VRCT-VOX-Generated=true", "X-VRCT-VOX-Generated=false"),
            EARLIER.replace("X-VRCT-VOX-Generated=true", "# X-VRCT-VOX-Generated=true is not ours"),
        ] {
            let directory = applications();
            let old = directory.path().join("io.github.kein5.vrct-vox.desktop");
            std::fs::write(&old, &content).unwrap();
            write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
            assert_eq!(std::fs::read_to_string(&old).unwrap(), content);
        }
    }

    // CT-03 (docs/spec/contracts.md): the old file stays until the new one is in place.
    #[test]
    fn the_old_file_stays_when_the_new_one_cannot_be_written() {
        let directory = applications();
        let old = directory.path().join("io.github.kein5.vrct-vox.desktop");
        std::fs::write(&old, EARLIER).unwrap();
        // The new name is taken by a folder: the portal has no desktop file of its own.
        std::fs::create_dir(directory.path().join("io.github.kein5.astarot.desktop")).unwrap();
        assert_eq!(write_desktop_file(directory.path(), "/opt/astarot/astarot"), Err(Code::PortalDesktopFileFailed));
        assert_eq!(std::fs::read_to_string(&old).unwrap(), EARLIER, "nothing is removed before the new file is in place");
    }

    #[test]
    fn converts_vrct_keys_to_portal_triggers() {
        assert_eq!(trigger(&keys(&["Ctrl", "Shift", "Q"])).as_deref(), Some("CTRL+SHIFT+q"));
        assert_eq!(trigger(&keys(&["Super", "Alt", "F2"])).as_deref(), Some("LOGO+ALT+F2"));
        assert_eq!(trigger(&keys(&["Ctrl", " "])).as_deref(), Some("CTRL+space"));
        assert_eq!(trigger(&keys(&["Ctrl", "1"])).as_deref(), Some("CTRL+1"));
        assert_eq!(trigger(&keys(&["Ctrl"])), None);
        assert_eq!(trigger(&keys(&["Ctrl", "A", "B"])), None);
        assert_eq!(trigger(&keys(&["Ctrl", "+"])), None);
    }

    #[test]
    fn symbol_keys_become_their_keysym_names() {
        // The 11 symbols the UI records, by the names the shortcuts specification gives them.
        let named: Vec<_> = SYMBOL_KEYS.iter().map(|(symbol, _)| trigger(&keys(&["Ctrl", "Shift", &symbol.to_string()]))).collect();
        assert_eq!(named, ["grave", "minus", "equal", "bracketleft", "bracketright", "backslash", "semicolon",
            "apostrophe", "comma", "period", "slash"].map(|name| Some(format!("CTRL+SHIFT+{name}"))));
        assert_eq!(trigger(&keys(&["Alt", "/"])).as_deref(), Some("ALT+slash"));
        // Saved before the UI recorded the key: what Shift typed is read as the key.
        assert_eq!(trigger(&keys(&["Ctrl", "Shift", "?"])).as_deref(), Some("CTRL+SHIFT+slash"));
        assert_eq!(trigger(&keys(&["Ctrl", "Shift", "!"])).as_deref(), Some("CTRL+SHIFT+1"));
        // Without Shift, a typed character is not a key the UI records.
        assert_eq!(trigger(&keys(&["Ctrl", "?"])), None);
        assert_eq!(trigger(&keys(&["Ctrl", "Shift", "¥"])), None);
        assert_eq!(qt_key(&keys(&["Ctrl", "Shift", "/"])), Some(QT_CTRL | QT_SHIFT | 0x2F));
        assert_eq!(qt_key(&keys(&["Ctrl", "Shift", "?"])), Some(QT_CTRL | QT_SHIFT | 0x2F));
        assert_eq!(qt_key(&keys(&["Ctrl", "["])), Some(QT_CTRL | 0x5B));
        assert_eq!(qt_key(&keys(&["Ctrl", "?"])), None);
        assert_eq!(qt_text(QT_CTRL | QT_SHIFT | 0x2F), "Ctrl+Shift+/");
    }

    #[test]
    fn converts_vrct_keys_to_kde_key_codes() {
        // Values as KDE stores them for Ctrl+Shift+Q and Ctrl+Alt+Q.
        assert_eq!(qt_key(&keys(&["Ctrl", "Shift", "Q"])), Some(100_663_377));
        assert_eq!(qt_key(&keys(&["Ctrl", "Alt", "Q"])), Some(201_326_673));
        assert_eq!(qt_key(&keys(&["Super", "F2"])), Some(QT_META | 0x0100_0031));
        assert_eq!(qt_key(&keys(&["Ctrl", " "])), Some(QT_CTRL | 0x20));
        assert_eq!(qt_key(&keys(&["Ctrl", "+"])), None);
        assert_eq!(qt_text(100_663_377), "Ctrl+Shift+Q");
        assert_eq!(qt_text(QT_META | QT_ALT | 0x0100_0031), "Meta+Alt+F2");
    }

    /// The keys the UI records by name (KeyboardEvent.key, HotkeysEntry.tsx) become the shortcuts
    /// specification's names for the portal; a name that is not a plain word is refused.
    #[test]
    fn named_keys_become_the_portals_key_names() {
        for (name, portal) in [("Space", "space"), ("Enter", "Return"), ("ArrowUp", "Up"), ("ArrowDown", "Down"),
            ("ArrowLeft", "Left"), ("ArrowRight", "Right"), ("F12", "F12"), ("Escape", "Escape"), ("Home", "Home")] {
            assert_eq!(trigger(&keys(&["Ctrl", name])), Some(format!("CTRL+{portal}")), "{name}");
        }
        // The browser's names that xkbcommon-keysyms.h does not have, by the keysym WebKitGTK reads
        // as each, under its canonical name there.
        for (name, portal) in [("PageUp", "Prior"), ("PageDown", "Next"), ("Backspace", "BackSpace"),
            ("PrintScreen", "Print"), ("ScrollLock", "Scroll_Lock"), ("NumLock", "Num_Lock"), ("CapsLock", "Caps_Lock"),
            ("ContextMenu", "Menu")] {
            assert_eq!(trigger(&keys(&["Ctrl", name])), Some(format!("CTRL+{portal}")), "{name}");
        }
        assert_eq!(trigger(&keys(&["Shift", "Alt", "PageDown"])).as_deref(), Some("SHIFT+ALT+Next"));
        // Names that are the same in both stay as they are.
        for name in ["Tab", "End", "Insert", "Delete", "Pause", "F1", "F24"] {
            assert_eq!(trigger(&keys(&["Ctrl", name])), Some(format!("CTRL+{name}")), "{name}");
        }
        for name in ["Num Lock", "Page-Up", "Fünf"] {
            assert_eq!(trigger(&keys(&["Ctrl", name])), None, "{name}");
        }
    }

    /// KDE is given each named key the UI records as its Qt key, and the key KDE kept reads back
    /// in the UI's own names. A key KDE kept that the UI cannot name shows as `?`.
    #[test]
    fn named_keys_go_to_kde_and_read_back_in_the_uis_names() {
        let named = QT_NAMED.iter().map(|(name, _)| (*name).to_owned());
        let functions = (1..=35).map(|n| format!("F{n}"));
        for name in named.chain(functions) {
            let combined = qt_key(&keys(&["Ctrl", "Alt", &name])).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(qt_text(combined), format!("Ctrl+Alt+{name}"));
        }
        assert_eq!(qt_key(&keys(&["Ctrl", "Pause"])), None);
        assert_eq!(qt_key(&keys(&["Ctrl", "F36"])), None);
        // One key besides the modifiers, as for the portal.
        assert_eq!(qt_key(&keys(&["Ctrl", "A", "B"])), None);
        // Print (Qt::Key_Print), set in KDE's own settings.
        assert_eq!(qt_text(QT_CTRL | 0x0100_0009), "Ctrl+?");
    }

    #[test]
    fn this_apps_own_file_follows_the_binary_and_anyone_elses_stays() {
        let directory = applications();
        let file = directory.path().join("io.github.kein5.astarot.desktop");
        // The AppImage moved: the file this app wrote names the new place.
        std::fs::write(&file, desktop_entry("/home/user/Downloads/ASTAROT.AppImage")).unwrap();
        write_desktop_file(directory.path(), "/home/user/Applications/ASTAROT.AppImage").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), desktop_entry("/home/user/Applications/ASTAROT.AppImage"));
        // A packager's or the user's file under the same name, without the marker, is theirs.
        let theirs = "[Desktop Entry]\nType=Application\nName=ASTAROT\nExec=astarot %U\n";
        std::fs::write(&file, theirs).unwrap();
        write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    }

    /// A file under the name that cannot be read may be anyone's: it is not replaced.
    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let directory = applications();
        let file = directory.path().join("io.github.kein5.astarot.desktop");
        let theirs = "[Desktop Entry]\nType=Application\nName=ASTAROT\nExec=astarot %U\n";
        std::fs::write(&file, theirs).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        // root reads it anyway, and then finds it is not this app's.
        let readable = std::fs::read_to_string(&file).is_ok();
        let written = write_desktop_file(directory.path(), "/opt/astarot/astarot");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
        assert_eq!(written, if readable { Ok(()) } else { Err(Code::PortalDesktopFileFailed) });
    }

    #[test]
    fn a_file_that_cannot_be_written_leaves_the_one_there() {
        let directory = applications();
        let file = directory.path().join("io.github.kein5.astarot.desktop");
        let before = desktop_entry("/home/user/Downloads/ASTAROT.AppImage");
        std::fs::write(&file, &before).unwrap();
        // The file is written beside it first; here a folder holds that name.
        std::fs::create_dir(directory.path().join(".io.github.kein5.astarot.desktop.tmp")).unwrap();
        assert_eq!(write_desktop_file(directory.path(), "/opt/astarot/astarot"), Err(Code::PortalDesktopFileFailed));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    }

    #[test]
    fn a_lost_or_replaced_portal_or_backend_ends_the_session() {
        assert!(portal_owner_lost(DESTINATION, ":1.48", &[]));
        assert!(portal_owner_lost("org.freedesktop.impl.portal.desktop.kde", ":1.60", &[]));
        assert!(portal_owner_lost("org.freedesktop.impl.portal.desktop.gnome", ":1.61", &[]));
        // A name that appears for the first time took no session with it.
        assert!(!portal_owner_lost(DESTINATION, "", &[]));
        assert!(!portal_owner_lost("org.freedesktop.impl.portal.desktop.kde", "", &[]));
        assert!(!portal_owner_lost("org.freedesktop.impl.portal.desktopx", ":1.62", &[]));
        assert!(!portal_owner_lost("org.kde.kglobalaccel", ":1.10", &[]));
    }

    #[test]
    fn only_the_backend_that_serves_the_portal_ends_the_session() {
        let holders = ["org.freedesktop.impl.portal.desktop.gnome".to_owned()];
        assert!(portal_owner_lost("org.freedesktop.impl.portal.desktop.gnome", ":1.61", &holders));
        assert!(!portal_owner_lost("org.freedesktop.impl.portal.desktop.gtk", ":1.62", &holders));
        // The frontend itself always counts.
        assert!(portal_owner_lost(DESTINATION, ":1.48", &holders));
    }

    #[test]
    fn desktop_exec_is_quoted() {
        assert_eq!(quote("/opt/a b/$x\"y"), "\"/opt/a b/\\$x\\\"y\"");
    }
}
