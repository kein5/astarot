//! Runs the backend core for the screens in a browser (the integration tests, ADR-017).
//!
//! It is not the app's IPC or event delivery, which Scirlin is held for.
//!
//! astarot-browser-core-bridge --state <settings folder> [--port <port>]
//!
//! It listens on 127.0.0.1 and prints `ws://127.0.0.1:<port>` once ready. Over the WebSocket the
//! page's stand-in for Tauri's IPC sends what the app's `backend_start`, `backend_write` and
//! `backend_kill` commands carry (`src-tauri/src/backend_host.rs`), as JSON text frames:
//!
//! - `{"op": "start"}`: a new run of the core on the settings folder, answered `{"op": "started"}`.
//!   A run that is still going is stopped first, its settings saved.
//! - `{"op": "write", "line": "..."}`: one request line.
//! - `{"op": "kill"}`: the run ends.
//!
//! The core answers with `{"op": "line", "line": "..."}` and, when the run ends,
//! `{"op": "exit", "code": n}`. When the page goes away, or standard input closes, the run is
//! stopped and its settings saved, as the app does when it quits.

mod services;

use serde_json::{Value, json};
use std::io::{self, Read};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tungstenite::{Message, WebSocket};
use astarot_core::config::{Environment, Platform};
use astarot_core::{Backend, Options, Sink};

/// How long a stopping run may take to save its settings.
const STOP_LIMIT: Duration = Duration::from_secs(15);
/// How long a page's connection waits for a line of the core before it reads the page again: a
/// frame from the page waits at most this long to be read. The core's lines go out at once.
const TURN: Duration = Duration::from_millis(5);

struct Args {
    state: PathBuf,
    port: u16,
}

fn args() -> Args {
    let mut state = None;
    let mut port = 0;
    let mut list = std::env::args().skip(1);
    while let Some(flag) = list.next() {
        let value = list.next().unwrap_or_else(|| usage(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--state" => state = Some(PathBuf::from(value)),
            "--port" => port = value.parse().unwrap_or_else(|_| usage("--port needs a number")),
            _ => usage(&format!("unknown argument {flag}")),
        }
    }
    Args { state: state.unwrap_or_else(|| usage("--state is required")), port }
}

fn usage(problem: &str) -> ! {
    eprintln!("{problem}\nusage: astarot-browser-core-bridge --state <settings folder> [--port <port>]");
    std::process::exit(2);
}

/// The folders of a run, all inside the test's settings folder.
fn environment(state: &PathBuf) -> Environment {
    Environment {
        version: "0.0.0".into(),
        state_dir: state.clone(),
        app_dir: state.join("app"),
        data_dir: state.join("data"),
        platform: Platform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    }
}

/// The run of the core, shared by the connections one after another.
type Current = Arc<Mutex<Option<Backend>>>;

fn stop(current: &Current) {
    if let Some(backend) = current.lock().unwrap().take() {
        backend.kill_and_wait(STOP_LIMIT);
    }
}

fn start(state: &PathBuf, current: &Current, to_page: Sender<Value>) {
    stop(current);
    let lines = to_page.clone();
    let sink = Sink {
        line: Arc::new(move |line| {
            let _ = lines.send(json!({"op": "line", "line": line}));
        }),
        exit: Arc::new(move |code| {
            let _ = to_page.send(json!({"op": "exit", "code": code}));
        }),
    };
    let mut options = Options::new(environment(state));
    options.services = services::stand_ins(state);
    *current.lock().unwrap() = Some(Backend::start(options, sink));
}

/// One page: its frames in, the core's lines out, until it goes away.
///
/// This thread alone holds the connection's socket (#1419). A second handle to it, made by
/// `try_clone` for a thread of its own to write the core's lines, can be inherited on Windows
/// (rust-lang/rust#70719), and a child process takes every handle that can be: one the core
/// started while the page was open (the file manager, a helper of the speech servers) kept the
/// connection open after the bridge had closed it, as in the OBS server (#1073).
fn serve(stream: TcpStream, state: &PathBuf, current: &Current) {
    let Ok(mut socket) = tungstenite::accept(stream) else { return };
    // From here on a read with nothing to read gives way to the core's lines.
    if socket.get_ref().set_nonblocking(true).is_err() {
        return;
    }
    let (to_page, outgoing) = channel::<Value>();
    converse(&mut socket, &outgoing, |text| answer(text, state, current, &to_page));
    // The page went away: the run stops and saves its settings, as when the app quits.
    stop(current);
}

/// Whether a WebSocket error only says that the socket has nothing to give, or can take nothing,
/// now.
fn would_block(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(error) if error.kind() == io::ErrorKind::WouldBlock)
}

