//! A connection to a [`Url`] under the network policy: plain HTTP only to this PC and the LAN,
//! also when a name looks up somewhere else, TLS with the Mozilla roots everywhere else, and an
//! HTTPS one through an HTTP proxy when one is given.

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use rustls::pki_types::ServerName;

use crate::proxy::{tunnel, Proxy, TunnelError};
use crate::socket::{connect_address, Cancel, Socket};
use crate::tls::{client_config, Stream};
use crate::url::{is_local_ip, Url};

/// How long each step may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    /// Each read (not the whole answer): a peer that keeps sending keeps the connection alive,
    /// as httpx's read timeout does.
    pub read: Duration,
    pub write: Duration,
}

impl Timeouts {
    pub const fn all(seconds: f64) -> Timeouts {
        let d = Duration::from_millis((seconds * 1000.0) as u64);
        Timeouts { connect: d, read: d, write: d }
    }
}

/// Why [`open_url`] opened no connection. It says nothing of the URL.
#[derive(Debug)]
pub enum OpenError {
    /// The URL may not be reached this way: a local name that looks up outside this PC and the
    /// LAN for plain HTTP, a host TLS cannot name, or a proxy authorization with a line break.
    Refused,
    /// Nothing answered: no address was found, or each refused or timed out.
    Unreachable,
    /// The proxy cannot be used (it is not HTTP, or the URL is plain HTTP) or refused the tunnel.
    Proxy,
    /// The proxy's answer to `CONNECT` was not HTTP.
    ProxyAnswer,
    /// The `Cancel` ended it.
    Cancelled,
    /// The connection or the TLS handshake failed or timed out.
    Io(io::Error),
}

/// Looks the URL's host up and connects to the first of its addresses that answers within
/// `wait`. Plain HTTP stays on this PC and the LAN even when a name (`localhost`, `.local`) is
/// looked up to somewhere else.
fn direct(url: &Url, wait: Duration) -> Result<TcpStream, OpenError> {
    let addresses = (url.host.as_str(), url.port).to_socket_addrs().map_err(|_| OpenError::Unreachable)?;
    let addresses: Vec<_> = addresses.filter(|a| url.tls || is_local_ip(a.ip())).collect();
    if addresses.is_empty() && !url.tls {
        return Err(OpenError::Refused);
    }
    // A refused connection and one that timed out both mean nothing answered (requests'
    // ConnectTimeout is a ConnectionError too).
    addresses.into_iter().find_map(|address| connect_address(&address, wait).ok()).ok_or(OpenError::Unreachable)
}

/// Looks a proxy up and connects to the first of its addresses that answers within `wait`. A
/// proxy may be anywhere: only the `CONNECT` line goes to it in the clear.
fn through(host: &str, port: u16, wait: Duration) -> Result<TcpStream, OpenError> {
    let addresses = (host, port).to_socket_addrs().map_err(|_| OpenError::Unreachable)?;
    addresses.into_iter().find_map(|address| connect_address(&address, wait).ok()).ok_or(OpenError::Unreachable)
}

/// Opens a connection to the URL's host: plain HTTP only to this PC and the LAN, TLS with the
/// Mozilla roots otherwise (the handshake done now), and an HTTPS one through `proxy` when given.
/// Each read waits at most `timeouts.read`. A `cancel` gives up the lookup and the connection
/// being made, and ends a read within 20 ms, as long as the stream lives.
pub fn open_url(url: &Url, timeouts: Timeouts, cancel: Option<&Cancel>, proxy: Option<&Proxy>) -> Result<Stream, OpenError> {
    let (open, authorization): (Box<dyn FnOnce() -> Result<TcpStream, OpenError> + Send>, _) = match proxy {
        None => {
            let target = url.clone();
            (Box::new(move || direct(&target, timeouts.connect)), None)
        }
        // Only HTTPS goes through a proxy: plain HTTP stays on this PC and the LAN.
        Some(Proxy::Http { host, port, authorization }) if url.tls => {
            let (host, port) = (host.clone(), *port);
            (Box::new(move || through(&host, port, timeouts.connect)), authorization.as_deref())
        }
        Some(_) => return Err(OpenError::Proxy),
    };
    let tcp = match cancel {
        None => open()?,
        // The lookup and the connection both block: both run where a cancel can leave them.
        Some(cancel) => match cancel.run(open) {
            Some(result) => result?,
            None if cancel.is_cancelled() => return Err(OpenError::Cancelled),
            None => return Err(OpenError::Io(io::Error::other("no thread for the connection"))),
        },
    };
    // A backstop: a read starts only once the socket has data, so it never waits for this.
    tcp.set_read_timeout(Some(timeouts.read)).map_err(OpenError::Io)?;
    tcp.set_write_timeout(Some(timeouts.write)).map_err(OpenError::Io)?;
    let _ = tcp.set_nodelay(true);
    let mut socket = Socket::new(tcp, cancel.cloned().unwrap_or_default());
    socket.set_read_wait(Some(timeouts.read));
    if proxy.is_some() {
        tunnel(&mut socket, &url.host, url.port, authorization).map_err(|error| match error {
            TunnelError::Authorization => OpenError::Refused,
            TunnelError::Refused => OpenError::Proxy,
            TunnelError::Malformed => OpenError::ProxyAnswer,
            TunnelError::Io(error) => OpenError::Io(error),
        })?;
    }
    if !url.tls {
        return Ok(Stream::Plain(socket));
    }
    if ServerName::try_from(url.host.clone()).is_err() {
        return Err(OpenError::Refused);
    }
    Stream::tls(socket, &url.host, client_config()).map_err(OpenError::Io)
}
