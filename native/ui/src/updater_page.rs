//! The Updater page of the settings: the version that runs, whether a newer one is out,
//! fetching it, and installing it.
//!
//! The rules are the shipping app's (`Updater.tsx`, `appUpdate.ts`, `AppUpdateController.tsx`).
//! Where the shipping app fetches and installs with one button, this page keeps the two steps
//! apart: the file is fetched and its signature verified first, and then installed.
//!
//! - The page says the version that runs, and what an update can do for this copy of the app:
//!   one the user installed with the installer, an AppImage in a folder that can be written and
//!   the tar.gz install their updates here; a ZIP or a read-only AppImage is updated by hand; a
//!   package manager's copy and a development build never look.
//! - "Check for updates" asks on the update channel chosen. The start-up check, which the core
//!   runs while "Check for updates at start" is on, reaches the page as the core's own line
//!   (`/run/software_update_info`). A check the user did not press says nothing when it fails.
//! - A newer version is offered with the way to its release notes. On a copy that installs its
//!   updates, a button fetches its file and verifies the signature; the fetch shows how far it
//!   has come and can be stopped. Once the file was verified, a button installs it and restarts
//!   the app, as the shipping app's does. The install checks the signature again over what it
//!   puts in place. When it fails, the page says why, and the running version stays.
//! - The update channel and the start-up check are settings, shown only for copies that look
//!   for updates. That the start-up check asks at each start is said under its name, and what it
//!   asks and sends are the hint after that sentence.
//!
//! Opening the page asks nothing of the network: a check starts with its button, and a fetch
//! with its own. Nothing is installed but by the install's own button.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::updater as page_text;
use astarot_i18n::keys::cpui::settings::updater as text;
use astarot_i18n::keys::{app_update, fork_distribution};
use astarot_i18n::{Key, tr};
use astarot_platform::{UpdateChannel, UpdateCheckResult, UpdateFetchProgress, UpdateFetchResult, UpdateInstallResult, UpdateMode, UpdateService, UrlOpener};
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, progress, status_readout};
use serde_json::Value;

use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::Text;
use crate::core_link::CoreLink;
use crate::setting_rows::{ChoiceRow, LeadSwitchRow, Writes, choice_row, switch_row_with_lead};
use crate::settings_frame::{PageUi, sections};

/// The line by which the core says what its start-up check found.
pub const UPDATE_INFO_LINE: &str = "/run/software_update_info";
/// Where every release is.
pub const RELEASES_URL: &str = "https://github.com/kein5/astarot/releases";
/// Where the notes of a version are: its release page.
const RELEASE_PAGE: &str = "https://github.com/kein5/astarot/releases/tag/v";
/// How often the page looks at a check or a fetch that runs.
const BUSY_POLL: Duration = Duration::from_millis(100);
/// The size not known: what the fetch's counter holds until the server has said.
const UNKNOWN: u64 = u64::MAX;

/// A newer version that is out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub version: String,
    /// Its release notes.
    pub notes_url: String,
    /// Whether this copy can fetch and install it from here: the release carries this app's own
    /// file for it. The core's check says so too; an answer of the core's without it is taken
    /// to be, until a fetch finds it is not.
    pub installable: bool,
}

impl Offered {
    fn of(version: &str, notes_url: Option<String>) -> Self {
        Self { version: version.to_owned(), notes_url: notes_url.unwrap_or_else(|| format!("{RELEASE_PAGE}{version}")), installable: true }
    }
}

/// The setting of the update channel, while its change is being saved.
const CHANNEL_SETTING: &str = "updater.release_channel";

/// Where the page is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    /// Nothing was asked yet, or a check the user did not press found out nothing.
    Idle,
    Checking,
    UpToDate,
    /// A newer version is out.
    Available,
    /// Its file is being fetched.
    Fetching,
    /// Its file was fetched and its signature holds.
    Verified,
    /// The verified file is being put in place, or is in place and the app restarts.
    Installing,
}

/// The words of a failure, by the fixed name the updater gave: the shipping app's texts for
/// what the user can do about it.
pub fn failure_key(reason: &str) -> Key {
    match reason {
        "update_check_manifest" | "update_check_no_platform" => app_update::errors::UPDATE_METADATA_MISSING,
        "update_download_failed" => app_update::errors::UPDATE_DOWNLOAD_FAILED,
        "update_signature_invalid" => app_update::errors::UPDATE_SIGNATURE_INVALID,
        "update_install_failed" => app_update::errors::UPDATE_INSTALL_FAILED,
        "update_install_not_writable" => text::INSTALL_NOT_WRITABLE,
        "update_install_holds_user_data" => text::INSTALL_HOLDS_USER_DATA,
        "update_install_holds_other_files" => text::INSTALL_HOLDS_OTHER_FILES,
        "update_install_not_replaceable" => text::INSTALL_NOT_REPLACEABLE,
        "update_install_started_inside" => text::INSTALL_STARTED_INSIDE,
        "update_install_replaced_meanwhile" => text::INSTALL_REPLACED_MEANWHILE,
        "update_not_checked" => app_update::errors::UPDATE_NOT_CHECKED,
        "update_fetched_file_gone" => text::FETCHED_FILE_GONE,
        "update_unsupported" | "package_manager" | "development_build" | "unsupported_install" | "unreadable_version" | "no_updater" => {
            app_update::errors::UPDATE_UNSUPPORTED
        }
        // The network, a forward to another host, and anything this screen has no name for.
        _ => app_update::errors::UPDATE_CHECK_FAILED,
    }
}