/// Gives the page's text frames to `answer` and sends it what comes from `outgoing`, on a socket
/// in non-blocking mode, until the page has closed the connection or it fails.
fn converse(socket: &mut WebSocket<TcpStream>, outgoing: &Receiver<Value>, mut answer: impl FnMut(&str)) {
    loop {
        // All the page has sent. `read` answers a ping itself, and replies to a close: the read
        // after that reply ends with ConnectionClosed.
        match socket.read() {
            Ok(Message::Text(text)) => {
                answer(text.as_str());
                continue;
            }
            Ok(_) => continue,
            Err(error) if would_block(&error) => {}
            Err(_) => return,
        }
        // Then all the core has said, waiting up to TURN for it.
        let mut next = match outgoing.recv_timeout(TURN) {
            Ok(value) => Some(value),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(value) = next {
            // Nothing goes out after the page's close but the reply to it.
            if socket.can_write() {
                match socket.write(Message::text(value.to_string())) {
                    Ok(()) => {}
                    // Kept, and sent by a flush below or later.
                    Err(error) if would_block(&error) => {}
                    Err(_) => return,
                }
            }
            next = outgoing.try_recv().ok();
        }
        match socket.flush() {
            Ok(()) => {}
            Err(error) if would_block(&error) => {}
            Err(_) => return,
        }
    }
}

/// What one text frame of the page asks for.
fn answer(text: &str, state: &PathBuf, current: &Current, to_page: &Sender<Value>) {
    let Ok(request) = serde_json::from_str::<Value>(text) else { return };
    match request["op"].as_str() {
        Some("start") => {
            start(state, current, to_page.clone());
            let _ = to_page.send(json!({"op": "started"}));
        }
        Some("write") => {
            if let (Some(line), Some(backend)) = (request["line"].as_str(), current.lock().unwrap().as_ref()) {
                backend.write_line(line);
            }
        }
        Some("kill") => {
            if let Some(backend) = current.lock().unwrap().as_ref() {
                backend.kill();
            }
        }
        _ => {}
    }
}

fn main() {
    let Args { state, port } = args();
    std::fs::create_dir_all(&state).unwrap_or_else(|error| usage(&format!("cannot make {}: {error}", state.display())));
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|error| usage(&format!("cannot listen: {error}")));
    let current: Current = Arc::new(Mutex::new(None));
    // Standard input closing is the test's request to stop: the run saves its settings first.
    let stopping = Arc::clone(&current);
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        stop(&stopping);
        std::process::exit(0);
    });
    println!("ws://{}", listener.local_addr().expect("a listening address"));
    for stream in listener.incoming().flatten() {
        serve(stream, &state, &current);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use std::thread::JoinHandle;
    use std::time::Instant;

    /// A settings folder of the test's own, removed when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("astarot-browser-core-bridge-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The bridge on a port of its own, serving one page on a thread of its own. The thread ends
    /// once the page has gone and the run, if any, has stopped.
    fn bridge(state: PathBuf) -> (u16, JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve(stream, &state, &Arc::new(Mutex::new(None)));
        });
        (port, served)
    }

    /// A page connected to the bridge on `port`. When this returns, the handshake is done, so the
    /// bridge has taken the connection. Each read of the page waits at most 5 seconds.
    fn page(port: u16) -> WebSocket<TcpStream> {
        let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tungstenite::client(format!("ws://127.0.0.1:{port}"), tcp).unwrap().0
    }

    fn send(page: &mut WebSocket<TcpStream>, frame: Value) {
        page.send(Message::text(frame.to_string())).unwrap();
    }

    /// The bridge's frames, up to the first one `wanted` picks.
    fn until(page: &mut WebSocket<TcpStream>, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            if let Message::Text(text) = page.read().unwrap() {
                let frame: Value = serde_json::from_str(text.as_str()).unwrap();
                if wanted(&frame) {
                    return frame;
                }
            }
        }
    }

    /// Closes the page's side and reads on until the connection ends: whether the bridge replied
    /// to the close, and the error the last read ended with. ConnectionClosed is a connection the
    /// bridge has closed; an I/O error that the read ran out of time is one still open.
    fn close(page: &mut WebSocket<TcpStream>) -> (bool, tungstenite::Error) {
        page.close(None).unwrap();
        let mut replied = false;
        loop {
            match page.read() {
                Ok(Message::Close(_)) => replied = true,
                Ok(_) => {}
                Err(error) => return (replied, error),
            }
        }
    }

    /// A process that waits about 10 seconds, started the way the core starts the file manager
    /// or a helper. A child process on Windows takes every handle of ours that can be inherited.
    fn waiting_child() -> Child {
        let mut command = if cfg!(windows) {
            let mut ping = Command::new("ping");
            ping.args(["-n", "11", "127.0.0.1"]);
            ping
        } else {
            let mut sleep = Command::new("sleep");
            sleep.arg("10");
            sleep
        };
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
    }

    #[test]
    fn a_page_runs_the_core_hears_its_end_and_stops_it_when_it_goes() {
        let folder = Folder::new("runs");
        let (port, served) = bridge(folder.0.clone());
        let mut page = page(port);
        send(&mut page, json!({"op": "start"}));
        until(&mut page, |frame| frame["op"] == "started");
        let request = astarot_core::protocol::request_line("/get/data/version", None);
        send(&mut page, json!({"op": "write", "line": request}));
        let answer = until(&mut page, |frame| {
            frame["op"] == "line"
                && frame["line"].as_str().and_then(|line| serde_json::from_str::<Value>(line).ok()).is_some_and(|line| line["endpoint"] == "/get/data/version")
        });
        let line: Value = serde_json::from_str(answer["line"].as_str().unwrap()).unwrap();
        assert_eq!(line["status"], 200, "{line}");
        // A run the page kills ends, and the page hears it; the next start is a new run.
        send(&mut page, json!({"op": "kill"}));
        assert_eq!(until(&mut page, |frame| frame["op"] == "exit")["code"], -1);
        send(&mut page, json!({"op": "start"}));
        until(&mut page, |frame| frame["op"] == "started");
        let (replied, end) = close(&mut page);
        assert!(replied, "the bridge did not reply to the page's close");
        assert!(matches!(end, tungstenite::Error::ConnectionClosed), "the connection did not end with the close: {end:?}");
        served.join().unwrap();
        // The run stopped with the page and saved its settings, as when the app quits.
        assert!(folder.0.join("config.json").is_file(), "no settings were saved");
    }

    // The socket is in non-blocking mode: what the page cannot take yet is kept, and goes out
    // as the page reads, in order.
    #[test]
    fn the_core_s_lines_wait_for_a_page_that_reads_slowly_and_come_in_order() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        // Each line is handed over only when the bridge takes it, so the page starts to read
        // only after the bridge has taken the last one, and has found the socket full.
        let (to_page, outgoing) = std::sync::mpsc::sync_channel::<Value>(0);
        let served = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            socket.get_ref().set_nonblocking(true).unwrap();
            converse(&mut socket, &outgoing, |_| {});
        });
        let mut page = page(port);
        // 32 MiB, far more than the two sockets hold, while the page reads nothing.
        let text = "x".repeat(64 * 1024);
        for index in 0..512 {
            to_page.send(json!({"index": index, "text": text})).unwrap();
        }
        std::thread::sleep(Duration::from_millis(200));
        for index in 0..512 {
            assert_eq!(until(&mut page, |_| true)["index"], index);
        }
        let (replied, end) = close(&mut page);
        assert!(replied, "the bridge did not reply to the page's close");
        assert!(matches!(end, tungstenite::Error::ConnectionClosed), "the connection did not end with the close: {end:?}");
        served.join().unwrap();
    }

    // #1419, as #1073 in the OBS server: a process started while a page is open must not keep
    // the page's connection open once the bridge has closed it. On Windows a child process takes
    // every handle that can be inherited, and a socket's copy made by `try_clone` can be
    // (rust-lang/rust#70719). The bridge gave such a copy to the thread that wrote the core's
    // lines, so the connection stayed open in the child until the child exited.
    #[test]
    fn a_child_process_started_while_a_page_is_open_does_not_keep_its_connection() {
        let folder = Folder::new("child");
        let (port, served) = bridge(folder.0.clone());
        let mut page = page(port);
        let mut child = waiting_child();
        let started = Instant::now();
        let (replied, end) = close(&mut page);
        let waited = started.elapsed();
        let child_running = child.try_wait().unwrap().is_none();
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            matches!(end, tungstenite::Error::ConnectionClosed),
            "the connection did not end with the close: {end:?} after {waited:?}"
        );
        assert!(child_running, "the child exited before the connection ended, so nothing was checked");
        assert!(replied, "the bridge did not reply to the page's close");
        served.join().unwrap();
    }
}
