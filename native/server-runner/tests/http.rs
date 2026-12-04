//! What the loopback client does with a body at its limit, over it and thrown away, beside the
//! tests in `src/http.rs`.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use astarot_server_runner::http::{request, Body};

/// A loopback server that reads the request, then writes `reply` and holds the connection
/// until the test ends.
fn serve(reply: &'static [u8]) -> (u16, mpsc::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (hold, held) = mpsc::channel::<()>();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        stream.write_all(reply).unwrap();
        let _ = held.recv();
    });
    (port, hold)
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

#[test]
fn a_body_of_exactly_its_limit_is_kept() {
    let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc");
    assert_eq!(request(port, "GET", "/", None, Body::Keep(3), soon(), None).unwrap().body, b"abc");
}

#[test]
fn a_length_over_the_limit_is_refused_before_the_body_is_read() {
    // Only two of the hundred bytes come: the length alone refuses it, without waiting for them.
    let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nab");
    let started = Instant::now();
    let error = request(port, "GET", "/", None, Body::Keep(5), soon(), None).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(started.elapsed() < Duration::from_secs(2), "the request waited {:?}", started.elapsed());
}

#[test]
fn a_discarded_body_is_waited_for_to_its_end() {
    // The rest of the body never comes, so the request ends at its deadline.
    let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nab");
    let deadline = Instant::now() + Duration::from_millis(300);
    let error =
        request(port, "POST", "/v1/audio/speech", Some(("application/json", b"{}")), Body::Discard, deadline, None);
    assert_eq!(error.err().map(|error| error.kind()), Some(ErrorKind::TimedOut));
}