/// Whether an install that failed with `reason` cannot succeed until the app is started again:
/// what it found stays so for the whole run (the folder the app was started from, or the
/// version another run put in place), and the same install would fail the same way.
fn needs_a_new_start(reason: &str) -> bool {
    matches!(reason, "update_install_started_inside" | "update_install_replaced_meanwhile")
}

/// The percent of a fetch, when the size is known: never more than 100.
pub fn percent(progress: UpdateFetchProgress) -> Option<u64> {
    let total = progress.total.filter(|total| *total > 0)?;
    Some((progress.received.saturating_mul(100) / total).min(100))
}

/// What a copy of the app is told about its updates, by how it was installed.
pub fn policy_key(mode: &UpdateMode, kind: &str) -> Key {
    match (mode, kind) {
        (UpdateMode::Install, _) => app_update::policy::INSTALL,
        (UpdateMode::PackageManager(_), _) => app_update::policy::PACKAGE_MANAGER,
        (UpdateMode::Manual, "windows_portable") => app_update::policy::WINDOWS_PORTABLE,
        (UpdateMode::Manual, "appimage_read_only") => app_update::policy::APPIMAGE_READ_ONLY,
        _ => app_update::policy::DISABLED,
    }
}

/// A check, a fetch or an install that runs on a thread of its own.
enum Job {
    Check { result: Receiver<UpdateCheckResult>, asked_by_user: bool, channel: UpdateChannel },
    Fetch { result: Receiver<UpdateFetchResult>, received: Arc<AtomicU64>, total: Arc<AtomicU64>, cancel: Arc<AtomicBool>, channel: UpdateChannel },
    Install { result: Receiver<UpdateInstallResult> },
}

/// Wakes the app from the thread of an install that has ended, so that its restart is not kept
/// waiting for a frame: a minimized window draws none.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The page over the app's updater.
pub struct UpdaterPage {
    writes: Writes,
    status: UpdateStatus,
    offered: Option<Offered>,
    /// The version whose file was verified, and where the file is.
    verified: Option<String>,
    verified_at: Option<PathBuf>,
    /// Whether the last fetch found another version out than the one it was asked for.
    changed: bool,
    /// The channel the page's own check or fetch last found out how things are on: a line of
    /// the core's check that comes after it is older, as the core checks again only when the
    /// channel changes.
    answered_on: Option<UpdateChannel>,
    /// The channel was changed and saved: it is looked at once the page can.
    check_channel: bool,
    /// Why the last check or fetch the user asked for failed, by its fixed name.
    failure: Option<String>,
    /// Whether the last fetch was stopped by the user.
    stopped: bool,
    job: Option<Job>,
    /// The install is ready, and the app restarts to finish it: taken once ([`Self::take_restart`]).
    restart: bool,
    /// The install is ready, but the user put the restart off. Installing again only takes the
    /// restart, and no other version is looked for: the next restart finishes this one, and an
    /// AppImage was replaced already.
    restart_waits: bool,
    /// Why no install can succeed until the app is started again, by its fixed name
    /// ([`needs_a_new_start`]): said for the rest of the run, and neither a download nor an
    /// install is offered, as what they lead to would fail the same way.
    restart_needed: Option<String>,
    /// The number of the core's last line about its own check that was taken.
    info_seq: u64,
    /// The channel what the page found belongs to (an offer, or that nothing is newer): another
    /// channel's is not shown.
    offered_on: Option<UpdateChannel>,
    link_failed: Arc<Mutex<Option<String>>>,
}

impl Default for UpdaterPage {
    fn default() -> Self {
        Self {
            writes: Writes::new(),
            status: UpdateStatus::Idle,
            offered: None,
            verified: None,
            verified_at: None,
            changed: false,
            answered_on: None,
            check_channel: false,
            failure: None,
            stopped: false,
            job: None,
            restart: false,
            restart_waits: false,
            restart_needed: None,
            info_seq: 0,
            offered_on: None,
            link_failed: Arc::new(Mutex::new(None)),
        }
    }
}

/// The update channel the settings name.
pub fn channel_of(config: &Config) -> UpdateChannel {
    if config.read(keys::SELECTED_RELEASE_CHANNEL) == "beta" { UpdateChannel::Beta } else { UpdateChannel::Stable }
}

