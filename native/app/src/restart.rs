//! Starts the app again after it has ended, for a setting that applies from the next start.
//!
//! The restart is a quit followed by a new process: the run ends as any quit does (the core
//! stops and writes the settings), the single-instance lock is let go, and only then is the new
//! process started, so it is not taken for a second copy. The Tauri shell of 0.8.x did the same
//! through `request_restart` (`app_restart` in `src-tauri/src/lib.rs` of v0.8.0, #1533).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Set for the process a restart starts, so that it knows the run it replaces may still be
/// letting go of the single-instance lock.
pub const RESTARTED_ENV: &str = "ASTAROT_RESTARTED";
/// How long a process started by a restart waits between two tries for the lock.
pub const ACQUIRE_RETRY_EVERY: std::time::Duration = std::time::Duration::from_millis(250);
/// Set for the process a restart starts when the update the run before was to put in place at
/// its end could not be: the new run says so.
pub const UPDATE_NOT_INSTALLED_ENV: &str = "ASTAROT_UPDATE_NOT_INSTALLED";

/// Whether a restart started this process.
pub fn started_by_restart() -> bool {
    std::env::var_os(RESTARTED_ENV).is_some_and(|value| value == "1")
}

/// Whether the run before could not put an update in place. The mark is taken out of this
/// process's environment, so that no process this one starts carries it: not a later restart,
/// and not the installer of an update, whose new run would say it wrongly.
///
/// # Safety
///
/// It changes the process's environment: call it at the start, before any other thread runs.
pub unsafe fn take_update_not_installed() -> bool {
    let marked = std::env::var_os(UPDATE_NOT_INSTALLED_ENV).is_some_and(|value| value == "1");
    // SAFETY: the caller runs it before any other thread, which could read the environment.
    unsafe { std::env::remove_var(UPDATE_NOT_INSTALLED_ENV) };
    marked
}

/// How often to ask for the single-instance lock. A process started by a restart asks for five
/// seconds: on Linux the run it replaces gives its name on the session bus back in the
/// background, and a new run that came first would otherwise end as a second copy. Any other
/// start asks once, as a second copy must end at once.
pub fn acquire_attempts(restarted: bool) -> u32 {
    if restarted { 20 } else { 1 }
}

/// What to start, and with which arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relaunch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// The folder this run started in, by its path, for the new run to start in. Taken at the
    /// start: once an update has traded the app's folder for its new version, the folder this
    /// process is in is the old version's, which goes at the next start, and a path relative to
    /// it (in the arguments, or a settings folder such as `../data`) would lead elsewhere.
    pub directory: Option<PathBuf>,
}

