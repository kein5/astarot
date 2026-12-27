//! Opt-in LAN inference (ADR-030). Only the desktop owns a listener. No general IPC,
//! client-specified upstream, or credentials are forwarded to the bundled servers.

use super::Core;
use astarot_speech_server::{Profile, State};
use astarot_translation::http::is_local_ip;
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const KEY: &str = "REMOTE_SERVER_KEY";
const WAIT: Duration = Duration::from_secs(10);
const LIMIT: usize = 256 * 1024;

#[derive(Default)]
struct Run {
    stopped: AtomicBool,
    clients: Mutex<Vec<Weak<Connection>>>,
}

struct Connection {
    client: TcpStream,
    upstream: Mutex<Option<TcpStream>>,
}

impl Connection {
    fn close(&self) {
        let _ = self.client.shutdown(Shutdown::Both);
        if let Some(socket) = self.upstream.lock().unwrap().as_ref() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

impl Run {
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        for client in self
            .clients
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
        {
            client.close();
        }
    }

    fn active(&self, core: &Core) -> bool {
        !self.stopped.load(Ordering::Acquire) && !core.shutdown_requested()
    }
}

/// Drop to stop accepting requests and close active streams.
pub struct Server {
    run: Arc<Run>,
    key: Arc<String>,
    listener: Option<thread::JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.run.stop();
        if let Some(handle) = self.listener.take() {
            let _ = handle.join();
        }
    }
}

impl Server {
    /// Called off the UI thread. Fail closed if the OS vault is unavailable.
    pub fn start(core: Arc<Core>, address: SocketAddr, rotate: bool) -> io::Result<Self> {
        if !is_local_ip(address.ip()) || address.port() == 0 || core.shutdown_requested() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let listener = TcpListener::bind(address)?;
        Self::activate(core, listener, rotate)
    }

    fn activate(core: Arc<Core>, listener: TcpListener, rotate: bool) -> io::Result<Self> {
        listener.set_nonblocking(true)?;
        let store = core.config().secret_store();
        let denied = |_| io::Error::from(io::ErrorKind::PermissionDenied);
        if !matches!(store.kind(), "secret_service" | "credential_manager")
            && !(cfg!(test) && store.kind() == "memory")
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let key = match store.read(KEY).map_err(denied)? {
            Some(key)
                if !rotate && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                key
            }
            _ => {
                let mut bytes = [0; 32];
                getrandom::fill(&mut bytes).map_err(|_| io::ErrorKind::Other)?;
                let key = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
                crate::config::secrets::write_verified(store.as_ref(), KEY, &key)
                    .map_err(denied)?;
                key
            }
        };
        Self::listen(core, listener, Arc::new(key))
    }

    fn listen(core: Arc<Core>, listener: TcpListener, key: Arc<String>) -> io::Result<Self> {
        let run = Arc::new(Run::default());
        let state = run.clone();
        let token = key.clone();
        let handle = thread::Builder::new().spawn(move || {
            while state.active(&core) {
                match listener.accept() {
                    Ok((socket, peer)) if is_local_ip(peer.ip()) => {
                        let mut clients = state.clients.lock().unwrap();
                        clients.retain(|c| c.strong_count() > 0);
                        if clients.len() >= 16 || !state.active(&core) {
                            continue;
                        }
                        let client = Arc::new(Connection {
                            client: socket,
                            upstream: Mutex::new(None),
                        });
                        clients.push(Arc::downgrade(&client));
                        let (core, run, key) = (core.clone(), state.clone(), token.clone());
                        let _ = thread::Builder::new().spawn(move || {
                            let _ = serve(&core, &run, &client, &key, |profile| {
                                bundled(&core, &run, profile)
                            });
                            client.close();
                        });
                    }
                    Ok(_) => (),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25))
                    }
                    Err(_) => break,
                }
            }
            state.stop();
        })?;
        Ok(Self {
            run,
            key,
            listener: Some(handle),
        })
    }

    /// Only for an explicit copy action.
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn running(&self) -> bool {
        !self.run.stopped.load(Ordering::Acquire)
    }
}

