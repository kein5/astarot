//! Opening the WebSocket to a conversation service.
//!
//! `wss://` goes over TLS with the Mozilla roots, through the system proxy when one is set;
//! `ws://` only to this PC and the LAN (vLLM-Omni on the user's own machine), under the network
//! policy of the shared transport (`astarot_net_transport::open_url`, #1343), as the translation
//! providers' requests are. The key goes in a sensitive request header. No error carries the URL, a header or a body.

use std::fmt;
use std::time::Duration;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{HandshakeError, WebSocket};
use astarot_net_transport::proxy::system_proxy_for;
use astarot_net_transport::{open_url, Cancel, OpenError as Unopened, Stream, Timeouts, Url};

/// The most one event from the service may hold: an answer's audio comes in small parts.
const MAX_EVENT: usize = 16 * 1024 * 1024;

/// A service's API key. Its debug representation hides the value.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    pub fn new(key: impl Into<String>) -> Key {
        Key(key.into())
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

/// Where the conversation goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// `wss://api.openai.com/v1/realtime`, or `ws://<this PC or the LAN>:<port>/v1/realtime` for
    /// vLLM-Omni.
    pub url: String,
    /// Sent as `?model=`. `None` leaves it to the server: vLLM-Omni serves one model, and refuses
    /// a name that is not its own.
    pub model: Option<String>,
    /// Sent as `Authorization: Bearer`. vLLM-Omni may need none.
    pub key: Option<Key>,
}

/// How the connection reaches the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    /// Through the proxy the environment or Windows' Internet Settings name (`wss://` only).
    SystemProxy,
    /// Without a proxy.
    Direct,
    /// Only to this PC, without a look-up of any other name: for tests, so that no key reaches a
    /// real service.
    LoopbackOnly,
}

/// Why the connection could not be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// Not a `ws://` or `wss://` URL, or `ws://` outside this PC and the LAN.
    Url,
    /// Nothing answered, or the proxy refused the tunnel.
    Unreachable,
    /// The service refused the key (401, 403).
    KeyRefused,
    /// No realtime endpoint at that path (404).
    NotFound,
    /// The service answered the handshake with another status, or not as a WebSocket.
    Refused,
    /// The connection broke or timed out during the handshake.
    Broken,
    Cancelled,
}

impl OpenError {
    pub fn code(self) -> &'static str {
        match self {
            OpenError::Url => "talk_url_invalid",
            OpenError::Unreachable => "talk_unreachable",
            OpenError::KeyRefused => "talk_key_refused",
            OpenError::NotFound => "talk_endpoint_not_found",
            OpenError::Refused => "talk_handshake_refused",
            OpenError::Broken => "talk_connection_broken",
            OpenError::Cancelled => "talk_cancelled",
        }
    }
}

pub type Socket = WebSocket<Stream>;

/// The URL as the HTTP client reads it (`ws` as `http`), and the WebSocket target with the model.
fn targets(service: &Service) -> Result<(Url, String), OpenError> {
    let (scheme, rest) = service.url.split_once("://").ok_or(OpenError::Url)?;
    let http_scheme = match scheme.to_ascii_lowercase().as_str() {
        "ws" => "http",
        "wss" => "https",
        _ => return Err(OpenError::Url),
    };
    let url = Url::parse(&format!("{http_scheme}://{rest}")).map_err(|_| OpenError::Url)?;
    let mut target = format!("{}://{}", scheme.to_ascii_lowercase(), rest);
    if let Some(model) = &service.model {
        target.push(if target.contains('?') { '&' } else { '?' });
        target.push_str("model=");
        target.push_str(&percent(model));
    }
    Ok((url, target))
}

