//! Connected TCP sockets whose reads a [`Cancel`] can end and a time can bound.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a read that waits for data goes before it looks at its [`Cancel`] again.
pub const STOP_CHECK: Duration = Duration::from_millis(20);

/// Stops the reads of the sockets it is given, from any thread: a read waiting on one ends
/// within [`STOP_CHECK`] with `ConnectionAborted`, and so does every read and write after it.
/// Clones share it; a cancel is final. It holds no handle to a socket.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// The error of a read or write that a [`Cancel`] ended.
pub fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, "the connection was stopped")
}

/// A connected socket whose reads wait for data with `poll` (`WSAPoll` on Windows), a slice at a
/// time, so that its [`Cancel`] ends a stalled read within a slice. Each read waits at most its
/// read wait, and no read goes past its deadline; either ends the read with `TimedOut`, and the
/// socket can be read again after it. Writes are the socket's own, with its write timeout.
#[derive(Debug)]
pub struct Socket {
    tcp: TcpStream,
    cancel: Cancel,
    wait: Option<Duration>,
    deadline: Option<Instant>,
}

impl Socket {
    /// Each read waits without a limit until [`set_read_wait`](Self::set_read_wait) or
    /// [`set_deadline`](Self::set_deadline) gives one.
    pub fn new(tcp: TcpStream, cancel: Cancel) -> Socket {
        Socket { tcp, cancel, wait: None, deadline: None }
    }

    /// How long one read may wait from now on; `None` waits without a limit.
    pub fn set_read_wait(&mut self, wait: Option<Duration>) {
        self.wait = wait;
    }

    /// A time no read goes past, whatever its read wait; `None` for none.
    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    pub fn cancel(&self) -> &Cancel {
        &self.cancel
    }

    /// The socket, for its options (`set_nodelay`, `set_write_timeout`). Reading or writing it
    /// directly would go around the [`Cancel`] and the read wait.
    pub fn tcp(&self) -> &TcpStream {
        &self.tcp
    }
}

impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let until = match (self.wait.map(|wait| Instant::now() + wait), self.deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        loop {
            if self.cancel.is_cancelled() {
                return Err(cancelled());
            }
            let slice = match until {
                None => STOP_CHECK,
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "no data before the timeout"));
                    }
                    left.min(STOP_CHECK)
                }
            };
            if readable(&self.tcp, slice)? {
                match self.tcp.read(buf) {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    other => return other,
                }
            }
        }
    }
}

impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(cancelled());
        }
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// Waits up to `wait` for the socket to have data, an end or an error to read; false when the
/// time ran out first.
#[cfg(unix)]
pub fn readable(tcp: &TcpStream, wait: Duration) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd { fd: tcp.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let millis = libc::c_int::try_from(wait.as_millis().max(1)).unwrap_or(libc::c_int::MAX);
    // SAFETY: one valid pollfd for a socket the TcpStream owns, for the length of the call.
    match unsafe { libc::poll(&mut fd, 1, millis) } {
        -1 => {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                Ok(false)
            } else {
                Err(error)
            }
        }
        ready => Ok(ready > 0),
    }
}

/// Waits up to `wait` for the socket to have data, an end or an error to read; false when the
/// time ran out first.
#[cfg(windows)]
pub fn readable(tcp: &TcpStream, wait: Duration) -> io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAGetLastError, WSAPoll, POLLRDNORM, SOCKET, SOCKET_ERROR, WSAPOLLFD};
    let mut fd = WSAPOLLFD { fd: tcp.as_raw_socket() as SOCKET, events: POLLRDNORM, revents: 0 };
    let millis = i32::try_from(wait.as_millis().max(1)).unwrap_or(i32::MAX);
    // SAFETY: one valid WSAPOLLFD for a socket the TcpStream owns, for the length of the call.
    match unsafe { WSAPoll(&mut fd, 1, millis) } {
        // SAFETY: reads this thread's last Winsock error, right after the call that set it.
        SOCKET_ERROR => Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() })),
        ready => Ok(ready > 0),
    }
}

/// Connects to `host:port`, each address in turn (as Python's `create_connection` does), with
/// `timeout` for each.
pub fn connect(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address");
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}
