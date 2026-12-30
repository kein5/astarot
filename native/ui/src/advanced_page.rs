//! The advanced page of the settings: the message logs and where they go, where the settings
//! are kept, the GPU report, where OSC is sent, the block length of the voice changer, and safe
//! mode with what its limit leaves of each memory (#1971). The
//! WebSocket server and the OBS Browser Source stand between the last two
//! ([`stream_servers`](crate::stream_servers)).
//!
//! The rules are the shipping app's (`AdvancedSettings.tsx`, `logDestination.ts`,
//! `fieldChecks.ts`, `rvcBlockChoices.ts`):
//!
//! - A text or a number is saved on Enter and when the keyboard leaves its field. A text that
//!   cannot be right (a folder that is not a whole path, an address that is not an IP address,
//!   a port outside 1 to 65535) is not sent, and the reason is said under the field.
//! - The folder of the message logs is typed, chosen with the system's folder picker, or put
//!   back to the default. The core checks that it can write there; a folder it refuses is said
//!   in the words of its code, and the logs then go to the default folder.
//! - The port is sent as a number, never as a text.
//! - The block length is "Automatic" or 20 to 200 ms in steps of 20. Choosing "Automatic" again
//!   is sent too: the core then has the GPU timed again.
//! - Safe mode (#1971) is a switch, on by default; what its limit leaves of each memory is 0 to
//!   8 GiB in whole GiB, 4 by default. The feature switches follow through the core's answer.
//!
//! The page changes nothing by being shown: every change is a press or a text that was typed.
//! The folders are opened by the core in the system's file manager, on a press.

use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{Int, LogDirectoryInput, OscIpAddressInput, PortNumber};
use astarot_core::controller::live::transport::LiveIpcHost;
use astarot_core::controller::resource_budget::Budget;
use astarot_i18n::errors::{self, ErrorContext};
use astarot_i18n::keys::backend_errors;
use astarot_i18n::keys::config_page::advanced_settings as text;
use astarot_i18n::keys::config_page::notifications::OPENED_FOLDER;
use astarot_i18n::keys::config_page::others::auto_export_message_logs as log_text;
use astarot_i18n::keys::config_page::vrchat::osc_pointer;
use astarot_i18n::keys::cpui::settings::advanced as own_text;
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::tr;
use astarot_platform::{DialogKey, DialogOutcome, DialogService, PickKind, PickRequest, UrlOpener};
use cpui::{IconName, Ui};
use segal_cpui::{
    ReadoutTone, RowDescription, SegalTheme, SwitchOptions, TrailingControl, scaled_switch,
    setting_group, setting_group_with_hint, setting_row_trailing, setting_row_with_focus,
};
use serde_json::Value;

use crate::core_link::{CoreLink, RequestSlot};
use crate::gpu_report::GpuReport;
use crate::io_flow::format_bytes;
use crate::live_cli::apply_live_cli_toggle;
use crate::setting_rows::{ChoiceRow, SwitchRow, TextRow, TextSpec, Texts, Writes, choice_row, land, path_text_field, range_placeholder, said_under, switch_row, text_row};
use crate::settings_frame::{PageUi, sections};
use crate::stream_servers::StreamServers;

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const LOGGER: &str = "advanced.auto_export_message_logs";
    pub const LOG_FOLDER: &str = "advanced.message_logs_destination";
    pub const CONFIG_FILE: &str = "advanced.open_config_filepath";
    pub const OSC_IP: &str = "advanced.osc_ip_address";
    pub const OSC_PORT: &str = "advanced.osc_port";
    pub const OSC_QUERY: &str = "advanced.osc_query";
    pub const RVC_BLOCK: &str = "advanced.rvc_block_ms";
    pub const SAFE_MODE: &str = "advanced.safe_mode";
    pub const BUDGET_DEDUCTION: &str = "advanced.resource_budget_deduction";
    pub const LIVE_CLI_ENABLED: &str = "advanced.live_cli_enabled";
    pub const LIVE_CLI_ALLOW_WORKFLOW_WRITE: &str = "advanced.live_cli_allow_workflow_write";
    pub const LIVE_CLI_ALLOW_WORKFLOW_SWITCH: &str = "advanced.live_cli_allow_workflow_switch";
    pub const LIVE_CLI_ALLOW_START_PASSIVE: &str = "advanced.live_cli_allow_start_passive";
    pub const LIVE_CLI_ALLOW_START_MIC: &str = "advanced.live_cli_allow_start_mic";
    pub const LIVE_CLI_ALLOW_START_VOICE_OUT: &str = "advanced.live_cli_allow_start_voice_out";
    pub const LIVE_CLI_ALLOW_VOICE_MUTE: &str = "advanced.live_cli_allow_voice_mute";
    pub const LIVE_CLI_ALLOW_VOICE_UNMUTE: &str = "advanced.live_cli_allow_voice_unmute";
    pub const REMOTE_SERVER: &str = "advanced.remote_server";
}

/// The press that opens the folder of the message logs: a request of its own beside the
/// folder's change, so that each waits for its own answer.
const OPEN_LOG_FOLDER: &str = "advanced.open_log_folder";
/// The picker of the folder of the message logs, in the window the settings are drawn in.
const LOG_FOLDER_PICKER: &str = "advanced.log-folder";
/// The lengths of a block the core accepts, besides "Automatic" (0).
pub const RVC_BLOCK_AUTO: i64 = 0;

/// The lengths that can be chosen, in ms: "Automatic" first, then 20 to 200 in steps of 20.
pub fn rvc_block_lengths() -> Vec<i64> {
    std::iter::once(RVC_BLOCK_AUTO).chain((1..=10).map(|step| step * 20)).collect()
}

/// The saved length as one of the choices: what the core would not keep shows as "Automatic".
pub fn rvc_block_choice(saved: i64) -> i64 {
    if rvc_block_lengths().contains(&saved) { saved } else { RVC_BLOCK_AUTO }
}

/// What safe mode's limit can leave of each memory, in GiB, as the shipping app offers it
/// (`RESOURCE_BUDGET_DEDUCTIONS` in AdvancedSettings.tsx): 0 to 8, 4 by default (#1925).
pub const BUDGET_DEDUCTIONS_GIB: [i64; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];

fn budget_deduction_words(gib: i64) -> String {
    tr!(text::resource_budget_deduction::OPTION, gib = gib).to_string()
}

fn rvc_block_words(ms: i64) -> String {
    if ms == RVC_BLOCK_AUTO { text::rvc_block_ms::AUTOMATIC.to_string() } else { tr!(text::rvc_block_ms::LENGTH, ms = ms).to_string() }
}

/// Whether a text is a whole path on this system, as the core asks it (`Path::is_absolute`): a
/// path of another system is none here. `C:\logs` typed on Linux would be refused by the core,
/// which then puts the logs back into the default folder.
pub fn is_absolute_path(path: &str) -> bool {
    std::path::Path::new(path).is_absolute()
}
/// The folder a typed text names, or the code of why it names none. Checked before anything is
/// sent: the core puts the logs back into the default folder when it refuses one.
pub fn log_folder_of(typed: &str) -> Result<String, &'static str> {
    let trimmed = typed.trim();
    if trimmed.is_empty() {
        Err("log_directory_invalid")
    } else if !is_absolute_path(trimmed) {
        Err("log_directory_not_absolute")
    } else {
        Ok(trimmed.to_owned())
    }
}

