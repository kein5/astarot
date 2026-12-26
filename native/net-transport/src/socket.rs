//! Connected TCP sockets whose reads a [`Cancel`] can end and a time can bound.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// How long a read that waits for data goes before it looks at its [`Cancel`] again.
pub const STOP_CHECK: Duration = Duration::from_millis(20);

/// Stops the reads of the sockets it is given, from any thread: a read waiting on one ends
/// within [`STOP_CHECK`] with `ConnectionAborted`, and so does every read and write after it.
/// Clones share it; a cancel is final. It holds no handle to a socket.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

/// Why [`Cancel::run_until`] returned without the worker's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunAbort {
    Cancelled,
    TimedOut,
    SpawnFailed,
}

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

    /// Runs `work` on a thread of its own and waits for it, looking at the cancel every
    /// [`STOP_CHECK`]; `None` when this is cancelled first, or when no thread could be started.
    /// What `work` gives after a cancel is dropped there. For work that blocks and cannot be
    /// stopped, a name lookup or a connection being made: the standard library can give up
    /// neither.
    pub fn run<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        self.run_until(work, None).ok()
    }

    /// Like [`run`](Self::run), also stopping once `deadline` has passed even if `work` is still
    /// blocked in DNS resolution or TCP connect.
    pub fn run_until<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        deadline: Option<Instant>,
    ) -> Result<T, RunAbort> {
        if self.is_cancelled() {
            return Err(RunAbort::Cancelled);
        }
        if deadline.is_some_and(|until| Instant::now() >= until) {
            return Err(RunAbort::TimedOut);
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        if std::thread::Builder::new()
            .name("cancellable-connect".into())
            .spawn(move || {
                let _ = sender.send(work());
            })
            .is_err()
        {
            return Err(RunAbort::SpawnFailed);
        }
        loop {
            let slice = match deadline {
                None => STOP_CHECK,
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(RunAbort::TimedOut);
                    }
                    left.min(STOP_CHECK)
                }
            };
            match receiver.recv_timeout(slice) {
                Ok(value) => return Ok(value),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.is_cancelled() {
                        return Err(RunAbort::Cancelled);
                    }
                    if deadline.is_some_and(|until| Instant::now() >= until) {
                        return Err(RunAbort::TimedOut);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(RunAbort::SpawnFailed),
            }
        }
    }

    /// [`connect_address`], given up when cancelled (then `ConnectionAborted`). A connection
    /// given up ends on its thread by its own timeout, and is closed if it is made.
    pub fn connect(&self, address: SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
        self.run(move || connect_address(&address, timeout)).unwrap_or_else(|| Err(cancelled()))
    }
}

/// The error of a read or write that a [`Cancel`] ended.
pub fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, "the connection was stopped")
}

/// A connected socket whose reads wait for data with `poll` (`WSAPoll` on Windows), a slice at a
/// time, so that its [`Cancel`] ends a stalled read within a slice. Each read waits at most its
/// read wait, and no read goes past its deadline; either ends the read with `TimedOut` (with
/// `WouldBlock` when the read wait is zero: a read that does not wait), and the socket can be
/// read again after it.
///
/// Writes are the socket's own, with its write timeout. On a socket in non-blocking mode a write
/// that cannot go on now is `WouldBlock`, unless a write wait is set: it then waits, the same way
/// as a read, for the socket to take more.
#[derive(Debug)]
pub struct Socket {
    tcp: TcpStream,
    cancel: Cancel,
    wait: Option<Duration>,
    write_wait: Option<Duration>,
    deadline: Option<Instant>,
}

impl Socket {
    /// Each read waits without a limit until [`set_read_wait`](Self::set_read_wait) or
    /// [`set_deadline`](Self::set_deadline) gives one.
    pub fn new(tcp: TcpStream, cancel: Cancel) -> Socket {
        Socket { tcp, cancel, wait: None, write_wait: None, deadline: None }
    }

    /// How long one read may wait from now on; `None` waits without a limit, and zero does not
    /// wait at all.
    pub fn set_read_wait(&mut self, wait: Option<Duration>) {
        self.wait = wait;
    }

    /// How long one write on a socket in non-blocking mode may wait for the socket to take more;
    /// `None` does not wait (`WouldBlock`).
    pub fn set_write_wait(&mut self, wait: Option<Duration>) {
        self.write_wait = wait;
    }

