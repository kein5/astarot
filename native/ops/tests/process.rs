//! The owned child and the bounded run of `astarot_ops::process` (#1348), on a stand-in child
//! (tests/fixture/fake_child.rs), so that they run on Linux and Windows alike.

use std::process::Command;
use std::time::{Duration, Instant};

use astarot_ops::process::{run, Keep, OwnedChild, RunError, Running};

fn child(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fake-child"));
    command.args(args);
    command
}

/// Whether a process with this id is still there (it may be another one by now; the tests only
/// look right after their own child ended).
fn alive(id: u32) -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::kill(id as libc::pid_t, 0) == 0 }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, id) };
        if process.is_null() {
            return false;
        }
        let running = unsafe { WaitForSingleObject(process, 0) } == WAIT_TIMEOUT;
        unsafe { CloseHandle(process) };
        running
    }
}

#[test]
fn a_run_reads_both_streams_while_the_child_writes() {
    // Far more than a pipe holds, on both streams: a run that read one stream after the other,
    // or read them only after the child ended, would stall here until its time ran out.
    let output = run(child(&["write", "300000", "300000"]), Keep::First(1000), Keep::First(1 << 20), Duration::from_secs(30)).unwrap();
    assert!(output.status.success());
    assert_eq!((output.stdout.bytes.len(), output.stdout.truncated), (1000, true));
    assert_eq!((output.stderr.bytes.len(), output.stderr.truncated), (300000, false));
}

#[test]
fn a_stream_kept_as_nothing_goes_nowhere() {
    let output = run(child(&["write", "300000", "10"]), Keep::Nothing, Keep::First(64), Duration::from_secs(30)).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, Default::default());
    assert_eq!((output.stderr.bytes, output.stderr.truncated), (b"xxxxxxxxxx".to_vec(), false));
}

#[test]
fn a_run_gives_the_childs_exit_status() {
    let output = run(child(&["exit", "3"]), Keep::First(64), Keep::First(64), Duration::from_secs(30)).unwrap();
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn a_child_that_cannot_start_is_a_spawn_error() {
    let result = run(Command::new("astarot-no-such-program"), Keep::First(64), Keep::Nothing, Duration::from_secs(5));
    assert!(matches!(result, Err(RunError::Spawn(_))), "{result:?}");
}

#[test]
fn a_run_past_its_time_is_killed() {
    let running = Running::start(child(&["sleep", "30000"]), Keep::First(64), Keep::First(64)).unwrap();
    let child = running.child().clone();
    let started = Instant::now();
    let result = running.wait(Duration::from_millis(200), &|| false);
    assert!(matches!(result, Err(RunError::TimedOut)), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!child.running());
}

#[test]
fn a_cancelled_run_is_killed() {
    let running = Running::start(child(&["sleep", "30000"]), Keep::Nothing, Keep::Nothing).unwrap();
    let child = running.child().clone();
    let started = Instant::now();
    let result = running.wait(Duration::from_secs(30), &|| started.elapsed() > Duration::from_millis(100));
    assert!(matches!(result, Err(RunError::Cancelled)), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!child.running());
}

#[test]
fn output_held_by_a_process_the_child_left_ends_the_run_at_its_deadline() {
    let started = Instant::now();
    let result = run(child(&["leave", "5000"]), Keep::First(64), Keep::Nothing, Duration::from_millis(500));
    assert!(matches!(result, Err(RunError::TimedOut)), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn end_asks_first_then_kills_a_child_that_does_not_listen() {
    let polite = OwnedChild::spawn(child(&["sleep", "30000"])).unwrap();
    assert!(polite.end(Duration::from_secs(2)));
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(polite.try_wait().unwrap().and_then(|status| status.signal()), Some(libc::SIGTERM));
    }

    let folder = tempfile::tempdir().unwrap();
    let ready = folder.path().join("ready");
    let deaf = OwnedChild::spawn(child(&["deaf", ready.to_str().unwrap()])).unwrap();
    // It ignores SIGTERM before it is asked to end.
    let until = Instant::now() + Duration::from_secs(10);
    while !ready.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ready.exists(), "the child did not start");
    assert!(deaf.end(Duration::from_millis(300)));
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(deaf.try_wait().unwrap().and_then(|status| status.signal()), Some(libc::SIGKILL));
    }
}

#[test]
fn a_dropped_child_is_ended() {
    let owned = OwnedChild::spawn(child(&["sleep", "30000"])).unwrap();
    let id = owned.id();
    assert!(alive(id));
    drop(owned);
    assert!(!alive(id), "the child outlived its owner");
}

#[cfg(target_os = "linux")]
#[test]
fn a_child_ends_with_the_thread_that_started_it() {
    use std::os::unix::process::ExitStatusExt;
    // The thread hands the child out and ends; the kernel ends the child with it.
    let owned = std::thread::spawn(|| OwnedChild::spawn(child(&["sleep", "30000"])).unwrap()).join().unwrap();
    let status = owned.wait_timeout(Duration::from_secs(5)).unwrap().expect("the child outlived its thread");
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}
