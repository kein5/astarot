//! DIAG (Issue #1073, never merged): whether a receive that its own 20 ms socket timeout cut short
//! loses bytes on this OS. Until 2026-11-29 (8288683ef) the TTS client read a speech this way: a
//! socket timeout of at most 20 ms, a blocking `recv`, and again on `TimedOut`. Microsoft's
//! documentation of `SO_RCVTIMEO` says a blocking receive that times out leaves the socket in an
//! indeterminate state, with a potential for data loss. The read of `astarot-net-transport`
//! (poll, then `recv` only when there is data) is run the same way as the control.
//!
//! Each connection gets a chunked answer shaped like the fake speech.cpp server's: a head, then 25
//! chunks of 960 bytes, then the last chunk, written with a gap before each chunk. The client
//! reads until the server closes and compares every byte. Environment: `DIAG_ITER` connections per
//! thread (default 200), `DIAG_THREADS` threads (default 8).

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use astarot_net_transport::{Cancel, Socket};

const CHUNKS: usize = 25;
const CHUNK: usize = 960;

#[derive(Clone, Copy, Debug)]
enum Gaps {
    /// `sleep(0)` before each chunk, as the fake server with no pace.
    Zero,
    /// 0 to 25 ms before each chunk.
    Jitter,
    /// 18 to 22 ms before each chunk: around the 20 ms receive timeout.
    Boundary,
    /// Within 15 ms either side of the receive timeout this OS really waits for a 20 ms socket
    /// timeout (measured first): a timeout and the next chunk then meet now and then.
    Around(Duration),
}

fn env(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn expected_with(chunks: usize) -> Vec<u8> {
    let body: Vec<u8> = (0..chunks * CHUNK).map(|i| (i % 251) as u8).collect();
    let mut answer = b"HTTP/1.1 200 X\r\nContent-Type: audio/pcm\r\nTransfer-Encoding: chunked\r\nConnection: close\r\nX-Sample-Rate: 24000\r\n\r\n".to_vec();
    for chunk in body.chunks(CHUNK) {
        answer.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
        answer.extend_from_slice(chunk);
        answer.extend_from_slice(b"\r\n");
    }
    answer.extend_from_slice(b"0\r\n\r\n");
    answer
}

/// A server that answers every connection the same way, with `gaps` before each chunk.
fn serve(gaps: Gaps, chunks: usize) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seed = Arc::new(AtomicU64::new(0x9e37_79b9_7f4a_7c15));
    thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut socket) = socket else { continue };
            let seed = seed.clone();
            thread::spawn(move || {
                socket.set_nodelay(true).unwrap();
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                while !request.ends_with(b"\r\n\r\n") {
                    if socket.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    request.push(byte[0]);
                }
                let answer = expected_with(chunks);
                let head_end = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                if socket.write_all(&answer[..head_end]).is_err() {
                    return;
                }
                let mut at = head_end;
                let piece = format!("{:x}\r\n", CHUNK).len() + CHUNK + 2;
                for _ in 0..chunks {
                    let r = seed.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 40;
                    let gap = match gaps {
                        Gaps::Zero => Duration::ZERO,
                        Gaps::Jitter => Duration::from_micros(r % 25_001),
                        Gaps::Boundary => Duration::from_micros(18_000 + r % 4_001),
                        Gaps::Around(timeout) => (timeout + Duration::from_micros(r % 30_001)).saturating_sub(Duration::from_millis(15)),
                    };
                    thread::sleep(gap);
                    if socket.write_all(&answer[at..at + piece]).is_err() {
                        return;
                    }
                    at += piece;
                }
                let _ = socket.write_all(&answer[at..]);
            });
        }
    });
    port
}

fn connect(port: u16) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_nodelay(true).unwrap();
    (&stream).write_all(b"GET /v1/audio/speech HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
    stream
}

/// The TTS client's receive until 2026-11-29: at most 20 ms of socket timeout, then again.
fn old_read(port: u16) -> Result<(Vec<u8>, u64), String> {
    let stream = connect(port);
    let deadline = Instant::now() + Duration::from_secs(5);
    let (mut received, mut timeouts) = (Vec::new(), 0u64);
    let mut chunk = [0u8; 8192];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(format!("deadline after {} bytes, {timeouts} timeouts", received.len()));
        }
        stream.set_read_timeout(Some(remaining.min(Duration::from_millis(20)))).unwrap();
        match (&stream).read(&mut chunk) {
            Ok(0) => return Ok((received, timeouts)),
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => timeouts += 1,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(format!("{:?} (os {:?}) after {} bytes, {timeouts} timeouts", error.kind(), error.raw_os_error(), received.len())),
        }
    }
}

