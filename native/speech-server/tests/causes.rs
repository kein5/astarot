//! Why a server failed reaches the diagnostic log (#1796): one line per failure,
//! `CODE: origin: reason (detail)`, through the process-wide sink of `astarot-error-codes`. What
//! the server printed, a model path and the text a standby speaks never do. Real processes through
//! the stand-in (`fake-speech`); no model, GPU or audio.
//!
//! The sink is the process's, so the tests here take turns ([`turn`]): the lines a test reads are
//! those of its own servers.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use astarot_error_codes::{CauseSink, DiagnosticCause};
use astarot_speech_server::bundle::{EXECUTABLE, VERSION};
use astarot_speech_server::server::{Hooks, Launch, SpeechServer, State};
use astarot_speech_server::settings::{start_options, Profile, StartOptions};
use astarot_speech_server::Code;
use serde_json::json;

const FAKE: &str = env!("CARGO_BIN_EXE_fake-speech");
const SECOND: Duration = Duration::from_secs(3);

/// The process's sink. While writes are held, a write waits, as a write to a log that stalls
/// would.
#[derive(Default)]
struct Lines(Mutex<Vec<String>>, Mutex<Hold>, Condvar);

/// Whether writes wait, and whose turn it is, under one lock: a test's [`let_go_in`] lets go of
/// the writes only while its own turn lasts.
#[derive(Default)]
struct Hold {
    turn: u32,
    held: bool,
}

impl CauseSink for Lines {
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
        drop(self.2.wait_while(self.1.lock().unwrap(), |hold| hold.held).unwrap());
        self.0.lock().unwrap().push(format!("{code}: {cause}"));
    }
}

impl Lines {
    fn hold(&self, held: bool) {
        self.1.lock().unwrap().held = held;
        self.2.notify_all();
    }

    /// A new turn: writes go, and a net of an earlier turn no longer touches them.
    fn next_turn(&self) {
        let mut hold = self.1.lock().unwrap();
        hold.turn += 1;
        hold.held = false;
        drop(hold);
        self.2.notify_all();
    }

    /// Lets the writes go, if it is still `turn`.
    fn let_go_in_turn(&self, turn: u32) {
        let mut hold = self.1.lock().unwrap();
        if hold.turn == turn {
            hold.held = false;
            drop(hold);
            self.2.notify_all();
        }
    }
}

fn lines() -> &'static Lines {
    static LINES: OnceLock<Arc<Lines>> = OnceLock::new();
    LINES.get_or_init(|| {
        let lines = Arc::new(Lines::default());
        astarot_error_codes::set_cause_sink(lines.clone());
        lines
    })
}

/// This test's turn at the sink, with no line written yet.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    lines().next_turn();
    lines().0.lock().unwrap().clear();
    turn
}

/// The lines written since the last look. Each holds only names and numbers: nothing the stand-in
/// printed (it names `/private/...` files), no path and no sentence.
fn written() -> Vec<String> {
    let written = std::mem::take(&mut *lines().0.lock().unwrap());
    for line in &written {
        assert!(line.chars().all(|c| c.is_ascii_alphanumeric() || " _.-:()".contains(c)), "{line}");
    }
    written
}

/// Lets the sink's writes go in `after`: a net for a close that would wait for a held write without
/// a limit, so that such a close ends and its test fails rather than hangs. Started once the
/// failure is seen, so that a slow start cannot let the write go before the close.
fn let_go_in(after: Duration) {
    let turn = lines().1.lock().unwrap().turn;
    std::thread::spawn(move || {
        std::thread::sleep(after);
        lines().let_go_in_turn(turn);
    });
}

