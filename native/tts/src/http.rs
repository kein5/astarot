//! A minimal HTTP/1.1 client for one request per connection, on the shared transport
//! (`astarot-net-transport`, #1343): plain HTTP only to this PC and the LAN, TLS with the Mozilla
//! roots elsewhere, optional base path prefixes, and optional extra headers.
//!
//! Only what speech.cpp's documented API and external speech engines need: a GET or a JSON POST,
//! a status line and headers, and a body framed by `Content-Length`, chunked transfer coding or
//! the connection's end. Redirects are not followed.
//!
//! Every receive waits with `poll` (`WSAPoll` on Windows) at most 20 ms at a time and then looks
//! at the [`Interrupter`]'s cancel, so cancellation is bounded even where shutting a socket down
//! does not wake a blocked receive (Winsock). The caller's timeout and deadline still bound each
//! receive as a whole.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use astarot_net_transport::http::{self as wire, send_request};
use astarot_net_transport::{open_url_by, Cancel, OpenError, Stream, Timeouts, Url};

/// Wakes a connection's reader (and any pending connect/lookup) from another thread. Never closes
/// the socket; the reader owns the final close.
#[derive(Clone)]
pub(crate) struct Interrupter(Cancel);

impl Interrupter {
    pub(crate) fn new() -> Self {
        Self(Cancel::new())
    }

    pub(crate) fn cancel(&self) -> Cancel {
        self.0.clone()
    }

    pub(crate) fn interrupt(&self) {
        self.0.cancel();
    }
}

#[derive(Debug)]
pub(crate) enum HttpError {
    Timeout,
    Interrupted,
    /// The connection or the response failed; [`Fault`] says how.
    Transport(Fault),
}

/// How a response failed to arrive (#861): the speech's status keeps it as a fixed word, so that a
/// failed read can be told apart without any of the response's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The socket failed: the address did not resolve, a connect or a receive failed.
    Socket,
    /// The stream ended before the head, a body's announced length or a chunk was complete.
    EndedEarly,
    /// The head, a length or a chunk was not in the form HTTP/1.1 gives it.
    Malformed,
}

impl Fault {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Fault::Socket => "socket",
            Fault::EndedEarly => "ended_early",
            Fault::Malformed => "malformed",
        }
    }
}


/// What an I/O error on the connection was: an interrupt, a time limit, or one of the
/// [`Fault`]s (an end before the head, the length or a chunk was complete is `EndedEarly`, a
/// head, length or chunk out of form is `Malformed`).
fn classify(error: io::Error, cancel: &Cancel) -> HttpError {
    if cancel.is_cancelled() {
        return HttpError::Interrupted;
    }
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => HttpError::Timeout,
        io::ErrorKind::UnexpectedEof => HttpError::Transport(Fault::EndedEarly),
        io::ErrorKind::InvalidData => HttpError::Transport(Fault::Malformed),
        _ => HttpError::Transport(Fault::Socket),
    }
}

pub(crate) struct Connection {
    stream: Stream,
    host_header: String,
    base_path: String,
    /// The limit for each receive and send; `None` waits without limit.
    timeout: Option<Duration>,
}

/// Resolve and connect to `base_url` under the shared network policy within `timeout`: plain HTTP
/// only to this PC and the LAN (re-checked after DNS lookup), TLS with the Mozilla roots elsewhere.
/// `cancel` aborts DNS lookup, connecting, TLS handshake, and reads. The returned connection has no
/// residual overall deadline (callers may install one via [`Connection::set_deadline`]).
pub(crate) fn connect(base_url: &str, timeout: Duration, cancel: Cancel) -> Result<Connection, HttpError> {
    let mut connection = connect_until(base_url, timeout, Instant::now() + timeout, cancel)?;
    connection.set_deadline(None);
    Ok(connection)
}