    /// A time no read or write goes past, whatever its wait; `None` for none.
    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub fn cancel(&self) -> &Cancel {
        &self.cancel
    }

    /// The cancel from now on, for a stream whose owner stops it its own way from a point on
    /// (with a close frame, for one).
    pub fn set_cancel(&mut self, cancel: Cancel) {
        self.cancel = cancel;
    }

    /// The socket, for its options (`set_nodelay`, `set_write_timeout`, `set_nonblocking`).
    /// Reading or writing it directly would go around the [`Cancel`] and the waits.
    pub fn tcp(&self) -> &TcpStream {
        &self.tcp
    }
}

/// Waits in slices of at most [`STOP_CHECK`] until the socket is ready for `want`, `until`
/// passes or `cancel` is cancelled; Ok(false) when the time ran out. Once `until` has passed,
/// nothing is waited for or tried again: a deadline stops even a peer that keeps sending.
fn wait_until(tcp: &TcpStream, cancel: &Cancel, until: Option<Instant>, want: Want) -> io::Result<bool> {
    loop {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let slice = match until {
            None => STOP_CHECK,
            Some(until) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(false);
                }
                left.min(STOP_CHECK)
            }
        };
        if ready(tcp, want, slice)? {
            return Ok(true);
        }
    }
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "no data before the timeout")
}

impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.wait.is_some_and(|wait| wait.is_zero()) {
            // A read that does not wait: what has arrived, or WouldBlock.
            if self.cancel.is_cancelled() {
                return Err(cancelled());
            }
            if self.deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(timed_out());
            }
            if !ready(&self.tcp, Want::Read, Duration::ZERO)? {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            return self.tcp.read(buf);
        }
        let until = match (self.wait.map(|wait| Instant::now() + wait), self.deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        loop {
            if !wait_until(&self.tcp, &self.cancel, until, Want::Read)? {
                return Err(timed_out());
            }
            match self.tcp.read(buf) {
                // Ready, and then nothing to read after all (a socket in non-blocking mode): wait
                // on, within the same time.
                Err(error) if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) => {}
                other => return other,
            }
        }
    }
}

impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let until = match (self.write_wait.map(|wait| Instant::now() + wait), self.deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        loop {
            if self.cancel.is_cancelled() {
                return Err(cancelled());
            }
            if self.deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(timed_out());
            }
            match self.tcp.write(buf) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && until.is_some() => {
                    if !wait_until(&self.tcp, &self.cancel, until, Want::Write)? {
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "the peer took nothing before the timeout"));
                    }
                }
                other => return other,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// What [`ready`] waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Read,
    Write,
}

/// The milliseconds `poll` waits for `wait`, rounded up: zero only for no wait at all.
fn millis(wait: Duration) -> i32 {
    i32::try_from(wait.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
}

/// Waits up to `wait` for the socket to have data, an end or an error to read; false when the
/// time ran out first. Zero does not wait.
pub fn readable(tcp: &TcpStream, wait: Duration) -> io::Result<bool> {
    ready(tcp, Want::Read, wait)
}

#[cfg(unix)]
fn ready(tcp: &TcpStream, want: Want, wait: Duration) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    let events = match want {
        Want::Read => libc::POLLIN,
        Want::Write => libc::POLLOUT,
    };
    let mut fd = libc::pollfd { fd: tcp.as_raw_fd(), events, revents: 0 };
    // SAFETY: one valid pollfd for a socket the TcpStream owns, for the length of the call.
    match unsafe { libc::poll(&mut fd, 1, millis(wait)) } {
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

#[cfg(windows)]
fn ready(tcp: &TcpStream, want: Want, wait: Duration) -> io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAGetLastError, WSAPoll, POLLRDNORM, POLLWRNORM, SOCKET, SOCKET_ERROR, WSAPOLLFD};
    let events = match want {
        Want::Read => POLLRDNORM,
        Want::Write => POLLWRNORM,
    };
    let mut fd = WSAPOLLFD { fd: tcp.as_raw_socket() as SOCKET, events, revents: 0 };
    // SAFETY: one valid WSAPOLLFD for a socket the TcpStream owns, for the length of the call.
    match unsafe { WSAPoll(&mut fd, 1, millis(wait)) } {
        // SAFETY: reads this thread's last Winsock error, right after the call that set it.
        SOCKET_ERROR => Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() })),
        ready => Ok(ready > 0),
    }
}

