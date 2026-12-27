//! A connection to a [`Url`] under the network policy: plain HTTP only to this PC and the LAN,
//! also when a name looks up somewhere else, TLS with the Mozilla roots everywhere else, and an
//! HTTPS one through an HTTP proxy when one is given.

use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;

use crate::proxy::{tunnel, Proxy, TunnelError};
use crate::socket::{connect_address, Cancel, RunAbort, Socket};
use crate::tls::{client_config, Stream};
use crate::url::{is_local_ip, is_public_https_url, is_public_ip, Url};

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

/// Connects to the first address in `addresses` that answers within `wait` (and `deadline`, when
/// set). Distinguishes a timeout across all tried addresses (`OpenError::Io(TimedOut)`) from a
/// refusal or missing address (`OpenError::Unreachable`).
fn connect_any(addresses: Vec<SocketAddr>, wait: Duration, deadline: Option<Instant>) -> Result<TcpStream, OpenError> {
    if addresses.is_empty() {
        return Err(OpenError::Unreachable);
    }
    let mut timed_out = false;
    let mut non_timeout = false;
    for address in addresses {
        let budget = match deadline {
            Some(until) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out")));
                }
                wait.min(left)
            }
            None => wait,
        };
        match connect_address(&address, budget) {
            Ok(stream) => return Ok(stream),
            Err(error) if matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                timed_out = true;
            }
            Err(_) => {
                non_timeout = true;
            }
        }
    }
    if timed_out && !non_timeout {
        Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out")))
    } else {
        Err(OpenError::Unreachable)
    }
}

/// Looks the URL's host up and connects to the first of its addresses that answers within
/// `wait` (and `deadline`, when set). Plain HTTP stays on this PC and the LAN even when a name
/// (`localhost`, `.local`) is looked up to somewhere else.
fn direct(url: &Url, public_only: bool, wait: Duration, deadline: Option<Instant>) -> Result<TcpStream, OpenError> {
    let addresses = (url.host.as_str(), url.port).to_socket_addrs().map_err(|_| OpenError::Unreachable)?;
    let addresses = permitted_addresses(addresses, url.tls, public_only)?;
    connect_any(addresses, wait, deadline)
}

// Filter the actual candidates passed to connect_any. Never resolve a checked name a second time.
fn permitted_addresses(addresses: impl Iterator<Item = SocketAddr>, tls: bool, public_only: bool) -> Result<Vec<SocketAddr>, OpenError> {
    let addresses: Vec<_> = addresses.filter(|a| {
        if public_only {
            let ip = a.ip().to_canonical();
            tls && !is_local_ip(ip) && !ip.is_unspecified() && !ip.is_multicast() && ip != std::net::Ipv4Addr::BROADCAST
        } else {
            tls || is_local_ip(a.ip())
        }
    }).collect();
    if addresses.is_empty() && (!tls || public_only) {
        return Err(OpenError::Refused);
    }
    Ok(addresses)
}

/// Looks a proxy up and connects to the first of its addresses that answers within `wait` (and
/// `deadline`, when set). A proxy may be anywhere: only the `CONNECT` line goes to it in the clear.
fn through(host: &str, port: u16, wait: Duration, deadline: Option<Instant>) -> Result<TcpStream, OpenError> {
    let addresses = (host, port).to_socket_addrs().map_err(|_| OpenError::Unreachable)?;
    connect_any(addresses.collect(), wait, deadline)
}

/// Opens a connection to the URL's host: plain HTTP only to this PC and the LAN, TLS with the
/// Mozilla roots otherwise (the handshake done now), and an HTTPS one through `proxy` when given.
/// Each read waits at most `timeouts.read`. A `cancel` gives up the lookup and the connection
/// being made, and ends a read within 20 ms, as long as the stream lives.
pub fn open_url(url: &Url, timeouts: Timeouts, cancel: Option<&Cancel>, proxy: Option<&Proxy>) -> Result<Stream, OpenError> {
    open_url_by(url, timeouts, None, cancel, proxy)
}

/// Like [`open_url`], with an optional overall `deadline` that bounds DNS lookup, TCP connect,
/// proxy `CONNECT`, and the TLS handshake together. When `deadline` is `Some`, it remains active
/// on the returned stream's socket until the caller clears or updates it; when `None`, the proxy
/// tunnel and TLS handshake are still bounded by `timeouts.connect.max(timeouts.read)` and the
/// returned stream starts with no overall deadline.
pub fn open_url_by(
    url: &Url,
    timeouts: Timeouts,
    deadline: Option<Instant>,
    cancel: Option<&Cancel>,
    proxy: Option<&Proxy>,
) -> Result<Stream, OpenError> {
    open_checked(url, timeouts, deadline, cancel, proxy, false)
}

