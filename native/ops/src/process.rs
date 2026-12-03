//! The child processes the app starts, owned so that none outlives its owner, and the commands
//! it runs to their end within a time limit (#1348).
//!
//! - [`OwnedChild`]: a child that cannot outlive the thread that started it. On Linux the kernel
//!   sends it SIGKILL when that thread ends (`PR_SET_PDEATHSIG`), so a crash of the app cannot
//!   leave a server holding the GPU. On Windows it sits in a kill-on-close job object whose only
//!   handle this process holds; it starts suspended, so it is in the job before it runs, and it
//!   gets no console window and no power throttling. Dropping it ends it on every OS.
//! - [`run`] and [`Running`]: a command run to its end within a time limit, with both output
//!   streams read while it runs (a pipe nobody reads stops a child that writes more than the pipe
//!   holds, 64 KiB on Linux), killed when the time is up or the caller cancels.
//!
//! Start an owned child on a thread that lives as long as the child should: on Linux the thread,
//! not the process, owns it, so a child started from a short-lived worker thread ends with that
//! thread. [`Running`] cannot leave the thread that started it for that reason.
//!
//! The environment and the streams are the caller's: nothing here restores the host's
//! environment under the AppImage, and nothing logs what a child writes.

use std::io::{self, Read};
use std::marker::PhantomData;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(5);
/// How long a killed child is waited for. SIGKILL and `TerminateProcess` usually end it at once,
/// but not always: the kernel can hold it in a wait nothing interrupts, and on a Windows PC whose
/// cores were all busy a GPU server took up to 15.4 s to go after `TerminateProcess` (#1786). An
/// owner that needs to know when such a child is gone looks for it later rather than waiting
/// longer here.
const KILL_WAIT: Duration = Duration::from_millis(500);
/// How long the output of a child that has ended may take to arrive, even at its deadline.
const DRAIN_GRACE: Duration = Duration::from_millis(250);

/// A started child that cannot outlive the thread that started it. Any thread may signal it,
/// wait for it or end it while another does the same.
pub struct OwnedChild {
    child: Mutex<Child>,
    #[cfg(windows)]
    _job: windows::Job,
}

impl OwnedChild {
    /// Starts `command` under the calling thread's ownership. Its streams, environment and
    /// working folder are as `command` sets them.
    pub fn spawn(command: Command) -> io::Result<OwnedChild> {
        #[cfg(windows)]
        {
            windows::spawn(command)
        }
        #[cfg(not(windows))]
        {
            #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
            let mut command = command;
            #[cfg(target_os = "linux")]
            end_with_this_thread(&mut command);
            Ok(OwnedChild { child: Mutex::new(command.spawn()?) })
        }
    }

    fn child(&self) -> MutexGuard<'_, Child> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn id(&self) -> u32 {
        self.child().id()
    }

    pub fn take_stdin(&self) -> Option<ChildStdin> {
        self.child().stdin.take()
    }

    pub fn take_stdout(&self) -> Option<ChildStdout> {
        self.child().stdout.take()
    }

    pub fn take_stderr(&self) -> Option<ChildStderr> {
        self.child().stderr.take()
    }

    /// Its exit status once it has ended (and is reaped), without waiting.
    pub fn try_wait(&self) -> io::Result<Option<ExitStatus>> {
        self.child().try_wait()
    }

    pub fn running(&self) -> bool {
        matches!(self.try_wait(), Ok(None))
    }

    /// Waits at most `timeout` for it to end: None while it still runs.
    pub fn wait_timeout(&self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(Some(status));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(POLL);
        }
    }

    /// Asks it to end with SIGTERM, which it may handle or ignore. Windows has no such request:
    /// there the child is ended.
    pub fn terminate(&self) {
        let mut child = self.child();
        // Only a child not yet reaped is signalled, so its id cannot have been reused.
        if let Ok(None) = child.try_wait() {
            #[cfg(unix)]
            unsafe {
                libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
            }
            #[cfg(not(unix))]
            {
                let _ = child.kill();
            }
        }
    }

    /// Ends it at once (SIGKILL; `TerminateProcess` on Windows).
    pub fn kill(&self) {
        let mut child = self.child();
        if let Ok(None) = child.try_wait() {
            let _ = child.kill();
        }
    }

    /// Kills it and waits at most `within` for its end. False when its end could not be
    /// confirmed.
    pub fn kill_and_reap(&self, within: Duration) -> bool {
        self.kill();
        matches!(self.wait_timeout(within), Ok(Some(_)))
    }

    /// Asks it to end, gives it `grace` to do so, then kills it. False when its end could not be
    /// confirmed within `grace` and the wait after the kill (0.5 s): it may still go later, which
    /// [`OwnedChild::try_wait`] tells.
    pub fn end(&self, grace: Duration) -> bool {
        match self.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(_) => return false,
        }
        self.terminate();
        if matches!(self.wait_timeout(grace), Ok(Some(_))) {
            return true;
        }
        self.kill_and_reap(KILL_WAIT)
    }
}