/// Like [`connect`], enforcing a single overall `deadline` across DNS lookup, TCP connect, and TLS
/// handshake, and keeping that deadline active on the returned connection.
pub(crate) fn connect_until(base_url: &str, timeout: Duration, deadline: Instant, cancel: Cancel) -> Result<Connection, HttpError> {
    let url = Url::parse(base_url).map_err(|_| HttpError::Transport(Fault::Socket))?;
    let base_path = url.target.trim_end_matches('/').to_owned();
    let host_header = url.host_header();
    let timeouts = Timeouts { connect: timeout, read: timeout, write: timeout };
    let stream = open_url_by(&url, timeouts, Some(deadline), Some(&cancel), None).map_err(|error| {
        if cancel.is_cancelled() {
            return HttpError::Interrupted;
        }
        match error {
            OpenError::Cancelled => HttpError::Interrupted,
            OpenError::Io(io_err) if matches!(io_err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => HttpError::Timeout,
            _ => HttpError::Transport(Fault::Socket),
        }
    })?;
    Ok(Connection { stream, host_header, base_path, timeout: Some(timeout) })
}

impl Connection {
    pub(crate) fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
        self.stream.socket_mut().set_read_wait(timeout);
    }

    pub(crate) fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.stream.socket_mut().set_deadline(deadline);
    }

    pub(crate) fn send(&mut self, method: &str, path: &str, extra_headers: &[(&str, &str)], body: Option<(&str, &[u8])>) -> Result<(), HttpError> {
        let cancel = self.stream.socket().cancel().clone();
        if cancel.is_cancelled() {
            return Err(HttpError::Interrupted);
        }
        let full_path = if self.base_path.is_empty() {
            path.to_owned()
        } else {
            format!("{}{path}", self.base_path)
        };
        let length = body.map(|(_, body)| body.len().to_string());
        let mut headers = Vec::with_capacity(2 + extra_headers.len() + 2);
        headers.push(("Host", self.host_header.as_str()));
        headers.push(("Accept-Encoding", "identity"));
        headers.extend_from_slice(extra_headers);
        if let (Some((content_type, _)), Some(length)) = (body, &length) {
            headers.extend([("Content-Length", length.as_str()), ("Content-Type", content_type)]);
        }
        let write_timeout = match (self.timeout, self.stream.socket().deadline()) {
            (timeout, Some(deadline)) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(HttpError::Timeout);
                }
                Some(timeout.map_or(remaining, |t| t.min(remaining)))
            }
            (timeout, None) => timeout,
        };
        let _ = self.stream.socket_mut().tcp().set_write_timeout(write_timeout);
        send_request(&mut self.stream, method, &full_path, &headers, body.map_or(&[][..], |(_, body)| body)).map_err(|error| classify(error, &cancel))
    }

    /// Read the status line and headers.
    pub(crate) fn response(self) -> Result<Response, HttpError> {
        let cancel = self.stream.socket().cancel().clone();
        let answer = wire::read_response(self.stream, "GET").map_err(|error| classify(error, &cancel))?;
        let headers = answer.headers.into_iter().map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned())).collect();
        Ok(Response { body: answer.body, cancel, status: answer.status, headers })
    }
}

pub(crate) struct Response {
    body: wire::Body<Stream>,
    cancel: Cancel,
    pub(crate) status: u16,
    headers: Vec<(String, String)>,
}