/// The folder the picker gave, as it is, or the code of why it names none.
pub fn picked_log_folder(picked: &str) -> Result<String, &'static str> {
    if picked.trim().is_empty() {
        Err("log_directory_invalid")
    } else if !is_absolute_path(picked) {
        Err("log_directory_not_absolute")
    } else {
        Ok(picked.to_owned())
    }
}

/// What became of a folder that was typed or chosen for the message logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderCommit {
    /// It was sent to the core.
    Sent,
    /// It is the folder in use: nothing was sent.
    Same,
    /// It was not sent: why is said under the field, or another change waits.
    NotSent,
}

/// The folder the message logs go into now: the one chosen, or else the default one.
pub fn log_folder_in_use(config: &Config) -> String {
    config.read(keys::CONVERSATION_LOG_DIRECTORY).unwrap_or_else(|| config.read(keys::PATH_LOGS))
}

/// A code of the folder of the message logs in words: its own, or else that the path is not valid.
pub fn log_folder_words(code: &str) -> String {
    errors::error_key(code, ErrorContext::LogDirectory, &[]).map(|key| key.to_string()).unwrap_or_default()
}

/// Whether a text is where OSC can be sent: an IPv4 or an IPv6 address, the latter with a zone
/// after `%` if needed. Spaces around it are not let through, as the core takes the text as it is.
pub fn is_osc_address(typed: &str) -> bool {
    match typed.split_once('%') {
        None => typed.parse::<IpAddr>().is_ok(),
        Some((address, zone)) => !zone.is_empty() && !zone.contains('%') && address.parse::<Ipv6Addr>().is_ok(),
    }
}

/// The port a typed text names: a whole number from 1 to 65535.
pub fn port_of(typed: &str) -> Option<u16> {
    typed.trim().parse::<u16>().ok().filter(|port| *port != 0)
}

type FolderResult = Result<String, &'static str>;

/// The worker owns no page state. Publish the result before waking the app, even when
/// no window draws and no tray clock is running.
fn check_folder(path: String, waker: Option<cpui::Waker>) -> std::io::Result<std::sync::mpsc::Receiver<FolderResult>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().spawn(move || {
        let result = match std::fs::metadata(&path) {
            Ok(found) if found.is_dir() => Ok(path),
            Ok(_) => Err("log_directory_not_directory"),
            Err(_) => Err("log_directory_missing"),
        };
        if tx.send(result).is_ok() && let Some(waker) = waker {
            waker.wake();
        }
    })?;
    Ok(rx)
}

/// Only the fact of an interrupted check survives exit, never the proposed folder.
fn interruption_marker(config_path: &std::path::Path) -> std::path::PathBuf {
    config_path.with_file_name("config.json.log-folder-check-interrupted")
}

pub(crate) fn take_folder_interruption(config_path: &std::path::Path) -> bool {
    consume_marker(&interruption_marker(config_path), |path| std::fs::remove_file(path))
}

fn valid_marker(path: &std::path::Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|info| info.is_file() && info.len() == 0)
}

fn consume_marker(path: &std::path::Path, remove: impl FnOnce(&std::path::Path) -> std::io::Result<()>) -> bool {
    if !valid_marker(path) {
        return false;
    }
    // A read-only settings directory can cause a repeat notice, but must not hide this one.
    let _ = remove(path);
    true
}

