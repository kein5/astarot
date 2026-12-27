//! A small blocking HTTP/1.1 client for the provider APIs, on the shared transport
//! (`astarot-net-transport`, #1343).
//!
//! One request per connection (`Connection: close`), no redirects, no cookies. Plain HTTP is
//! allowed only to a local address (as [`models/network_policy.py`] allows it); everything else
//! goes over TLS with the Mozilla roots. No proxy is used, except by [`system_proxy`], which
//! the core gives the translation providers and speech recognition ([`crate::proxy`]). Errors carry a fixed kind, never the URL, a header
//! or a body: the URL of a provider may carry a key in Python's SDKs, and the bodies carry the
//! user's text.
//!
//! A request given a [`Cancel`] ends within about 20 ms of its cancel, whether it is connecting
//! or waiting for the answer (decision 81 in `docs/records/core-integration.md`).
//!
//! [`models/network_policy.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/network_policy.py

use astarot_net_transport::connection::{open_url, OpenError};
use astarot_net_transport::http::{read_response as read_answer, send_request};
use astarot_net_transport::url::InvalidUrl;
use crate::proxy::Proxy;
use std::io::{self, Read};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use astarot_net_transport::connection::Timeouts;
pub use astarot_net_transport::proxy::system_proxy_for;
pub use astarot_net_transport::url::{is_local_host, is_local_ip, Url};
/// Stops the requests and connections it is given: a connection being made is given up, and a
/// read waiting for the peer ends, within about 20 ms. Clones share it; a cancel is final.
pub use astarot_net_transport::Cancel;
/// A connection to a request's host: plain on this PC and the LAN, TLS with the Mozilla roots
/// everywhere else.
pub use astarot_net_transport::Stream;

/// The most a response body may have. A model list or a translation is far smaller.
const MAX_BODY: usize = 16 * 1024 * 1024;

/// Why a request failed. Nothing of the request is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// The URL could not be used (scheme, host, plain HTTP to a public host).
    Url,
    /// Nothing answered: the connection was refused or no address was found.
    Unreachable,
    Timeout,
    /// The connection broke or TLS failed.
    Io,
    /// The answer was not HTTP, or too large.
    Protocol,
    /// The request's [`Cancel`] ended it.
    Cancelled,
    /// The body was larger than the request allowed ([`Request::max_body`]). Only a request that
    /// sets its own limit gets it; the client's own cap stays [`HttpError::Protocol`].
    TooLarge,
}

impl HttpError {
    pub fn code(self) -> &'static str {
        match self {
            HttpError::Url => "url_refused",
            HttpError::Unreachable => "unreachable",
            HttpError::Timeout => "timeout",
            HttpError::Io => "connection_failed",
            HttpError::Protocol => "protocol_error",
            HttpError::Cancelled => "cancelled",
            HttpError::TooLarge => "too_large",
        }
    }
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for HttpError {}

fn from_io(error: &io::Error) -> HttpError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => HttpError::Timeout,
        _ => HttpError::Io,
    }
}

impl From<InvalidUrl> for HttpError {
    fn from(_: InvalidUrl) -> HttpError {
        HttpError::Url
    }
}

fn from_open(error: OpenError) -> HttpError {
    match error {
        OpenError::Refused => HttpError::Url,
        OpenError::Unreachable => HttpError::Unreachable,
        OpenError::Proxy => HttpError::Io,
        OpenError::ProxyAnswer => HttpError::Protocol,
        OpenError::Cancelled => HttpError::Cancelled,
        OpenError::Io(error) => from_io(&error),
    }
}