impl UpdaterPage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    pub fn offered(&self) -> Option<&Offered> {
        self.offered.as_ref()
    }

    /// Whether a check, a fetch or an install runs, or the app restarts for an install: no other
    /// is started meanwhile.
    pub fn is_busy(&self) -> bool {
        self.job.is_some() || self.status == UpdateStatus::Installing
    }

    /// Whether an install is ready and the app is to restart now to finish it. True once.
    pub fn take_restart(&mut self) -> bool {
        std::mem::take(&mut self.restart)
    }

    /// The user went back to something unsaved instead of restarting: the page offers the
    /// restart again, and what the install put aside waits for it.
    pub fn put_off_restart(&mut self) {
        if self.job.is_none() && self.status == UpdateStatus::Installing {
            self.restart = false;
            self.restart_waits = true;
            self.status = UpdateStatus::Verified;
        }
    }

    /// Whether a change of the update channel is being saved: what the page found belongs to the
    /// channel before, and nothing of it is fetched or installed until the change is answered.
    fn channel_saving(&self) -> bool {
        self.writes.is_pending(CHANNEL_SETTING)
    }

    /// Takes what an install that runs ended with, without a frame: the app calls it when it is
    /// woken while no window draws ([`Wake`]). The rest waits for [`Self::poll`].
    pub fn poll_install(&mut self) {
        let Some(Job::Install { result }) = &self.job else { return };
        let installed = match result.try_recv() {
            Ok(installed) => installed,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => UpdateInstallResult::Failed { reason: "update_install_failed".to_owned() },
        };
        self.job = None;
        self.take_install(installed);
    }

    /// Starts a check on `channel`, on a thread of its own. Not while another check or a fetch
    /// runs, nor while a restart waits to finish an install. `asked_by_user` is false for a check that follows a change of the channel: its
    /// failure is not said.
    pub fn check(&mut self, updater: &Arc<dyn UpdateService>, channel: UpdateChannel, asked_by_user: bool) -> bool {
        if self.is_busy() || self.restart_waits || !matches!(updater.mode(), UpdateMode::Install | UpdateMode::Manual) {
            return false;
        }
        let (send, result) = channel_pair();
        let updater = Arc::clone(updater);
        std::thread::Builder::new()
            .name("astarot-update-check".to_owned())
            .spawn(move || {
                let _ = send.send(updater.check_for_update(channel));
            })
            .ok();
        self.job = Some(Job::Check { result, asked_by_user, channel });
        self.status = UpdateStatus::Checking;
        self.failure = None;
        self.stopped = false;
        self.changed = false;
        true
    }

    /// Starts fetching the offered version on a thread of its own. Only from an offer this copy
    /// can install, on a copy that fetches updates, not while a check or another fetch runs, not
    /// while a change of the channel is being saved, and not after an install that only a new
    /// start of the app can get past.
    pub fn fetch(&mut self, updater: &Arc<dyn UpdateService>, channel: UpdateChannel) -> bool {
        if self.is_busy() || self.channel_saving() || self.status != UpdateStatus::Available || updater.mode() != UpdateMode::Install || self.restart_needed.is_some() {
            return false;
        }
        // Only the version on the button is fetched.
        let Some(version) = self.offered.as_ref().filter(|offered| offered.installable).map(|offered| offered.version.clone()) else { return false };
        let (send, result) = channel_pair();
        let (received, total, cancel) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(UNKNOWN)), Arc::new(AtomicBool::new(false)));
        let updater = Arc::clone(updater);
        let (told_received, told_total, asked_to_stop) = (Arc::clone(&received), Arc::clone(&total), Arc::clone(&cancel));
        std::thread::Builder::new()
            .name("astarot-update-fetch".to_owned())
            .spawn(move || {
                let progress = move |progress: UpdateFetchProgress| {
                    told_received.store(progress.received, Ordering::SeqCst);
                    told_total.store(progress.total.unwrap_or(UNKNOWN), Ordering::SeqCst);
                };
                let _ = send.send(updater.fetch_update(channel, &version, &progress, &asked_to_stop));
            })
            .ok();
        self.job = Some(Job::Fetch { result, received, total, cancel, channel });
        self.status = UpdateStatus::Fetching;
        self.failure = None;
        self.stopped = false;
        self.changed = false;
        true
    }

    /// Starts installing the verified version on a thread of its own. Only once its file was
    /// verified, on a copy that installs its updates, not while anything else runs, and not while
    /// a change of the channel is being saved: the version verified is the channel's before.
    /// When the install is ready the app restarts ([`Self::take_restart`]); `wake`, when given,
    /// is called once it has ended.
    pub fn install(&mut self, updater: &Arc<dyn UpdateService>, wake: Option<Wake>) -> bool {
        if self.is_busy() || self.channel_saving() || self.status != UpdateStatus::Verified || updater.mode() != UpdateMode::Install || self.restart_needed.is_some() {
            return false;
        }
        let Some(version) = self.verified.clone() else { return false };
        if std::mem::take(&mut self.restart_waits) {
            self.take_install(UpdateInstallResult::Ready { version });
            return true;
        }
        let (send, result) = channel_pair();
        let updater = Arc::clone(updater);
        std::thread::Builder::new()
            .name("astarot-update-install".to_owned())
            .spawn(move || {
                let _ = send.send(updater.install_update(&version));
                if let Some(wake) = wake {
                    wake();
                }
            })
            .ok();
        self.job = Some(Job::Install { result });
        self.status = UpdateStatus::Installing;
        self.failure = None;
        self.stopped = false;
        self.changed = false;
        true
    }

    /// Asks the fetch that runs to stop. It ends once the fetch has noticed.
    pub fn stop_fetch(&mut self) {
        if let Some(Job::Fetch { cancel, .. }) = &self.job {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    /// How far the fetch that runs has come.
    pub fn fetch_progress(&self) -> Option<UpdateFetchProgress> {
        match &self.job {
            Some(Job::Fetch { received, total, .. }) => {
                let total = total.load(Ordering::SeqCst);
                Some(UpdateFetchProgress { received: received.load(Ordering::SeqCst), total: (total != UNKNOWN).then_some(total) })
            }
            _ => None,
        }
    }

    /// Once a frame, on whichever page: takes what a check or a fetch found, and what the core's
    /// own check said. Returns how long until the next look, while one runs.
    pub fn poll(&mut self, link: Option<&CoreLink>, config: &Config) -> Option<Duration> {
        if let Some(link) = link {
            self.writes.poll(link);
        }
        // Another channel was saved: it is checked, as the shipping app does, also while the
        // check at start is off (the core does not ask then).
        if self.writes.take_ended(CHANNEL_SETTING) && self.writes.refusal(CHANNEL_SETTING).is_none() {
            self.check_channel = true;
        }
        let channel = channel_of(config);
        // What the page's own check or fetch ended with, and the channel it was started on.
        let ended = match self.job.take() {
            Some(Job::Check { result, asked_by_user, channel: asked_on }) => match result.try_recv() {
                Ok(found) => Some((self.take_check(found, asked_by_user, asked_on, channel), asked_on)),
                Err(TryRecvError::Empty) => {
                    self.job = Some(Job::Check { result, asked_by_user, channel: asked_on });
                    None
                }
                Err(TryRecvError::Disconnected) => {
                    Some((self.take_check(UpdateCheckResult::Unavailable { reason: "update_check_failed".to_owned() }, asked_by_user, asked_on, channel), asked_on))
                }
            },
            Some(Job::Fetch { result, received, total, cancel, channel: asked_on }) => match result.try_recv() {
                Ok(fetched) => Some((self.take_fetch(fetched, asked_on), asked_on)),
                Err(TryRecvError::Empty) => {
                    self.job = Some(Job::Fetch { result, received, total, cancel, channel: asked_on });
                    None
                }
                Err(TryRecvError::Disconnected) => Some((self.take_fetch(UpdateFetchResult::Failed { reason: "update_download_failed".to_owned() }, asked_on), asked_on)),
            },
            // An install says nothing of what is out on a channel.
            Some(Job::Install { result }) => {
                match result.try_recv() {
                    Ok(installed) => self.take_install(installed),
                    Err(TryRecvError::Empty) => self.job = Some(Job::Install { result }),
                    Err(TryRecvError::Disconnected) => self.take_install(UpdateInstallResult::Failed { reason: "update_install_failed".to_owned() }),
                }
                None
            }
            None => None,
        };
        // The page's own check or fetch found out how things are on the channel chosen now: what
        // the core's check said while it ran is older, and is not taken after it. One that found
        // out nothing, or one of the channel before, leaves the core's line to be taken below.
        if let Some((true, asked_on)) = ended
            && asked_on == channel
        {
            self.answered_on = Some(asked_on);
            if let Some(said) = link.and_then(|link| link.latest_event(crate::core_link::LatestPush::SoftwareUpdateInfo)) {
                self.info_seq = said.seq;
            }
        }
        // What the page found out on another channel says nothing of the lines of this one.
        if self.answered_on.is_some_and(|on| on != channel) {
            self.answered_on = None;
        }
        // An offer of another channel than the one chosen now is no offer any more, and that
        // nothing is newer there says nothing of the channel chosen now.
        if self.offered_on.is_some_and(|on| on != channel) && !self.is_busy() && !self.restart_waits {
            self.forget_offer();
        }
        // After the page's own: a line that waited for it is taken in the look it ended in.
        if let Some(link) = link {
            self.take_core_check(link, config);
        }
        self.is_busy().then_some(BUSY_POLL)
    }

    fn forget_offer(&mut self) {
        self.offered = None;
        self.offered_on = None;
        self.verified = None;
        self.verified_at = None;
        self.changed = false;
        if matches!(self.status, UpdateStatus::Available | UpdateStatus::Verified | UpdateStatus::UpToDate) {
            self.status = UpdateStatus::Idle;
        }
    }

    /// What a check found. One that ended after another channel was chosen says nothing: its
    /// answer belongs to the channel before. Whether it found out how things are.
    fn take_check(&mut self, found: UpdateCheckResult, asked_by_user: bool, asked_on: UpdateChannel, now_on: UpdateChannel) -> bool {
        if asked_on != now_on {
            self.status = UpdateStatus::Idle;
            return false;
        }
        match found {
            UpdateCheckResult::Available { version, notes_url, installable } => {
                self.offered = Some(Offered { installable, ..Offered::of(&version, notes_url) });
                self.offered_on = Some(asked_on);
                self.verified = None;
                self.status = UpdateStatus::Available;
                true
            }
            UpdateCheckResult::UpToDate => {
                self.offered = None;
                self.offered_on = Some(asked_on);
                self.status = UpdateStatus::UpToDate;
                true
            }
            UpdateCheckResult::Unavailable { reason } => {
                // An offer found before stays an offer; a check nobody pressed says nothing.
                self.status = if self.offered.is_some() { UpdateStatus::Available } else { UpdateStatus::Idle };
                if asked_by_user {
                    self.failure = Some(reason);
                }
                false
            }
        }
    }

    /// What a fetch of `asked_on` ended with. Whether it found out how things are.
    fn take_fetch(&mut self, fetched: UpdateFetchResult, asked_on: UpdateChannel) -> bool {
        match fetched {
            UpdateFetchResult::Verified { version, path } => {
                // The version it verified is the one that is told, with its own release notes.
                if self.offered.as_ref().is_none_or(|offered| offered.version != version) {
                    self.offered = Some(Offered::of(&version, None));
                }
                self.verified = Some(version);
                self.verified_at = Some(path);
                self.status = UpdateStatus::Verified;
                true
            }
            UpdateFetchResult::Changed { version, installable } => {
                // Another version is out than the one on the button: it is offered instead,
                // and the user chooses again. Nothing was fetched.
                self.offered = Some(Offered { installable, ..Offered::of(&version, None) });
                self.offered_on = Some(asked_on);
                self.verified = None;
                self.changed = true;
                self.status = UpdateStatus::Available;
                true
            }
            UpdateFetchResult::UpToDate => {
                self.offered = None;
                self.offered_on = Some(asked_on);
                self.status = UpdateStatus::UpToDate;
                true
            }
            UpdateFetchResult::Cancelled => {
                self.stopped = true;
                self.status = UpdateStatus::Available;
                false
            }
            // The release has no file this copy installs: the offer stays, to get by hand.
            UpdateFetchResult::Failed { reason } if reason == "update_not_installable" => {
                if let Some(offered) = &mut self.offered {
                    offered.installable = false;
                }
                self.status = UpdateStatus::Available;
                false
            }
            UpdateFetchResult::Failed { reason } => {
                self.failure = Some(reason);
                self.status = UpdateStatus::Available;
                false
            }
        }
    }

    /// What an install ended with. A ready one restarts the app, and the page stays on it until
    /// the app ends. A failed one says why; a file whose signature no longer holds, or none that
    /// was verified, is fetched again, one that only a new start of the app can get past is not
    /// offered again in this run, and anything else can be installed again.
    fn take_install(&mut self, installed: UpdateInstallResult) {
        match installed {
            UpdateInstallResult::Ready { .. } => {
                self.status = UpdateStatus::Installing;
                self.restart = true;
            }
            UpdateInstallResult::Failed { reason } if needs_a_new_start(&reason) => {
                self.status = UpdateStatus::Verified;
                self.restart_needed = Some(reason);
            }
            UpdateInstallResult::Failed { reason } => {
                if matches!(reason.as_str(), "update_signature_invalid" | "update_not_checked" | "update_fetched_file_gone") {
                    self.verified = None;
                    self.verified_at = None;
                    self.status = if self.offered.is_some() { UpdateStatus::Available } else { UpdateStatus::Idle };
                } else {
                    self.status = UpdateStatus::Verified;
                }
                self.failure = Some(reason);
            }
        }
    }

    /// What the core's own check said since the last look: a newer version is an offer. That
    /// nothing is newer is not taken from it: it also says so when it did not ask.
    fn take_core_check(&mut self, link: &CoreLink, config: &Config) {
        // While a check or a fetch of the page's own runs, the line waits: what that one finds
        // decides whether the line is still wanted ([`Self::poll`]). One that waits for a restart
        // is for the run after it.
        if self.is_busy() || self.restart_waits {
            return;
        }
        let Some(said) = link.latest_event(crate::core_link::LatestPush::SoftwareUpdateInfo).filter(|said| said.seq > self.info_seq) else { return };
        self.info_seq = said.seq;
        if said.status != 200 || said.result.get("is_update_available").and_then(Value::as_bool) != Some(true) {
            return;
        }
        // The line names the channel that was asked. An offer of another channel than the one
        // chosen now is none: the core checks the new channel itself and says so again.
        let now_on = channel_of(config);
        let asked_on = match said.result.get("channel").and_then(Value::as_str) {
            Some("beta") => UpdateChannel::Beta,
            Some(_) => UpdateChannel::Stable,
            None => now_on,
        };
        // The page found out how things are on this channel after the core's check began.
        if asked_on != now_on || self.answered_on == Some(now_on) {
            return;
        }
        if let Some(version) = said.result.get("new_version").and_then(Value::as_str).filter(|version| !version.is_empty()) {
            if self.verified.as_deref() == Some(version) {
                return;
            }
            let installable = said.result.get("installable").and_then(Value::as_bool).unwrap_or(true);
            self.offered = Some(Offered { installable, ..Offered::of(version, None) });
            self.offered_on = Some(asked_on);
            self.status = UpdateStatus::Available;
        }
    }

    /// The changes of the page's settings, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn writes_for_test(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// The setting of the update channel, as the page's changes name it.
    #[doc(hidden)]
    pub const CHANNEL_SETTING: &'static str = CHANNEL_SETTING;

    /// Takes a state as given, for a screen drawn without an updater that answers.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, status: UpdateStatus, offered: Option<Offered>, failure: Option<&str>) {
        self.verified = (status == UpdateStatus::Verified).then(|| offered.as_ref().map(|offered| offered.version.clone())).flatten();
        self.status = status;
        self.offered = offered;
        self.failure = failure.map(str::to_owned);
    }

    /// Draws the page.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        updater: &Arc<dyn UpdateService>,
        urls: &dyn UrlOpener,
    ) {
        let mode = updater.mode();
        let looks = matches!(mode, UpdateMode::Install | UpdateMode::Manual);
        let channel = channel_of(config);
        let busy = self.is_busy();
        let saving = self.channel_saving();
        let restart_waits = self.restart_waits;
        let small = theme.typography.description;
        let quiet = theme.palette.description_text;
        let (mut check, mut fetch, mut stop, mut install, mut open_notes) = (false, false, false, false, false);
        let status = self.status.clone();
        let offered = self.offered.clone();
        let fetched = self.fetch_progress();
        let stopping = matches!(&self.job, Some(Job::Fetch { cancel, .. }) if cancel.load(Ordering::SeqCst));
        let link_failed = self.link_failed.lock().map(|failed| failed.clone()).unwrap_or_default();

        page.section(ui, sections::UPDATER, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&astarot_i18n::keys::cpui::UPDATE_GROUP.to_string()}>
                    <col class="w-full gap-sm">
                        {
                            // The version that runs, with its channel when it is a beta.
                            let version = updater.current_version();
                            let beta = semver_is_beta(version);
                            // i18n-exempt: the app's name with its version
                            let running = if beta { format!("ASTAROT {version} {}", app_update::BETA_CHANNEL) } else { format!("ASTAROT {version}") };
                            let heading = match &offered {
                                Some(update) if status == UpdateStatus::Available => format!("{running} → {}", update.version),
                                _ => running,
                            };
                            segal_cpui::view!(ui, theme, {
                                <text class="w-full text-subheading">{heading}</text>
                            });

                            // What is known of a newer version.
                            let version_of = |offered: &Option<Offered>| offered.as_ref().map(|offered| offered.version.clone()).unwrap_or_default();
                            match &status {
                                UpdateStatus::Idle => {}
                                UpdateStatus::Checking => segal_cpui::loading_readout(ui, theme, &tr!(app_update::status::CHECKING).to_string(), 0),
                                UpdateStatus::UpToDate => status_readout(ui, theme, ReadoutTone::Active, &tr!(app_update::status::UP_TO_DATE).to_string()),
                                UpdateStatus::Available => {
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Active} message={&tr!(app_update::status::AVAILABLE, version = version_of(&offered)).to_string()} />
                                    });
                                    // A copy that installs its updates, offered a version it cannot
                                    // install: the release page below is where to get it.
                                    if mode == UpdateMode::Install && offered.as_ref().is_some_and(|offered| !offered.installable) {
                                        segal_cpui::view!(ui, theme, {
                                            <status_readout tone={ReadoutTone::Info} message={&tr!(text::BY_HAND).to_string()} />
                                        });
                                    }
                                }
                                // A progress bar's label is only read aloud. Show the stop request as text.
                                UpdateStatus::Fetching if stopping => {
                                    status_readout(ui, theme, ReadoutTone::Info, &astarot_i18n::keys::cpui::settings::STOPPING_DOWNLOAD.to_string());
                                }
                                UpdateStatus::Fetching => {
                                    let words = match fetched.and_then(percent) {
                                        Some(percent) => tr!(app_update::status::DOWNLOADING_PERCENT, percent = percent).to_string(),
                                        None => tr!(app_update::status::DOWNLOADING).to_string(),
                                    };
                                    let words = if let Some(update) = &offered { format!("{} · {words}", update.version) } else { words };
                                    if let Some(data) = fetched && let Some(total) = data.total.filter(|n| *n > 0) {
                                        let amount = crate::model_downloads::size_of(data.received, total);
                                        let received = amount.split_whitespace().next().unwrap_or_default();
                                        ui.text(format!("{received} / {}", crate::model_downloads::file_size(total))).text_color(quiet).text_size(small);
                                    }
                                    let fraction = fetched.and_then(percent).map(|percent| percent as f64 / 100.0);
                                    progress(ui, theme, ReadoutTone::Info, &words, fraction);
                                }
                                UpdateStatus::Verified if restart_waits => {
                                    let verified = self.verified.clone().unwrap_or_else(|| version_of(&offered));
                                    // The file of an AppImage was replaced already, so any next start is the new version.
                                    let words = if updater.install_kind() == "appimage" {
                                        tr!(text::RESTART_WAITS, version = verified)
                                    } else {
                                        tr!(text::RESTART_OR_CANCEL, version = verified)
                                    };
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Active} message={&words.to_string()} />
                                    });
                                }
                                UpdateStatus::Verified => {
                                    let verified = self.verified.clone().unwrap_or_else(|| version_of(&offered));
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Active} message={&tr!(text::VERIFIED, version = verified).to_string()} />
                                    });
                                    // Where the file was kept, to find it: it can be selected and copied.
                                    if let Some(path) = &self.verified_at {
                                        ui.text(tr!(text::SAVED_AT)).text_size(small).text_color(quiet);
                                        // i18n-exempt: a path to copy
                                        ui.text(path.to_string_lossy().into_owned()).mono().text_size(small).selectable();
                                    }
                                }
                                UpdateStatus::Installing => status_readout(ui, theme, ReadoutTone::Info, &tr!(app_update::status::INSTALLING).to_string()),
                            }
                            if self.changed {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Info} message={&tr!(text::CHANGED, version = version_of(&offered)).to_string()} />
                                });
                            }
                            if self.stopped {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Info} message={&tr!(text::STOPPED).to_string()} />
                                });
                            }
                            if let Some(reason) = &self.failure {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&failure_key(reason).to_string()} />
                                });
                            }
                            if let Some(reason) = &self.restart_needed {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&failure_key(reason).to_string()} />
                                });
                            }

                            // What an update can do for this copy of the app.
                            ui.text(policy_key(&mode, updater.install_kind()).to_string()).text_size(small).text_color(quiet);

                            // The buttons are a part of their own: the search leads to the check only
                            // on a copy that has it.
                            {
                                page.section(ui, sections::UPDATER_CHECK, |ui, page| {
                                    ui.flow().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                                        if mode == UpdateMode::Install && status == UpdateStatus::Verified && self.restart_needed.is_none() {
                                            // The version whose file was verified is the one installed.
                                            let verified = self.verified.clone().unwrap_or_else(|| version_of(&offered));
                                            let words = tr!(app_update::INSTALL, version = verified).to_string();
                                            let held = busy || saving;
                                            let button = ui.button(&words).primary().disabled(held).response();
                                            if !held {
                                                page.tab_stop(&button);
                                            }
                                            install = button.clicked() && !held;
                                        }
                                        let installable = offered.as_ref().is_some_and(|offered| offered.installable);
                                        if mode == UpdateMode::Install && (status == UpdateStatus::Fetching || (status == UpdateStatus::Available && installable && self.restart_needed.is_none())) {
                                            if status == UpdateStatus::Fetching {
                                                let button = ui.button(tr!(text::STOP)).outline().disabled(stopping).response();
                                                if !stopping {
                                                    page.tab_stop(&button);
                                                    stop = button.clicked();
                                                }
                                            } else {
                                                let words = tr!(text::FETCH, version = version_of(&offered)).to_string();
                                                let held = busy || saving;
                                                let button = ui.button(&words).primary().disabled(held).response();
                                                if !held {
                                                    page.tab_stop(&button);
                                                }
                                                fetch = button.clicked() && !held;
                                            }
                                        }
                                        // The release notes of the version found, or else every release.
                                        let notes = match &offered {
                                            Some(offered) => tr!(app_update::RELEASE_PAGE, version = &offered.version).to_string(),
                                            None => fork_distribution::RELEASES.to_string(),
                                        };
                                        let button = ui.button(&notes).icon_end(cpui::IconName::ExternalLink).small().outline().response();
                                        page.reveal_target(ui, "updater.releases", &button);
                                        open_notes = button.clicked();
                                        if looks && status != UpdateStatus::Fetching {
                                            let held = busy || restart_waits;
                                            let button = ui.button(tr!(app_update::CHECK)).ghost().disabled(held).response();
                                            if !held {
                                                page.reveal_target(ui, "updater.check", &button);
                                            }
                                            check = button.clicked() && !held;
                                        }
                                    });
                                });
                            }

                            if let Some(url) = &link_failed {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&tr!(astarot_i18n::keys::model_downloads::LINK_ERROR).to_string()} />
                                });
                                // i18n-exempt: a URL to copy
                                ui.text(url).mono().text_size(small).selectable();
                            }
                        }
                    </col>
                </setting_group>
            });
        });

        // The settings of the check, for the copies that look for updates.
        let mut channel_chosen = None;
        if looks {
            let writes = &mut self.writes;
            page.section(ui, sections::UPDATER_SETTINGS, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(page_text::release_channel::LABEL).to_string()}>
                        {
                            let ready = link.is_some_and(CoreLink::is_ready);
                            let channels =
                                [("stable".to_owned(), page_text::release_channel::STABLE.to_string()), ("beta".to_owned(), page_text::release_channel::BETA.to_string())];
                            let saved = if channel == UpdateChannel::Beta { "beta" } else { "stable" };
                            channel_chosen = choice_row(
                                ui,
                                theme,
                                page,
                                ChoiceRow {
                                    blocked: None,
                                    id: CHANNEL_SETTING,
                                    label: page_text::release_channel::LABEL,
                                    description: Some(page_text::release_channel::DESC),
                                    value: saved,
                                    options: &channels,
                                    disabled: !ready || writes.is_pending(CHANNEL_SETTING) || busy || restart_waits,
                                    refusal: writes.refusal(CHANNEL_SETTING),
                                },
                            );
                            // That the app asks for a new version at each start stays on screen under the
                            // row's name; what it asks and what it sends are the hint after that sentence
                            // (DESIGN.md: what leaves the PC), as the Tauri app's row has them.
                            switch_row_with_lead(
                                ui,
                                theme,
                                page,
                                writes,
                                link,
                                LeadSwitchRow {
                                    id: "updater.check_at_start",
                                    label: app_update::CHECK_AT_START,
                                    lead: app_update::CHECK_AT_START_LEAD,
                                    details: app_update::CHECK_AT_START_DESC,
                                    on: config.read(keys::CHECK_SOFTWARE_UPDATES),
                                    name: "check_software_updates",
                                    blocked: None,
                                },
                            );
                        }
                    </setting_group>
                });
            });
        }

        if let (Some(chosen), Some(link)) = (channel_chosen, link) {
            self.writes.send_command(link, CHANNEL_SETTING, CoreCommand::SetReleaseChannel(Text(chosen)));
            ui.request_repaint();
        }
        if check {
            self.check(updater, channel, true);
            ui.request_repaint();
        }
        // The channel saved is looked at, as a check nobody pressed: its failure is not said.
        if self.check_channel && !self.is_busy() {
            self.check_channel = false;
            if self.check(updater, channel, false) {
                ui.request_repaint();
            }
        }
        if fetch {
            self.fetch(updater, channel);
            ui.request_repaint();
        }
        if stop {
            self.stop_fetch();
            ui.request_repaint();
        }
        if install {
            let waker = ui.waker();
            self.install(updater, Some(Arc::new(move || waker.wake())));
            ui.request_repaint();
        }
        if open_notes {
            let url = offered.as_ref().map_or_else(|| RELEASES_URL.to_owned(), |offered| offered.notes_url.clone());
            let failed = urls.open(&url).is_err().then_some(url);
            if let Ok(mut kept) = self.link_failed.lock() {
                *kept = failed;
            }
            ui.request_repaint();
        }
    }
}

