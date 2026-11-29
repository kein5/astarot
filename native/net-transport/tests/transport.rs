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