fn percent(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn is_loopback(host: &str) -> bool {
    host == "localhost" || host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Opens the WebSocket. Connecting, the TLS handshake and the WebSocket handshake each wait at
/// most `wait` for the service; `cancel` gives them up within about 20 ms. The socket's reads
/// then wait at most `poll`, so that a thread can read and send in turn.
pub fn open(service: &Service, network: Network, wait: Duration, poll: Duration, cancel: &Cancel) -> Result<Socket, OpenError> {
    open_socket(service, false, network, wait, poll, cancel)
}

/// Whether a service answers at its address (#1524): the WebSocket is opened as a conversation
/// opens it, then closed at once. Nothing else is sent, so no session starts. Each step waits at
/// most `wait`.
pub fn answers(service: &Service, network: Network, wait: Duration) -> Result<(), OpenError> {
    let mut socket = open(service, network, wait, wait, &Cancel::new())?;
    // A polite close; the server's reply to it is not waited for.
    let _ = socket.close(None);
    let _ = socket.flush();
    Ok(())
}

pub(crate) fn open_gemini(url: &str, key: Key, network: Network, wait: Duration, poll: Duration, cancel: &Cancel) -> Result<Socket, OpenError> {
    open_socket(&Service { url: url.into(), model: None, key: Some(key) }, true, network, wait, poll, cancel)
}

fn open_socket(service: &Service, gemini: bool, network: Network, wait: Duration, poll: Duration, cancel: &Cancel) -> Result<Socket, OpenError> {
    let (url, target) = targets(service)?;
    if network == Network::LoopbackOnly && !is_loopback(&url.host) {
        return Err(OpenError::Unreachable);
    }
    let proxy = match network {
        Network::SystemProxy => system_proxy_for(&url),
        Network::Direct | Network::LoopbackOnly => None,
    };
    let timeouts = Timeouts { connect: wait, read: wait, write: wait };
    let stream = open_url(&url, timeouts, Some(cancel), proxy.as_ref()).map_err(|error| match error {
        _ if cancel.is_cancelled() => OpenError::Cancelled,
        Unopened::Cancelled => OpenError::Cancelled,
        Unopened::Refused => OpenError::Url,
        _ => OpenError::Unreachable,
    })?;
    let mut request = target.into_client_request().map_err(|_| OpenError::Url)?;
    if let Some(Key(key)) = &service.key {
        let (header, value) = if gemini { ("x-goog-api-key", key.clone()) } else { ("authorization", format!("Bearer {key}")) };
        let mut value = HeaderValue::from_str(&value).map_err(|_| OpenError::KeyRefused)?;
        value.set_sensitive(true);
        request.headers_mut().insert(header, value);
    }
    request.headers_mut().insert("User-Agent", HeaderValue::from_static("ASTAROT"));
    let config = WebSocketConfig::default().max_message_size(Some(MAX_EVENT)).max_frame_size(Some(MAX_EVENT));
    let (mut socket, _) = tungstenite::client::client_with_config(request, stream, Some(config)).map_err(|error| match error {
        _ if cancel.is_cancelled() => OpenError::Cancelled,
        HandshakeError::Failure(tungstenite::Error::Http(response)) => match response.status().as_u16() {
            401 | 403 => OpenError::KeyRefused,
            404 => OpenError::NotFound,
            _ => OpenError::Refused,
        },
        HandshakeError::Failure(tungstenite::Error::Io(_)) | HandshakeError::Interrupted(_) => OpenError::Broken,
        HandshakeError::Failure(_) => OpenError::Refused,
    })?;
    socket.get_mut().socket_mut().set_read_wait(Some(poll));
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(url: &str, model: Option<&str>) -> Service {
        Service { url: url.into(), model: model.map(str::to_string), key: Some(Key::new("sk-secret")) }
    }

    #[test]
    fn the_model_goes_in_the_query_and_only_websocket_urls_are_taken() {
        let (url, target) = targets(&service("wss://api.openai.com/v1/realtime", Some("gpt-realtime"))).unwrap();
        assert!(url.tls);
        assert_eq!((url.host.as_str(), url.port), ("api.openai.com", 443));
        assert_eq!(target, "wss://api.openai.com/v1/realtime?model=gpt-realtime");
        let (url, target) = targets(&service("ws://192.168.1.20:8000/v1/realtime?duplex=0", Some("Qwen/Qwen3 Omni"))).unwrap();
        assert!(!url.tls);
        assert_eq!(target, "ws://192.168.1.20:8000/v1/realtime?duplex=0&model=Qwen%2FQwen3%20Omni");
        assert_eq!(targets(&service("https://api.openai.com/v1/realtime", None)).unwrap_err(), OpenError::Url);
        assert_eq!(targets(&service("api.openai.com", None)).unwrap_err(), OpenError::Url);
    }

    #[test]
    fn plain_websocket_stays_on_this_pc_and_the_lan() {
        let cancel = Cancel::new();
        let wait = Duration::from_millis(200);
        let outside = service("ws://8.8.8.8:80/v1/realtime", None);
        assert_eq!(open(&outside, Network::Direct, wait, wait, &cancel).err(), Some(OpenError::Url));
    }

    #[test]
    fn tests_never_reach_a_real_service() {
        let cancel = Cancel::new();
        let wait = Duration::from_millis(200);
        let real = service("wss://api.openai.com/v1/realtime", Some("gpt-realtime"));
        assert_eq!(open(&real, Network::LoopbackOnly, wait, wait, &cancel).err(), Some(OpenError::Unreachable));
    }

    // #1524: a check opens the WebSocket and closes it, without a word of a session; an address
    // where nothing listens, or where no realtime endpoint is, says why.
    #[test]
    fn a_check_opens_and_closes_the_websocket_and_says_why_it_failed() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let wait = Duration::from_secs(2);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut socket = tungstenite::accept(tcp).unwrap();
            // The first thing the server hears is the close: nothing of a session was sent.
            let message = socket.read().unwrap();
            assert!(message.is_close(), "{message:?}");
        });
        let local = Service { url: address, model: None, key: None };
        assert_eq!(answers(&local, Network::Direct, wait), Ok(()));
        server.join().unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let nothing = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
        drop(listener);
        let gone = Service { url: nothing, model: None, key: None };
        assert_eq!(answers(&gone, Network::Direct, wait), Err(OpenError::Unreachable));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}/elsewhere", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut tcp, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = tcp.read(&mut request).unwrap();
            tcp.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").unwrap();
        });
        let elsewhere = Service { url: address, model: None, key: None };
        assert_eq!(answers(&elsewhere, Network::Direct, wait), Err(OpenError::NotFound));
        server.join().unwrap();
    }

    #[test]
    fn the_key_shows_nowhere_but_in_its_header() {
        let shown = format!("{:?}", service("wss://api.openai.com/v1/realtime", None));
        assert!(!shown.contains("sk-secret"), "{shown}");
        assert!(shown.contains("Key(..)"));
    }
}
