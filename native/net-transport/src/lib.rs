//! The network transport the ASTAROT crates share (#1343): connected sockets whose reads can be
//! stopped from another thread and bounded in time, TLS with the Mozilla roots, and the framing
//! of HTTP/1.1.
//!
//! - [`socket`]: [`Cancel`], [`Socket`] and [`connect`]. A read waits for data with `poll`
//!   (`WSAPoll` on Windows) in slices of at most 20 ms and looks at its [`Cancel`] between them.
//!   It reads only once the socket has something to read, so a wait that runs out never leaves a
//!   read cut short by a socket timeout behind.
//! - [`tls`]: [`client_config`] and [`Stream`], a socket in the clear or under TLS.
//! - [`http`]: a request written as given, and a response read with its body framed by
//!   `Content-Length`, chunked transfer coding or the connection's end.
//! - [`url`] and [`connection`]: the URLs the crates connect to and the network policy for them
//!   (plain HTTP only to this PC and the LAN), and [`open_url`], which connects under it,
//!   through a [`proxy`] when one is given.
//! - [`proxy`]: the proxy of the environment or of Windows' Internet Settings, and `CONNECT`.
//!
//! Why reads wait this way: on Windows, shutting a socket down from another thread does not end
//! a read blocked on it (#884), and a read or write that its own socket timeout cut short leaves
//! a Windows socket in no defined state. A [`Cancel`] is only a flag for the same reason it
//! holds no second handle to the socket: a handle made by `try_clone` can be inherited on
//! Windows, and a child process the app started while a connection was open kept it open
//! (#1073).
//!
//! No proxy is used unless one is given, nothing follows a redirect by itself, and nothing here
//! logs or puts into an error a URL, a header or a body.

pub mod connection;
pub mod http;
pub mod proxy;
pub mod socket;
pub mod tls;
pub mod url;

pub use connection::{open_public_https_ssrf_safe, open_url, open_url_by, OpenError, Timeouts};
pub use socket::{connect, connect_address, Cancel, RunAbort, Socket};
pub use tls::{client_config, open, Stream};
pub use url::Url;

/// The TLS client settings type of [`client_config`] and [`open`], for a caller that keeps one.
pub use rustls::ClientConfig;