/// Direct HTTPS without local destinations. A proxy resolves the destination itself,
/// so a caller that requires this check cannot use a proxy.
pub fn open_nonlocal_https(url: &Url, timeouts: Timeouts, cancel: Option<&Cancel>) -> Result<Stream, OpenError> {
    if !url.tls {
        return Err(OpenError::Refused);
    }
    open_checked(url, timeouts, None, cancel, None, true)
}

fn open_checked(
    url: &Url,
    timeouts: Timeouts,
    deadline: Option<Instant>,
    cancel: Option<&Cancel>,
    proxy: Option<&Proxy>,
    public_only: bool,
) -> Result<Stream, OpenError> {
    if cancel.is_some_and(Cancel::is_cancelled) {
        return Err(OpenError::Cancelled);
    }
    if deadline.is_some_and(|until| Instant::now() >= until) {
        return Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out")));
    }
    let (open, authorization): (Box<dyn FnOnce() -> Result<TcpStream, OpenError> + Send>, _) = match proxy {
        None => {
            let target = url.clone();
            (Box::new(move || direct(&target, public_only, timeouts.connect, deadline)), None)
        }
        // Only HTTPS goes through a proxy: plain HTTP stays on this PC and the LAN.
        Some(Proxy::Http { host, port, authorization }) if url.tls => {
            let (host, port) = (host.clone(), *port);
            (Box::new(move || through(&host, port, timeouts.connect, deadline)), authorization.as_deref())
        }
        Some(_) => return Err(OpenError::Proxy),
    };
    let tcp = if cancel.is_some() || deadline.is_some() {
        let fallback;
        let runner = match cancel {
            Some(c) => c,
            None => {
                fallback = Cancel::new();
                &fallback
            }
        };
        match runner.run_until(open, deadline) {
            Ok(result) => result?,
            Err(RunAbort::Cancelled) => return Err(OpenError::Cancelled),
            Err(RunAbort::TimedOut) => return Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out"))),
            Err(RunAbort::SpawnFailed) => return Err(OpenError::Io(io::Error::other("no thread for the connection"))),
        }
    } else {
        open()?
    };
    let handshake_deadline = deadline.unwrap_or_else(|| Instant::now() + timeouts.connect.max(timeouts.read));
    let remaining = handshake_deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out")));
    }
    // A backstop: a read starts only once the socket has data, so it never waits for this.
    tcp.set_read_timeout(Some(timeouts.read.min(remaining))).map_err(OpenError::Io)?;
    tcp.set_write_timeout(Some(timeouts.write.min(remaining))).map_err(OpenError::Io)?;
    let _ = tcp.set_nodelay(true);
    let mut socket = Socket::new(tcp, cancel.cloned().unwrap_or_default());
    socket.set_read_wait(Some(timeouts.read));
    socket.set_deadline(Some(handshake_deadline));
    if proxy.is_some() {
        tunnel(&mut socket, &url.host, url.port, authorization).map_err(|error| match error {
            TunnelError::Authorization => OpenError::Refused,
            TunnelError::Refused => OpenError::Proxy,
            TunnelError::Malformed => OpenError::ProxyAnswer,
            TunnelError::Io(error) => OpenError::Io(error),
        })?;
    }
    let mut stream = if !url.tls {
        Stream::Plain(socket)
    } else {
        if ServerName::try_from(url.host.clone()).is_err() {
            return Err(OpenError::Refused);
        }
        Stream::tls(socket, &url.host, client_config()).map_err(OpenError::Io)?
    };
    stream.socket_mut().set_deadline(deadline);
    let _ = stream.socket_mut().tcp().set_read_timeout(Some(timeouts.read));
    let _ = stream.socket_mut().tcp().set_write_timeout(Some(timeouts.write));
    Ok(stream)
}

/// Resolves `url.host` and connects only if every resolved IP address is globally routable
/// ([`is_public_ip`]). Fails with [`OpenError::Refused`] if any resolved address is non-public.
fn direct_public_only(url: &Url, wait: Duration, deadline: Option<Instant>) -> Result<TcpStream, OpenError> {
    let addresses: Vec<SocketAddr> = (url.host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|_| OpenError::Unreachable)?
        .collect();
    if addresses.is_empty() {
        return Err(OpenError::Unreachable);
    }
    if addresses.iter().any(|a| !is_public_ip(a.ip())) {
        return Err(OpenError::Refused);
    }
    connect_any(addresses, wait, deadline)
}

