//! The command a server, or one of its listings, is started with.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use astarot_server_runner::command;

fn set<'a>(command: &'a std::process::Command, key: &str) -> Option<Option<&'a OsStr>> {
    command.get_envs().find(|(name, _)| *name == OsStr::new(key)).map(|(_, value)| value)
}

#[test]
fn a_given_environment_is_passed_with_colour_turned_off() {
    let environment = Some(vec![(OsString::from("ASTAROT_SERVER_RUNNER_TEST"), OsString::from("given"))]);
    let started = command(Path::new("speech"), &environment);
    assert_eq!(started.get_program(), OsStr::new("speech"));
    assert_eq!(set(&started, "ASTAROT_SERVER_RUNNER_TEST"), Some(Some(OsStr::new("given"))));
    assert_eq!(set(&started, "NO_COLOR"), Some(Some(OsStr::new("1"))));
}

#[test]
fn colour_is_turned_off_in_the_inherited_environment_too() {
    let started = command(Path::new("llama-server"), &None);
    assert_eq!(started.get_program(), OsStr::new("llama-server"));
    assert_eq!(set(&started, "NO_COLOR"), Some(Some(OsStr::new("1"))));
}