fn reply(mut out: &TcpStream, status: &str, body: Value) -> io::Result<()> {
    let body = body.to_string();
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

// Stop exactly at the end of the header. Do not lose a first WebSocket frame.
fn head(mut socket: &TcpStream) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + WAIT;
    let mut data = Vec::new();
    let mut chunk = [0; 2048];
    while data.len() < 16384 && Instant::now() < deadline {
        let n = socket.peek(&mut chunk)?;
        if n == 0 {
            break;
        }
        let old = data.len();
        data.extend_from_slice(&chunk[..n]);
        let end = old.saturating_sub(3);
        let found = data[end..]
            .windows(4)
            .position(|p| p == b"\r\n\r\n")
            .map(|i| end + i + 4);
        if let Some(stop) = found {
            data.truncate(stop);
        }
        socket.read_exact(&mut data[old..])?;
        if found.is_some() {
            return Ok(data);
        }
    }
    Err(io::ErrorKind::InvalidData.into())
}

fn one<'a>(headers: &[httparse::Header<'a>], name: &str) -> Option<&'a str> {
    let mut values = headers.iter().filter(|h| h.name.eq_ignore_ascii_case(name));
    let value = std::str::from_utf8(values.next()?.value).ok()?;
    values.next().is_none().then_some(value)
}

fn serve(
    core: &Core,
    run: &Run,
    conn: &Connection,
    key: &str,
    resolve: impl FnOnce(Profile) -> Option<SocketAddr>,
) -> io::Result<()> {
    let socket = &conn.client;
    socket.set_read_timeout(Some(WAIT))?;
    socket.set_write_timeout(Some(WAIT))?;
    let data = head(socket)?;
    let mut headers = [httparse::EMPTY_HEADER; 48];
    let mut req = httparse::Request::new(&mut headers);
    if !matches!(req.parse(&data), Ok(httparse::Status::Complete(_))) {
        return reply(socket, "400 Bad Request", Value::Null);
    }
    if one(req.headers, "Authorization").and_then(|s| s.strip_prefix("Bearer ")) != Some(key) {
        return reply(socket, "401 Unauthorized", Value::Null);
    }
    let has = |name: &str| {
        req.headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case(name))
    };
    if has("Transfer-Encoding") || has("Origin") || !run.active(core) {
        return reply(socket, "400 Bad Request", Value::Null);
    }
    let method = req.method.unwrap_or_default();
    let path = req.path.unwrap_or_default();
    let body = match read_body(socket, method, req.headers) {
        Ok(body) => body,
        Err(io::ErrorKind::InvalidInput) => return reply(socket, "400 Bad Request", Value::Null),
        Err(io::ErrorKind::FileTooLarge) => {
            return reply(socket, "413 Content Too Large", Value::Null);
        }
        Err(kind) => return Err(kind.into()),
    };
    if path.starts_with("/mt/") {
        return translate(core, run, socket, method, path, &body);
    }
    speech(core, run, conn, resolve, &req, &body)
}

fn read_body(
    mut socket: &TcpStream,
    method: &str,
    headers: &[httparse::Header<'_>],
) -> Result<Vec<u8>, io::ErrorKind> {
    let length = one(headers, "Content-Length");
    if method != "POST" {
        if headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("Content-Length"))
            && length != Some("0")
        {
            return Err(io::ErrorKind::InvalidInput);
        }
        return Ok(Vec::new());
    }
    let len = length
        .and_then(|v| v.parse().ok())
        .filter(|n| (1..=LIMIT).contains(n))
        .ok_or(io::ErrorKind::FileTooLarge)?;
    let mut body = vec![0; len];
    let deadline = Instant::now() + WAIT;
    let mut rest = body.as_mut_slice();
    while !rest.is_empty() {
        socket
            .set_read_timeout(Some(
                deadline
                    .checked_duration_since(Instant::now())
                    .ok_or(io::ErrorKind::TimedOut)?,
            ))
            .map_err(|e| e.kind())?;
        let n = socket.read(rest).map_err(|e| e.kind())?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof);
        }
        rest = &mut rest[n..];
    }
    Ok(body)
}