/// An answer: the status, the headers (names in lower case) and the body (chunks joined).
#[derive(Clone, Debug, Default)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// An answer without headers.
    pub fn new(status: u16, body: Vec<u8>) -> Response {
        Response { status, headers: Vec::new(), body }
    }

    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body).ok()
    }

    /// The first header of that name (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A request to send.
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<(&'a str, String)>,
    pub body: Option<Vec<u8>>,
    /// Ends the request when it is cancelled ([`HttpError::Cancelled`]); without one, the
    /// request runs until its answer or its timeouts.
    pub cancel: Option<Cancel>,
    /// The most bytes of the answer's body to read; a longer body stops the reading there and
    /// fails with [`HttpError::TooLarge`]. `None` reads up to the client's own cap ([`MAX_BODY`]).
    pub max_body: Option<usize>,
    /// Require direct HTTPS and exclude local addresses after DNS resolution.
    pub nonlocal_https: bool,
}

impl<'a> Request<'a> {
    pub fn get(url: &'a str) -> Request<'a> {
        Request { method: "GET", url, headers: Vec::new(), body: None, cancel: None, max_body: None, nonlocal_https: false }
    }

    pub fn post_json(url: &'a str, body: &serde_json::Value) -> Request<'a> {
        Request {
            method: "POST",
            url,
            headers: vec![("Content-Type", "application/json".to_string())],
            body: Some(serde_json::to_vec(body).unwrap_or_default()),
            cancel: None,
            max_body: None,
            nonlocal_https: false,
        }
    }

    pub fn post_form(url: &'a str, body: impl Into<String>) -> Request<'a> {
        Request {
            method: "POST",
            url,
            headers: vec![("Content-Type", "application/x-www-form-urlencoded".to_string())],
            body: Some(body.into().into_bytes()),
            cancel: None,
            max_body: None,
            nonlocal_https: false,
        }
    }

    /// The body may have at most `bytes` (and never more than the client's own cap).
    pub fn max_body(mut self, bytes: usize) -> Request<'a> {
        self.max_body = Some(bytes);
        self
    }

    pub fn header(mut self, name: &'a str, value: impl Into<String>) -> Request<'a> {
        self.headers.push((name, value.into()));
        self
    }

    /// The request ends when `cancel` is cancelled.
    pub fn cancellable(mut self, cancel: &Cancel) -> Request<'a> {
        self.cancel = Some(cancel.clone());
        self
    }
}

/// Sends one request and reads the whole answer. A request whose [`Cancel`] is cancelled fails
/// with [`HttpError::Cancelled`], unless its whole answer was already read.
pub fn send(request: &Request<'_>, timeouts: Timeouts) -> Result<Response, HttpError> {
    send_through(request, timeouts, None)
}

/// [`send`] through `proxy` (an HTTPS request only; a plain one with a proxy fails, as does an
/// [`Proxy::Unsupported`] one).
pub fn send_through(request: &Request<'_>, timeouts: Timeouts, proxy: Option<&Proxy>) -> Result<Response, HttpError> {
    let cancelled = || request.cancel.as_ref().is_some_and(Cancel::is_cancelled);
    if cancelled() {
        return Err(HttpError::Cancelled);
    }
    match exchange(request, timeouts, proxy) {
        Err(_) if cancelled() => Err(HttpError::Cancelled),
        other => other,
    }
}

fn exchange(request: &Request<'_>, timeouts: Timeouts, proxy: Option<&Proxy>) -> Result<Response, HttpError> {
    let url = Url::parse(request.url)?;
    if request.headers.iter().any(|(_, value)| value.contains(['\r', '\n'])) {
        return Err(HttpError::Url);
    }
    let mut stream = if request.nonlocal_https {
        if proxy.is_some() {
            return Err(HttpError::Url);
        }
        astarot_net_transport::connection::open_nonlocal_https(&url, timeouts, request.cancel.as_ref())
    } else {
        open_url(&url, timeouts, request.cancel.as_ref(), proxy)
    }.map_err(from_open)?;
    let host = url.host_header();
    let length = match &request.body {
        Some(body) => Some(body.len().to_string()),
        None if request.method != "GET" => Some("0".to_string()),
        None => None,
    };
    let mut headers: Vec<(&str, &str)> = vec![("Host", &host), ("User-Agent", "ASTAROT"), ("Accept", "application/json"), ("Connection", "close")];
    headers.extend(request.headers.iter().map(|(name, value)| (*name, value.as_str())));
    if let Some(length) = &length {
        headers.push(("Content-Length", length));
    }
    send_request(&mut stream, request.method, &url.target, &headers, request.body.as_deref().unwrap_or_default()).map_err(|e| from_io(&e))?;
    read_response_up_to(stream, request.max_body)
}

/// The whole answer on `stream`: its head (an interim answer skipped) and its body, at most
/// [`MAX_BODY`]. A head that is not HTTP is [`HttpError::Protocol`]; a body cut short or broken
/// is [`HttpError::Io`].
#[cfg(test)]
fn read_response(stream: impl Read) -> Result<Response, HttpError> {
    read_response_up_to(stream, None)
}

/// `read_response` (kept for the tests) with the request's own limit on the body: one byte over
/// it is read, and then [`HttpError::TooLarge`], so that no more than the limit and a byte of the
/// body is read. More may have come in from the network: the head is read in blocks, and the block
/// that ends it can carry some of the body.
fn read_response_up_to(stream: impl Read, limit: Option<usize>) -> Result<Response, HttpError> {
    let mut answer = read_answer(stream, "GET").map_err(|error| match error.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => HttpError::Protocol,
        _ => from_io(&error),
    })?;
    let cap = limit.map_or(MAX_BODY, |limit| limit.min(MAX_BODY));
    let body = answer.body.read_up_to(cap + 1).map_err(|e| from_io(&e))?;
    if body.len() > cap {
        return Err(if limit.is_some() { HttpError::TooLarge } else { HttpError::Protocol });
    }
    if answer.body.ended_early() {
        return Err(HttpError::Io);
    }
    let headers = answer.headers.into_iter().map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string())).collect();
    Ok(Response { status: answer.status, headers, body })
}

