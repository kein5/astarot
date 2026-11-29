//! OSCQuery over HTTP: this app's own service (what tinyoscquery served) and the
//! client that asks VRChat's service for its host info and a parameter value.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use astarot_net_transport::http::{read_response, send_request};
use astarot_net_transport::{connect_address, Cancel, Socket};
use serde_json::Value;

use super::mdns::{Mdns, ServiceSpec};

/// Each HTTP request, served or sent, has this absolute deadline.
pub const HTTP_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
pub const OSCJSON_TYPE: &str = "_oscjson._tcp.local.";
pub const OSC_TYPE: &str = "_osc._udp.local.";
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 4 * 1024 * 1024;

/// Access of an advertised endpoint (tinyoscquery's `OSCAccess`).
pub const READWRITE_VALUE: u8 = 3;

/// A JSON string the way Python's `json.dumps` writes it (`ensure_ascii=True`).
pub fn python_json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7f => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A node of the OSCQuery tree, with tinyoscquery's JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub full_path: String,
    pub access: Option<u8>,
    pub description: Option<String>,
    /// `None` until the first child is added, as in tinyoscquery.
    pub contents: Option<Vec<Node>>,
}

impl Node {
    pub fn new(full_path: &str) -> Self {
        Self { full_path: full_path.to_string(), access: None, description: None, contents: None }
    }

    pub fn root() -> Self {
        Self { description: Some("root node".into()), ..Self::new("/") }
    }

    pub fn find(&self, full_path: &str) -> Option<&Node> {
        if self.full_path == full_path {
            return Some(self);
        }
        self.contents.as_ref()?.iter().find_map(|child| child.find(full_path))
    }

    fn find_mut(&mut self, full_path: &str) -> Option<&mut Node> {
        if self.full_path == full_path {
            return Some(self);
        }
        self.contents.as_mut()?.iter_mut().find_map(|child| child.find_mut(full_path))
    }

    /// `add_child_node`: missing parents are made on the way.
    pub fn add(&mut self, child: Node) {
        let Some((parent, _)) = child.full_path.rsplit_once('/') else { return };
        let parent = if parent.is_empty() { "/" } else { parent }.to_string();
        if self.find(&parent).is_none() {
            self.add(Node::new(&parent));
        }
        if let Some(parent) = self.find_mut(&parent) {
            parent.contents.get_or_insert_with(Vec::new).push(child);
        }
    }

    /// `advertise_endpoint(address, access=READWRITE_VALUE)` with no value.
    pub fn advertise(&mut self, address: &str) {
        self.add(Node { access: Some(READWRITE_VALUE), ..Node::new(address) });
    }

    /// tinyoscquery's JSON: CONTENTS, FULL_PATH, ACCESS, DESCRIPTION, in that order,
    /// leaving out what is unset.
    pub fn to_json(&self) -> String {
        let mut fields = Vec::new();
        if let Some(contents) = &self.contents {
            // A Python dict: a repeated key keeps its first place and its last value.
            let mut keys: Vec<(String, String)> = Vec::new();
            for child in contents {
                let key = child.full_path.rsplit('/').next().unwrap_or("").to_string();
                let value = child.to_json();
                match keys.iter_mut().find(|(k, _)| *k == key) {
                    Some(entry) => entry.1 = value,
                    None => keys.push((key, value)),
                }
            }
            let body: Vec<String> =
                keys.into_iter().map(|(k, v)| format!("{}: {}", python_json_string(&k), v)).collect();
            fields.push(format!("\"CONTENTS\": {{{}}}", body.join(", ")));
        }
        fields.push(format!("\"FULL_PATH\": {}", python_json_string(&self.full_path)));
        if let Some(access) = self.access {
            fields.push(format!("\"ACCESS\": {access}"));
        }
        if let Some(description) = &self.description {
            fields.push(format!("\"DESCRIPTION\": {}", python_json_string(description)));
        }
        format!("{{{}}}", fields.join(", "))
    }
}