/// Opens an SSRF-safe public HTTPS connection to `url` (plugin stage 6b): requires `https` on port 443,
/// rejects local hosts and non-public IP literals up front, resolves DNS once, rejects the target
/// if any resolved IP is non-public (loopback, RFC 1918, ULA, link-local, CGNAT, multicast,
/// reserved, IPv4-mapped private), connects directly to the verified IP without re-resolving, and
/// establishes TLS with the Mozilla roots using `url.host` as SNI.
pub fn open_public_https_ssrf_safe(
    url: &Url,
    timeouts: Timeouts,
    deadline: Option<Instant>,
    cancel: Option<&Cancel>,
) -> Result<Stream, OpenError> {
    if !is_public_https_url(url) {
        return Err(OpenError::Refused);
    }
    if cancel.is_some_and(Cancel::is_cancelled) {
        return Err(OpenError::Cancelled);
    }
    if deadline.is_some_and(|until| Instant::now() >= until) {
        return Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out")));
    }
    if ServerName::try_from(url.host.clone()).is_err() {
        return Err(OpenError::Refused);
    }
    let target = url.clone();
    let open = move || direct_public_only(&target, timeouts.connect, deadline);
    let tcp = if cancel.is_some() || deadline.is_some() {
        let fallback;
        let runner = match cancel {
            Some(c) => c,
            None => {
                fallback = Cancel::new();
                &fallback
            }
        };
        match runner.run_until(open, deadline) {
            Ok(result) => result?,
            Err(RunAbort::Cancelled) => return Err(OpenError::Cancelled),
            Err(RunAbort::TimedOut) => return Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out"))),
            Err(RunAbort::SpawnFailed) => return Err(OpenError::Io(io::Error::other("no thread for the connection"))),
        }
    } else {
        open()?
    };
    let handshake_deadline = deadline.unwrap_or_else(|| Instant::now() + timeouts.connect.max(timeouts.read));
    let remaining = handshake_deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(OpenError::Io(io::Error::new(io::ErrorKind::TimedOut, "connection timed out")));
    }
    tcp.set_read_timeout(Some(timeouts.read.min(remaining))).map_err(OpenError::Io)?;
    tcp.set_write_timeout(Some(timeouts.write.min(remaining))).map_err(OpenError::Io)?;
    let _ = tcp.set_nodelay(true);
    let mut socket = Socket::new(tcp, cancel.cloned().unwrap_or_default());
    socket.set_read_wait(Some(timeouts.read));
    socket.set_deadline(Some(handshake_deadline));
    let mut stream = Stream::tls(socket, &url.host, client_config()).map_err(OpenError::Io)?;
    stream.socket_mut().set_deadline(deadline);
    let _ = stream.socket_mut().tcp().set_read_timeout(Some(timeouts.read));
    let _ = stream.socket_mut().tcp().set_write_timeout(Some(timeouts.write));
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nonlocal_request_never_tries_a_local_fallback() {
        let local = ["127.0.0.1", "10.0.0.1", "192.168.0.1", "172.16.0.1", "169.254.1.1", "::1", "fc00::1", "fe80::1", "::ffff:127.0.0.1"];
        let addresses = || local.iter().map(|ip| SocketAddr::new(ip.parse().unwrap(), 443));
        let remote: SocketAddr = "192.0.2.1:443".parse().unwrap();
        assert!(matches!(permitted_addresses(addresses(), true, true), Err(OpenError::Refused)));
        assert_eq!(permitted_addresses(addresses().chain([remote]).chain(addresses()), true, true).unwrap(), [remote]);
        assert_eq!(permitted_addresses(addresses(), true, false).unwrap().len(), local.len());
        assert!(matches!(permitted_addresses([remote].into_iter(), false, false), Err(OpenError::Refused)));
        for ip in ["0.0.0.0", "::", "::ffff:10.0.0.1", "255.255.255.255", "ff02::1"] {
            let addr = SocketAddr::new(ip.parse().unwrap(), 443);
            assert!(matches!(permitted_addresses([addr].into_iter(), true, true), Err(OpenError::Refused)));
        }
    }
}
