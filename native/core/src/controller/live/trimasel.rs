//! One local delivery for review, independent of live CLI acceptance (ADR-041).
use super::{PlatformStream, constant_time_eq, platform, read_ndjson_line, write_ndjson_line};
use serde::Deserialize;
use std::{
    io::{self, BufReader, Read, Write},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(1);

#[cfg(target_os = "linux")]
fn connect() -> io::Result<(platform::Stream, Option<String>)> {
    let root = std::env::var_os("XDG_RUNTIME_DIR").ok_or(io::ErrorKind::NotFound)?;
    let root = std::path::PathBuf::from(root);
    if !root.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok((
        platform::connect_trimasel(&root.join("trimasel/astarot.sock"))?,
        None,
    ))
}

#[cfg(windows)]
fn connect() -> io::Result<(platform::Stream, Option<String>)> {
    use std::path::{Component, PathBuf, Prefix};
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?);
    if !root.is_absolute()
        || !matches!(root.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut nonce = String::new();
    std::fs::File::open(root.join("TRIMASEL/astarot.nonce"))?
        .take(33)
        .read_to_string(&mut nonce)?;
    if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let pipe = format!(
        r"\\.\pipe\trimasel-astarot-{}",
        platform::current_user_sid_string()?
    );
    Ok((platform::connect_trimasel(&pipe, LIMIT)?, Some(nonce)))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn connect() -> io::Result<(platform::Stream, Option<String>)> {
    Err(io::ErrorKind::Unsupported.into())
}

// Limit the whole exchange, including a peer that trickles partial frames.
struct Channel(platform::Stream, Instant);
impl Channel {
    fn remaining(&self) -> io::Result<Duration> {
        self.1
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or(io::ErrorKind::TimedOut.into())
    }
}
impl Read for Channel {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(Some(self.remaining()?))?;
        self.0.read(buf)
    }
}
impl Write for Channel {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(Some(self.remaining()?))?;
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        // Both transports write directly. Never wait on Windows FlushFileBuffers.
        Ok(())
    }
}

#[derive(Deserialize)]
struct Ready {
    protocol: u32,
    ready: bool,
    nonce: Option<String>,
}

/// A positive reply means the receiver took the text for review.
pub fn deliver(text: &str, current: impl Fn() -> bool) -> bool {
    let Ok((stream, nonce)) = connect() else {
        return false;
    };
    exchange(stream, nonce.as_deref(), text, current)
}

fn exchange(
    stream: platform::Stream,
    nonce: Option<&str>,
    text: &str,
    current: impl Fn() -> bool,
) -> bool {
    let mut reader = BufReader::new(Channel(stream, Instant::now() + LIMIT));
    let Ok(Some(line)) = read_ndjson_line(&mut reader, 1024) else {
        return false;
    };
    let Ok(ready) = serde_json::from_str::<Ready>(&line) else {
        return false;
    };
    if ready.protocol != 1
        || !ready.ready
        || nonce.is_some_and(|n| {
            !constant_time_eq(
                n.as_bytes(),
                ready.nonce.as_deref().unwrap_or_default().as_bytes(),
            )
        })
        || !reader.buffer().is_empty()
        || !current()
    {
        return false;
    }
    let request = serde_json::json!({"kind":"review","text":text});
    if write_ndjson_line(reader.get_mut(), &request).is_err() {
        return false;
    }
    let Ok(Some(reply)) = read_ndjson_line(&mut reader, 1024) else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(&reply).is_ok_and(|v| v["ok"] == true)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn attempt(hello: &str, ack: &str, current: bool) -> (bool, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("receiver");
        assert!(platform::connect_trimasel(&path).is_err());
        let socket = UnixListener::bind(&path).unwrap();
        let client = platform::connect_trimasel(&path).unwrap();
        let (mut stream, _) = socket.accept().unwrap();
        // Queue the full greeting first. An oversized payload lets exchange close
        // the socket before a separate write of the newline.
        writeln!(stream, "{hello}").unwrap();
        std::thread::scope(|s| {
            let receiver = s.spawn(move || {
                let line = read_ndjson_line(&mut BufReader::new(&stream), 262144)
                    .unwrap()
                    .unwrap_or_default();
                if !line.is_empty() {
                    writeln!(stream, "{ack}").unwrap();
                }
                line
            });
            let ok = exchange(client, Some("test"), "例\n二", || current);
            (ok, receiver.join().unwrap())
        })
    }

    #[test]
    fn trimasel_reviews_exact_text_and_requires_ack() {
        let hello = r#"{"protocol":1,"ready":true,"nonce":"test"}"#;
        let (ok, line) = attempt(hello, r#"{"ok":true}"#, true);
        assert!(ok);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&line).unwrap(),
            serde_json::json!({"kind":"review","text":"例\n二"})
        );
        for ack in [r#"{"ok":false}"#, "bad", ""] {
            assert!(!attempt(hello, ack, true).0);
        }
        assert_eq!(attempt(hello, "", false), (false, String::new()));
        for invalid in [
            hello.replace("test", "other"),
            hello.replace('1', "2"),
            hello.replace("true", "false"),
            "x".repeat(1025),
        ] {
            assert_eq!(attempt(&invalid, "", true), (false, String::new()));
        }
    }
}