/// tinyoscquery's host info for a UDP OSC server on loopback.
pub fn host_info_json(name: &str, osc_port: u16) -> String {
    format!(
        "{{\"NAME\": {}, \"OSC_IP\": \"127.0.0.1\", \"OSC_PORT\": {osc_port}, \"OSC_TRANSPORT\": \"UDP\", \
         \"EXTENSIONS\": {{\"ACCESS\": true, \"CLIPMODE\": false, \"RANGE\": true, \"TYPE\": true, \"VALUE\": true}}}}",
        python_json_string(name)
    )
}

/// Read a request head before the socket's deadline, never more than 64 KiB. The reads wait
/// with poll (WSAPoll on Windows) and look at the service's stop between slices of 20 ms, so
/// that stopping the service does not wait for a slow peer, without a short socket timeout
/// that would leave a Windows socket in no defined state (#1343).
fn read_head(socket: &mut Socket) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    let mut buffer = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && !head.windows(2).any(|w| w == b"\n\n") {
        if head.len() > MAX_HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let read = socket.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        head.extend_from_slice(&buffer[..read]);
    }
    Ok(head)
}

struct ServiceState {
    name: String,
    osc_port: u16,
    root: Node,
}

fn serve_one(stream: TcpStream, state: &RwLock<ServiceState>, stopping: &Cancel) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(HTTP_REQUEST_TIMEOUT));
    let mut stream = Socket::new(stream, stopping.clone());
    // An absolute deadline also stops a peer that drips partial headers.
    stream.set_deadline(Some(Instant::now() + HTTP_REQUEST_TIMEOUT));
    let Ok(head) = read_head(&mut stream) else {
        let _ = stream.tcp().shutdown(Shutdown::Both);
        return;
    };
    let text = String::from_utf8_lossy(&head);
    let line = text.lines().next().unwrap_or("");
    let words: Vec<&str> = line.split_whitespace().collect();
    let reply = match words.as_slice() {
        // A page in a browser can rebind its own name to 127.0.0.1 and read this service as
        // same-origin; its requests carry that name in `Host` (#459). VRChat and other OSCQuery
        // clients ask by address. A request without `Host` (HTTP/1.0) cannot come from a browser.
        ["GET", ..] if !host_allowed(request_header(&text, "host")) => Some((403, "Forbidden", String::new())),
        ["GET", path, ..] => {
            let state = state.read().unwrap_or_else(|e| e.into_inner());
            if path.contains("HOST_INFO") {
                Some((200, "OK", host_info_json(&state.name, state.osc_port)))
            } else {
                match state.root.find(path) {
                    Some(node) => Some((200, "OK", node.to_json())),
                    None => Some((404, "Not Found", "OSC Path not found".to_string())),
                }
            }
        }
        [] => None,
        _ => Some((501, "Not Implemented", String::new())),
    };
    if let Some((status, reason, body)) = reply {
        let response =
            format!("HTTP/1.0 {status} {reason}\r\nContent-type: text/json\r\nConnection: close\r\n\r\n{body}");
        let _ = stream.write_all(response.as_bytes());
    }
    let _ = stream.tcp().shutdown(Shutdown::Both);
}

/// The value of a request header, if present (the first one, case-insensitive name).
fn request_header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines()
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
}

/// No `Host`, or one that names an IP address or `localhost`, as the OBS browser source checks it.
fn host_allowed(host: Option<&str>) -> bool {
    host.is_none() || crate::obs::is_trusted_host_header(host)
}

/// This app's OSCQuery service: the HTTP server for its tree and host info, and its
/// two mDNS advertisements (`_oscjson._tcp` and `_osc._udp`) with the address 127.0.0.1.
pub struct QueryService {
    state: Arc<RwLock<ServiceState>>,
    http_port: u16,
    stopping: Cancel,
    http_thread: Option<JoinHandle<()>>,
    mdns: Option<Mdns>,
}

