//! Keep the stop probe in its own process. No sibling test can start another
//! server on the released port or spawn a child with a copy of the listener.
mod common;

use astarot_adapters::obs::{ObsBrowserSourceServer, ObsPageSettings};
use common::obs::{closed, stalled};
use socket2::{Domain, Socket, Type};
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr};

#[test]
fn handler_admission_is_bounded_and_stop_rejects_new_clients() {
    let server = ObsBrowserSourceServer::new("127.0.0.1", 0, "secret-token", None, ObsPageSettings::default);
    server.start().unwrap();
    let address = server.local_addr().unwrap();
    let mut requests: Vec<_> = (0..16).map(|_| stalled(address.port(), "GET /obs")).collect();

    // The accept loop handles connections in order. Refusal must happen while
    // all sixteen earlier requests are still open, not after their deadline.
    let mut extra = stalled(address.port(), "GET /obs");
    assert!(closed(&mut extra), "the 17th request is refused");
    for request in &requests {
        request.set_nonblocking(true).unwrap();
        assert_eq!(request.peek(&mut [0]).unwrap_err().kind(), ErrorKind::WouldBlock);
        request.set_nonblocking(false).unwrap();
    }

    // Bind the client while the server still owns its port. Otherwise Linux
    // can pick the released destination port as the source and connect to itself.
    let probe = Socket::new(Domain::IPV4, Type::STREAM, None).unwrap();
    probe.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into()).unwrap();
    assert_ne!(probe.local_addr().unwrap().as_socket().unwrap(), address);
    server.stop();
    assert!(server.is_stopped());
    assert_eq!(probe.connect(&address.into()).unwrap_err().kind(), ErrorKind::ConnectionRefused);
    for request in &mut requests {
        assert!(closed(request));
    }
}