/// Sends a request: [`direct`] in the app, a stand-in in tests.
pub type Transport = Arc<dyn Fn(&Request<'_>, Timeouts) -> Result<Response, HttpError> + Send + Sync>;

/// The network as it is.
pub fn direct() -> Transport {
    Arc::new(send)
}

/// The network through the proxy the environment or Windows' Internet Settings name, read for
/// each request; this PC, the LAN and the hosts the settings leave out go straight
/// ([`crate::proxy`], decision 15 (4)). Speech recognition's engines use it.
pub fn system_proxy() -> Transport {
    Arc::new(|request, timeouts| {
        let proxy = Url::parse(request.url).ok().and_then(|url| system_proxy_for(&url));
        send_through(request, timeouts, proxy.as_ref())
    })
}

/// Only loopback addresses; anything else fails as if nothing answered, without a lookup. For
/// tests, so that a saved key never reaches a real provider. Each read and write may take at
/// least 2 seconds, so that a busy test machine does not miss the 0.2 seconds a local server has
/// to answer; connecting keeps its time, so a closed port fails as fast as in the app.
pub fn loopback_only() -> Transport {
    Arc::new(|request, timeouts| {
        let floor = Duration::from_secs(2);
        let timeouts = Timeouts {
            connect: timeouts.connect,
            read: timeouts.read.max(floor),
            write: timeouts.write.max(floor),
        };
        let url = Url::parse(request.url)?;
        let loopback = url.host == "localhost" || url.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !loopback {
            return Err(HttpError::Unreachable);
        }
        send(request, timeouts)
    })
}

/// A deadline over several requests (`DiscoveryScope`): each request gets at most what is left.
#[derive(Clone, Copy, Debug)]
pub struct Deadline(Instant);

impl Deadline {
    pub fn after(duration: Duration) -> Deadline {
        Deadline(Instant::now() + duration)
    }

    /// The timeouts of the next request, cut to what is left; `Err` when nothing is.
    pub fn cut(&self, timeouts: Timeouts) -> Result<Timeouts, HttpError> {
        let left = self.0.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(HttpError::Timeout);
        }
        Ok(Timeouts {
            connect: timeouts.connect.min(left),
            read: timeouts.read.min(left),
            write: timeouts.write.min(left),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::SocketAddr;
    use std::sync::mpsc;

    #[test]
    fn a_url_that_the_network_policy_refuses_is_an_url_error() {
        assert_eq!(Url::parse("http://example.com/v1").map_err(HttpError::from), Err(HttpError::Url));
        assert_eq!(send(&Request::get("http://example.com/v1"), Timeouts::all(1.0)).unwrap_err(), HttpError::Url);
        assert_eq!(send(&Request::get("https://h.example/").header("X", "a\r\nB: c"), Timeouts::all(1.0)).unwrap_err(), HttpError::Url);
    }

    #[test]
    fn a_response_is_read_by_its_length() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nX-Name:  A \r\n\r\nokEXTRA";
        let response = read_response(&raw[..]).unwrap();
        assert_eq!((response.status, response.body.as_slice()), (200, &b"ok"[..]));
        assert_eq!(response.headers, [("content-length".to_string(), "2".to_string()), ("x-name".to_string(), "A".to_string())]);
        let short = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nok";
        assert_eq!(read_response(&short[..]).unwrap_err(), HttpError::Io);
        assert_eq!(read_response(&b"HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\nok"[..]).unwrap_err(), HttpError::Protocol);
        assert_eq!(read_response(&b"NOT HTTP\r\n\r\n"[..]).unwrap_err(), HttpError::Protocol);
        assert_eq!(read_response(&b""[..]).unwrap_err(), HttpError::Protocol);
    }

    #[test]
    fn a_request_s_own_limit_stops_the_body_one_byte_over_it() {
        // #2049: a dictionary read from a URL takes at most 3 MB, not the client's 16 MB.
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n0123456789";
        assert_eq!(read_response_up_to(&raw[..], Some(10)).unwrap().body, b"0123456789");
        assert_eq!(read_response_up_to(&raw[..], Some(9)).unwrap_err(), HttpError::TooLarge);
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\n012345\r\n4\r\n6789\r\n0\r\n\r\n";
        assert_eq!(read_response_up_to(Trickle(&chunked[..], 3), Some(9)).unwrap_err(), HttpError::TooLarge);
        assert_eq!(read_response_up_to(Trickle(&chunked[..], 3), Some(10)).unwrap().body, b"0123456789");
        assert_eq!(Request::get("https://h.example/").max_body(9).max_body, Some(9));
    }

    #[test]
    fn a_final_answer_read_together_with_100_continue_is_kept() {
        // #470: the final answer behind the interim one was dropped, and the closed connection
        // then failed the request.
        let raw = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
        let response = read_response(&raw[..]).unwrap();
        assert_eq!((response.status, response.body.as_slice()), (200, &b"ok"[..]));
        // Read in pieces, as before.
        let response = read_response(Trickle(&raw[..], 5)).unwrap();
        assert_eq!((response.status, response.body.as_slice()), (200, &b"ok"[..]));
    }

    /// Hands out at most `.1` bytes per read.
    struct Trickle<'a>(&'a [u8], usize);

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let count = self.0.len().min(self.1).min(buf.len());
            buf[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    #[test]
    fn a_chunked_body_is_joined_however_it_arrives() {
        let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        let mut expected: Vec<u8> = Vec::new();
        for number in 0..500u32 {
            let chunk = format!("piece {number};");
            raw.extend(format!("{:x}\r\n{chunk}\r\n", chunk.len()).as_bytes());
            expected.extend(chunk.as_bytes());
        }
        raw.extend(b"0\r\n\r\nNEXT");
        for step in [1, 7, 16 * 1024] {
            let response = read_response(Trickle(&raw, step)).unwrap();
            assert_eq!(response.body, expected, "{step}");
        }
        // A size that is not one, or would overflow, fails without a panic.
        for broken in [&b"zz\r\nab"[..], b"ffffffffffffffff\r\nabc\r\n0\r\n\r\n", b"3\r\nab"] {
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            raw.extend(broken);
            assert_eq!(read_response(&raw[..]).unwrap_err(), HttpError::Io);
        }
    }

    /// A server on a loopback port that takes connections and holds them open without a word.
    fn silent() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/v1/models", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming().flatten() {
                held.push(stream);
            }
        });
        url
    }

    /// Cancels `cancel` after `delay`; the thread gives the instant it did.
    fn cancel_after(cancel: &Cancel, delay: Duration) -> std::thread::JoinHandle<Instant> {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let at = Instant::now();
            cancel.cancel();
            at
        })
    }

    #[test]
    fn a_cancel_ends_a_request_whose_answer_never_comes() {
        // Decision 81: Python shut the socket of a list request down when its session stopped.
        let url = silent();
        let cancel = Cancel::new();
        let timer = cancel_after(&cancel, Duration::from_millis(100));
        let result = send(&Request::get(&url).cancellable(&cancel), Timeouts::all(5.0));
        let ended = Instant::now();
        let cancelled_at = timer.join().unwrap();
        assert_eq!(result.unwrap_err(), HttpError::Cancelled);
        let late = ended.saturating_duration_since(cancelled_at);
        assert!(late < Duration::from_millis(100), "ended {late:?} after the cancel");

        // A request cancelled before it starts sends nothing.
        let started = Instant::now();
        assert_eq!(send(&Request::get(&url).cancellable(&cancel), Timeouts::all(5.0)).unwrap_err(), HttpError::Cancelled);
        assert!(started.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn a_cancel_gives_up_a_connection_being_made() {
        // A peer that never answers the connection (a host that drops it) holds the connection
        // until its timeout; a cancel leaves it there.
        let cancel = Cancel::new();
        let timer = cancel_after(&cancel, Duration::from_millis(50));
        let given = cancel.run(|| {
            std::thread::sleep(Duration::from_secs(2));
            7
        });
        let ended = Instant::now();
        let cancelled_at = timer.join().unwrap();
        assert_eq!(given, None);
        let late = ended.saturating_duration_since(cancelled_at);
        assert!(late < Duration::from_millis(100), "ended {late:?} after the cancel");
        // Once cancelled, nothing more is tried.
        let refused = cancel.connect(SocketAddr::from(([127, 0, 0, 1], 9)), Duration::from_secs(1)).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::ConnectionAborted);
        // What ends before any cancel is given.
        assert_eq!(Cancel::new().run(|| 7), Some(7));
    }

    /// A loopback port where a connection attempt just failed. A port the OS chose for port 0 and
    /// that was let go can be chosen again at once, for the listener of another test or as the
    /// local port of the very connection made to it, which then reaches itself; either way a
    /// request to it gets a socket instead of a refusal. This one is below the ranges the OS
    /// picks ports from by default (Linux from 32768, Windows from 49152) and above the ports
    /// the core's tests give their servers (`free_port` in `native/core/tests/common/net.rs`).
    fn closed_port() -> u16 {
        let refuses = |port: &u16| Cancel::new().connect(SocketAddr::from(([127, 0, 0, 1], *port)), Duration::from_secs(1)).is_err();
        (32000..32768).find(refuses).expect("a loopback port nothing listens on")
    }

    #[test]
    fn a_cancel_gives_up_a_connection_to_a_closed_loopback_port() {
        // Linux refuses a closed loopback port at once, and so does Windows now (the shared
        // transport's connect). Either way the request ends soon after the cancel instead of
        // waiting out the connection's timeout.
        let url = format!("http://127.0.0.1:{}/v1/models", closed_port());
        let cancel = Cancel::new();
        let timer = cancel_after(&cancel, Duration::from_millis(50));
        let started = Instant::now();
        let result = send(&Request::get(&url).cancellable(&cancel), Timeouts::all(5.0));
        let waited = started.elapsed();
        timer.join().unwrap();
        assert!(matches!(result, Err(HttpError::Cancelled | HttpError::Unreachable)), "{result:?}");
        assert!(waited < Duration::from_millis(500), "{waited:?}");
    }

    #[test]
    fn a_request_that_may_be_cancelled_still_waits_for_a_slow_answer_up_to_its_read_timeout() {
        // An answer that comes in pieces over several slices of 20 ms is read whole.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/v1/models", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = [0u8; 1024];
            let _ = stream.read(&mut head);
            std::thread::sleep(Duration::from_millis(150));
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n").unwrap();
            std::thread::sleep(Duration::from_millis(80));
            stream.write_all(b"ok").unwrap();
        });
        let cancel = Cancel::new();
        let response = send(&Request::get(&url).cancellable(&cancel), Timeouts::all(5.0)).unwrap();
        assert_eq!((response.status, response.body.as_slice()), (200, &b"ok"[..]));

        // Each read still waits at most the read timeout.
        let timeouts = Timeouts { connect: Duration::from_secs(1), read: Duration::from_millis(200), write: Duration::from_secs(1) };
        let started = Instant::now();
        assert_eq!(send(&Request::get(&silent()).cancellable(&cancel), timeouts).unwrap_err(), HttpError::Timeout);
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(190) && waited < Duration::from_secs(1), "{waited:?}");
    }

    /// A proxy on this PC that answers a `CONNECT` with `status`, then keeps what came through
    /// the tunnel: the head it got and the first bytes after it.
    fn proxy_answering(status: &'static str) -> (u16, mpsc::Receiver<(String, Vec<u8>)>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes()).unwrap();
            let mut after = [0u8; 5];
            let read = stream.read(&mut after).unwrap_or(0);
            let _ = sender.send((String::from_utf8_lossy(&head).into_owned(), after[..read].to_vec()));
        });
        (port, receiver)
    }

    #[test]
    fn a_nonlocal_request_refuses_loopback_and_cannot_delegate_dns_to_a_proxy() {
        let mut request = Request::get("https://127.0.0.1:9/");
        assert!(!request.nonlocal_https);
        request.nonlocal_https = true;
        let timeouts = Timeouts::all(1.0);
        assert_eq!(send(&request, timeouts).unwrap_err(), HttpError::Url);
        let proxy = Proxy::Http { host: "127.0.0.1".into(), port: 9, authorization: None };
        assert_eq!(send_through(&request, timeouts, Some(&proxy)).unwrap_err(), HttpError::Url);
    }

    #[test]
    fn https_goes_through_a_proxy_tunnel_with_its_authorization() {
        let timeouts = Timeouts::all(5.0);
        let request = Request::get("https://api.example.com/v1/models");
        let proxy = |port, authorization: Option<&str>| Proxy::Http {
            host: "127.0.0.1".into(),
            port,
            authorization: authorization.map(str::to_string),
        };
        // A refused authorization fails the request.
        let (port, seen) = proxy_answering("407 Proxy Authentication Required");
        let failed = send_through(&request, timeouts, Some(&proxy(port, Some("Basic dXNlcjpwdw=="))));
        assert_eq!(failed.unwrap_err(), HttpError::Io);
        let (head, _) = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(head.starts_with("CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n"), "{head}");
        assert!(head.contains("\r\nProxy-Authorization: Basic dXNlcjpwdw==\r\n"), "{head}");
        // An open tunnel carries the TLS handshake with the host itself (a record of type 22).
        let (port, seen) = proxy_answering("200 Connection established");
        assert_eq!(send_through(&request, timeouts, Some(&proxy(port, None))).unwrap_err(), HttpError::Io);
        let (head, after) = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!head.contains("Proxy-Authorization"), "{head}");
        assert_eq!(after.first(), Some(&22), "{after:?}");
        // A proxy it cannot use fails the request; plain HTTP never goes through one.
        assert_eq!(send_through(&request, timeouts, Some(&Proxy::Unsupported)).unwrap_err(), HttpError::Io);
        assert_eq!(send_through(&Request::get("http://127.0.0.1:9/"), timeouts, Some(&proxy(9, None))).unwrap_err(), HttpError::Io);
    }
}