impl QueryService {
    /// Serve and advertise `server_name` for the OSC server on `osc_port`. On failure
    /// everything acquired so far is closed before the error returns.
    pub fn start(server_name: &str, osc_port: u16) -> io::Result<Self> {
        let state = Arc::new(RwLock::new(ServiceState { name: server_name.to_string(), osc_port, root: Node::root() }));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let http_port = listener.local_addr()?.port();
        let stopping = Cancel::new();
        let serving_state = state.clone();
        let serving_stop = stopping.clone();
        let http_thread = thread::Builder::new().name("osc_query_http".into()).spawn(move || {
            while !serving_stop.is_cancelled() {
                match listener.accept() {
                    Ok((stream, _)) => serve_one(stream, &serving_state, &serving_stop),
                    Err(_) => thread::sleep(POLL_INTERVAL),
                }
            }
        })?;
        let mut service = Self { state, http_port, stopping, http_thread: Some(http_thread), mdns: None };
        let mdns = Mdns::start()?; // `service` is dropped (and its thread stopped) on error.
        mdns.register(ServiceSpec {
            service_type: OSCJSON_TYPE.into(),
            instance: format!("{server_name}.{OSCJSON_TYPE}"),
            host: format!("{server_name}.oscjson.local."),
            port: http_port,
            txt: vec!["txtvers=1".into()],
            address: Ipv4Addr::LOCALHOST,
        });
        mdns.register(ServiceSpec {
            service_type: OSC_TYPE.into(),
            instance: format!("{server_name}.{OSC_TYPE}"),
            host: format!("{server_name}.osc.local."),
            port: osc_port,
            txt: vec!["txtvers=1".into()],
            address: Ipv4Addr::LOCALHOST,
        });
        service.mdns = Some(mdns);
        Ok(service)
    }

    pub fn http_port(&self) -> u16 {
        self.http_port
    }

    pub fn advertise_endpoint(&self, address: &str) {
        self.state.write().unwrap_or_else(|e| e.into_inner()).root.advertise(address);
    }

    /// Withdraw the advertisements and stop the HTTP server.
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stopping.cancel();
        if let Some(mdns) = self.mdns.take() {
            mdns.close();
        }
        if let Some(thread) = self.http_thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for QueryService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---------------------------------------------------------------- client

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientError {
    /// Connecting, sending or reading failed or took too long.
    Transport,
    /// The body was not JSON.
    Json,
}

/// `GET http://<ip>:<port><path>`, without proxies or redirects, within 2 seconds.
/// `Ok(None)` for any status other than 200.
pub fn get_json(ip: IpAddr, port: u16, path: &str) -> Result<Option<Value>, ClientError> {
    let deadline = Instant::now() + HTTP_REQUEST_TIMEOUT;
    let address = SocketAddr::new(ip, port);
    let tcp = connect_address(&address, HTTP_REQUEST_TIMEOUT).map_err(|_| ClientError::Transport)?;
    tcp.set_write_timeout(Some(HTTP_REQUEST_TIMEOUT)).map_err(|_| ClientError::Transport)?;
    let mut socket = Socket::new(tcp, Cancel::new());
    socket.set_deadline(Some(deadline));
    let host = match ip {
        IpAddr::V4(v4) => format!("{v4}:{port}"),
        IpAddr::V6(v6) => format!("[{v6}]:{port}"),
    };
    let headers = [("Host", host.as_str()), ("User-Agent", "ASTAROT"), ("Accept", "*/*"), ("Connection", "close")];
    send_request(&mut socket, "GET", path, &headers, b"").map_err(|_| ClientError::Transport)?;
    // The body by its length or chunks, or to the end of the connection.
    let mut answer = read_response(socket, "GET").map_err(|_| ClientError::Transport)?;
    let body = answer.body.read_up_to(MAX_BODY + 1).map_err(|_| ClientError::Transport)?;
    if body.len() > MAX_BODY {
        return Err(ClientError::Transport);
    }
    if answer.status != 200 {
        return Ok(None);
    }
    serde_json::from_slice(&body).map(Some).map_err(|_| ClientError::Json)
}
