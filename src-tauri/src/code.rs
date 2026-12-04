//! The codes the app's own commands fail with, in one table (#1796).
//!
//! A command of the app (not the core's requests) that fails answers the window with one of these
//! codes, by its wire string. Some the windows tell apart (`caption_overlay_no_monitor`,
//! `portal_timeout`, ...); the others they log or explain with their general words. The
//! convention's macro (`astarot_error_codes::code_table!`) builds [`Code`] and the lookup by wire
//! string from the same rows, so a command cannot fail with a code that has no row, and two codes
//! cannot share a wire string.
//!
//! Why a call into Tauri or the system failed is not a code. It goes to the app's log as a
//! [`DiagnosticCause`] ([`failed`]): fixed names and an I/O error's number, never the error's
//! text, which may name a file or a window.

use astarot_error_codes::DiagnosticCause;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

astarot_error_codes::code_table! {
    /// One of the codes the app's own commands fail with. Codes never carry the error's text, a
    /// path, a window's title or what the user wrote.
    pub enum Code {
        // The main window and the app: a command from another window, and a main window that
        // could not be brought back.
        MainWindowForbidden = "main_window_forbidden";
        MainWindowUnavailable = "main_window_unavailable";
        AppRestartForbidden = "app_restart_forbidden";

        // The core's run, which only the main window starts and stops.
        BackendForbidden = "backend_forbidden";
        BackendStartFailed = "backend_start_failed";
        BackendSessionEnded = "backend_session_ended";

        // The VR panel: its window, the page handed to the core, its state and its notices.
        VrPanelForbidden = "vr_panel_forbidden";
        VrPanelUnavailable = "vr_panel_unavailable";
        VrPanelSurfaceTimeout = "vr_panel_surface_timeout";
        VrPanelStateForbidden = "vr_panel_state_forbidden";
        VrPanelStateUnavailable = "vr_panel_state_unavailable";
        VrPanelEventInvalid = "vr_panel_event_invalid";

        // The settings window.
        SettingsWindowForbidden = "settings_window_forbidden";
        SettingsWindowInvalid = "settings_window_invalid";
        SettingsWindowUnavailable = "settings_window_unavailable";

        // Quick Chat.
        QuickChatForbidden = "quick_chat_forbidden";
        QuickChatInvalidRequest = "quick_chat_invalid_request";
        QuickChatEmpty = "quick_chat_empty";
        QuickChatBusy = "quick_chat_busy";
        QuickChatNotReady = "quick_chat_not_ready";
        QuickChatUnavailable = "quick_chat_unavailable";

        // The desktop captions.
        CaptionOverlayForbidden = "caption_overlay_forbidden";
        CaptionOverlayInvalid = "caption_overlay_invalid";
        CaptionOverlayUnavailable = "caption_overlay_unavailable";
        CaptionOverlayUnsupported = "caption_overlay_unsupported";
        CaptionOverlayNoMonitor = "caption_overlay_no_monitor";

        // The AI's avatar over the desktop: its window, its cues, and the VRM file it reads.
        AvatarOverlayForbidden = "avatar_overlay_forbidden";
        AvatarOverlayInvalid = "avatar_overlay_invalid";
        AvatarOverlayUnavailable = "avatar_overlay_unavailable";
        AvatarOverlayUnsupported = "avatar_overlay_unsupported";
        AvatarOverlayNoMonitor = "avatar_overlay_no_monitor";
        AvatarOverlayModelMissing = "avatar_overlay_model_missing";
        AvatarOverlayModelTooLarge = "avatar_overlay_model_too_large";
        AvatarOverlayModelUnreadable = "avatar_overlay_model_unreadable";
        AvatarOverlayModelInvalid = "avatar_overlay_model_invalid";

        // The tray companion: its panel, its hexagram and the main window it shows.
        CompanionForbidden = "companion_forbidden";
        CompanionOff = "companion_off";
        CompanionInvalid = "companion_invalid";
        CompanionBusy = "companion_busy";
        CompanionUnavailable = "companion_unavailable";
        CompanionNoMain = "companion_no_main";
        CompanionNoMonitor = "companion_no_monitor";
        CompanionNoHandle = "companion_no_handle";

        // The system's folder and file pickers.
        FilePickerInvalid = "file_picker_invalid";
        FolderPickerUnavailable = "folder_picker_unavailable";
        FilePickerUnavailable = "file_picker_unavailable";

        // The desktop's portals (Linux): their requests, and the global shortcuts.
        PortalForbidden = "portal_forbidden";
        PortalUnavailable = "portal_unavailable";
        PortalTimeout = "portal_timeout";
        PortalCancelled = "portal_cancelled";
        PortalRequestFailed = "portal_request_failed";
        PortalAppIdUnavailable = "portal_app_id_unavailable";
        PortalDesktopFileFailed = "portal_desktop_file_failed";
        PortalShortcutsUnsupported = "portal_shortcuts_unsupported";
        PortalShortcutUnknown = "portal_shortcut_unknown";
        PortalShortcutInvalid = "portal_shortcut_invalid";

        // App updates: a command from another window, a copy that cannot update itself, a check
        // or an install already running, and the check's, the download's and the install's
        // failures.
        UpdateForbidden = "update_forbidden";
        UpdateUnsupported = "update_unsupported";
        UpdateBusy = "update_busy";
        UpdateCheckFailed = "update_check_failed";
        UpdateMetadataMissing = "update_metadata_missing";
        UpdateNotChecked = "update_not_checked";
        UpdateNotListed = "update_not_listed";
        UpdateNotFound = "update_not_found";
        UpdateDownloadFailed = "update_download_failed";
        UpdateSignatureInvalid = "update_signature_invalid";
        UpdateInstallFailed = "update_install_failed";

        // A window shared through the ScreenCast portal for chat reading (Linux).
        ScreencastForbidden = "screencast_forbidden";
        ScreencastUnavailable = "screencast_unavailable";
        ScreencastUnsupported = "screencast_unsupported";
        ScreencastHelperMissing = "screencast_helper_missing";
        ScreencastHelperFailed = "screencast_helper_failed";
        ScreencastStreamTimeout = "screencast_stream_timeout";
    }
}

