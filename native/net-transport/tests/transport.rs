//! The contract of the shared transport (#1343) on loopback servers, in the clear and under TLS,
//! on Linux and Windows alike: a read can be stopped from another thread while it waits, a read
//! that waits too long ends without spoiling the stream, and HTTP bodies come framed.
//!
//! The Windows part is what #884 found: shutting a socket down from another thread does not end
//! a read blocked on it there, and a read cut short by its own socket timeout leaves a Windows
//! socket in no defined state.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use astarot_net_transport::http::{read_response, send_request};
use astarot_net_transport::{connect, open, Cancel, ClientConfig, Socket, Stream};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

/// A loopback server that runs `serve` on its one connection.
fn server(serve: impl FnOnce(TcpStream) + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        serve(stream);
    });
    port
}

/// A socket to `port` whose reads `cancel` ends, waiting at most `wait` each.
fn socket(port: u16, cancel: Cancel, wait: Option<Duration>) -> Socket {
    let tcp = connect("127.0.0.1", port, Duration::from_secs(5)).unwrap();
    let mut socket = Socket::new(tcp, cancel);
    socket.set_read_wait(wait);
    socket
}

// #2555: on Windows, `select` and `WSAPoll` tell that a connecting socket is ready only at a later
// tick of the system timer (15.6 ms) in a third or more of the connects, long after the peer took
// the connection. Each round connects at 24 moments spread over a tick, so nearly every round of
// such a wait has a late connect. A connect a busy PC held up does not come in every round.
#[test]
fn a_connect_returns_once_it_is_made_and_not_at_a_later_timer_tick() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || listener.incoming().for_each(drop));
    let round = || -> Vec<Duration> {
        let connects = (0..24u64).map(|n| {
            thread::sleep(Duration::from_micros(500 + n * 7_300 % 15_600));
            let started = Instant::now();
            connect("127.0.0.1", port, Duration::from_secs(5)).unwrap();
            started.elapsed()
        });
        connects.filter(|took| *took > Duration::from_millis(5)).collect()
    };
    let mut late = Vec::new();
    for _ in 0..30 {
        late = round();
        if late.is_empty() {
            return;
        }
    }
    panic!("each of 30 rounds had late connects, the last one {late:?}");
}

