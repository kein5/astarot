//! Why a server failed reaches the diagnostic log (#1796): one line per failure,
//! `CODE: origin: reason (detail)`, through the process-wide sink of `astarot-error-codes`. What
//! the server printed, the model's path and the key never do. Real processes through the stand-in
//! (`fake-llama`); no model, GPU or translation.
//!
//! The sink is the process's, so the tests here take turns ([`turn`]): the lines a test reads are
//! those of its own servers.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use astarot_error_codes::{CauseSink, DiagnosticCause};
use astarot_llama_server::{Code, Device, LlamaServer, Options, State};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-llama");
const WAIT: Duration = Duration::from_secs(10);

/// The process's sink. While `held`, a write waits, as a write to a log that stalls would.
#[derive(Default)]
struct Lines(Mutex<Vec<String>>, Mutex<bool>, Condvar);

impl CauseSink for Lines {
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
        drop(self.2.wait_while(self.1.lock().unwrap(), |held| *held).unwrap());
        self.0.lock().unwrap().push(format!("{code}: {cause}"));
    }
}

impl Lines {
    fn hold(&self, held: bool) {
        *self.1.lock().unwrap() = held;
        self.2.notify_all();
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
    lines().hold(false);
    lines().0.lock().unwrap().clear();
    turn
}

/// The lines written since the last look. Each holds only names and numbers: nothing the stand-in
/// printed (the model's path), no key and no sentence.
fn written() -> Vec<String> {
    let written = std::mem::take(&mut *lines().0.lock().unwrap());
    for line in &written {
        assert!(line.chars().all(|c| c.is_ascii_alphanumeric() || " _.-:()".contains(c)), "{line}");
        assert!(!line.contains("key"), "{line}");
    }
    written
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("astarot-llama-causes-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path.canonicalize().unwrap())
    }

    /// The options of a server whose model is `<name>.gguf`: the stem picks what the stand-in does.
    fn options(&self, name: &str) -> Options {
        let model = self.0.join(format!("{name}.gguf"));
        std::fs::write(&model, b"GGUF\x03\0\0\0").unwrap();
        Options { binary: FAKE.into(), model, device: Device::Cpu, api_key: "key-for-this-start".into(), environment: None, start_timeout: WAIT }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Starts a server with `options`, waits for its start to fail and closes it, which joins the
/// thread that writes its causes.
fn failed(options: Options) -> (Code, Vec<String>) {
    let server = LlamaServer::new(options, None);
    server.start().unwrap();
    let code = server.wait_ready(WAIT).unwrap_err();
    server.close(WAIT);
    assert_eq!(server.health().state, State::Failed);
    (code, written())
}

#[test]
fn a_server_that_ends_is_logged_with_its_exit_status() {
    let _turn = turn();
    let folder = Folder::new();
    for (mode, code, line) in [
        ("crash", Code::LlamaServerExited, "llama_server_exited: llama_server.launch: exited (exit status 1)"),
        ("oom", Code::LlamaServerOutOfMemory, "llama_server_out_of_memory: llama_server.launch: exited (exit status 1)"),
        ("bad_model", Code::LlamaServerModelInvalid, "llama_server_model_invalid: llama_server.launch: exited (exit status 1)"),
    ] {
        assert_eq!(failed(folder.options(mode)), (code, vec![line.to_owned()]), "{mode}");
    }
}

#[test]
fn a_server_that_ends_after_it_was_ready_is_logged_with_its_exit_status() {
    let _turn = turn();
    let folder = Folder::new();
    let server = LlamaServer::new(folder.options("die"), None);
    server.start().unwrap();
    let base = server.wait_ready(WAIT).unwrap();
    // `die` ends with 3 after its first completion; the request's answer does not matter here.
    let address = base.strip_prefix("http://").unwrap();
    if let Ok(mut stream) = std::net::TcpStream::connect(address) {
        use std::io::{Read, Write};
        let body = r#"{"prompt":"x"}"#;
        let head = format!(
            "POST /completion HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer key-for-this-start\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.read_to_end(&mut Vec::new());
    }
    let deadline = std::time::Instant::now() + WAIT;
    while server.health().state != State::Failed {
        assert!(std::time::Instant::now() < deadline, "the server did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
    server.close(WAIT);
    assert_eq!(written(), ["llama_server_exited: llama_server.launch: exited (exit status 3)"]);
}

#[test]
fn a_server_that_cannot_be_launched_is_logged_with_the_os_error() {
    let _turn = turn();
    let folder = Folder::new();
    let mut options = folder.options("ok");
    options.binary = folder.0.join("no-llama-server");
    // The file is not there: ENOENT, and ERROR_FILE_NOT_FOUND on Windows, are both 2.
    let line = "llama_server_launch_failed: llama_server.launch: spawn_failed (os error 2)";
    assert_eq!(failed(options), (Code::LlamaServerLaunchFailed, vec![line.to_owned()]));
}

#[test]
fn a_server_that_does_not_get_ready_is_logged_with_why() {
    let _turn = turn();
    let folder = Folder::new();
    let mut slow = folder.options("wait");
    slow.start_timeout = Duration::from_millis(500);
    let line = "llama_server_start_timeout: llama_server.ready: not_listening";
    assert_eq!(failed(slow), (Code::LlamaServerStartTimeout, vec![line.to_owned()]));
    let line = "llama_server_readiness: llama_server.ready: status (http 500)";
    assert_eq!(failed(folder.options("bad_health")), (Code::LlamaServerReadiness, vec![line.to_owned()]));
    let line = "llama_server_protocol: llama_server.output: line_too_long";
    assert_eq!(failed(folder.options("overflow")), (Code::LlamaServerProtocol, vec![line.to_owned()]));
}

#[test]
fn a_write_that_stalls_holds_a_close_up_only_within_its_time_limit() {
    let _turn = turn();
    let folder = Folder::new();
    lines().hold(true);
    // Let the write go later, so that a close that waited for it without a limit would end too.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        lines().hold(false);
    });
    let server = LlamaServer::new(folder.options("crash"), None);
    server.start().unwrap();
    // The end was told before the write: the owner's wait, and a close that gives up in its time.
    assert_eq!(server.wait_ready(WAIT), Err(Code::LlamaServerExited));
    let began = Instant::now();
    assert!(!server.close(Duration::from_millis(200)));
    assert!(began.elapsed() < Duration::from_secs(1), "the close took {:?}", began.elapsed());
    assert!(server.close(WAIT));
    assert_eq!(written(), ["llama_server_exited: llama_server.launch: exited (exit status 1)"]);
}

#[test]
fn a_stopped_server_writes_nothing() {
    let _turn = turn();
    let folder = Folder::new();
    // Stopped while it loads, and after it was ready.
    let loading = LlamaServer::new(folder.options("wait"), None);
    loading.start().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(loading.close(WAIT));
    let ready = LlamaServer::new(folder.options("ok"), None);
    ready.start().unwrap();
    ready.wait_ready(WAIT).unwrap();
    assert!(ready.close(WAIT));
    assert_eq!((loading.health().state, ready.health().state), (State::Stopped, State::Stopped));
    assert_eq!(written(), Vec::<String>::new());
}
