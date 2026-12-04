//! A bounded HTTP/1.1 client for the numeric loopback address only, on the shared transport
//! (`astarot-net-transport`, #1343).
//!
//! Every request has one deadline for the connect, the headers and the body, and can be
//! interrupted from another thread: its reads wait with `poll` (`WSAPoll` on Windows) in slices
//! of 20 ms and look at the [`Cancel`] between them, so a cancel ends a blocked read on Windows
//! too, where shutting the socket down would not (#884). Bodies are never logged or put into an
//! error.
//!
//! The servers the app owns are asked with it: the speech.cpp servers here, and llama.cpp's server
//! of a translation LLM in `astarot-llama-server`.

use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use astarot_net_transport::http::{read_response, send_request};
use astarot_net_transport::{connect_address, Socket};

/// Stops a request that is in flight, and any request begun after it.
pub use astarot_net_transport::Cancel;

pub enum Body {
    /// Keep the body; one longer than this many bytes is an error.
    Keep(usize),
    /// Read the body to its end and throw it away.
    Discard,
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

/// What is left before `deadline`; `TimedOut` when nothing is.
fn left(deadline: Instant) -> io::Result<Duration> {
    deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or_else(|| io::ErrorKind::TimedOut.into())
}

/// One request to `127.0.0.1:port`. `content` is the content type and the body to send.
pub fn request(
    port: u16,
    method: &str,
    path: &str,
    content: Option<(&str, &[u8])>,
    keep: Body,
    deadline: Instant,
    cancel: Option<&Cancel>,
) -> io::Result<Response> {
    let remaining = left(deadline)?;
    if cancel.is_some_and(Cancel::is_cancelled) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let tcp = connect_address(&address, remaining)?;
    tcp.set_write_timeout(Some(left(deadline)?))?;
    let mut socket = Socket::new(tcp, cancel.cloned().unwrap_or_default());
    socket.set_deadline(Some(deadline));
    let host = format!("127.0.0.1:{port}");
    let length = content.map(|(_, body)| body.len().to_string());
    let mut headers = vec![("Host", host.as_str()), ("Connection", "close")];
    if let (Some((kind, _)), Some(length)) = (content, &length) {
        headers.extend([("Content-Type", kind), ("Content-Length", length.as_str())]);
    }
    send_request(&mut socket, method, path, &headers, content.map_or(&[][..], |(_, body)| body))?;

    let mut answer = read_response(socket, method)?;
    let status = answer.status;
    match keep {
        Body::Keep(limit) => {
            if answer.body.length_remaining().is_some_and(|length| length > limit as u64) {
                return Err(invalid());
            }
            let body = answer.body.read_up_to(limit.saturating_add(1))?;
            if body.len() > limit {
                return Err(invalid());
            }
            if answer.body.ended_early() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            Ok(Response { status, body })
        }
        Body::Discard => {
            let mut block = [0u8; 16384];
            while answer.body.read(&mut block)? > 0 {}
            Ok(Response { status, body: Vec::new() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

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
    fn a_body_is_kept_by_its_framing_up_to_its_limit() {
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n");
        let answer = request(port, "GET", "/", None, Body::Keep(5), soon(), None).unwrap();
        assert_eq!((answer.status, answer.body.as_slice()), (200, &b"abcde"[..]));
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc");
        assert_eq!(request(port, "GET", "/", None, Body::Keep(5), soon(), None).unwrap().body, b"abc");
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc");
        assert_eq!(request(port, "GET", "/", None, Body::Keep(2), soon(), None).err().map(|e| e.kind()), Some(io::ErrorKind::InvalidData));
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\nabcdef\r\n0\r\n\r\n");
        assert_eq!(request(port, "GET", "/", None, Body::Keep(5), soon(), None).err().map(|e| e.kind()), Some(io::ErrorKind::InvalidData));
        // A chunk size that would overflow is an error, not a panic.
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nabc\r\n0\r\n\r\n");
        assert!(request(port, "GET", "/", None, Body::Keep(5), soon(), None).is_err());
    }

    #[test]
    fn a_discarded_body_is_read_to_its_end() {
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nwave");
        let answer = request(port, "POST", "/v1/audio/speech", Some(("application/json", b"{}")), Body::Discard, soon(), None).unwrap();
        assert_eq!((answer.status, answer.body.len()), (200, 0));
    }

    #[test]
    fn a_cancel_ends_a_request_whose_answer_stalls() {
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nab");
        let cancel = Cancel::new();
        let cancelling = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            cancelling.cancel();
        });
        let started = Instant::now();
        let error = request(port, "GET", "/", None, Body::Keep(1000), Instant::now() + Duration::from_secs(30), Some(&cancel)).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
        assert!(started.elapsed() < Duration::from_secs(2), "the request waited {:?}", started.elapsed());
        // A request begun after the cancel is not sent.
        assert_eq!(request(port, "GET", "/", None, Body::Discard, soon(), Some(&cancel)).err().map(|e| e.kind()), Some(io::ErrorKind::Interrupted));
    }

    #[test]
    fn the_deadline_bounds_the_whole_request() {
        let (port, _hold) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nab");
        let started = Instant::now();
        let error = request(port, "GET", "/", None, Body::Keep(1000), Instant::now() + Duration::from_millis(200), None).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