/// A command's failure goes to the window as the code's wire string, as the strings did.
impl serde::Serialize for Code {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// What a failed call keeps for the log: an I/O error's number or kind, never its message.
pub(crate) trait Cause {
    fn cause(&self, origin: &'static str, reason: &'static str) -> DiagnosticCause;
}

impl Cause for tauri::Error {
    fn cause(&self, origin: &'static str, reason: &'static str) -> DiagnosticCause {
        match self {
            tauri::Error::Io(error) => DiagnosticCause::io(origin, reason, error),
            _ => DiagnosticCause::new(origin, reason),
        }
    }
}

impl Cause for std::io::Error {
    fn cause(&self, origin: &'static str, reason: &'static str) -> DiagnosticCause {
        DiagnosticCause::io(origin, reason, self)
    }
}

/// A call of Windows (COM, the shell's dialogs): the HRESULT it answered with, as the OS's number.
#[cfg(windows)]
impl Cause for ::windows::core::Error {
    fn cause(&self, origin: &'static str, reason: &'static str) -> DiagnosticCause {
        DiagnosticCause::new(origin, reason).with(astarot_error_codes::Detail::OsError(self.code().0))
    }
}

/// Answers a failed call with `code`, and writes why it failed to the app's log: `origin`, the
/// step that failed (`reason`) and, for an I/O error, its number.
pub(crate) fn failed<E: Cause>(code: Code, origin: &'static str, reason: &'static str) -> impl FnOnce(E) -> Code {
    move |error| report(code, &error.cause(origin, reason))
}

/// Writes `cause` to the app's log as one line, `CODE: origin: reason (detail)`, and gives back
/// `code`. The app's log is the start-up log (`logs/startup.log`), which the app writes from
/// before the core starts and after it ends.
///
/// The line goes to a thread of its own, which writes it ([`Writer`]): a command that failed
/// does not wait for the disk before it lets go of what it holds (a portal's request or session,
/// a window) and answers. A line that cannot be handed over (the queue is full, or the thread
/// could not be started) is dropped, never written in place.
pub(crate) fn report(code: Code, cause: &DiagnosticCause) -> Code {
    write_line(format!("{code}: {cause}"));
    code
}

/// What the writer's thread is handed.
enum Task {
    Line(String),
    /// Answer once every line before it is written.
    Flush(SyncSender<()>),
}

/// The thread that writes the causes to the app's log, in the order they come. At most
/// [`QUEUED`] lines wait; a line that comes while the queue is full is dropped, so a disk that
/// stalls holds up no command.
struct Writer(SyncSender<Task>);

/// How many lines may wait for the writer.
const QUEUED: usize = 256;

fn writer() -> Option<&'static Writer> {
    static WRITER: OnceLock<Option<Writer>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (sender, receiver) = sync_channel(QUEUED);
            std::thread::Builder::new()
                .name("astarot-cause-log".into())
                .spawn(move || write_all(receiver, crate::startup_log))
                .ok()?;
            Some(Writer(sender))
        })
        .as_ref()
}

