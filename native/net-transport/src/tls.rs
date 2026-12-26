//! TLS with the Mozilla roots, over a [`Socket`].

use std::io::{self, Read, Write};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};

use crate::socket::{connect, Cancel, Socket};

/// The TLS settings of every connection: TLS 1.2 or 1.3, the Mozilla roots of `webpki-roots`
/// (the store the app's `tauri-plugin-http` uses too), no client certificate, HTTP/1.1 only.
pub fn client_config() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
            let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .expect("the ring provider supports TLS 1.2 and 1.3")
                .with_root_certificates(roots)
                .with_no_client_auth();
            Arc::new(config)
        })
        .clone()
}

/// A connection in the clear or under TLS. A read that its socket's read wait or deadline ends
/// fails with `TimedOut` and leaves the stream readable, under TLS too: the socket reads only
/// what has arrived, so TLS never sees a record cut short.
pub enum Stream {
    Plain(Socket),
    Tls(Box<StreamOwned<ClientConnection, Socket>>),
}

impl Stream {
    /// TLS to `host` over `socket`, with the handshake done now, so that a certificate the
    /// roots do not accept fails here. Any deadline set on `socket` bounds the whole handshake.
    pub fn tls(socket: Socket, host: &str, config: Arc<ClientConfig>) -> io::Result<Stream> {
        let name = ServerName::try_from(host.to_string()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "server name"))?;
        let connection = ClientConnection::new(config, name).map_err(io::Error::other)?;
        let mut stream = StreamOwned::new(connection, socket);
        while stream.conn.is_handshaking() {
            if stream.sock.cancel().is_cancelled() {
                return Err(crate::socket::cancelled());
            }
            if let Some(deadline) = stream.sock.deadline() {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "TLS handshake timed out"));
                }
                let _ = stream.sock.tcp().set_write_timeout(Some(remaining));
            }
            stream.conn.complete_io(&mut stream.sock)?;
        }
        Ok(Stream::Tls(Box::new(stream)))
    }

    pub fn socket(&self) -> &Socket {
        match self {
            Stream::Plain(socket) => socket,
            Stream::Tls(stream) => &stream.sock,
        }
    }

    /// The socket, for its read wait and deadline.
    pub fn socket_mut(&mut self) -> &mut Socket {
        match self {
            Stream::Plain(socket) => socket,
            Stream::Tls(stream) => &mut stream.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(socket) => socket.read(buf),
            Stream::Tls(stream) => match stream.read(buf) {
                // A peer that closes without close_notify ends the stream as plain TCP does; the
                // framing (Content-Length, chunks) decides whether what came was complete.
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
                other => other,
            },
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(socket) => socket.write(buf),
            Stream::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(socket) => socket.flush(),
            Stream::Tls(stream) => stream.flush(),
        }
    }
}

/// Connects to `host:port` ([`connect`]), with `timeout` for connecting, for each read's wait and
/// for each write, and under TLS to `host` when `tls` is given. `cancel` ends its reads.
pub fn open(host: &str, port: u16, timeout: Duration, tls: Option<Arc<ClientConfig>>, cancel: Cancel) -> io::Result<Stream> {
    let tcp = connect(host, port, timeout)?;
    // A backstop: a read starts only once the socket has data, so it never waits for this.
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(timeout))?;
    let mut socket = Socket::new(tcp, cancel);
    socket.set_read_wait(Some(timeout));
    match tls {
        None => Ok(Stream::Plain(socket)),
        Some(config) => Stream::tls(socket, host, config),
    }
}