fn channel_pair<T>() -> (std::sync::mpsc::Sender<T>, Receiver<T>) {
    channel()
}

/// Whether a version is a prerelease: it carries a part after a hyphen.
fn semver_is_beta(version: &str) -> bool {
    version.split('+').next().is_some_and(|core| core.contains('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_said_in_the_words_for_what_the_user_can_do() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(failure_key("update_check_network"), app_update::errors::UPDATE_CHECK_FAILED);
        assert_eq!(failure_key("update_check_forwarded"), app_update::errors::UPDATE_CHECK_FAILED);
        assert_eq!(failure_key("update_check_manifest"), app_update::errors::UPDATE_METADATA_MISSING);
        assert_eq!(failure_key("update_check_no_platform"), app_update::errors::UPDATE_METADATA_MISSING);
        assert_eq!(failure_key("update_download_failed"), app_update::errors::UPDATE_DOWNLOAD_FAILED);
        assert_eq!(failure_key("update_signature_invalid"), app_update::errors::UPDATE_SIGNATURE_INVALID);
        assert_eq!(failure_key("update_install_failed"), app_update::errors::UPDATE_INSTALL_FAILED);
        assert_eq!(failure_key("update_install_not_writable"), text::INSTALL_NOT_WRITABLE);
        assert_eq!(failure_key("update_install_holds_user_data"), text::INSTALL_HOLDS_USER_DATA);
        assert_eq!(failure_key("update_install_holds_other_files"), text::INSTALL_HOLDS_OTHER_FILES);
        assert_eq!(failure_key("update_not_checked"), app_update::errors::UPDATE_NOT_CHECKED);
        assert_eq!(failure_key("update_fetched_file_gone"), text::FETCHED_FILE_GONE);
        assert_eq!(failure_key("update_install_not_replaceable"), text::INSTALL_NOT_REPLACEABLE);
        assert_eq!(failure_key("update_install_started_inside"), text::INSTALL_STARTED_INSIDE);
        assert_eq!(failure_key("update_install_replaced_meanwhile"), text::INSTALL_REPLACED_MEANWHILE);
        assert!(needs_a_new_start("update_install_started_inside"));
        assert!(needs_a_new_start("update_install_replaced_meanwhile"));
        assert!(!needs_a_new_start("update_install_failed"));
        assert!(!needs_a_new_start("update_install_not_writable"));
        assert_eq!(failure_key("package_manager"), app_update::errors::UPDATE_UNSUPPORTED);
        assert_eq!(failure_key("a_later_one"), app_update::errors::UPDATE_CHECK_FAILED, "one this screen has no name for");
    }

    #[test]
    fn the_percent_of_a_fetch_is_known_only_with_its_size_and_never_passes_a_hundred() {
        let at = |received, total| percent(UpdateFetchProgress { received, total });
        assert_eq!(at(0, Some(200)), Some(0));
        assert_eq!(at(101, Some(200)), Some(50));
        assert_eq!(at(200, Some(200)), Some(100));
        assert_eq!(at(300, Some(200)), Some(100));
        assert_eq!(at(10, None), None);
        assert_eq!(at(10, Some(0)), None);
    }

    #[test]
    fn a_copy_is_told_what_updates_it_by_how_it_was_installed() {
        for kind in ["windows_installer", "appimage", "linux_archive"] {
            assert_eq!(policy_key(&UpdateMode::Install, kind), app_update::policy::INSTALL, "{kind}");
        }
        assert_eq!(policy_key(&UpdateMode::Manual, "windows_portable"), app_update::policy::WINDOWS_PORTABLE);
        assert_eq!(policy_key(&UpdateMode::Manual, "appimage_read_only"), app_update::policy::APPIMAGE_READ_ONLY);
        assert_eq!(policy_key(&UpdateMode::PackageManager("deb".into()), "package_manager"), app_update::policy::PACKAGE_MANAGER);
        assert_eq!(policy_key(&UpdateMode::Disabled, "development"), app_update::policy::DISABLED);
        assert!(semver_is_beta("0.9.0-beta.2") && !semver_is_beta("0.9.0") && !semver_is_beta("0.9.0+build-1"));
    }
}