fn translate(
    core: &Core,
    run: &Run,
    socket: &TcpStream,
    method: &str,
    path: &str,
    body: &[u8],
) -> io::Result<()> {
    match (method, path) {
        ("GET", "/mt/v1/models") => {
            return reply(
                socket,
                "200 OK",
                json!({"data":[{"id":core.remote_weight(),"object":"model"}]}),
            );
        }
        ("POST", "/mt/v1/chat/completions") => {
            let Some(input) = serde_json::from_slice::<Value>(body).ok() else {
                return reply(socket, "400 Bad Request", Value::Null);
            };
            let Some((model, source, target, text)) = translation(&input) else {
                return reply(socket, "400 Bad Request", Value::Null);
            };
            return match core.remote_translate(model, source, target, text, || run.active(core)) {
                Some(answer) => reply(
                    socket,
                    "200 OK",
                    json!({"choices":[{"message":{"role":"assistant","content":answer},"finish_reason":"stop"}]}),
                ),
                None => reply(socket, "503 Service Unavailable", Value::Null),
            };
        }
        _ => reply(socket, "404 Not Found", Value::Null),
    }
}

fn speech(
    core: &Core,
    run: &Run,
    conn: &Connection,
    resolve: impl FnOnce(Profile) -> Option<SocketAddr>,
    req: &httparse::Request<'_, '_>,
    body: &[u8],
) -> io::Result<()> {
    let socket = &conn.client;
    let method = req.method.unwrap_or_default();
    let path = req.path.unwrap_or_default();
    let Some((profile, target)) = route(method, path) else {
        return reply(socket, "404 Not Found", Value::Null);
    };
    if method == "POST" && !speech_body(body) {
        return reply(socket, "400 Bad Request", Value::Null);
    }
    let upgrade = target.starts_with("/v1/realtime");
    let extra = if upgrade {
        if !one(req.headers, "Upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
            || one(req.headers, "Sec-WebSocket-Version") != Some("13")
        {
            return reply(socket, "400 Bad Request", Value::Null);
        }
        let Some(ws) =
            one(req.headers, "Sec-WebSocket-Key").filter(|s| s.len() == 24 && s.is_ascii())
        else {
            return reply(socket, "400 Bad Request", Value::Null);
        };
        format!(
            "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: {ws}\r\nSec-WebSocket-Version: 13\r\n"
        )
    } else {
        format!(
            "Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        )
    };
    let Some(addr) = resolve(profile) else {
        return reply(socket, "503 Service Unavailable", Value::Null);
    };
    forward(
        core,
        run,
        conn,
        addr,
        format!("{method} {target} HTTP/1.1\r\nHost: {addr}\r\n{extra}\r\n"),
        body,
        upgrade,
    )
}

fn forward(
    core: &Core,
    run: &Run,
    conn: &Connection,
    addr: SocketAddr,
    request: String,
    body: &[u8],
    upgrade: bool,
) -> io::Result<()> {
    let mut socket = &conn.client;
    let mut local = TcpStream::connect_timeout(&addr, WAIT)?;
    local.set_write_timeout(Some(WAIT))?;
    local.set_read_timeout(Some(Duration::from_secs(120)))?;
    *conn.upstream.lock().unwrap() = Some(local.try_clone()?);
    if !run.active(core) {
        return Ok(());
    }
    local.write_all(request.as_bytes())?;
    local.write_all(body)?;
    if upgrade {
        let response = head(&local)?;
        socket.write_all(&response)?;
        if !response.starts_with(b"HTTP/1.1 101 ") {
            return Ok(());
        }
        socket.set_read_timeout(None)?;
        local.set_read_timeout(None)?;
        return thread::scope(|scope| {
            scope.spawn(|| {
                let _ = io::copy(&mut &conn.client, &mut &local);
                conn.close();
            });
            let result = io::copy(&mut &local, &mut &conn.client);
            conn.close();
            result.map(|_| ())
        });
    }
    io::copy(&mut local, &mut socket).map(|_| ())
}

// Only the PCM requests made by the speech.cpp client, including warm-up.
fn speech_body(body: &[u8]) -> bool {
    let Ok(Value::Object(fields)) = serde_json::from_slice(body) else {
        return false;
    };
    fields.get("response_format").and_then(Value::as_str) == Some("pcm")
        && fields.get("input").is_some_and(Value::is_string)
        && fields.keys().all(|k| {
            matches!(
                k.as_str(),
                "model"
                    | "input"
                    | "voice"
                    | "language"
                    | "response_format"
                    | "seed"
                    | "instructions"
                    | "voice_caption"
                    | "codec_decoder"
                    | "max_seconds"
            )
        })
}

// Stage one's OpenAI-compatible client puts the pair in the fixed header before
// the glossary, history and user instructions. Never run the supplied prompt.
fn translation(input: &Value) -> Option<(&str, &str, &str, &str)> {
    let [system, user] = input["messages"].as_array()?.as_slice() else {
        return None;
    };
    if system["role"] != "system" || user["role"] != "user" {
        return None;
    }
    let pair = system["content"]
        .as_str()?
        .lines()
        .nth(4)?
        .strip_prefix("Translate the user provided text from ")?
        .strip_suffix('.')?;
    let (from, to) = pair.split_once(" to ")?;
    Some((
        input["model"].as_str()?,
        from,
        to,
        user["content"].as_str()?,
    ))
}

fn route<'a>(method: &str, path: &'a str) -> Option<(Profile, &'a str)> {
    let (profile, target) = [
        ("/asr", Profile::Asr),
        ("/tts/ja", Profile::Japanese),
        ("/tts/multi", Profile::Multilingual),
    ]
    .into_iter()
    .find_map(|(prefix, p)| path.strip_prefix(prefix).map(|t| (p, t)))?;
    match (method, target) {
        ("GET", "/health" | "/v1/models") => (),
        ("POST", "/v1/audio/speech") if profile != Profile::Asr => (),
        ("GET", t)
            if profile == Profile::Asr
                && (t == "/v1/realtime"
                    || t.strip_prefix("/v1/realtime?model=").is_some_and(|m| {
                        m.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b))
                    })) =>
        {
            ()
        }
        _ => return None,
    }
    Some((profile, target))
}

fn bundled(core: &Core, run: &Run, profile: Profile) -> Option<SocketAddr> {
    let servers = core.speech_servers();
    let hub = servers.hub();
    let generation = {
        let _guard = servers.settings_guard();
        let state = hub.profile_state(profile);
        if matches!(state.health.state, State::Stopped | State::Failed) {
            let options = servers.start_options(core, profile).ok()?;
            if !run.active(core) {
                return None;
            }
            hub.start(profile, options, state.generation).ok()?;
        }
        hub.profile_state(profile).generation
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    while run.active(core) && Instant::now() < deadline {
        let state = hub.profile_state(profile);
        if state.generation != generation {
            break;
        }
        match state.health.state {
            State::Ready => {
                return hub
                    .binding(profile)
                    .ok()?
                    .strip_prefix("http://")?
                    .parse::<SocketAddr>()
                    .ok()
                    .filter(|a| a.ip().is_loopback());
            }
            State::Preparing => thread::sleep(Duration::from_millis(50)),
            _ => break,
        }
    }
    None
}

#[cfg(test)]
mod tests;