impl Drop for OwnedChild {
    /// A child still running is killed and reaped. Closing the job would end it on Windows
    /// anyway; elsewhere it would run on until its owner thread ended.
    fn drop(&mut self) {
        let child = self.child.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Ok(None) = child.try_wait() {
            let _ = child.kill();
            let deadline = Instant::now() + KILL_WAIT;
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                thread::sleep(POLL);
            }
        }
    }
}

/// The kernel kills the child (SIGKILL) when the thread that forked it ends.
#[cfg(target_os = "linux")]
fn end_with_this_thread(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    let parent = std::process::id() as libc::pid_t;
    // Runs in the child between fork and exec: only async-signal-safe calls.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                return Err(io::Error::last_os_error());
            }
            // The owner may have died before prctl took effect.
            if libc::getppid() != parent {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
}

/// What a run keeps of one of the child's output streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Nothing: the stream goes to the null device.
    Nothing,
    /// Its first bytes, at most this many. The rest is read and dropped, so that the child
    /// never waits on a full pipe.
    First(usize),
}

/// What a run kept of one stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub bytes: Vec<u8>,
    /// The child wrote more than [`Keep::First`] kept.
    pub truncated: bool,
}

/// How a run ended when it ran to its end.
#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Kept,
    pub stderr: Kept,
}

/// Why a run has no [`Output`]. The child is killed in every case but [`RunError::Spawn`].
#[derive(Debug)]
pub enum RunError {
    /// It could not be started.
    Spawn(io::Error),
    /// It did not end within its time, or its output did not close by then (a process it
    /// started still holds the stream).
    TimedOut,
    /// The caller cancelled it.
    Cancelled,
    /// Its state or its output could not be read.
    Wait(io::Error),
}

/// Runs `command` to its end within `timeout`, with no input and its output kept as `stdout`
/// and `stderr` say. On time-out it is killed.
pub fn run(command: Command, stdout: Keep, stderr: Keep, timeout: Duration) -> Result<Output, RunError> {
    Running::start(command, stdout, stderr)?.wait(timeout, &|| false)
}

/// A command started by [`Running::start`], to be waited for on the thread that started it.
pub struct Running {
    child: Arc<OwnedChild>,
    stdout: Option<Receiver<Kept>>,
    stderr: Option<Receiver<Kept>>,
    // Not Send: on Linux the starting thread owns the child, so it must not end first.
    _owner: PhantomData<*const ()>,
}

impl Running {
    /// Starts `command` as an [`OwnedChild`] with no input and its output streams read on threads
    /// of their own as `stdout` and `stderr` say.
    pub fn start(mut command: Command, stdout: Keep, stderr: Keep) -> Result<Running, RunError> {
        command.stdin(Stdio::null()).stdout(stdio(stdout)).stderr(stdio(stderr));
        let child = Arc::new(OwnedChild::spawn(command).map_err(RunError::Spawn)?);
        // A failure here drops the child, which ends it.
        let stdout = drain(child.take_stdout(), stdout, "astarot-child-stdout").map_err(RunError::Spawn)?;
        let stderr = drain(child.take_stderr(), stderr, "astarot-child-stderr").map_err(RunError::Spawn)?;
        Ok(Running { child, stdout, stderr, _owner: PhantomData })
    }

    /// The child, for another thread to end while this one waits.
    pub fn child(&self) -> &Arc<OwnedChild> {
        &self.child
    }