impl Response {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }

    pub(crate) fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.body.stream_mut().socket_mut().set_read_wait(timeout);
    }

    pub(crate) fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.body.stream_mut().socket_mut().set_deadline(deadline);
    }

    /// Body bytes still announced by `Content-Length` (Python's `response.length`).
    pub(crate) fn length_remaining(&self) -> Option<u64> {
        self.body.length_remaining()
    }

    /// Up to `limit` body bytes that are available now, waiting for at least
    /// one. Empty at the end of the body (Python's `read1`).
    pub(crate) fn read_some(&mut self, limit: usize) -> Result<Vec<u8>, HttpError> {
        let mut data = vec![0u8; limit.max(1)];
        let count = self.body.read(&mut data).map_err(|error| classify(error, &self.cancel))?;
        if count == 0 && self.body.ended_early() {
            return Err(HttpError::Transport(Fault::EndedEarly));
        }
        data.truncate(count);
        Ok(data)
    }

    /// Read the body up to `limit` bytes; `None` when it is longer. A longer body is read only one
    /// byte past `limit`, which tells that it is longer.
    pub(crate) fn read_body(&mut self, limit: usize) -> Result<Option<Vec<u8>>, HttpError> {
        let mut body = Vec::new();
        loop {
            let chunk = self.read_some((limit.saturating_add(1) - body.len()).min(8192))?;
            if chunk.is_empty() {
                return Ok(Some(body));
            }
            body.extend_from_slice(&chunk);
            if body.len() > limit {
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    fn serve(reply: &'static [u8]) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request);
            socket.write_all(reply).unwrap();
        });
        port
    }

    fn get(port: u16) -> Response {
        let mut connection = connect(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2), Cancel::new()).unwrap();
        connection.send("GET", "/", &[], None).unwrap();
        connection.response().unwrap()
    }

    #[test]
    fn chunked_body_with_extensions_and_trailers() {
        let port = serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX-A: 1\r\n\r\n3;x=y\r\nabc\r\n2\r\nde\r\n0\r\nT: v\r\n\r\n");
        let mut response = get(port);
        assert_eq!(response.status, 200);
        assert_eq!(response.header("x-a"), Some("1"));
        assert_eq!(response.read_body(10).unwrap().unwrap(), b"abcde");
        assert_eq!(response.length_remaining(), None);
    }

    #[test]
    fn content_length_and_close_framing() {
        let mut response = get(serve(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef"));
        assert_eq!(response.read_body(10).unwrap().unwrap(), b"abc");
        assert_eq!(response.length_remaining(), Some(0));
        let mut response = get(serve(b"HTTP/1.0 200 OK\r\n\r\nxyz"));
        assert_eq!(response.read_body(2).unwrap(), None);
    }

    #[test]
    fn a_body_past_the_limit_is_read_only_one_byte_past_it() {
        let reply = format!("HTTP/1.1 400 X\r\nContent-Length: 20000\r\n\r\n{}", "a".repeat(20000));
        let mut response = get(serve(Box::leak(reply.into_bytes().into_boxed_slice())));
        assert_eq!(response.read_body(8192).unwrap(), None);
        assert_eq!(response.length_remaining(), Some(20000 - 8193));
        let reply = format!("HTTP/1.1 400 X\r\nContent-Length: 8192\r\n\r\n{}", "a".repeat(8192));
        assert_eq!(get(serve(Box::leak(reply.into_bytes().into_boxed_slice()))).read_body(8192).unwrap().map(|body| body.len()), Some(8192));
    }

    #[test]
    fn truncated_bodies_are_transport_errors() {
        let mut response = get(serve(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc"));
        assert!(matches!(response.read_body(10), Err(HttpError::Transport(Fault::EndedEarly))));
        let mut response = get(serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nab"));
        assert!(matches!(response.read_body(10), Err(HttpError::Transport(Fault::EndedEarly))));
    }

    #[test]
    fn a_chunk_out_of_form_is_told_from_one_that_ended_early() {
        // #861: which of the two a failed speech read was is kept in the speech's status.
        let mut response = get(serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nab"));
        assert!(matches!(response.read_body(10), Err(HttpError::Transport(Fault::Malformed))));
        let mut response = get(serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabXY\r\n"));
        assert!(matches!(response.read_body(10), Err(HttpError::Transport(Fault::Malformed))));
        let port = serve(b"HTTP/1.1 200 OK\r\nContent-Le");
        let mut connection = connect(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2), Cancel::new()).unwrap();
        connection.send("GET", "/", &[], None).unwrap();
        assert!(matches!(connection.response(), Err(HttpError::Transport(Fault::EndedEarly))));
        assert_eq!([Fault::Socket.word(), Fault::EndedEarly.word(), Fault::Malformed.word()], ["socket", "ended_early", "malformed"]);
    }

    #[test]
    fn malformed_status_is_rejected() {
        let port = serve(b"SPEECH 200 OK\r\n\r\n");
        let mut connection = connect(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2), Cancel::new()).unwrap();
        connection.send("GET", "/", &[], None).unwrap();
        assert!(matches!(connection.response(), Err(HttpError::Transport(Fault::Malformed))));
    }

    #[test]
    fn base_path_prefix_and_extra_headers_are_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let n = socket.read(&mut request).unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
            String::from_utf8_lossy(&request[..n]).into_owned()
        });
        let mut connection = connect(&format!("http://127.0.0.1:{port}/tts/ja"), Duration::from_secs(2), Cancel::new()).unwrap();
        connection.send("GET", "/health", &[("Authorization", "Bearer secret-token")], None).unwrap();
        let mut response = connection.response().unwrap();
        assert_eq!(response.read_body(16).unwrap().unwrap(), b"ok");
        let raw = handle.join().unwrap();
        assert!(raw.starts_with("GET /tts/ja/health HTTP/1.1\r\n"), "{raw}");
        assert!(raw.contains("Authorization: Bearer secret-token\r\n"), "{raw}");
    }

    #[test]
    fn refused_loopback_connect_is_a_socket_fault_not_a_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let started = Instant::now();
        let error = connect(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2), Cancel::new()).err().expect("closed port must fail");
        assert!(matches!(error, HttpError::Transport(Fault::Socket)), "expected Socket fault, got {error:?}");
        assert!(started.elapsed() < Duration::from_secs(1), "refused loopback connect waited {:?}", started.elapsed());
    }

    /// Test server that accepts TCP and drips 1 byte of an incomplete TLS record every 30 ms so
    /// per-read timeouts reset while only an overall deadline can terminate the handshake.
    pub(crate) fn spawn_slow_drip_tls_server() -> (u16, std::sync::mpsc::Sender<()>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let server = thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else { return };
            for step in 0usize.. {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                let byte = [0x16u8, 0x03, 0x03, 0x04, 0x00].get(step).copied().unwrap_or(0);
                if socket.write_all(&[byte]).is_err() {
                    break;
                }
                let _ = socket.flush();
                thread::sleep(Duration::from_millis(30));
            }
        });
        (port, stop_tx, server)
    }

    #[test]
    fn connect_until_bounds_slow_drip_tls_handshake_and_classifies_timeout() {
        let (port, stop_tx, server) = spawn_slow_drip_tls_server();
        let started = Instant::now();
        let deadline = started + Duration::from_millis(220);
        let error = connect_until(&format!("https://127.0.0.1:{port}"), Duration::from_secs(2), deadline, Cancel::new())
            .err()
            .expect("slow-drip TLS must time out");
        let elapsed = started.elapsed();
        let _ = stop_tx.send(());
        let _ = server.join();
        assert!(matches!(error, HttpError::Timeout), "expected HttpError::Timeout, got {error:?}");
        assert!(elapsed < Duration::from_millis(1200), "connect_until waited {elapsed:?}");
    }
}
