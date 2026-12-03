//! How a server, or one of its listings, is started: the environment of the child.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};

/// What a child of this app is started with besides `NO_COLOR`: None inherits this
/// process's environment, Some replaces it (a packaged app passes the one it had
/// before its own loader changed the library paths).
pub type Environment = Option<Vec<(OsString, OsString)>>;

/// The command that starts `binary` (a speech.cpp or llama.cpp server, or one of their listings) in
/// `environment`.
pub fn command(binary: &Path, environment: &Environment) -> Command {
    let mut command = Command::new(binary);
    match environment {
        Some(environment) => {
            command.env_clear().envs(environment.iter().map(|(key, value)| (key, value)));
        }
        // Under the AppImage, the host's environment rather than the GUI's (#924, item 22).
        None => {
            astarot_app_identity::appimage::restore_host_environment(&mut command);
        }
    }
    // Every child is started as an `astarot_ops::process::OwnedChild`, which on Windows also
    // gives it no console window.
    command.env("NO_COLOR", "1").stdin(Stdio::null());
    command
}
