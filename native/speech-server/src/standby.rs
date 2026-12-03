//! Optional bounded warm requests to an owned Irodori-TTS GPU server.
//!
//! Generated audio is discarded here: no router, user text, microphone or queue. This
//! trades idle power for latency; it is never enabled by default. Why a standby failed goes to the
//! diagnostic log as its thread's last step (`crate::cause`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use astarot_error_codes::{Detail, DiagnosticCause};
use astarot_server_runner::http::{request, Body, Cancel, Response};

use crate::cause::{Failure, STANDBY};
use crate::warmup::speech_request;
use crate::Code;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    /// `warming`, `ready`, `failed` or `stopped`.
    pub state: &'static str,
    pub completed: u64,
    pub error_code: Option<Code>,
}

struct Shared {
    health: Health,
    token: Option<Arc<Cancel>>,
    thread: Option<JoinHandle<()>>,
    started: bool,
    /// The requests are over: nothing of the standby touches the server any more.
    finished: bool,
    /// After `finished`: the cause of a failure is written too, and the thread is about to return.
    written: bool,
}

struct Inner {
    port: u16,
    interval: Duration,
    stop: AtomicBool,
    shared: Mutex<Shared>,
    changed: Condvar,
}

pub struct LowLatencyStandby {
    inner: Arc<Inner>,
}

impl LowLatencyStandby {
    pub fn new(port: u16) -> LowLatencyStandby {
        LowLatencyStandby::with_interval(port, Duration::from_millis(100))
    }

    pub fn with_interval(port: u16, interval: Duration) -> LowLatencyStandby {
        let health = Health { state: "warming", completed: 0, error_code: None };
        let shared = Shared { health, token: None, thread: None, started: false, finished: false, written: false };
        LowLatencyStandby {
            inner: Arc::new(Inner {
                port,
                interval,
                stop: AtomicBool::new(false),
                shared: Mutex::new(shared),
                changed: Condvar::new(),
            }),
        }
    }

    pub fn health(&self) -> Health {
        self.inner.shared.lock().unwrap().health.clone()
    }

    pub fn start(&self) -> Result<(), Code> {
        let mut shared = self.inner.shared.lock().unwrap();
        if shared.started || self.inner.stop.load(Ordering::SeqCst) {
            return Err(Code::LowLatencySingleUse);
        }
        shared.started = true;
        let inner = self.inner.clone();
        let thread = std::thread::Builder::new().name("astarot-standby".into()).spawn(move || inner.run());
        match thread {
            Ok(thread) => shared.thread = Some(thread),
            Err(error) => {
                shared.finished = true;
                shared.written = true;
                shared.health = Health { state: "failed", completed: 0, error_code: Some(Code::SpeechServerLowLatencyFailed) };
                drop(shared);
                Failure::io(Code::SpeechServerLowLatencyFailed, STANDBY, "thread_spawn_failed", &error).report();
            }
        }
        Ok(())
    }

    /// Stop the requests. False when they did not end within `timeout`. The cause a failed standby
    /// writes after them does not change the answer: the thread is joined once it is written within
    /// the time left, and is left to end by itself otherwise.
    pub fn close(&self, timeout: Duration) -> bool {
        self.inner.stop.store(true, Ordering::SeqCst);
        let mut shared = self.inner.shared.lock().unwrap();
        if let Some(token) = shared.token.clone() {
            token.cancel();
        }
        self.inner.changed.notify_all();
        if !shared.started {
            return true;
        }
        let deadline = Instant::now() + timeout;
        while !shared.finished {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { return false };
            shared = self.inner.changed.wait_timeout(shared, remaining).unwrap().0;
        }
        while !shared.written {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { break };
            shared = self.inner.changed.wait_timeout(shared, remaining).unwrap().0;
        }
        let written = shared.written;
        if let Some(thread) = shared.thread.take() {
            drop(shared);
            if written {
                let _ = thread.join();
            }
        }
        true
    }
}

/// Why a standby request failed: its I/O error's number or kind, or the HTTP status the server
/// answered with.
fn request_cause(answer: &std::io::Result<Response>) -> DiagnosticCause {
    match answer {
        Err(error) => DiagnosticCause::io(STANDBY, "request_failed", error),
        Ok(response) => DiagnosticCause::new(STANDBY, "status").with(Detail::HttpStatus(response.status)),
    }
}

impl Inner {
    fn run(&self) {
        // The standby is Irodori-TTS's, in the Japanese profile (`PROFILES`).
        let body = speech_request("あ。", "ja", Some(0));
        let mut failed = None;
        while !self.stop.load(Ordering::SeqCst) {
            let token = Arc::new(Cancel::new());
            {
                let mut shared = self.shared.lock().unwrap();
                if self.stop.load(Ordering::SeqCst) {
                    break;
                }
                shared.token = Some(token.clone());
            }
            // Bound the entire discard operation, including a stalled body.
            let deadline = Instant::now() + Duration::from_secs(2);
            let answer = request(
                self.port,
                "POST",
                "/v1/audio/speech",
                Some(("application/json", &body)),
                Body::Discard,
                deadline,
                Some(&token),
            );
            let spoken = answer.as_ref().is_ok_and(|response| response.status == 200);
            let mut shared = self.shared.lock().unwrap();
            shared.token = None;
            if !spoken || token.is_cancelled() {
                failed = (!self.stop.load(Ordering::SeqCst)).then(|| request_cause(&answer));
                break;
            }
            shared.health.state = "ready";
            shared.health.completed += 1;
            let (_shared, _) =
                self.changed.wait_timeout_while(shared, self.interval, |_| !self.stop.load(Ordering::SeqCst)).unwrap();
        }
        let mut shared = self.shared.lock().unwrap();
        shared.token = None;
        if self.stop.load(Ordering::SeqCst) {
            shared.health.state = "stopped";
            shared.health.error_code = None;
            failed = None;
        } else if failed.is_some() {
            shared.health.state = "failed";
            shared.health.error_code = Some(Code::SpeechServerLowLatencyFailed);
        }
        shared.finished = true;
        self.changed.notify_all();
        // The thread's last step. A slow write changes no answer: a `close` joins this thread
        // only once it has written, within its time limit.
        if let Some(cause) = failed {
            drop(shared);
            Failure { code: Code::SpeechServerLowLatencyFailed, cause }.report();
            shared = self.shared.lock().unwrap();
        }
        shared.written = true;
        self.changed.notify_all();
    }
}