    /// Waits for the child's end and its output, at most `timeout`. `cancelled` is asked about
    /// every 5 ms; when it says so, the child is killed.
    pub fn wait(self, timeout: Duration, cancelled: &dyn Fn() -> bool) -> Result<Output, RunError> {
        let deadline = Instant::now() + timeout;
        let status = loop {
            if cancelled() {
                self.child.kill_and_reap(KILL_WAIT);
                return Err(RunError::Cancelled);
            }
            match self.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
                Ok(None) => {
                    self.child.kill_and_reap(KILL_WAIT);
                    return Err(RunError::TimedOut);
                }
                Err(error) => {
                    self.child.kill_and_reap(KILL_WAIT);
                    return Err(RunError::Wait(error));
                }
            }
        };
        // The streams close when the child ends, unless a process it started holds them; that
        // one is not waited for past the deadline, and its reader thread is left to it.
        let until = deadline.max(Instant::now() + DRAIN_GRACE);
        let collect = |receiver: Option<Receiver<Kept>>| match receiver {
            None => Ok(Kept::default()),
            Some(receiver) => receiver.recv_timeout(until.saturating_duration_since(Instant::now())).map_err(|error| match error {
                RecvTimeoutError::Timeout => RunError::TimedOut,
                RecvTimeoutError::Disconnected => RunError::Wait(io::Error::other("output_reader_failed")),
            }),
        };
        Ok(Output { status, stdout: collect(self.stdout)?, stderr: collect(self.stderr)? })
    }
}

fn stdio(keep: Keep) -> Stdio {
    match keep {
        Keep::Nothing => Stdio::null(),
        Keep::First(_) => Stdio::piped(),
    }
}

/// Reads `stream` to its end on a thread of its own, keeping what `keep` says.
fn drain(stream: Option<impl Read + Send + 'static>, keep: Keep, name: &str) -> io::Result<Option<Receiver<Kept>>> {
    let (Keep::First(limit), Some(mut stream)) = (keep, stream) else { return Ok(None) };
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new().name(name.into()).spawn(move || {
        let mut kept = Kept::default();
        let mut chunk = [0u8; 8192];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    let room = limit.saturating_sub(kept.bytes.len());
                    kept.bytes.extend_from_slice(&chunk[..read.min(room)]);
                    kept.truncated |= read > room;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = sender.send(kept);
    })?;
    Ok(Some(receiver))
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        ProcessPowerThrottling, SetProcessInformation, CREATE_NO_WINDOW, CREATE_SUSPENDED,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE,
    };

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process: HANDLE) -> i32;
    }

    /// A kill-on-close job object holding one child.
    pub(super) struct Job(pub(super) HANDLE);

    // The handle is used only to put the child in the job, and closed once, by the thread that
    // drops the job.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    impl Job {
        fn new() -> io::Result<Job> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(handle);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }

    /// Windows treats a process without a window as background work and keeps it on efficiency
    /// cores. Best effort: an older Windows runs the child without this hint.
    fn no_throttling(process: HANDLE) {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        unsafe {
            SetProcessInformation(
                process,
                ProcessPowerThrottling,
                (&raw const state).cast(),
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            );
        }
    }

    /// Started suspended, so that it is in the job before it runs: it cannot escape.
    pub(super) fn spawn(mut command: Command) -> io::Result<super::OwnedChild> {
        let job = Job::new()?;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = command.spawn()?;
        let process = child.as_raw_handle() as HANDLE;
        let held = unsafe { AssignProcessToJobObject(job.0, process) } != 0;
        let failure = if held { None } else { Some(io::Error::last_os_error()) };
        if held {
            no_throttling(process);
        }
        if !held || unsafe { NtResumeProcess(process) } != 0 {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failure.unwrap_or_else(|| io::Error::other("resume_failed")));
        }
        Ok(super::OwnedChild { child: Mutex::new(child), _job: job })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::os::windows::io::AsRawHandle;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;

    use super::OwnedChild;

    #[test]
    fn the_child_runs_in_its_own_job() {
        let mut command = Command::new("ping");
        command.args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null());
        let owned = OwnedChild::spawn(command).unwrap();
        let mut inside = 0;
        let asked = unsafe { IsProcessInJob(owned.child().as_raw_handle() as HANDLE, owned._job.0, &mut inside) };
        assert_ne!(asked, 0);
        assert_ne!(inside, 0, "the child is not in the job");
        assert!(owned.running(), "the child was not resumed, or it ended");
        assert!(owned.end(Duration::from_millis(500)));
    }
}