/// Connects to `host:port`, each address in turn (as Python's `create_connection` does), with
/// `timeout` for each ([`connect_address`]).
pub fn connect(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address");
    for address in (host, port).to_socket_addrs()? {
        match connect_address(&address, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Connects to `address` within `timeout`.
#[cfg(not(windows))]
pub fn connect_address(address: &SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    TcpStream::connect_timeout(address, timeout)
}

/// On Windows, a TCP connect to a closed loopback port retries SYN packets for ~2 s before
/// reporting `WSAECONNREFUSED`, so a 2 s `TcpStream::connect_timeout` expires with `TimedOut`
/// (`stalled`) instead of `ConnectionRefused` (`socket`). Setting `SIO_TCP_INITIAL_RTO` with
/// `TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS` on loopback sockets makes Winsock report
/// `WSAECONNREFUSED` immediately on the first RST.
///
/// The wait is for the event Winsock sets when the connect ends (`WSAEventSelect`), not `select`
/// or `WSAPoll`: those tell that a connecting socket is ready only at a later tick of the system
/// timer in a third or more of the connects to this PC, 10 to 25 ms after the peer took the
/// connection. A spoken translation connects twice, so it could come two ticks late (#2555).
#[cfg(windows)]
pub fn connect_address(address: &SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    use std::mem::{size_of, zeroed};
    use std::os::windows::io::{FromRawSocket, RawSocket};
    use std::ptr::{null, null_mut};
    use std::sync::Once;

    use windows_sys::Win32::Networking::WinSock::{
        closesocket, connect as ws_connect, ioctlsocket, WSACloseEvent, WSACreateEvent, WSAEnumNetworkEvents, WSAEventSelect, WSAGetLastError,
        WSAIoctl, WSASocketW, WSAStartup, WSAWaitForMultipleEvents, AF_INET, AF_INET6, FD_CONNECT, FD_CONNECT_BIT, FIONBIO, INVALID_SOCKET,
        IPPROTO_TCP, SIO_TCP_INITIAL_RTO, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKET, SOCKET_ERROR, SOCK_STREAM, TCP_INITIAL_RTO_DEFAULT_RTT,
        TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS, TCP_INITIAL_RTO_PARAMETERS, WSADATA, WSAEINPROGRESS, WSAEVENT, WSAEWOULDBLOCK, WSANETWORKEVENTS,
        WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED, WSA_INVALID_EVENT, WSA_WAIT_FAILED, WSA_WAIT_TIMEOUT,
    };

    if timeout.is_zero() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cannot set a 0 duration timeout"));
    }

    static WINSOCK: Once = Once::new();
    WINSOCK.call_once(|| {
        // SAFETY: `WSAStartup` initializes WinSock 2.2 into the zeroed `WSADATA` struct.
        let mut data: WSADATA = unsafe { zeroed() };
        let _ = unsafe { WSAStartup(0x0202, &mut data) };
    });

    struct OwnedEvent(WSAEVENT);
    impl Drop for OwnedEvent {
        fn drop(&mut self) {
            // SAFETY: `self.0` is an open event object owned exclusively by this guard.
            unsafe { WSACloseEvent(self.0) };
        }
    }

    struct OwnedSocket(SOCKET);
    impl Drop for OwnedSocket {
        fn drop(&mut self) {
            // SAFETY: `self.0` is an open WinSock socket owned exclusively by this guard.
            unsafe { closesocket(self.0) };
        }
    }

    let family = match address {
        SocketAddr::V4(_) => AF_INET as i32,
        SocketAddr::V6(_) => AF_INET6 as i32,
    };
    // Made before the socket, so that the socket, which refers to it, closes first.
    // SAFETY: WinSock is initialized above.
    let event = OwnedEvent(unsafe { WSACreateEvent() });
    if event.0 == WSA_INVALID_EVENT {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    // SAFETY: WinSock is initialized above; flags match Rust std's `TcpStream` socket creation.
    let raw = unsafe { WSASocketW(family, SOCK_STREAM, IPPROTO_TCP, null(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
    if raw == INVALID_SOCKET {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    let owned = OwnedSocket(raw);

    if address.ip().is_loopback() {
        let params = TCP_INITIAL_RTO_PARAMETERS {
            Rtt: TCP_INITIAL_RTO_DEFAULT_RTT as u16,
            MaxSynRetransmissions: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS as u8,
        };
        let mut returned = 0u32;
        // SAFETY: `owned.0` is an open TCP socket and `params` lives across this synchronous IOCTL.
        let _ = unsafe {
            WSAIoctl(
                owned.0,
                SIO_TCP_INITIAL_RTO,
                (&params as *const TCP_INITIAL_RTO_PARAMETERS).cast(),
                size_of::<TCP_INITIAL_RTO_PARAMETERS>() as u32,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
                None,
            )
        };
    }

    // This also puts the socket in non-blocking mode.
    // SAFETY: `owned.0` is an open socket and `event.0` an open event object.
    if unsafe { WSAEventSelect(owned.0, event.0, FD_CONNECT as i32) } == SOCKET_ERROR {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }

    let connected = match address {
        SocketAddr::V4(v4) => {
            // SAFETY: `SOCKADDR_IN` is a plain C struct; zeroing initializes `sin_zero`.
            let mut sa: SOCKADDR_IN = unsafe { zeroed() };
            sa.sin_family = AF_INET;
            sa.sin_port = v4.port().to_be();
            sa.sin_addr.S_un.S_addr = u32::from(*v4.ip()).to_be();
            // SAFETY: `sa` is a valid `SOCKADDR_IN` of length `size_of::<SOCKADDR_IN>()`.
            unsafe { ws_connect(owned.0, (&sa as *const SOCKADDR_IN).cast::<SOCKADDR>(), size_of::<SOCKADDR_IN>() as i32) }
        }
        SocketAddr::V6(v6) => {
            // SAFETY: `SOCKADDR_IN6` is a plain C struct.
            let mut sa: SOCKADDR_IN6 = unsafe { zeroed() };
            sa.sin6_family = AF_INET6;
            sa.sin6_port = v6.port().to_be();
            sa.sin6_flowinfo = v6.flowinfo().to_be();
            sa.sin6_addr.u.Byte = v6.ip().octets();
            sa.Anonymous.sin6_scope_id = v6.scope_id();
            // SAFETY: `sa` is a valid `SOCKADDR_IN6` of length `size_of::<SOCKADDR_IN6>()`.
            unsafe { ws_connect(owned.0, (&sa as *const SOCKADDR_IN6).cast::<SOCKADDR>(), size_of::<SOCKADDR_IN6>() as i32) }
        }
    };

    if connected == SOCKET_ERROR {
        let error = unsafe { WSAGetLastError() };
        if error != WSAEWOULDBLOCK && error != WSAEINPROGRESS {
            return Err(io::Error::from_raw_os_error(error));
        }
        // SAFETY: one open event object, for the length of the call.
        match unsafe { WSAWaitForMultipleEvents(1, (&event.0 as *const WSAEVENT).cast(), 1, millis(timeout) as u32, 0) } {
            WSA_WAIT_TIMEOUT => return Err(io::Error::new(io::ErrorKind::TimedOut, "connection timed out")),
            WSA_WAIT_FAILED => return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() })),
            _ => {}
        }
        // SAFETY: `WSANETWORKEVENTS` is a plain C struct, which the call fills in.
        let mut ended: WSANETWORKEVENTS = unsafe { zeroed() };
        // SAFETY: `owned.0` is an open socket, `event.0` the event it was given and `ended` a valid struct.
        if unsafe { WSAEnumNetworkEvents(owned.0, event.0, &mut ended) } == SOCKET_ERROR {
            return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
        }
        match ended.iErrorCode[FD_CONNECT_BIT as usize] {
            0 => {}
            error => return Err(io::Error::from_raw_os_error(error)),
        }
    }

    // A socket that still reports to an event cannot be put back in blocking mode.
    // SAFETY: `owned.0` is an open socket; no event is given.
    if unsafe { WSAEventSelect(owned.0, 0, 0) } == SOCKET_ERROR {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    let mut blocking = 0u32;
    // SAFETY: `owned.0` is an open socket and `blocking` is a valid `u32`.
    if unsafe { ioctlsocket(owned.0, FIONBIO, &mut blocking) } == SOCKET_ERROR {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }

    let raw = owned.0;
    std::mem::forget(owned);
    // SAFETY: `raw` is a connected, blocking WinSock socket whose ownership transfers to `TcpStream`.
    Ok(unsafe { TcpStream::from_raw_socket(raw as RawSocket) })
}