fn create_marker(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::File::create_new(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && valid_marker(path) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Neither a stalled settings share nor a full stderr pipe may hold up core shutdown.
fn write_before(until: Instant, write: impl FnOnce() -> std::io::Result<()> + Send + 'static) -> std::io::Result<()> {
    use std::io::ErrorKind;
    use std::sync::mpsc::RecvTimeoutError;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().spawn(move || {
        let _ = tx.send(write());
    })?;
    match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => Err(ErrorKind::TimedOut.into()),
        Err(RecvTimeoutError::Disconnected) => Err(ErrorKind::BrokenPipe.into()),
    }
}

fn write_notice(
    marker: std::path::PathBuf,
    until: Instant,
    report: impl FnOnce(std::io::ErrorKind) -> std::io::Result<()> + Send + 'static,
) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = Arc::clone(&cancelled);
    let result = write_before(until, move || {
        if worker_cancelled.load(Ordering::Acquire) {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        create_marker(&marker)
    });
    if let Err(error) = result {
        cancelled.store(true, Ordering::Release);
        let _ = write_before(until, move || report(error.kind()));
    }
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct AdvancedPage {
    remote: RemotePanel,
    writes: Writes,
    texts: Texts,
    /// The change of the folder of the message logs: its refusal has words of its own.
    log_write: RequestSlot,
    folder_check: Option<std::sync::mpsc::Receiver<FolderResult>>,
    folder_waker: Option<cpui::Waker>,
    folder_interrupted: bool,
    /// Why the folder was not taken, in words.
    log_problem: Option<String>,
    /// The row whose folder the file manager was opened with.
    opened: Option<&'static str>,
    /// Whether the folder of the message logs is opened once the folder that was typed is
    /// saved: "Open" was pressed with a change in the field.
    open_when_saved: bool,
    /// The folder the logs go into, as the page last drew it: a picker's choice is checked
    /// against it.
    folder_in_use: String,
    gpu: GpuReport,
    /// The WebSocket server and the OBS Browser Source.
    servers: StreamServers,
    /// Last error from toggling a live CLI setting or syncing the local IPC server.
    live_cli_error: Option<String>,
    was_ready: bool,
}

impl AdvancedPage {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn set_folder_waker(&mut self, waker: cpui::Waker) {
        self.folder_waker = Some(waker);
    }

    fn reset_for_core(&mut self, ready: bool) {
        if ready != self.was_ready {
            *self = Self {
                was_ready: ready,
                gpu: std::mem::take(&mut self.gpu),
                folder_waker: self.folder_waker.take(),
                folder_interrupted: self.folder_interrupted || self.log_folder_is_pending(),
                ..Self::default()
            };
        }
    }

    fn remember_interruption(&self, config_path: &std::path::Path, until: Instant) {
        if self.log_folder_is_pending() || self.folder_interrupted {
            // The UI is closing. Report the failure without logging either path.
            write_notice(interruption_marker(config_path), until, |kind| {
                use std::io::Write;
                writeln!(std::io::stderr(), "Could not confirm log folder interruption notice: {kind}")
            });
        }
    }

    /// The changes of the rows on their way, for a test that refuses one.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// On a page other than this one: a start of the GPU check that waits for its answer, or a
    /// stop that waits to be sent or answered, is still taken care of. Nothing is asked when no
    /// check was started here. Returns how long until the next look, while one is due.
    pub fn poll_away(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        // "Open" pressed with a change of the log folder opens it once the change is taken,
        // whichever page is shown then.
        self.take_folder_check(link);
        if self.open_when_saved || self.writes.is_pending(rows::LOGGER) {
            self.writes.poll(link);
        }
        self.take_log_answer(link);
        let gpu = self.gpu.waits_for_core().then(|| self.gpu.poll(link, now)).flatten();
        self.next_poll(gpu)
    }

    fn next_poll(&self, gpu: Option<Duration>) -> Option<Duration> {
        let folder = self.log_folder_is_pending().then_some(Duration::from_millis(50));
        gpu.into_iter().chain(folder).min()
    }

    /// The GPU report, for a test that gives it a state.
    #[doc(hidden)]
    pub fn gpu_mut(&mut self) -> &mut GpuReport {
        &mut self.gpu
    }

    /// Whether the change of the folder of the message logs waits for the core's answer.
    pub fn log_folder_is_pending(&self) -> bool {
        self.folder_check.is_some() || self.log_write.is_pending()
    }

    pub(crate) fn holds_messages(&self, auto_save: bool) -> bool {
        self.log_folder_is_pending() && (auto_save || self.writes.is_pending(rows::LOGGER))
    }

    #[cfg(test)]
    pub(crate) fn set_folder_check_for_test(&mut self, rx: std::sync::mpsc::Receiver<Result<String, &'static str>>) {
        self.folder_check = Some(rx);
    }

    /// Once a frame while the page is shown: takes the answers and what a picker chose, and
    /// asks for the state of the GPU check while one runs. Returns how long until the next look,
    /// while one is due.
    pub fn poll(&mut self, link: &CoreLink, dialogs: &dyn DialogService, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        self.reset_for_core(ready);
        let wait = self.gpu.poll(link, now);
        self.servers.poll(link, dialogs);
        if !ready {
            return None;
        }
        self.writes.poll(link);
        for row in [OPEN_LOG_FOLDER, rows::CONFIG_FILE] {
            if self.writes.take_ended(row) && self.writes.refusal(row).is_none() {
                self.opened = Some(row);
            }
        }
        self.take_folder_check(link);
        self.take_log_answer(link);
        match dialogs.take_outcome(&DialogKey::new(LOG_FOLDER_PICKER)) {
            Some(DialogOutcome::Picked(paths)) => {
                if let Some(path) = paths.first().map(|path| path.to_string_lossy().into_owned()) {
                    self.texts.put(rows::LOG_FOLDER, &path);
                    // Checked as a typed folder is: one removed since it was chosen is not sent.
                    // The picker's path is kept as it is, spaces at its ends too: only what is
                    // typed is trimmed.
                    let in_use = self.folder_in_use.clone();
                    self.commit_log_folder_as(&path, &in_use, Some(link), false);
                }
            }
            Some(DialogOutcome::Unavailable) => self.log_problem = Some(log_folder_words("folder_picker_unavailable")),
            Some(DialogOutcome::Cancelled) | None => {}
        }
        self.next_poll(wait)
    }

    fn take_folder_check(&mut self, link: &CoreLink) {
        use std::sync::mpsc::TryRecvError;
        let Some(check) = &self.folder_check else { return };
        if !link.is_ready() {
            self.folder_check = None;
            self.open_when_saved = false;
            self.folder_interrupted = true;
            return;
        }
        let result = match check.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("log_directory_missing"),
            Ok(result) => result,
        };
        self.folder_check = None;
        match result {
            Ok(path) => self.save_log_folder(Some(link), Some(path)),
            Err(code) => {
                self.folder_interrupted = true;
                self.open_when_saved = false;
                self.texts.set_problem(rows::LOG_FOLDER, Some(log_folder_words(code)));
            }
        }
    }

    /// Takes the answer to a change of the folder of the message logs. "Open" that was pressed
    /// with a change in the field opens the folder once the core has taken it, and not when it
    /// refused it.
    fn take_log_answer(&mut self, link: &CoreLink) {
        let Some(reply) = self.log_write.poll(link) else { return };
        let taken = reply.outcome.as_ref().is_ok_and(|answer| answer.get("error_code").and_then(Value::as_str).is_none());
        self.folder_interrupted = !taken;
        if std::mem::take(&mut self.open_when_saved) && taken {
            self.opened = None;
            self.writes.send_command(link, OPEN_LOG_FOLDER, CoreCommand::OpenFilepathLogs);
        }
        self.log_problem = match &reply.outcome {
            // The folder was taken; the answer still names what went wrong with one before.
            Ok(answer) => answer.get("error_code").and_then(Value::as_str).map(log_folder_words),
            Err(error) => Some(log_folder_words(error.error_code().unwrap_or_default())),
        };
    }

    /// The page is no longer shown: a text that was typed and not saved yet is saved now, as
    /// when the keyboard leaves its field. Its host calls this for every frame that draws
    /// another page; it sends at most once for each field that was left.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        for (id, typed) in self.texts.take_left() {
            if id == rows::LOG_FOLDER {
                self.commit_log_folder(&typed, &log_folder_in_use(config), link);
            } else {
                self.commit(id, typed, link);
            }
        }
        self.servers.left(config, link);
        self.opened = None;
    }

    /// The app ends: what was typed and not saved yet is saved as when the page is left, and
    /// the core's answers are waited for, up to `wait`, so that the core is not stopped under a
    /// change that is on its way.
    pub fn left_at_exit(&mut self, config: &Config, link: Option<&CoreLink>, wait: Duration) {
        let until = Instant::now() + wait;
        self.open_when_saved = false;
        self.left(config, link);
        let Some(link) = link else {
            self.remember_interruption(&config.path(), until);
            return;
        };
        loop {
            self.writes.poll(link);
            self.take_folder_check(link);
            self.take_log_answer(link);
            let waits = self.writes.has_pending() || self.log_folder_is_pending() || self.servers.waits(link);
            let remaining = until.saturating_duration_since(Instant::now());
            if !waits || remaining.is_zero() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5).min(remaining));
        }
    }

    /// Submit a result that arrived during the final poll, then wait for its reply
    /// alongside the other queued settings. No window remains to show a refusal.
    pub fn poll_folder_at_exit(&mut self, config: &Config, link: &CoreLink, until: Instant) -> bool {
        self.take_folder_check(link);
        if self.folder_check.take().is_some() {
            self.folder_interrupted = true;
        }
        self.take_log_answer(link);
        if self.log_write.is_pending() && Instant::now() < until {
            return true;
        }
        // Honor the caller's shutdown deadline instead of clamping to a short fixed window that
        // can expire before the marker-writer thread is even scheduled under CI load.
        self.remember_interruption(&config.path(), until);
        false
    }

    /// Checks a text that was typed into the field `id`, and sends it or says why it is not sent.
    fn commit(&mut self, id: &'static str, typed: String, link: Option<&CoreLink>) {
        let (command, problem) = match id {
            rows::OSC_IP => (
                is_osc_address(&typed).then(|| CoreCommand::SetOscIpAddress(OscIpAddressInput::Valid(typed))),
                text::osc_ip_address::errors::INVALID,
            ),
            rows::OSC_PORT => (
                port_of(&typed).map(|port| CoreCommand::SetOscPort(Some(PortNumber(port)))),
                backend_errors::VALIDATION_OSC_PORT_INVALID,
            ),
            _ => return,
        };
        match command {
            None => self.texts.set_problem(id, Some(problem.to_string())),
            Some(command) => {
                if let Some(link) = link
                    && self.writes.send_command(link, id, command)
                {
                    self.texts.sent(id);
                }
            }
        }
    }

    /// Checks a folder that was typed or chosen for the message logs, and sends it when it is
    /// another one than `in_use` and is there; or says why it is not sent. The core puts the
    /// logs back into the default folder when it refuses one, so a folder that is not there is
    /// not sent at all.
    fn commit_log_folder(&mut self, typed: &str, in_use: &str, link: Option<&CoreLink>) -> FolderCommit {
        self.commit_log_folder_as(typed, in_use, link, true)
    }

    /// [`Self::commit_log_folder`], with the spaces at the ends of `typed` taken off only when
    /// `trim`: a folder chosen in the picker is taken as the picker gave it.
    fn commit_log_folder_as(&mut self, typed: &str, in_use: &str, link: Option<&CoreLink>, trim: bool) -> FolderCommit {
        let checked = if trim { log_folder_of(typed) } else { picked_log_folder(typed) };
        let problem = match checked {
            Err(code) => code,
            // The same folder with spaces around it: nothing changes, and the default stays
            // the default rather than becoming a folder of the user's.
            Ok(path) if path == in_use => {
                self.folder_interrupted = false;
                self.texts.set_problem(rows::LOG_FOLDER, None);
                return FolderCommit::Same;
            }
            Ok(path) => {
                if self.log_folder_is_pending() {
                    return FolderCommit::NotSent;
                }
                if link.is_none_or(|link| !link.is_ready()) {
                    self.folder_interrupted = true;
                    return FolderCommit::NotSent;
                }
                if let Ok(rx) = check_folder(path, self.folder_waker.clone()) {
                    self.folder_interrupted = false;
                    self.texts.set_problem(rows::LOG_FOLDER, None);
                    self.folder_check = Some(rx);
                    return FolderCommit::Sent;
                }
                "log_directory_missing"
            }
        };
        self.folder_interrupted = true;
        // Said under the field until it is typed over or Escape puts the saved folder back.
        self.texts.set_problem(rows::LOG_FOLDER, Some(log_folder_words(problem)));
        FolderCommit::NotSent
    }

    /// Asks the core to keep the message logs in `folder`, or in the default folder for none.
    fn save_log_folder(&mut self, link: Option<&CoreLink>, folder: Option<String>) {
        let Some(link) = link.filter(|link| link.is_ready()) else {
            self.open_when_saved = false;
            self.folder_interrupted = true;
            return;
        };
        if self.log_write.is_pending() {
            return;
        }
        self.folder_interrupted = false;
        self.log_problem = None;
        self.log_write.send_command(
            link,
            CoreCommand::SetPathLogs(Some(match folder {
                Some(path) => LogDirectoryInput::Custom(path),
                None => LogDirectoryInput::Default,
            })),
        );
        // Once answered, the field shows what the core kept.
        self.texts.sent(rows::LOG_FOLDER);
    }

    /// Draws the head of the page: the message logs and their folder.
    pub fn show_head(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, dialogs: &dyn DialogService) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let saved_folder = log_folder_in_use(config);
        self.folder_in_use = saved_folder.clone();
        let log_pending = self.log_folder_is_pending();
        let (mut choose, mut reset, mut open_logs) = (false, false, false);
        let mut folder_to_save = None;
        page.section(ui, sections::ADVANCED_LOGS, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_LOGS).to_string()}>
                    {
                        switch_row(
                            ui,
                            theme,
                            page,
                            &mut self.writes,
                            link,
                            SwitchRow {
                                id: rows::LOGGER,
                                label: log_text::LABEL,
                                description: Some(log_text::DESC),
                                on: config.read(keys::LOGGER_FEATURE),
                                name: "logger_feature",
                                blocked: None,
                            },
                        );
                        let label = log_text::DESTINATION_LABEL.to_string();
                        // The field always holds the folder in use and an empty one is refused:
                        // going back to the default is its own button, not an empty field.
                        let placeholder = placeholder_text::LOG_FOLDER.to_string();
                        let (mut focused, mut submitted) = (false, false);
                        setting_row_with_focus(ui, theme, &label, None, |ui| {
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-xs">
                                    {
                                        let disabled = !ready || log_pending;
                                        segal_cpui::view!(ui, theme, {
                                            <row class="w-full gap-xs items-center">
                                                {
                                                    let spec = TextSpec { blocked: None, range: None, id: rows::LOG_FOLDER, name: &label, description: None, saved: &saved_folder, placeholder: Some(&placeholder), width: None, disabled: !ready, pending: log_pending };
                                                    (focused, submitted) = path_text_field(ui, page, &mut self.texts, spec);
                                                    // Compact icon-only buttons inline beside the path field keep the row single-line.
                                                    let mut style = ui.theme();
                                                    let side = style.control_height;
                                                    style.spacing = 0.0;
                                                    let mut icon_btn = |ui: &mut Ui<'_>, icon: IconName, words: String, disabled: bool| {
                                                        let said = [label.as_str(), words.as_str()].join(": ");
                                                        let response = ui.with_theme(style, |ui| {
                                                            ui.button("")
                                                                .w(side)
                                                                .icon(icon)
                                                                .icon_only()
                                                                .outline()
                                                                .disabled(disabled)
                                                                .aria_label(&said)
                                                                .tooltip(&words)
                                                                .response()
                                                        });
                                                        if !disabled {
                                                            page.tab_stop(&response);
                                                        }
                                                        focused |= response.focused();
                                                        response.clicked() && !disabled
                                                    };
                                                    choose = icon_btn(ui, IconName::Folder, log_text::CHOOSE_FOLDER.to_string(), disabled || !dialogs.is_available());
                                                    reset = icon_btn(ui, IconName::RotateCcw, log_text::RESET_FOLDER.to_string(), disabled);
                                                    // Not while a change of the folder waits: the core would open the
                                                    // folder from before it.
                                                    open_logs = icon_btn(ui, IconName::ExternalLink, log_text::OPEN_FOLDER.to_string(), !ready || log_pending || self.writes.is_pending(OPEN_LOG_FOLDER));
                                                }
                                            </row>
                                        });
                                        // What was typed and not sent, before what the core said.
                                        let interrupted = self.folder_interrupted.then(|| astarot_i18n::keys::cpui::LOG_FOLDER_INTERRUPTED.to_string());
                                        let problem = self.texts.problem(rows::LOG_FOLDER).or(self.log_problem.as_deref()).or(interrupted.as_deref()).or(self.writes.refusal(OPEN_LOG_FOLDER));
                                        said_under(ui, theme, None, problem);
                                        // Building a clipped row does not acknowledge the warning.
                                        self.show_opened(ui, theme, OPEN_LOG_FOLDER);
                                    }
                                </col>
                            });
                            focused
                        });
                        // Enter, or the keyboard left the field and its buttons.
                        folder_to_save = self.texts.settle(rows::LOG_FOLDER, &saved_folder, focused, submitted);
                    }
                </setting_group>
            });
        });

        if reset {
            self.save_log_folder(link, None);
            ui.request_repaint();
        } else if choose {
            let request = PickRequest::new(PickKind::Folder).title(log_text::CHOOSE_FOLDER.to_string()).initial_dir(saved_folder.clone());
            if dialogs.request(DialogKey::new(LOG_FOLDER_PICKER), request).is_err() && !dialogs.is_pending(&DialogKey::new(LOG_FOLDER_PICKER)) {
                self.log_problem = Some(log_folder_words("folder_picker_unavailable"));
            }
            ui.request_repaint();
        } else if let Some(typed) = folder_to_save {
            self.commit_log_folder(&typed, &saved_folder, link);
            ui.request_repaint();
        }
        if open_logs && self.texts.is_changed(rows::LOG_FOLDER) {
            // "Open" with another folder in the field: that one is saved first, and opened once
            // the core has taken it. A folder that cannot be sent opens nothing.
            // The same folder with spaces around it opens at once, as an unchanged one does.
            let typed = self.texts.text(rows::LOG_FOLDER).unwrap_or_default().to_owned();
            match self.commit_log_folder(&typed, &saved_folder, link) {
                FolderCommit::Sent => (self.open_when_saved, open_logs) = (true, false),
                FolderCommit::Same => {}
                FolderCommit::NotSent => open_logs = false,
            }
            ui.request_repaint();
        }
        if open_logs && let Some(link) = link {
            self.opened = None;
            self.writes.send_command(link, OPEN_LOG_FOLDER, CoreCommand::OpenFilepathLogs);
            ui.request_repaint();
        }
    }

    fn show_opened(&self, ui: &mut Ui<'_>, theme: &SegalTheme, row: &str) {
        if self.opened == Some(row) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&OPENED_FOLDER.to_string()} />
            });
        }
    }

    /// Draws the rest of the page: the settings folder, the GPU report, where OSC is sent, the WebSocket server, the
    /// OBS Browser Source, live CLI control, and the voice changer's block length.
    #[allow(clippy::too_many_arguments)]
    pub fn show_rest(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, urls: &dyn UrlOpener, dialogs: &dyn DialogService) {
        self.show_rest_with_live_cli(ui, theme, page, config, link, urls, dialogs, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_rest_with_live_cli(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        dialogs: &dyn DialogService,
        live_host: Option<&LiveIpcHost>,
    ) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let mut open_config = false;
        let config_path: String = config.read(keys::PATH_CONFIG);
        page.section(ui, sections::ADVANCED_CONFIG_FILE, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_CONFIG_FILE).to_string()}>
                    {
                        let label = text::open_config_filepath::LABEL.to_string();
                        setting_row_with_focus(ui, theme, &label, None, |ui| {
                            let mut focused = false;
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-xs">
                                    {
                                        segal_cpui::view!(ui, theme, {
                                            <row class="w-full gap-xs items-center">
                                                {
                                                    if !config_path.is_empty() {
                                                        // i18n-exempt: a path of this PC
                                                        // Keep the original string selectable. An unbroken Windows path would
                                                        // otherwise set the minimum width of the entire settings page.
                                                        ui.text(&config_path).mono().w_fill().truncate().text_size(theme.typography.description).aria_label(&config_path).tooltip(&config_path).selectable();
                                                    }
                                                    let disabled = !ready || self.writes.is_pending(rows::CONFIG_FILE);
                                                    let open_words = tr!(text::open_config_filepath::OPEN_FOLDER).to_string();
                                                    let mut style = ui.theme();
                                                    let side = style.control_height_sm;
                                                    style.spacing = 0.0;
                                                    let response = ui.with_theme(style, |ui| {
                                                        ui.button("")
                                                            .w(side)
                                                            .icon(IconName::ExternalLink)
                                                            .icon_only()
                                                            .small()
                                                            .outline()
                                                            .disabled(disabled)
                                                            .aria_label(&open_words)
                                                            .tooltip(&open_words)
                                                            .response()
                                                    });
                                                    land(ui, page, rows::CONFIG_FILE, &response, disabled);
                                                    open_config = response.clicked() && !disabled;
                                                    focused = response.focused();
                                                }
                                            </row>
                                        });
                                        said_under(ui, theme, None, self.writes.refusal(rows::CONFIG_FILE));
                                        self.show_opened(ui, theme, rows::CONFIG_FILE);
                                    }
                                </col>
                            });
                            focused
                        });
                    }
                </setting_group>
            });
        });

        if open_config && let Some(link) = link {
            self.opened = None;
            self.writes.send_command(link, rows::CONFIG_FILE, CoreCommand::OpenFilepathConfigFile);
            ui.request_repaint();
        }

        page.section(ui, sections::ADVANCED_GPU_CHECK, |ui, page| {
            let gpu_hint = [
                text::gpu_check::WHAT.to_string(),
                text::gpu_check::PRIVACY.to_string(),
                text::gpu_check::BEFORE.to_string(),
            ]
            .join("\n");
            setting_group_with_hint(ui, theme, &tr!(text::SECTION_LABEL_GPU_CHECK).to_string(), Some(&gpu_hint), |ui| {
                self.gpu.show(ui, theme, page, link, urls);
            });
        });

        let mut typed = Vec::new();
        page.section(ui, sections::ADVANCED_OSC, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_OSC).to_string()}>
                    {
                        segal_cpui::view!(ui, theme, {
                            <text class="text-description text-muted">{tr!(osc_pointer::DESC)}</text>
                        });
                        let address: String = config.read(keys::OSC_IP_ADDRESS);
                        let row = TextRow {
                            blocked: None,
                            range: None,
                            id: rows::OSC_IP,
                            label: text::osc_ip_address::LABEL,
                            description: None,
                            saved: &address,
                            placeholder: Some(placeholder_text::OSC_IP.to_string()),
                            width: 200.0,
                            disabled: !ready,
                            pending: self.writes.is_pending(rows::OSC_IP),
                            refusal: self.writes.refusal(rows::OSC_IP),
                        };
                        typed.extend(text_row(ui, theme, page, &mut self.texts, row).map(|text| (rows::OSC_IP, text)));
                        let port = config.read(keys::OSC_PORT).to_string();
                        let row = TextRow {
                            blocked: None,
                            range: Some((1, 65535)),
                            id: rows::OSC_PORT,
                            label: text::osc_port::LABEL,
                            description: None,
                            saved: &port,
                            placeholder: Some(range_placeholder(1, 65535)),
                            width: 140.0,
                            disabled: !ready,
                            pending: self.writes.is_pending(rows::OSC_PORT),
                            refusal: self.writes.refusal(rows::OSC_PORT),
                        };
                        typed.extend(text_row(ui, theme, page, &mut self.texts, row).map(|text| (rows::OSC_PORT, text)));
                        switch_row(
                            ui,
                            theme,
                            page,
                            &mut self.writes,
                            link,
                            SwitchRow {
                                id: rows::OSC_QUERY,
                                label: text::osc_query::LABEL,
                                description: Some(text::osc_query::DESC),
                                on: config.read(keys::OSC_QUERY),
                                name: "osc_query",
                                blocked: None,
                            },
                        );
                    }
                </setting_group>
            });
        });

        self.servers.show(ui, theme, page, config, link, dialogs);

        let saved_block = rvc_block_choice(config.read(keys::RVC_BLOCK_MS));
        let mut block_chosen = None;
        page.section(ui, sections::ADVANCED_RVC, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_RVC).to_string()}>
                    {
                        let label = text::rvc_block_ms::LABEL.to_string();
                        let description = text::rvc_block_ms::DESC.to_string();
                        let options: Vec<(String, String)> = rvc_block_lengths().into_iter().map(|length| (length.to_string(), rvc_block_words(length))).collect();
                        let saved_str = saved_block.to_string();
                        let mut chosen = saved_str.clone();
                        let disabled = !ready || self.writes.is_pending(rows::RVC_BLOCK);
                        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
                            let mut focused = false;
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-xs">
                                    {
                                        let response = ui.select(&mut chosen, options.as_slice()).w_fill().disabled(disabled).aria_label(&label).row_description(Some(&description)).response();
                                        land(ui, page, rows::RVC_BLOCK, &response, disabled);
                                        focused |= response.focused();
                                        if saved_block == RVC_BLOCK_AUTO {
                                            // A select reports only changes to another choice; offer an explicit
                                            // action to re-time the GPU when Automatic is already selected.
                                            let words = own_text::RVC_BLOCK_REMEASURE.to_string();
                                            let said = [label.as_str(), words.as_str()].join(": ");
                                            let remeasure = ui.button(&words).small().outline().disabled(disabled).aria_label(&said).row_description(Some(&description)).response();
                                            if !disabled {
                                                page.tab_stop(&remeasure);
                                            }
                                            focused |= remeasure.focused();
                                            if remeasure.clicked() && !disabled {
                                                block_chosen = Some(RVC_BLOCK_AUTO);
                                            }
                                        }
                                        said_under(ui, theme, None, self.writes.refusal(rows::RVC_BLOCK));
                                    }
                                </col>
                            });
                            focused
                        });
                        if chosen != saved_str && !disabled {
                            block_chosen = chosen.parse::<i64>().ok();
                        }
                    }
                </setting_group>
            });
        });

        let saved_deduction: i64 = config.read(keys::RESOURCE_BUDGET_DEDUCTION_GIB);
        let mut deduction_chosen = None;
        page.section(ui, sections::ADVANCED_SAFE_MODE, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_SAFE_MODE).to_string()}>
                    {
                        switch_row(
                            ui,
                            theme,
                            page,
                            &mut self.writes,
                            link,
                            SwitchRow {
                                id: rows::SAFE_MODE,
                                label: text::safe_mode::LABEL,
                                description: Some(text::safe_mode::DESC),
                                on: config.read(keys::SAFE_MODE),
                                name: "safe_mode",
                                blocked: None,
                            },
                        );
                        let options: Vec<(String, String)> = BUDGET_DEDUCTIONS_GIB.iter().map(|&gib| (gib.to_string(), budget_deduction_words(gib))).collect();
                        let saved_str = saved_deduction.to_string();
                        if let Some(chosen) = choice_row(
                            ui,
                            theme,
                            page,
                            ChoiceRow {
                                blocked: None,
                                id: rows::BUDGET_DEDUCTION,
                                label: text::resource_budget_deduction::LABEL,
                                description: Some(text::resource_budget_deduction::DESC),
                                value: &saved_str,
                                options: &options,
                                disabled: !ready || self.writes.is_pending(rows::BUDGET_DEDUCTION),
                                refusal: self.writes.refusal(rows::BUDGET_DEDUCTION),
                            },
                        ) {
                            deduction_chosen = chosen.parse::<i64>().ok();
                        }
                        if let Some(link) = link.filter(|link| link.is_ready()) {
                            if let Some(machine) = link.backend().core().cached_memory_sizes() {
                                let (vram, ram) = Budget::limits(machine, saved_deduction);
                                if vram.is_some() || ram.is_some() {
                                    let limits = tr!(own_text::MEMORY_LIMITS, vram = format_bytes(vram), ram = format_bytes(ram));
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Info} message={&limits.to_string()} />
                                    });
                                }
                            } else {
                                // The capacity reading can finish without changing any switch's readiness.
                                ui.request_repaint_after(Duration::from_millis(250));
                            }
                        }
                    }
                </setting_group>
            });
        });

        page.section(ui, sections::ADVANCED_REMOTE_SERVER, |ui, page| {
            self.remote.show(ui, theme, page, link);
        });
        self.show_live_cli_section(ui, theme, page, config, link, live_host);

        for (id, text) in typed {
            self.commit(id, text, link);
            ui.request_repaint();
        }
        if let (Some(gib), Some(link)) = (deduction_chosen, link)
            && gib != saved_deduction
        {
            self.writes.send_command(link, rows::BUDGET_DEDUCTION, CoreCommand::SetResourceBudgetDeductionGib(Int(Some(gib))));
            ui.request_repaint();
        }
        if let (Some(length), Some(link)) = (block_chosen, link)
            && (length != saved_block || length == RVC_BLOCK_AUTO)
        {
            self.writes.send_command(link, rows::RVC_BLOCK, CoreCommand::SetRvcBlockMs(Int(Some(length))));
            ui.request_repaint();
        }
    }

    fn show_live_cli_section(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        live_host: Option<&LiveIpcHost>,
    ) {
        let core = link.filter(|l| l.is_ready()).map(|l| l.backend().core());
        let saved_enabled = config.read(keys::LIVE_CLI_ENABLED);
        let effective_enabled = core
            .as_ref()
            .map(|c| c.live().effective_policy(config).0)
            .unwrap_or(saved_enabled);
        let launch_override = effective_enabled && !saved_enabled;
        let disabled = core.is_none();

        let mut toggled: Option<(&'static str, bool)> = None;
        let mut draw_toggle = |ui: &mut Ui<'_>,
                               page: &mut PageUi<'_>,
                               row_id: &'static str,
                               key_name: &'static str,
                               label: String,
                               desc: String,
                               on: bool,
                               extra_warning: Option<(ReadoutTone, String)>| {
            page.row(ui, row_id, 0.0, |ui, page| {
                let mut switch_resp = None;
                let control = |ui: &mut Ui<'_>| {
                    let mut shown = on;
                    let response = scaled_switch(
                        ui,
                        theme,
                        &mut shown,
                        "",
                        SwitchOptions {
                            disabled,
                            name: Some(&label),
                            description: Some(&desc),
                            at_row_end: true,
                            ..SwitchOptions::default()
                        },
                    );
                    land(ui, page, row_id, &response, disabled);
                    let focused = response.focused();
                    switch_resp = Some(response);
                    focused
                };
                let under = |ui: &mut Ui<'_>| {
                    if let Some((tone, ref msg)) = extra_warning {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={tone} message={msg} />
                        });
                    }
                };
                let interaction = setting_row_trailing(
                    ui,
                    theme,
                    &label,
                    Some(&desc),
                    TrailingControl::Switch,
                    control,
                    under,
                );
                let pressed = switch_resp
                    .as_ref()
                    .is_some_and(|switch| interaction.toggle_switch(ui, switch, disabled));
                if pressed && !disabled {
                    toggled = Some((key_name, !on));
                }
            });
        };

        page.section(ui, sections::ADVANCED_LIVE_CLI, |ui, page| {
            setting_group(
                ui,
                theme,
                &tr!(text::SECTION_LABEL_LIVE_CLI).to_string(),
                |ui| {
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ENABLED,
                        "LIVE_CLI_ENABLED",
                        text::live_cli_enabled::LABEL.to_string(),
                        text::live_cli_enabled::DESC.to_string(),
                        effective_enabled,
                        launch_override.then(|| {
                            (
                                ReadoutTone::Info,
                                text::live_cli_enabled::LAUNCH_OVERRIDE_NOTICE.to_string(),
                            )
                        }),
                    );
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ALLOW_WORKFLOW_WRITE,
                        "LIVE_CLI_ALLOW_WORKFLOW_WRITE",
                        text::live_cli_allow_workflow_write::LABEL.to_string(),
                        text::live_cli_allow_workflow_write::DESC.to_string(),
                        config.read(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE),
                        None,
                    );
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ALLOW_WORKFLOW_SWITCH,
                        "LIVE_CLI_ALLOW_WORKFLOW_SWITCH",
                        text::live_cli_allow_workflow_switch::LABEL.to_string(),
                        text::live_cli_allow_workflow_switch::DESC.to_string(),
                        config.read(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH),
                        None,
                    );
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ALLOW_START_PASSIVE,
                        "LIVE_CLI_ALLOW_START_PASSIVE",
                        text::live_cli_allow_start_passive::LABEL.to_string(),
                        text::live_cli_allow_start_passive::DESC.to_string(),
                        config.read(keys::LIVE_CLI_ALLOW_START_PASSIVE),
                        None,
                    );
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ALLOW_START_MIC,
                        "LIVE_CLI_ALLOW_START_MIC",
                        text::live_cli_allow_start_mic::LABEL.to_string(),
                        text::live_cli_allow_start_mic::DESC.to_string(),
                        config.read(keys::LIVE_CLI_ALLOW_START_MIC),
                        None,
                    );
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ALLOW_START_VOICE_OUT,
                        "LIVE_CLI_ALLOW_START_VOICE_OUT",
                        text::live_cli_allow_start_voice_out::LABEL.to_string(),
                        text::live_cli_allow_start_voice_out::DESC.to_string(),
                        config.read(keys::LIVE_CLI_ALLOW_START_VOICE_OUT),
                        None,
                    );
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ALLOW_VOICE_MUTE,
                        "LIVE_CLI_ALLOW_VOICE_MUTE",
                        text::live_cli_allow_voice_mute::LABEL.to_string(),
                        text::live_cli_allow_voice_mute::DESC.to_string(),
                        config.read(keys::LIVE_CLI_ALLOW_VOICE_MUTE),
                        None,
                    );
                    draw_toggle(
                        ui,
                        page,
                        rows::LIVE_CLI_ALLOW_VOICE_UNMUTE,
                        "LIVE_CLI_ALLOW_VOICE_UNMUTE",
                        text::live_cli_allow_voice_unmute::LABEL.to_string(),
                        text::live_cli_allow_voice_unmute::DESC.to_string(),
                        config.read(keys::LIVE_CLI_ALLOW_VOICE_UNMUTE),
                        Some((
                            ReadoutTone::Warning,
                            text::live_cli_allow_voice_unmute::WARNING.to_string(),
                        )),
                    );
                    if let Some(ref err) = self.live_cli_error {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={err} />
                        });
                    }
                },
            );
        });

        if let (Some((key_name, next)), Some(core)) = (toggled, core) {
            match apply_live_cli_toggle(core, live_host, key_name, next) {
                Ok(()) => self.live_cli_error = None,
                Err(err) => self.live_cli_error = Some(err),
            }
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_result_is_ready_when_the_app_wakes_without_a_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = cpui::Waker::new(move || { let _ = tx.send(()); });
        let result = check_folder(path.clone(), Some(waker)).unwrap();
        rx.recv_timeout(Duration::from_secs(5)).expect("worker wakes the app");
        assert_eq!(result.try_recv(), Ok(Ok(path)));
    }

    #[test]
    fn stopping_the_core_cancels_the_open_and_reports_the_unsent_folder_after_reconnect() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut page = AdvancedPage { was_ready: true, folder_check: Some(rx), open_when_saved: true, ..AdvancedPage::default() };
        page.reset_for_core(false);
        assert!(tx.send(Ok("late".into())).is_err());
        page.reset_for_core(true);
        assert!(page.folder_interrupted);
        assert!(!page.open_when_saved);
        assert!(!page.log_folder_is_pending());
    }

    #[test]
    fn an_unfinished_check_at_exit_leaves_one_notice_without_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.json");
        let (_tx, rx) = std::sync::mpsc::channel();
        let page = AdvancedPage { folder_check: Some(rx), ..AdvancedPage::default() };
        page.remember_interruption(&config, Instant::now() + Duration::from_secs(2));
        assert!(take_folder_interruption(&config));
        assert!(!take_folder_interruption(&config));
        AdvancedPage::default().remember_interruption(&config, Instant::now() + Duration::from_secs(2));
        assert!(!take_folder_interruption(&config));
    }

    #[test]
    fn an_undeletable_notice_still_warns_and_can_be_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.json");
        let marker = interruption_marker(&config);
        create_marker(&marker).unwrap();
        assert!(consume_marker(&marker, |_| Err(std::io::ErrorKind::PermissionDenied.into())));
        create_marker(&marker).unwrap();
        assert!(take_folder_interruption(&config));
        std::fs::write(&marker, b"unrelated").unwrap();
        assert!(create_marker(&marker).is_err());
        assert!(!take_folder_interruption(&config));
        assert_eq!(std::fs::read(marker).unwrap(), b"unrelated");
    }

    #[test]
    fn a_stalled_marker_write_times_out_and_errors_reach_the_caller() {
        use std::io::ErrorKind;
        let (release, blocked) = std::sync::mpsc::channel();
        let result = write_before(Instant::now(), move || {
            let _ = blocked.recv_timeout(Duration::from_secs(2));
            Ok(())
        });
        release.send(()).unwrap();
        assert_eq!(result.unwrap_err().kind(), ErrorKind::TimedOut);
        let error = write_before(Instant::now() + Duration::from_secs(2), || Err(ErrorKind::PermissionDenied.into()));
        assert_eq!(error.unwrap_err().kind(), ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_blocked_diagnostic_cannot_extend_the_marker_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing/notice");
        let (release, blocked) = std::sync::mpsc::channel();
        let (done, finished) = std::sync::mpsc::channel();
        write_notice(missing, Instant::now() + Duration::from_millis(50), move |kind| {
            let released = blocked.recv_timeout(Duration::from_secs(5)).is_ok();
            done.send((kind, released)).unwrap();
            Ok(())
        });
        release.send(()).unwrap();
        let (kind, released) = finished.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(kind, std::io::ErrorKind::NotFound | std::io::ErrorKind::TimedOut));
        assert!(released, "shutdown waited for the diagnostic to unblock");
    }

    #[test]
    fn poll_folder_at_exit_honors_the_callers_deadline_for_the_notice_marker() {
        let dir = tempfile::tempdir().unwrap();
        let env = astarot_core::config::Environment {
            version: "0.10.0-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: astarot_core::config::Platform::Linux,
            compute_devices: vec![astarot_core::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let mut options = astarot_core::backend::Options::new(env);
        options.logs = false;
        let link = CoreLink::start(options, crate::core_link::Hooks::default());
        let config = link.backend().core().config();
        let mut page = AdvancedPage { folder_interrupted: true, ..AdvancedPage::default() };
        assert!(!page.poll_folder_at_exit(config, &link, Instant::now() + Duration::from_secs(5)));
        assert!(interruption_marker(&config.path()).is_file(), "marker must be created within caller deadline");
        let _ = link.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn a_slow_folder_does_not_block_gpu_updates() {
        let (_tx, rx) = std::sync::mpsc::channel();
        let page = AdvancedPage { folder_check: Some(rx), ..AdvancedPage::default() };
        assert!(page.log_folder_is_pending());
        assert!(page.holds_messages(true));
        assert!(!page.holds_messages(false));
        assert!(!AdvancedPage::default().holds_messages(true));
        assert_eq!(page.next_poll(None), Some(Duration::from_millis(50)));
        assert_eq!(page.next_poll(Some(Duration::ZERO)), Some(Duration::ZERO));
    }

    #[test]
    fn a_folder_is_a_whole_path_before_it_is_sent() {
        // A whole path of this system, and what is none here: a path of the other system too.
        let (whole, not_whole): (&[&str], &[&str]) = if cfg!(windows) {
            (&["C:\\logs", "c:/logs", "\\\\host\\share\\logs"], &["logs", ".\\logs", "C:logs", "C:", "/home/a/logs", ""])
        } else {
            (&["/home/a/logs", "/"], &["logs", "./logs", "C:\\logs", "c:/logs", "\\\\host\\share", ""])
        };
        for path in whole {
            assert!(is_absolute_path(path), "{path}");
            assert_eq!(log_folder_of(&format!("  {path}  ")), Ok((*path).to_owned()), "the spaces around it are left out");
        }
        for path in not_whole {
            assert!(!is_absolute_path(path), "{path}");
        }
        assert_eq!(log_folder_of("   "), Err("log_directory_invalid"));
        assert_eq!(log_folder_of("logs"), Err("log_directory_not_absolute"));
    }

    #[test]
    fn a_code_of_the_log_folder_has_words_and_an_unknown_one_says_that_the_path_is_not_valid() {
        let _language = astarot_i18n::testing::use_language("en");
        let invalid = log_folder_words("log_directory_invalid");
        assert!(!invalid.is_empty());
        for code in ["log_directory_not_absolute", "log_directory_missing", "log_directory_not_directory", "log_directory_unwritable", "folder_picker_unavailable"] {
            let words = log_folder_words(code);
            assert!(!words.is_empty() && words != invalid, "{code}: {words}");
        }
        assert_eq!(log_folder_words("a_later_code"), invalid);
        assert_eq!(log_folder_words(""), invalid);
    }

    #[test]
    fn where_osc_is_sent_is_an_ip_address_and_a_port() {
        for address in ["127.0.0.1", "192.168.1.20", "::1", "fe80::1%eth0", "2001:db8::1"] {
            assert!(is_osc_address(address), "{address}");
        }
        for address in ["", " 127.0.0.1", "127.0.0.1 ", "127.0.0", "256.0.0.1", "01.2.3.4", "localhost", "127.0.0.1%eth0", "fe80::1%", "fe80::1%a%b"] {
            assert!(!is_osc_address(address), "{address}");
        }
        assert_eq!(port_of("9000"), Some(9000));
        assert_eq!(port_of("65535"), Some(65535));
        for port in ["0", "65536", "", "90 00", "-1", "9000.0"] {
            assert_eq!(port_of(port), None, "{port}");
        }
    }

    #[test]
    fn the_block_length_is_automatic_or_a_step_of_twenty() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(rvc_block_lengths(), [0, 20, 40, 60, 80, 100, 120, 140, 160, 180, 200]);
        assert_eq!(rvc_block_choice(60), 60);
        // What the core would not keep shows as "Automatic".
        assert_eq!(rvc_block_choice(30), 0);
        assert_eq!(rvc_block_choice(-20), 0);
        assert_eq!(rvc_block_words(0), "Automatic");
        assert_eq!(rvc_block_words(40), "40 ms");
    }
}

use astarot_core::controller::remote::Server;

#[derive(Default)]
struct RemotePanel {
    address: String,
    server: Option<Server>,
    pending: Option<std::sync::mpsc::Receiver<std::io::Result<Server>>>,
    failed: bool,
}

impl RemotePanel {
    fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>) {
        use text::remote_server as words;
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.request_repaint_after(Duration::from_millis(100)),
                result => {
                    self.server = result.ok().and_then(Result::ok);
                    self.failed = self.server.is_none();
                    self.pending = None;
                }
            }
        }
        if self.server.as_ref().is_some_and(|server| !server.running()) {
            self.server = None;
            self.failed = true;
        }
        segal_cpui::view!(ui, theme, {
            <setting_group title={&words::TITLE.to_string()}>
                {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Warning} message={&words::WARNING.to_string()} />
                    });
                    if let Some(server) = &self.server {
                        let url = format!("http://{}", self.address);
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&tr!(words::RUNNING, url = url.as_str()).to_string()} />
                        });
                        if ui.button(words::COPY_URL.to_string()).small().outline().response().clicked() {
                            ui.copy_text(&url);
                        }
                        if ui.button(words::COPY_KEY.to_string()).small().outline().response().clicked() {
                            ui.copy_text(server.key());
                        }
                        let stop = ui.button(words::STOP.to_string()).response();
                        land(ui, page, rows::REMOTE_SERVER, &stop, false);
                        if stop.clicked() {
                            self.server = None;
                            ui.request_repaint();
                        }
                        return;
                    }
                    if self.pending.is_some() {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&words::STARTING.to_string()} />
                        });
                        return;
                    }
                    let core = link.filter(|l| l.is_ready()).map(|l| l.backend().core());
                    let address_input = page.row(ui, rows::REMOTE_SERVER, 0.0, |ui, page| {
                        let response = ui.text_input(&mut self.address).aria_label(words::ADDRESS.to_string()).placeholder(words::ADDRESS.to_string()).w_fill().response();
                        land(ui, page, rows::REMOTE_SERVER, &response, false);
                        response
                    });
                    let _ = address_input;
                    for (label, rotate) in [(words::START, false), (words::ROTATE, true)] {
                        let button = ui.button(label.to_string()).disabled(core.is_none()).response();
                        if core.is_some() {
                            page.tab_stop(&button);
                        }
                        if button.clicked()
                            && let Some(core) = core.cloned()
                        {
                            self.failed = false;
                            let Ok(address) = self.address.parse() else {
                                self.failed = true;
                                break;
                            };
                            let (send, receive) = std::sync::mpsc::channel();
                            self.pending = Some(receive);
                            std::thread::spawn(move || {
                                let _ = send.send(Server::start(core, address, rotate));
                            });
                            ui.request_repaint();
                            break;
                        }
                    }
                    if self.failed {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={&words::FAILED.to_string()} />
                        });
                    }
                }
            </setting_group>
        });
    }
}