/// The read of `astarot-net-transport` since 2026-11-29: poll in 20 ms slices, then `recv`.
fn new_read(port: u16) -> Result<(Vec<u8>, u64), String> {
    let mut socket = Socket::new(connect(port), Cancel::new());
    socket.set_read_wait(Some(Duration::from_secs(5)));
    let mut received = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match socket.read(&mut chunk) {
            Ok(0) => return Ok((received, 0)),
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error) => return Err(format!("{:?} (os {:?}) after {} bytes", error.kind(), error.raw_os_error(), received.len())),
        }
    }
}

fn run(name: &str, gaps: Gaps, read: fn(u16) -> Result<(Vec<u8>, u64), String>) {
    run_with(name, gaps, CHUNKS, env("DIAG_ITER", 200), read);
}

fn run_with(name: &str, gaps: Gaps, chunks: usize, iterations: usize, read: fn(u16) -> Result<(Vec<u8>, u64), String>) {
    let threads = env("DIAG_THREADS", 8);
    let port = serve(gaps, chunks);
    let want = Arc::new(expected_with(chunks));
    let started = Instant::now();
    let results: Vec<(u64, u64, u64, Vec<String>)> = (0..threads)
        .map(|_| {
            let want = want.clone();
            thread::spawn(move || {
                let (mut ok, mut bad, mut timeouts, mut notes) = (0u64, 0u64, 0u64, Vec::new());
                for _ in 0..iterations {
                    match read(port) {
                        Ok((got, t)) => {
                            timeouts += t;
                            if got == *want {
                                ok += 1;
                            } else {
                                bad += 1;
                                let first = got.iter().zip(want.iter()).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
                                notes.push(format!("mismatch: got {} of {} bytes, first difference at {first}, {t} timeouts", got.len(), want.len()));
                            }
                        }
                        Err(error) => {
                            bad += 1;
                            notes.push(format!("error: {error}"));
                        }
                    }
                }
                (ok, bad, timeouts, notes)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    let ok: u64 = results.iter().map(|r| r.0).sum();
    let bad: u64 = results.iter().map(|r| r.1).sum();
    let timeouts: u64 = results.iter().map(|r| r.2).sum();
    let notes: Vec<&String> = results.iter().flat_map(|r| r.3.iter()).collect();
    eprintln!("DIAG1073 {name} gaps={gaps:?} os={} connections={} ok={ok} bad={bad} receive_timeouts={timeouts} seconds={:.1}", std::env::consts::OS, ok + bad, started.elapsed().as_secs_f64());
    for note in notes.iter().take(20) {
        eprintln!("DIAG1073 {name} gaps={gaps:?} {note}");
    }
}

#[test]
fn old_read_zero_gaps() {
    run("old_read", Gaps::Zero, old_read);
}

#[test]
fn old_read_jitter() {
    run("old_read", Gaps::Jitter, old_read);
}

#[test]
fn old_read_boundary() {
    run("old_read", Gaps::Boundary, old_read);
}

#[test]
fn new_read_zero_gaps() {
    run("new_read", Gaps::Zero, new_read);
}

#[test]
fn new_read_jitter() {
    run("new_read", Gaps::Jitter, new_read);
}

#[test]
fn new_read_boundary() {
    run("new_read", Gaps::Boundary, new_read);
}

/// How long a blocking receive with a 20 ms socket timeout really waits here, when no data comes
/// (the median of 9).
fn measured_timeout() -> Duration {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let _peer = listener.accept().unwrap();
    let mut waits: Vec<Duration> = (0..9)
        .map(|_| {
            stream.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
            let started = Instant::now();
            let error = (&stream).read(&mut [0u8; 16]).expect_err("nothing was sent");
            assert!(matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut), "{error:?}");
            started.elapsed()
        })
        .collect();
    waits.sort();
    eprintln!("DIAG1073 a 20 ms socket timeout waited {:?} (min {:?}, max {:?}) on {}", waits[4], waits[0], waits[8], std::env::consts::OS);
    waits[4]
}

#[test]
fn old_read_around_the_measured_timeout() {
    let timeout = measured_timeout();
    run_with("old_read", Gaps::Around(timeout), env("DIAG_AROUND_CHUNKS", 6), env("DIAG_AROUND_ITER", 40), old_read);
}

#[test]
fn new_read_around_the_measured_timeout() {
    let timeout = measured_timeout();
    run_with("new_read", Gaps::Around(timeout), env("DIAG_AROUND_CHUNKS", 6), env("DIAG_AROUND_ITER", 40), new_read);
}
