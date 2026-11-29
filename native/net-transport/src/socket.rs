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
        if self.is_cancelled() {
            return None;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("cancellable-connect".into())
            .spawn(move || {
                let _ = sender.send(work());
            })
            .ok()?;
        loop {
            match receiver.recv_timeout(STOP_CHECK) {
                Ok(value) => return Some(value),
                Err(mpsc::RecvTimeoutError::Timeout) if !self.is_cancelled() => {}
                Err(_) => return None,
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
#[cfg(windows)]
pub fn connect_address(address: &SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    use std::mem::{size_of, zeroed};
    use std::os::windows::io::{FromRawSocket, RawSocket};
    use std::ptr::{null, null_mut};
    use std::sync::Once;

    use windows_sys::Win32::Networking::WinSock::{
        closesocket, connect as ws_connect, getsockopt, ioctlsocket, select, WSAGetLastError, WSAIoctl, WSASocketW, WSAStartup, AF_INET,
        AF_INET6, FD_SET, FIONBIO, INVALID_SOCKET, IPPROTO_TCP, SIO_TCP_INITIAL_RTO, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKET, SOCKET_ERROR,
        SOCK_STREAM, SOL_SOCKET, SO_ERROR, TCP_INITIAL_RTO_DEFAULT_RTT, TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS, TCP_INITIAL_RTO_PARAMETERS,
        TIMEVAL, WSADATA, WSAEINPROGRESS, WSAEWOULDBLOCK, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED,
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

    let mut nonblocking = 1u32;
    // SAFETY: `owned.0` is an open socket and `nonblocking` is a valid `u32`.
    if unsafe { ioctlsocket(owned.0, FIONBIO, &mut nonblocking) } == SOCKET_ERROR {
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
        let mut writefds = FD_SET { fd_count: 1, fd_array: [0; 64] };
        writefds.fd_array[0] = owned.0;
        let mut exceptfds = FD_SET { fd_count: 1, fd_array: [0; 64] };
        exceptfds.fd_array[0] = owned.0;
        let mut tv = TIMEVAL {
            tv_sec: timeout.as_secs().min(i32::MAX as u64) as i32,
            tv_usec: timeout.subsec_micros() as i32,
        };
        if tv.tv_sec == 0 && tv.tv_usec == 0 {
            tv.tv_usec = 1;
        }
        // SAFETY: `writefds`, `exceptfds` and `tv` live across `select`.
        let ready = unsafe { select(0, null_mut(), &mut writefds, &mut exceptfds, &tv) };
        if ready == SOCKET_ERROR {
            return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
        }
        if ready == 0 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "connection timed out"));
        }
        let mut so_error = 0i32;
        let mut len = size_of::<i32>() as i32;
        // SAFETY: `owned.0` is an open socket and `so_error` holds `len` bytes.
        if unsafe { getsockopt(owned.0, SOL_SOCKET, SO_ERROR, (&mut so_error as *mut i32).cast(), &mut len) } == SOCKET_ERROR {
            return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
        }
        if so_error != 0 {
            return Err(io::Error::from_raw_os_error(so_error));
        }
        if writefds.fd_count == 0 {
            return Err(io::Error::new(io::ErrorKind::ConnectionRefused, "connection failed"));
        }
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
