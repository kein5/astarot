//! Starts the app again after it has ended, for a setting that applies from the next start.
//!
//! The restart is a quit followed by a new process: the run ends as any quit does (the core
//! stops and writes the settings), the single-instance lock is let go, and only then is the new
//! process started, so it is not taken for a second copy. The Tauri shell does the same through
//! `request_restart` (`src-tauri/src/lib.rs`, `app_restart`, #1533).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Set for the process a restart starts, so that it knows the run it replaces may still be
/// letting go of the single-instance lock.
pub const RESTARTED_ENV: &str = "ASTAROT_RESTARTED";
/// How long a process started by a restart waits between two tries for the lock.
pub const ACQUIRE_RETRY_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether a restart started this process.
pub fn started_by_restart() -> bool {
    std::env::var_os(RESTARTED_ENV).is_some_and(|value| value == "1")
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
        Self { program, arguments: arguments.into_iter().collect() }
    }

    /// The plan for this process.
    pub fn for_this_process() -> std::io::Result<Self> {
        let executable = std::env::current_exe()?;
        Ok(Self::plan(&executable, std::env::var_os("APPIMAGE").as_deref(), std::env::args_os().skip(1)))
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // Under the AppImage the new run starts from the host's environment, as the first one
        // did: its own start sets the AppImage's values again.
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        command.env(RESTARTED_ENV, "1");
        command
    }

    /// Starts the new process and returns without waiting for it. Call it last, once the core
    /// has stopped and the single-instance lock is let go.
    pub fn start(&self) -> std::io::Result<()> {
        self.command().spawn().map(drop)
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
        let plan = Relaunch { program: PathBuf::from("astarot-app"), arguments: os(&["a", "b"]) };
        let command = plan.command();
        assert_eq!(command.get_program(), OsStr::new("astarot-app"));
        assert_eq!(command.get_args().collect::<Vec<_>>(), [OsStr::new("a"), OsStr::new("b")]);
        // The new run is told that a restart started it.
        assert!(command.get_envs().any(|(name, value)| name == OsStr::new(RESTARTED_ENV) && value == Some(OsStr::new("1"))));
    }

    #[test]
    fn only_a_process_a_restart_started_waits_for_the_lock() {
        assert_eq!(acquire_attempts(false), 1, "a second copy ends at once");
        assert!(u64::from(acquire_attempts(true)) * ACQUIRE_RETRY_EVERY.as_millis() as u64 >= 5000);
    }

    #[test]
    fn a_program_that_is_not_there_fails_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let plan = Relaunch { program: dir.path().join("missing-program"), arguments: Vec::new() };
        assert!(plan.start().is_err());
    }
}
