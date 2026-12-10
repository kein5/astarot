//! A minimal HTTP/1.1 client for one local request per connection, on the shared transport
//! (`astarot-net-transport`, #1343).
//!
//! Only what speech.cpp's documented API needs: a GET or a JSON POST, a status line and headers,
//! and a body framed by `Content-Length`, chunked transfer coding or the connection's end.
//! Redirects are not followed.
//!
//! Every receive waits with `poll` (`WSAPoll` on Windows) at most 20 ms at a time and then looks
//! at the [`Interrupter`]'s cancel, so cancellation is bounded even where shutting a socket down
//! does not wake a blocked receive (Winsock). The caller's timeout and deadline still bound each
//! receive as a whole.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use astarot_net_transport::http::{self as wire, send_request};
use astarot_net_transport::{Cancel, Socket};

/// Wakes a connection's reader from another thread. Never closes the socket; the reader owns
/// the final close.
#[derive(Clone)]
pub(crate) struct Interrupter(Cancel);

impl Interrupter {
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
    socket: Socket,
    host_header: String,
    /// The limit for each receive and send; `None` waits without limit.
    timeout: Option<Duration>,
}

/// Resolve and connect within `timeout`, trying each address in turn. A closed loopback port is
/// refused at once on Windows too (`astarot_net_transport::connect_address`).
pub(crate) fn connect(host: &str, port: u16, timeout: Duration) -> Result<Connection, HttpError> {
    let tcp = astarot_net_transport::connect(host, port, timeout).map_err(|error| match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => HttpError::Timeout,
        _ => HttpError::Transport(Fault::Socket),
    })?;
    let _ = tcp.set_nodelay(true);
    let host_header = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let mut socket = Socket::new(tcp, Cancel::new());
    socket.set_read_wait(Some(timeout));
    Ok(Connection { socket, host_header, timeout: Some(timeout) })
}

impl Connection {
    pub(crate) fn interrupter(&self) -> Interrupter {
        Interrupter(self.socket.cancel().clone())
    }

    pub(crate) fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
        self.socket.set_read_wait(timeout);
    }

    pub(crate) fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.socket.set_deadline(deadline);
    }

    pub(crate) fn send(&mut self, method: &str, path: &str, body: Option<(&str, &[u8])>) -> Result<(), HttpError> {
        let cancel = self.socket.cancel().clone();
        if cancel.is_cancelled() {
            return Err(HttpError::Interrupted);
        }
        let length = body.map(|(_, body)| body.len().to_string());
        let mut headers = vec![("Host", self.host_header.as_str()), ("Accept-Encoding", "identity")];
        if let (Some((content_type, _)), Some(length)) = (body, &length) {
            headers.extend([("Content-Length", length.as_str()), ("Content-Type", content_type)]);
        }
        let _ = self.socket.tcp().set_write_timeout(self.timeout);
        send_request(&mut self.socket, method, path, &headers, body.map_or(&[][..], |(_, body)| body)).map_err(|error| classify(error, &cancel))
    }

    /// Read the status line and headers.
    pub(crate) fn response(self) -> Result<Response, HttpError> {
        let cancel = self.socket.cancel().clone();
        let answer = wire::read_response(self.socket, "GET").map_err(|error| classify(error, &cancel))?;
        let headers = answer.headers.into_iter().map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned())).collect();
        Ok(Response { body: answer.body, cancel, status: answer.status, headers })
    }
}

pub(crate) struct Response {
    body: wire::Body<Socket>,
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
        self.body.stream_mut().set_read_wait(timeout);
    }

    pub(crate) fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.body.stream_mut().set_deadline(deadline);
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
mod tests {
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
        let mut connection = connect("127.0.0.1", port, Duration::from_secs(2)).unwrap();
        connection.send("GET", "/", None).unwrap();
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
        let mut connection = connect("127.0.0.1", port, Duration::from_secs(2)).unwrap();
        connection.send("GET", "/", None).unwrap();
        assert!(matches!(connection.response(), Err(HttpError::Transport(Fault::EndedEarly))));
        assert_eq!([Fault::Socket.word(), Fault::EndedEarly.word(), Fault::Malformed.word()], ["socket", "ended_early", "malformed"]);
    }

    #[test]
    fn malformed_status_is_rejected() {
        let port = serve(b"SPEECH 200 OK\r\n\r\n");
        let mut connection = connect("127.0.0.1", port, Duration::from_secs(2)).unwrap();
        connection.send("GET", "/", None).unwrap();
        assert!(matches!(connection.response(), Err(HttpError::Transport(Fault::Malformed))));
    }

    #[test]
    fn refused_loopback_connect_is_a_socket_fault_not_a_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let started = Instant::now();
        let error = connect("127.0.0.1", port, Duration::from_secs(2)).err().expect("closed port must fail");
        assert!(matches!(error, HttpError::Transport(Fault::Socket)), "expected Socket fault, got {error:?}");
        assert!(started.elapsed() < Duration::from_secs(1), "refused loopback connect waited {:?}", started.elapsed());
    }
}