/// Waits for the sink to hold `count` lines, then takes them.
fn written_soon(count: usize) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while lines().0.lock().unwrap().len() < count && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    written()
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("astarot-speech-causes-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        // Beside the stand-in, on its file system, so that `place` can link it.
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path.canonicalize().unwrap())
    }

    /// The options of a speech profile whose model is `<name>.gguf`: the stem picks what the
    /// stand-in does.
    fn options(&self, name: &str, low_latency: bool) -> StartOptions {
        let model = self.0.join(format!("{name}.gguf"));
        std::fs::write(&model, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
        let row = json!({"model": model.to_str().unwrap(), "low_latency": low_latency});
        start_options(&json!({"profiles": {"japanese": row}}), Profile::Japanese).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn launch(binary: impl Into<PathBuf>, timeout: Duration) -> Launch {
    let mut launch = Launch::fixed(binary);
    launch.start_timeout = timeout;
    launch
}

fn server(options: StartOptions, launch: Launch, hooks: Hooks) -> SpeechServer {
    let server = SpeechServer::new(Profile::Japanese, options, launch, hooks);
    server.start().unwrap();
    server
}

fn wait_for(what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !what() {
        assert!(Instant::now() < deadline, "the condition did not come true");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Starts the stand-in with `options`, waits for the start to fail and closes the server, which
/// joins the thread that writes its causes.
fn failed(options: StartOptions, launch: Launch, hooks: Hooks) -> (Option<Code>, Vec<String>) {
    let server = server(options, launch, hooks);
    wait_for(|| server.health().state == State::Failed);
    server.close(SECOND);
    (server.health().error_code, written())
}

/// Puts the stand-in at `to`: a hard link on Unix, never a copy, as `tests/builds.rs` explains.
fn place(to: &Path) {
    #[cfg(unix)]
    std::fs::hard_link(FAKE, to).unwrap();
    #[cfg(not(unix))]
    std::fs::copy(FAKE, to).unwrap();
}

#[test]
fn a_server_that_ends_is_logged_with_its_exit_status_and_speech_cpp_s_own_code() {
    let _turn = turn();
    let folder = Folder::new();
    for (mode, code, line) in [
        ("crash", Code::SpeechServerExited, "speech_server_exited: speech_server.launch: exited (exit status 1)"),
        ("oom", Code::SpeechServerOutOfMemory, "speech_server_out_of_memory: speech_server.launch: out_of_memory (exit status 1)"),
        ("device_option", Code::SpeechServerDeviceFailed, "speech_server_device_failed: speech_server.launch: device (exit status 1)"),
        ("unreadable", Code::SpeechServerModelUnreadable, "speech_server_model_unreadable: speech_server.launch: model_file (exit status 1)"),
        // #2006: the same category of speech.cpp, told by what its line says of the file.
        ("too_new", Code::SpeechServerModelTooNew, "speech_server_model_too_new: speech_server.launch: model_file (exit status 1)"),
        ("unsupported", Code::SpeechServerModelUnsupported, "speech_server_model_unsupported: speech_server.launch: model_file (exit status 1)"),
        // A failure with no code of its own: the code stays `speech_server_exited`, and the log
        // says which it was.
        ("io", Code::SpeechServerExited, "speech_server_exited: speech_server.launch: io (exit status 1)"),
    ] {
        let told = failed(folder.options(mode, false), launch(FAKE, SECOND), Hooks::default());
        assert_eq!(told, (Some(code), vec![line.to_owned()]), "{mode}");
    }
}

#[test]
fn a_vulkan_build_without_its_loader_is_logged_as_such() {
    let _turn = turn();
    let folder = Folder::new();
    let copy = folder.0.join(if cfg!(windows) { "speech.exe" } else { "speech" });
    place(&copy);
    // The stand-in then says what the Linux loader says, and exits with its status.
    std::fs::write(folder.0.join("no-loader"), b"").unwrap();
    let told = failed(folder.options("tts", false), launch(&copy, SECOND), Hooks::default());
    let line = "speech_server_vulkan_missing: speech_server.launch: vulkan_loader_missing (exit status 127)";
    assert_eq!(told, (Some(Code::SpeechServerVulkanMissing), vec![line.to_owned()]));
}

#[test]
fn a_server_that_cannot_be_launched_is_logged_with_the_os_error() {
    let _turn = turn();
    let folder = Folder::new();
    let told = failed(folder.options("tts", false), launch(folder.0.join("no-speech"), SECOND), Hooks::default());
    // The file is not there: ENOENT, and ERROR_FILE_NOT_FOUND on Windows, are both 2.
    let line = "speech_server_launch_failed: speech_server.launch: spawn_failed (os error 2)";
    assert_eq!(told, (Some(Code::SpeechServerLaunchFailed), vec![line.to_owned()]));
}

#[test]
fn a_bundle_that_fails_its_check_is_logged_for_each_folder() {
    let _turn = turn();
    let folder = Folder::new();
    // The Vulkan build's folder holds the stand-in, pinned by another hash; the CPU build's folder
    // is not there.
    let vulkan = folder.0.join("speechcpp");
    std::fs::create_dir(&vulkan).unwrap();
    place(&vulkan.join(EXECUTABLE));
    let meta = json!({"schema": 1, "version": VERSION, "variant": "linux-x64-vulkan"});
    std::fs::write(vulkan.join("bundle.json"), meta.to_string()).unwrap();
    let mut launch = Launch::bundles(vec![vulkan, folder.0.join("speechcpp-cpu")]);
    launch.pins = vec![("linux-x64-vulkan".to_owned(), "0".repeat(64))].into();
    let told = failed(folder.options("tts", false), launch, Hooks::default());
    let lines = [
        "speech_bundle_missing_or_invalid: speech_server.bundle.speechcpp: hash_mismatch",
        // ENOENT, and ERROR_FILE_NOT_FOUND on Windows, are both 2.
        "speech_bundle_missing_or_invalid: speech_server.bundle.speechcpp-cpu: folder_missing (os error 2)",
    ];
    assert_eq!(told, (Some(Code::SpeechBundleMissingOrInvalid), lines.map(String::from).to_vec()));

    // No folder to check.
    let told = failed(folder.options("tts", false), Launch::bundles(Vec::new()), Hooks::default());
    let line = "speech_bundle_missing_or_invalid: speech_server.bundle: no_checked_build";
    assert_eq!(told, (Some(Code::SpeechBundleMissingOrInvalid), vec![line.to_owned()]));
}

#[test]
fn a_server_that_does_not_get_ready_is_logged_with_why() {
    let _turn = turn();
    let folder = Folder::new();
    for (mode, low_latency, timeout, code, line) in [
        ("wait", false, Duration::from_millis(500), Code::SpeechServerStartTimeout, "speech_server_start_timeout: speech_server.ready: not_listening"),
        ("overflow", false, SECOND, Code::SpeechServerProtocol, "speech_server_protocol: speech_server.output: line_too_long"),
        ("badhealth", false, SECOND, Code::SpeechServerReadiness, "speech_server_readiness: speech_server.ready: status (http 500)"),
        ("wrong", false, SECOND, Code::SpeechServerModelTasks, "speech_server_model_tasks: speech_server.ready: tasks_mismatch"),
        // The low-latency standby needs Irodori-TTS on a GPU.
        ("tts", true, SECOND, Code::SpeechServerLowLatencyRequiresGpuIrodori, "speech_server_low_latency_requires_gpu_irodori: speech_server.ready: model_unsupported"),
        ("irodori_cpu", true, SECOND, Code::SpeechServerLowLatencyRequiresGpuIrodori, "speech_server_low_latency_requires_gpu_irodori: speech_server.ready: on_cpu"),
    ] {
        let told = failed(folder.options(mode, low_latency), launch(FAKE, timeout), Hooks::default());
        assert_eq!(told, (Some(code), vec![line.to_owned()]), "{mode}");
    }
}

#[test]
fn a_standby_that_fails_is_logged_and_its_server_stays_ready() {
    let _turn = turn();
    let folder = Folder::new();
    // The stand-in holds the third standby request; the standby gives up on it after 2 s.
    let server = server(folder.options("irodori_standby_hold", true), launch(FAKE, SECOND), Hooks::default());
    wait_for(|| server.health().low_latency.is_some_and(|standby| standby.state == "failed"));
    assert_eq!(server.health().state, State::Ready);
    assert!(server.close(SECOND));
    assert_eq!(server.health().error_code, None);
    // The server's end does not wait for the standby's write, so the line may come a little later.
    assert_eq!(written_soon(1), ["speech_server_low_latency_failed: speech_server.standby: request_failed (io TimedOut)"]);
}

#[test]
fn an_end_hook_that_panics_is_logged_after_the_failure() {
    let _turn = turn();
    let folder = Folder::new();
    let hooks = Hooks { on_end: Some(Box::new(|_| panic!("the owner's hook"))), ..Hooks::default() };
    let server = server(folder.options("crash", false), launch(FAKE, SECOND), hooks);
    wait_for(|| server.health().error_code == Some(Code::SpeechServerNotificationFailed));
    server.close(SECOND);
    assert_eq!(
        written(),
        [
            "speech_server_exited: speech_server.launch: exited (exit status 1)",
            "speech_server_notification_failed: speech_server.hooks: on_end_panicked",
        ]
    );
}

#[test]
fn a_write_that_stalls_neither_holds_a_close_up_nor_changes_its_answer() {
    let _turn = turn();
    let folder = Folder::new();
    lines().hold(true);
    let server = server(folder.options("crash", false), launch(FAKE, SECOND), Hooks::default());
    wait_for(|| server.health().state == State::Failed);
    let_go_in(Duration::from_secs(3));
    // The run ended and its child is gone: the close says so in its time, the write held or not.
    let began = Instant::now();
    assert!(server.close(Duration::from_millis(200)));
    assert!(began.elapsed() < Duration::from_secs(1), "the close took {:?}", began.elapsed());
    // The thread writes once it is let go.
    lines().hold(false);
    assert_eq!(written_soon(1), ["speech_server_exited: speech_server.launch: exited (exit status 1)"]);
}

#[test]
fn a_close_waits_for_a_slow_write_within_its_time_limit() {
    let _turn = turn();
    let folder = Folder::new();
    lines().hold(true);
    let server = server(folder.options("crash", false), launch(FAKE, SECOND), Hooks::default());
    wait_for(|| server.health().state == State::Failed);
    let_go_in(Duration::from_millis(300));
    // The write ends within the close's time: the close waits for it, so the log has the line.
    assert!(server.close(SECOND));
    assert_eq!(written(), ["speech_server_exited: speech_server.launch: exited (exit status 1)"]);
}

#[test]
fn a_standby_whose_write_stalls_still_ends_with_its_server() {
    let _turn = turn();
    let folder = Folder::new();
    lines().hold(true);
    let server = server(folder.options("irodori_standby_hold", true), launch(FAKE, SECOND), Hooks::default());
    wait_for(|| server.health().low_latency.is_some_and(|standby| standby.state == "failed"));
    let_go_in(Duration::from_secs(5));
    // The standby's requests are over, so its end is confirmed though its write is held, and the
    // server's end does not wait for that write either.
    let began = Instant::now();
    assert!(server.close(Duration::from_millis(200)));
    assert!(began.elapsed() < Duration::from_secs(1), "the close took {:?}", began.elapsed());
    assert_eq!((server.health().state, server.health().error_code), (State::Stopped, None));
    lines().hold(false);
    assert_eq!(written_soon(1), ["speech_server_low_latency_failed: speech_server.standby: request_failed (io TimedOut)"]);
}

/// A stand-in whose process is still reported there after its cleanup ended it while `held` is
/// true, as a process slow to go on a loaded PC (#1786), looked for until `limit` has passed.
fn slow_to_go(held: &Arc<AtomicBool>, limit: Duration) -> Launch {
    let mut launch = launch(FAKE, SECOND);
    launch.slow_end = Some(held.clone());
    launch.end_check_limit = limit;
    launch
}

#[test]
fn a_process_still_there_at_the_checks_limit_is_logged_by_the_check() {
    let _turn = turn();
    let folder = Folder::new();
    let held = Arc::new(AtomicBool::new(true));
    let server = server(folder.options("tts", false), slow_to_go(&held, Duration::from_millis(500)), Hooks::default());
    wait_for(|| server.health().state == State::Ready);
    // The stop's waits leave the process to be looked for later, and say nothing of it.
    assert!(!server.close(SECOND));
    wait_for(|| server.health().state == State::Failed);
    // The check gives up at its limit and says why, once: not the stop's `child_not_ended`.
    assert_eq!(written_soon(1), ["speech_server_cleanup_unconfirmed: speech_server.cleanup: child_not_gone_by_limit"]);
    held.store(false, Ordering::SeqCst);
}

#[test]
fn a_process_found_gone_by_the_check_writes_nothing() {
    let _turn = turn();
    let folder = Folder::new();
    let held = Arc::new(AtomicBool::new(true));
    let server = server(folder.options("tts", false), slow_to_go(&held, Duration::from_secs(600)), Hooks::default());
    wait_for(|| server.health().state == State::Ready);
    assert!(!server.close(SECOND));
    assert_eq!(server.health().state, State::Stopping);
    held.store(false, Ordering::SeqCst);
    wait_for(|| server.health().state == State::Stopped);
    assert!(server.close(Duration::ZERO));
    assert_eq!(written(), Vec::<String>::new());
}

#[test]
fn a_stopped_server_writes_nothing() {
    let _turn = turn();
    let folder = Folder::new();
    // Stopped while it loads, and after it was ready.
    let loading = server(folder.options("wait", false), launch(FAKE, Duration::from_secs(20)), Hooks::default());
    wait_for(|| loading.pid().is_some());
    assert!(loading.close(SECOND));
    let ready = server(folder.options("tts", false), launch(FAKE, SECOND), Hooks::default());
    wait_for(|| ready.health().state == State::Ready);
    assert!(ready.close(SECOND));
    assert_eq!((loading.health().state, ready.health().state), (State::Stopped, State::Stopped));
    assert_eq!(written(), Vec::<String>::new());
}