impl Relaunch {
    /// The program to start again and the arguments to give it.
    ///
    /// An AppImage runs from a mount that goes away with the process, so the AppImage file
    /// itself (`$APPIMAGE`) is started, not the executable inside the mount. The arguments of
    /// this run are passed on.
    pub fn plan<I>(executable: &Path, appimage: Option<&OsStr>, arguments: I) -> Self
    where
        I: IntoIterator<Item = OsString>,
    {
        let program = appimage
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| executable.to_path_buf());
        Self { program, arguments: arguments.into_iter().collect(), directory: None }
    }

    /// The plan for this process, started as `executable` in `directory`: what the app read of
    /// itself when it started ([`crate::update::StartedFrom`]), so that a restart starts what an
    /// update of this run looks at, not a folder another run's update moved aside since.
    pub fn for_this_process(executable: Option<&Path>, directory: Option<PathBuf>) -> std::io::Result<Self> {
        let executable = executable.ok_or(std::io::ErrorKind::NotFound)?;
        let plan = Self::plan(executable, std::env::var_os("APPIMAGE").as_deref(), std::env::args_os().skip(1));
        Ok(Self { directory, ..plan })
    }

    /// The command of the new process. `update_not_installed` marks it as started after an
    /// update that could not be put in place.
    fn command(&self, update_not_installed: bool) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // A folder that is not there any more cannot be started in: the new run starts in this
        // one's, as any child does.
        if let Some(directory) = self.directory.as_deref().filter(|directory| directory.is_dir()) {
            command.current_dir(directory);
        }
        // Under the AppImage the new run starts from the host's environment, as the first one
        // did: its own start sets the AppImage's values again.
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        command.env(RESTARTED_ENV, "1");
        if update_not_installed {
            command.env(UPDATE_NOT_INSTALLED_ENV, "1");
        } else {
            command.env_remove(UPDATE_NOT_INSTALLED_ENV);
        }
        command
    }

    /// Starts the new process and returns without waiting for it. Call it last, once the core
    /// has stopped and the single-instance lock is let go.
    pub fn start(&self) -> std::io::Result<()> {
        self.command(false).spawn().map(drop)
    }

    /// Starts the new process as [`Self::start`] does, telling it that the update this run was
    /// to put in place at its end could not be: it starts as the version that ran, and says so.
    pub fn start_after_failed_update(&self) -> std::io::Result<()> {
        self.command(true).spawn().map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_same_executable_starts_again_with_the_same_arguments() {
        let plan = Relaunch::plan(Path::new("/opt/astarot/astarot-app"), None, os(&["--flag", "value"]));
        assert_eq!(plan.program, PathBuf::from("/opt/astarot/astarot-app"));
        assert_eq!(plan.arguments, os(&["--flag", "value"]));
    }

    #[test]
    fn an_appimage_starts_its_own_file_not_the_executable_in_the_mount() {
        let plan = Relaunch::plan(
            Path::new("/tmp/.mount_ASTAROabc/usr/bin/astarot-app"),
            Some(OsStr::new("/home/user/Apps/ASTAROT.AppImage")),
            os(&[]),
        );
        assert_eq!(plan.program, PathBuf::from("/home/user/Apps/ASTAROT.AppImage"));

        // An empty variable names nothing.
        let plan = Relaunch::plan(Path::new("/opt/astarot/astarot-app"), Some(OsStr::new("")), os(&[]));
        assert_eq!(plan.program, PathBuf::from("/opt/astarot/astarot-app"));
    }

    #[test]
    fn the_command_carries_the_program_and_arguments_and_no_console_streams() {
        let plan = Relaunch { program: PathBuf::from("astarot-app"), arguments: os(&["a", "b"]), directory: None };
        let command = plan.command(false);
        assert_eq!(command.get_program(), OsStr::new("astarot-app"));
        assert_eq!(command.get_args().collect::<Vec<_>>(), [OsStr::new("a"), OsStr::new("b")]);
        // The new run is told that a restart started it.
        assert!(command.get_envs().any(|(name, value)| name == OsStr::new(RESTARTED_ENV) && value == Some(OsStr::new("1"))));
    }

    #[test]
    fn only_a_restart_after_an_update_that_failed_says_so() {
        let plan = Relaunch { program: PathBuf::from("astarot-app"), arguments: Vec::new(), directory: None };
        let mark = |update_not_installed: bool| {
            let command = plan.command(update_not_installed);
            command.get_envs().find(|(name, _)| *name == OsStr::new(UPDATE_NOT_INSTALLED_ENV)).map(|(_, value)| value.map(OsStr::to_os_string))
        };
        assert_eq!(mark(true), Some(Some(OsString::from("1"))));
        // Any other restart takes the mark away, also when this run was given it.
        assert_eq!(mark(false), Some(None));
    }

    #[test]
    fn only_a_process_a_restart_started_waits_for_the_lock() {
        assert_eq!(acquire_attempts(false), 1, "a second copy ends at once");
        assert!(u64::from(acquire_attempts(true)) * ACQUIRE_RETRY_EVERY.as_millis() as u64 >= 5000);
    }

    #[test]
    fn a_program_that_is_not_there_fails_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let plan = Relaunch { program: dir.path().join("missing-program"), arguments: Vec::new(), directory: None };
        assert!(plan.start().is_err());
    }

    #[test]
    fn the_new_run_starts_in_the_folder_this_one_started_in_by_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let started_in = dir.path().join("ASTAROT");
        std::fs::create_dir(&started_in).unwrap();
        let plan = Relaunch { program: PathBuf::from("astarot-app"), arguments: Vec::new(), directory: Some(started_in.clone()) };
        // The path, whatever folder is there now: after a trade, the new version's.
        assert_eq!(plan.command(false).get_current_dir(), Some(started_in.as_path()));
        // A folder that is gone is not asked for.
        std::fs::remove_dir(&started_in).unwrap();
        assert_eq!(plan.command(false).get_current_dir(), None);
    }
}