#[test]
fn a_connection_is_handed_over_in_blocking_mode() {
    let port = server(|mut stream| {
        thread::sleep(Duration::from_millis(100));
        stream.write_all(b"late").unwrap();
    });
    let mut tcp = connect("127.0.0.1", port, Duration::from_secs(5)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut buffer = [0u8; 4];
    // In non-blocking mode this is `WouldBlock` at once.
    tcp.read_exact(&mut buffer).unwrap();
    assert_eq!(&buffer, b"late");
}

#[test]
fn a_loopback_port_nothing_listens_on_is_refused_at_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // A connection's own port: nothing listens on it, and nothing else can while it is open.
    let held = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let port = held.local_addr().unwrap().port();
    let started = Instant::now();
    let error = connect("127.0.0.1", port, Duration::from_secs(10)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
    // Windows tries the SYN again for about 2 seconds unless it is told not to.
    assert!(started.elapsed() < Duration::from_secs(1), "the refusal took {:?}", started.elapsed());
}

/// Cancels `cancel` from another thread after `after`.
fn cancel_after(cancel: &Cancel, after: Duration) {
    let cancel = cancel.clone();
    thread::spawn(move || {
        thread::sleep(after);
        cancel.cancel();
    });
}

#[test]
fn a_cancel_ends_a_read_that_waits_for_data() {
    let (_hold, held) = mpsc::channel::<()>();
    let port = server(move |stream| {
        // Holds the connection open and silent until the test ends.
        let _ = held.recv();
        drop(stream);
    });
    let cancel = Cancel::new();
    let mut socket = socket(port, cancel.clone(), None);
    cancel_after(&cancel, Duration::from_millis(100));
    let started = Instant::now();
    let error = socket.read(&mut [0u8; 16]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    assert!(started.elapsed() < Duration::from_secs(2), "the read waited {:?}", started.elapsed());
    // Every read and write after it fails the same way.
    assert_eq!(socket.read(&mut [0u8; 16]).unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    assert_eq!(socket.write(b"x").unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
}

#[test]
fn a_read_that_waits_too_long_leaves_the_stream_readable() {
    let (go, started) = mpsc::channel::<()>();
    let port = server(move |mut stream| {
        stream.write_all(b"first").unwrap();
        started.recv().unwrap();
        stream.write_all(b"second").unwrap();
        thread::sleep(Duration::from_millis(200));
    });
    let mut socket = socket(port, Cancel::new(), Some(Duration::from_millis(100)));
    let mut buffer = [0u8; 16];
    let read = socket.read(&mut buffer).unwrap();
    assert_eq!(&buffer[..read], b"first");
    // Nothing comes for longer than the read wait, twice over.
    for _ in 0..2 {
        assert_eq!(socket.read(&mut buffer).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
    go.send(()).unwrap();
    socket.set_read_wait(Some(Duration::from_secs(5)));
    let mut second = Vec::new();
    while second.len() < 6 {
        let read = socket.read(&mut buffer).unwrap();
        assert!(read > 0, "the stream ended early");
        second.extend_from_slice(&buffer[..read]);
    }
    assert_eq!(second, b"second");
}

#[test]
fn a_deadline_bounds_every_read_whatever_its_wait() {
    let (_hold, held) = mpsc::channel::<()>();
    let port = server(move |stream| {
        let _ = held.recv();
        drop(stream);
    });
    let mut socket = socket(port, Cancel::new(), Some(Duration::from_secs(30)));
    socket.set_deadline(Some(Instant::now() + Duration::from_millis(150)));
    let started = Instant::now();
    assert_eq!(socket.read(&mut [0u8; 16]).unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_read_that_does_not_wait_gives_what_has_arrived_or_would_block() {
    // On a socket in blocking mode, and on one in non-blocking mode.
    for nonblocking in [false, true] {
        let (go, started) = mpsc::channel::<()>();
        let port = server(move |mut stream| {
            started.recv().unwrap();
            stream.write_all(b"data").unwrap();
            thread::sleep(Duration::from_millis(500));
        });
        let mut socket = socket(port, Cancel::new(), Some(Duration::ZERO));
        socket.tcp().set_nonblocking(nonblocking).unwrap();
        let mut buffer = [0u8; 16];
        let started = Instant::now();
        assert_eq!(socket.read(&mut buffer).unwrap_err().kind(), io::ErrorKind::WouldBlock, "non-blocking: {nonblocking}");
        assert!(started.elapsed() < Duration::from_millis(500));
        go.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let read = loop {
            match socket.read(&mut buffer) {
                Ok(read) => break read,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < until => thread::sleep(Duration::from_millis(5)),
                Err(error) => panic!("{error}"),
            }
        };
        assert_eq!(&buffer[..read], b"data");
    }
}

#[test]
fn a_socket_in_non_blocking_mode_still_waits_for_its_read() {
    let port = server(|mut stream| {
        thread::sleep(Duration::from_millis(100));
        stream.write_all(b"late").unwrap();
        thread::sleep(Duration::from_millis(300));
    });
    let mut socket = socket(port, Cancel::new(), Some(Duration::from_secs(5)));
    socket.tcp().set_nonblocking(true).unwrap();
    let mut buffer = [0u8; 16];
    let read = socket.read(&mut buffer).unwrap();
    assert_eq!(&buffer[..read], b"late");
}

/// A peer that never reads, and a socket in non-blocking mode writing to it until the peer and
/// the system hold no more; the peer is let go when the test ends.
fn a_full_socket(cancel: Cancel) -> (Socket, mpsc::Sender<()>) {
    let (hold, held) = mpsc::channel::<()>();
    let port = server(move |stream| {
        let _ = held.recv();
        drop(stream);
    });
    let mut socket = socket(port, cancel, None);
    socket.tcp().set_nonblocking(true).unwrap();
    let block = [b'x'; 65536];
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        match socket.write(&block) {
            Ok(_) => assert!(Instant::now() < until, "the peer took everything"),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) => panic!("{error}"),
        }
    }
    (socket, hold)
}

#[test]
fn a_write_waits_for_a_full_socket_only_with_a_write_wait() {
    let (mut socket, _hold) = a_full_socket(Cancel::new());
    let block = [b'x'; 65536];
    // Without a write wait it does not wait: WouldBlock, or what still fits.
    let started = Instant::now();
    let _ = socket.write(&block);
    assert!(started.elapsed() < Duration::from_millis(100), "the write waited {:?}", started.elapsed());
    socket.set_write_wait(Some(Duration::from_millis(150)));
    // What still fits is written; once nothing does, the write waits its time and gives up.
    for _ in 0..100 {
        let started = Instant::now();
        match socket.write(&block) {
            Ok(_) => continue,
            Err(error) => {
                assert_eq!(error.kind(), io::ErrorKind::TimedOut);
                let waited = started.elapsed();
                assert!(waited >= Duration::from_millis(140) && waited < Duration::from_secs(2), "{waited:?}");
                return;
            }
        }
    }
    panic!("the socket never filled up");
}

#[test]
fn a_cancel_ends_a_write_that_waits() {
    let cancel = Cancel::new();
    let (mut socket, _hold) = a_full_socket(cancel.clone());
    socket.set_write_wait(Some(Duration::from_secs(30)));
    cancel_after(&cancel, Duration::from_millis(100));
    let started = Instant::now();
    let block = [b'x'; 65536];
    let error = loop {
        match socket.write(&block) {
            Ok(_) => assert!(started.elapsed() < Duration::from_secs(5), "the socket never filled up"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    assert!(started.elapsed() < Duration::from_secs(2), "the write waited {:?}", started.elapsed());
}

#[test]
fn a_cancel_set_aside_no_longer_ends_the_reads() {
    let (_hold, held) = mpsc::channel::<()>();
    let port = server(move |stream| {
        let _ = held.recv();
        drop(stream);
    });
    let first = Cancel::new();
    let mut socket = socket(port, first.clone(), Some(Duration::from_millis(100)));
    socket.set_cancel(Cancel::new());
    first.cancel();
    assert_eq!(socket.read(&mut [0u8; 16]).unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(socket.write(b"x").unwrap(), 1);
}

#[test]
fn a_cancel_ends_an_http_body_that_stalls() {
    let (_hold, held) = mpsc::channel::<()>();
    let port = server(move |mut stream| {
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request);
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nab").unwrap();
        let _ = held.recv();
    });
    let cancel = Cancel::new();
    let mut stream = open("127.0.0.1", port, Duration::from_secs(30), None, cancel.clone()).unwrap();
    send_request(&mut stream, "GET", "/", &[("Host", "127.0.0.1")], b"").unwrap();
    let mut response = read_response(stream, "GET").unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body.read_up_to(2).unwrap(), b"ab");
    cancel_after(&cancel, Duration::from_millis(100));
    let started = Instant::now();
    assert_eq!(response.body.read_up_to(98).unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    assert!(started.elapsed() < Duration::from_secs(2), "the body waited {:?}", started.elapsed());
}

/// A process that waits about 10 seconds, started the way the app starts its helpers. A child
/// process on Windows takes every handle of ours that can be inherited.
fn waiting_child() -> std::process::Child {
    let mut command = if cfg!(windows) {
        let mut ping = std::process::Command::new("ping");
        ping.args(["-n", "11", "127.0.0.1"]);
        ping
    } else {
        let mut sleep = std::process::Command::new("sleep");
        sleep.arg("10");
        sleep
    };
    use std::process::Stdio;
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

// #1419: a process started while a download runs must not keep its connection open once the
// download has stopped. On Windows a child process takes every handle that can be inherited. The
// stop of a download, and of a speech server's request, used to shut down a second handle to the
// socket made by `try_clone`, and such a copy can be inherited (rust-lang/rust#70719): a child
// started meanwhile kept the connection open after the app had closed it, as in the OBS server
// (#1073). A Cancel is only a flag, and `connect_address` makes the one handle so that no child
// can take it.
#[test]
fn a_child_process_started_during_a_download_does_not_keep_its_connection() {
    let (ended, end) = mpsc::channel();
    let port = server(move |mut stream| {
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request);
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nab").unwrap();
        // The client's end, whenever it comes.
        let _ = ended.send(stream.read(&mut [0u8; 16]).map_err(|error| error.kind()));
    });
    let cancel = Cancel::new();
    let mut stream = open("127.0.0.1", port, Duration::from_secs(30), None, cancel.clone()).unwrap();
    send_request(&mut stream, "GET", "/", &[("Host", "127.0.0.1")], b"").unwrap();
    let mut response = read_response(stream, "GET").unwrap();
    assert_eq!(response.body.read_up_to(2).unwrap(), b"ab");
    let mut child = waiting_child();
    // A download's stop: the cancel ends the read, and the connection goes with the response.
    cancel.cancel();
    assert_eq!(response.body.read_up_to(98).unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    let stopped = Instant::now();
    drop(response);
    // 5 seconds from the stop for the end to come. A child that is slow to start takes none of them.
    let end = end.recv_timeout(Duration::from_secs(5));
    let waited = stopped.elapsed();
    let child_running = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    // A child that exits on its own lets go of a connection it kept, and can still look running just
    // after: only a child the kill ended was running when the connection ended.
    let child_killed = !child.wait().unwrap().success();
    assert_eq!(end, Ok(Ok(0)), "the connection did not end with the download after {waited:?}");
    assert!(child_running && child_killed, "the child exited before the connection ended, so nothing was checked");
}

#[test]
fn a_chunked_body_comes_whole_as_it_trickles_in() {
    let port = server(|mut stream| {
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request);
        for part in [&b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"[..], b"3\r\nab", b"c\r\n2\r", b"\nde\r\n0\r\n", b"\r\n"] {
            stream.write_all(part).unwrap();
            stream.flush().unwrap();
            thread::sleep(Duration::from_millis(30));
        }
    });
    let mut stream = open("127.0.0.1", port, Duration::from_secs(5), None, Cancel::new()).unwrap();
    send_request(&mut stream, "GET", "/", &[("Host", "127.0.0.1")], b"").unwrap();
    let mut body = Vec::new();
    read_response(stream, "GET").unwrap().body.read_to_end(&mut body).unwrap();
    assert_eq!(body, b"abcde");
}

/// A TLS server on loopback for `localhost`, with a certificate of its own, and a client
/// configuration that trusts that certificate only.
fn tls_server(serve: impl FnOnce(&mut StreamOwned<ServerConnection, TcpStream>) + Send + 'static) -> (u16, Arc<ClientConfig>) {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let certificate: CertificateDer<'static> = made.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server_config = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key)
        .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(certificate).unwrap();
    let client = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
    let port = server(move |tcp| {
        let connection = ServerConnection::new(Arc::new(server_config)).unwrap();
        let mut stream = StreamOwned::new(connection, tcp);
        serve(&mut stream);
    });
    (port, Arc::new(client))
}

#[test]
fn under_tls_a_read_that_waits_too_long_leaves_the_stream_readable() {
    let (go, started) = mpsc::channel::<()>();
    let (port, config) = tls_server(move |stream| {
        let mut request = [0u8; 5];
        stream.read_exact(&mut request).unwrap();
        stream.write_all(b"first").unwrap();
        stream.flush().unwrap();
        started.recv().unwrap();
        // Two records, the second sent after a pause.
        stream.write_all(b"sec").unwrap();
        stream.flush().unwrap();
        thread::sleep(Duration::from_millis(50));
        stream.write_all(b"ond").unwrap();
        stream.flush().unwrap();
        thread::sleep(Duration::from_millis(200));
    });
    let mut stream = open("localhost", port, Duration::from_secs(5), Some(config), Cancel::new()).unwrap();
    assert!(matches!(stream, Stream::Tls(_)));
    stream.write_all(b"hello").unwrap();
    stream.flush().unwrap();
    let mut buffer = [0u8; 16];
    let read = stream.read(&mut buffer).unwrap();
    assert_eq!(&buffer[..read], b"first");
    stream.socket_mut().set_read_wait(Some(Duration::from_millis(100)));
    for _ in 0..2 {
        assert_eq!(stream.read(&mut buffer).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
    go.send(()).unwrap();
    stream.socket_mut().set_read_wait(Some(Duration::from_secs(5)));
    let mut second = Vec::new();
    while second.len() < 6 {
        let read = stream.read(&mut buffer).unwrap();
        assert!(read > 0, "the stream ended early");
        second.extend_from_slice(&buffer[..read]);
    }
    assert_eq!(second, b"second");
}

#[test]
fn under_tls_a_cancel_ends_a_read_that_waits_for_data() {
    let (_hold, held) = mpsc::channel::<()>();
    let (port, config) = tls_server(move |stream| {
        // Completes the handshake, then stays silent until the test ends.
        let mut request = [0u8; 1];
        let _ = stream.read(&mut request);
        let _ = held.recv();
    });
    let cancel = Cancel::new();
    let mut stream = open("localhost", port, Duration::from_secs(30), Some(config), cancel.clone()).unwrap();
    stream.write_all(b"x").unwrap();
    stream.flush().unwrap();
    cancel_after(&cancel, Duration::from_millis(100));
    let started = Instant::now();
    assert_eq!(stream.read(&mut [0u8; 16]).unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    assert!(started.elapsed() < Duration::from_secs(2), "the read waited {:?}", started.elapsed());
}

#[test]
fn a_certificate_the_mozilla_roots_do_not_accept_fails_the_connection() {
    let (port, _) = tls_server(|stream| {
        let mut request = [0u8; 1];
        let _ = stream.read(&mut request);
    });
    let result = open("localhost", port, Duration::from_secs(5), Some(astarot_net_transport::client_config()), Cancel::new());
    assert!(result.is_err(), "a self-signed certificate was accepted");
}

#[test]
fn open_url_by_enforces_overall_deadline_during_slow_drip_tls_handshake() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        // Drip 1 byte of a fake TLS record header every 30 ms — faster than `timeouts.read`,
        // so only the overall deadline can bound the handshake.
        let drip = [0x16u8, 0x03, 0x03, 0x04, 0x00];
        let mut i = 0usize;
        while stop_rx.try_recv().is_err() {
            let byte = if i < drip.len() { drip[i] } else { 0x00 };
            i += 1;
            if stream.write_all(&[byte]).is_err() {
                break;
            }
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(30));
        }
    });
    let url = astarot_net_transport::Url::parse(&format!("https://127.0.0.1:{port}")).unwrap();
    let timeouts = astarot_net_transport::Timeouts {
        connect: Duration::from_secs(2),
        read: Duration::from_secs(2),
        write: Duration::from_secs(2),
    };
    let deadline = Instant::now() + Duration::from_millis(220);
    let started = Instant::now();
    let error = astarot_net_transport::open_url_by(&url, timeouts, Some(deadline), None, None).err().expect("slow-drip TLS must time out");
    let elapsed = started.elapsed();
    let _ = stop_tx.send(());
    let _ = server.join();
    match error {
        astarot_net_transport::OpenError::Io(io_err) => {
            assert_eq!(io_err.kind(), io::ErrorKind::TimedOut, "expected TimedOut, got {io_err:?}");
        }
        other => panic!("expected OpenError::Io(TimedOut), got {other:?}"),
    }
    assert!(elapsed < Duration::from_millis(1200), "TLS handshake exceeded overall deadline: {elapsed:?}");
}

#[test]
fn open_url_by_reports_timeout_when_deadline_expires_and_unreachable_when_refused() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let url = astarot_net_transport::Url::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let timeouts = astarot_net_transport::Timeouts::all(2.0);
    let refused = astarot_net_transport::open_url_by(&url, timeouts, Some(Instant::now() + Duration::from_secs(2)), None, None)
        .err()
        .expect("closed port must fail");
    assert!(matches!(refused, astarot_net_transport::OpenError::Unreachable), "expected Unreachable, got {refused:?}");

    let expired = astarot_net_transport::open_url_by(&url, timeouts, Some(Instant::now()), None, None)
        .err()
        .expect("expired deadline must fail");
    assert!(
        matches!(expired, astarot_net_transport::OpenError::Io(ref e) if e.kind() == io::ErrorKind::TimedOut),
        "expected Io(TimedOut), got {expired:?}"
    );
}