/// Writes each line with `write`, in order, and answers each flush once the lines before it are.
fn write_all(tasks: Receiver<Task>, write: impl Fn(&str)) {
    for task in tasks {
        match task {
            Task::Line(line) => write(&line),
            Task::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

fn write_line(line: String) {
    if let Some(writer) = writer() {
        // Full or gone: the line is dropped, as the caller must not wait for the disk.
        let _ = writer.0.try_send(Task::Line(line));
    }
}

/// Waits up to `limit` for the lines handed to the writer so far to be written: at the end of
/// the run, so that the last causes are not lost with the process.
pub(crate) fn flush(limit: Duration) {
    let Some(writer) = writer() else { return };
    let (done, written) = sync_channel(1);
    let deadline = Instant::now() + limit;
    let mut task = Task::Flush(done);
    // The queue may be full for a moment: try again until the limit.
    loop {
        match writer.0.try_send(task) {
            Ok(()) => break,
            Err(TrySendError::Full(back)) if Instant::now() < deadline => {
                task = back;
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return,
        }
    }
    let _ = written.recv_timeout(deadline.saturating_duration_since(Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::{Cause, Code};

    #[test]
    fn every_code_is_found_by_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(Code::from_wire(code.as_str()), Some(code));
            assert_eq!(code.to_string(), code.as_str());
        }
        assert_eq!(Code::from_wire("anything"), None);
    }

    #[test]
    fn a_code_reaches_the_window_as_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(serde_json::to_value(code).unwrap(), serde_json::json!(code.as_str()));
        }
    }

    #[test]
    fn the_writer_writes_the_lines_in_order_and_answers_a_flush_after_them() {
        // Not the app's writer: its log is the real startup.log, whose folder a process settles
        // once (the Windows test of lib.rs settles it from a path of its own).
        use super::{Task, write_all};
        use std::sync::{Arc, Mutex, mpsc::sync_channel};
        let written = Arc::new(Mutex::new(Vec::new()));
        let (tasks, received) = sync_channel(4);
        let into = Arc::clone(&written);
        let thread = std::thread::spawn(move || write_all(received, |line: &str| into.lock().unwrap().push(line.to_owned())));
        let (done, flushed) = sync_channel(1);
        for task in [Task::Line("first".into()), Task::Line("second".into()), Task::Flush(done)] {
            tasks.send(task).unwrap();
        }
        flushed.recv_timeout(std::time::Duration::from_secs(5)).expect("the flush is answered");
        assert_eq!(*written.lock().unwrap(), ["first", "second"]);
        drop(tasks);
        thread.join().unwrap();
    }

    #[test]
    fn a_cause_keeps_an_io_errors_number_and_never_its_text() {
        let denied = std::io::Error::from_raw_os_error(13);
        let cause = tauri::Error::Io(std::io::Error::from_raw_os_error(13)).cause("app.test", "open");
        assert_eq!(cause.to_string(), "app.test: open (os error 13)");
        assert_eq!(denied.cause("app.test", "open"), cause);
        let named = std::io::Error::new(std::io::ErrorKind::NotFound, "/home/taro/secret.txt");
        assert_eq!(named.cause("app.test", "read").to_string(), "app.test: read (io NotFound)");
        // Another of Tauri's errors keeps the step only.
        assert_eq!(tauri::Error::WindowNotFound.cause("app.test", "show").to_string(), "app.test: show");
    }
}
