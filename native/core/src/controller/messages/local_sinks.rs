//! Built-in local external-integration sink nodes (`core.file_append` and `core.osc_send`).
//!
//! Safety boundaries enforced unconditionally (Issue #3010 Decision 630 Q7):
//! - Both nodes require explicit user consent (`requires_consent_kind`) and start disabled (`OFF`).
//! - `core.file_append` is strictly confined to the app-managed `append/` directory with an
//!   extension allowlist (`.txt`, `.csv`, `.jsonl`), symlink rejection (`O_NOFOLLOW` on Unix +
//!   metadata & canonical containment checks), per-entry size cap, and cumulative file size cap.
//! - `core.osc_send` is strictly confined to local destinations: loopback (`127.0.0.0/8`, `::1`,
//!   `"localhost"` without DNS) and explicit RFC 1918 / IPv6 ULA LAN IP literals. Public IPs,
//!   arbitrary hostnames, multicast, link-local, and broadcast destinations are rejected.
//! - Webhook and clipboard nodes are intentionally NOT built in (left to external plugins).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::{Component, Path, PathBuf};

use astarot_adapters::osc::packet::{OscArg, OscMessage};
use serde_json::json;

use super::utility::UtilityContext;

/// Default relative filename for `core.file_append`.
pub const DEFAULT_APPEND_FILE: &str = "astarot-append.txt";
/// Default output format for `core.file_append`.
pub const DEFAULT_APPEND_FORMAT: &str = "timestamped";
/// Maximum filename length in characters for `core.file_append`.
pub const APPEND_FILE_MAX_CHARS: usize = 128;
/// Maximum single appended entry size in bytes.
pub const MAX_APPEND_ENTRY_BYTES: usize = 4096;
/// Maximum cumulative file size for `core.file_append` (10 MiB).
pub const MAX_APPEND_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Default local OSC destination host (`127.0.0.1` loopback).
pub const DEFAULT_OSC_HOST: &str = "127.0.0.1";
/// Default local OSC destination port.
pub const DEFAULT_OSC_PORT: u64 = 9000;
/// Default OSC address path for `core.osc_send`.
pub const DEFAULT_OSC_ADDRESS: &str = "/astarot/text";
/// Default OSC argument type for `core.osc_send`.
pub const DEFAULT_OSC_VALUE_TYPE: &str = "string";
/// Maximum OSC host string length in characters.
pub const OSC_HOST_MAX_CHARS: usize = 64;
/// Maximum OSC address string length in characters.
pub const OSC_ADDRESS_MAX_CHARS: usize = 128;
/// Maximum UTF-8 byte length sent in a single `OscArg::String` payload.
pub const MAX_OSC_STRING_BYTES: usize = 1024;

const ALLOWED_APPEND_EXTENSIONS: &[&str] = &["txt", "csv", "jsonl"];

// ------------------------------------------------------------------------- core.file_append

/// Validates a relative filename for `core.file_append`.
///
/// Rejects absolute paths, drive prefixes, `..` / `.` segments, backslashes, control characters,
/// reserved Windows characters, and any extension outside `.txt`, `.csv`, and `.jsonl`.
pub fn validate_append_file_name(raw: &str) -> Result<&str, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > APPEND_FILE_MAX_CHARS {
        return Err("appendFile must be 1..=128 characters");
    }
    if trimmed.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\')) {
        return Err("appendFile contains forbidden path characters");
    }
    if trimmed.starts_with('/') || trimmed.ends_with('/') {
        return Err("appendFile must be a relative file path inside the managed append folder");
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err("appendFile must not be an absolute path");
    }
    let mut component_count = 0usize;
    for comp in path.components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_str().ok_or("appendFile must be valid UTF-8")?;
                if s.is_empty() || s == "." || s == ".." || s.ends_with(' ') || s.ends_with('.') {
                    return Err("appendFile contains an invalid path component");
                }
                component_count += 1;
            }
            _ => return Err("appendFile must not contain path traversal or root components"),
        }
    }
    if component_count == 0 || component_count > 3 {
        return Err("appendFile nesting depth must be 1..=3");
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !ext
        .as_deref()
        .is_some_and(|e| ALLOWED_APPEND_EXTENSIONS.contains(&e))
    {
        return Err("appendFile extension must be .txt, .csv, or .jsonl");
    }
    Ok(trimmed)
}

/// Resolves and verifies the target path strictly inside `managed_root`, refusing symlinks.
fn resolve_confined_append_path(managed_root: &Path, relative_file: &str) -> Result<PathBuf, &'static str> {
    let rel = validate_append_file_name(relative_file)?;
    fs::create_dir_all(managed_root).map_err(|_| "failed to create managed append directory")?;
    if fs::symlink_metadata(managed_root)
        .map_err(|_| "failed to inspect managed append directory")?
        .file_type()
        .is_symlink()
    {
        return Err("managed append directory must not be a symlink");
    }
    let canonical_root = managed_root
        .canonicalize()
        .map_err(|_| "failed to canonicalize managed append directory")?;

    let mut cur = canonical_root.clone();
    let rel_path = Path::new(rel);
    let components: Vec<_> = rel_path.components().collect();
    for (idx, comp) in components.iter().enumerate() {
        let Component::Normal(part) = comp else {
            return Err("invalid path component");
        };
        cur.push(part);
        let is_last = idx + 1 == components.len();
        if !is_last {
            if cur.exists() {
                let meta = fs::symlink_metadata(&cur).map_err(|_| "failed to inspect parent directory")?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err("symlink or non-directory component refused");
                }
            } else {
                fs::create_dir(&cur).map_err(|_| "failed to create subdirectory")?;
            }
            let canon_dir = cur
                .canonicalize()
                .map_err(|_| "failed to canonicalize subdirectory")?;
            if !canon_dir.starts_with(&canonical_root) {
                return Err("path escaped managed append directory");
            }
        } else if let Ok(meta) = fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err("target file must be a regular non-symlink file");
            }
        }
    }
    Ok(cur)
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn sanitize_single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

fn csv_escape(field: &str) -> String {
    let clean = sanitize_single_line(field);
    let escaped = clean.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

/// Formats one entry for `core.file_append` according to `format`, bounded to
/// [`MAX_APPEND_ENTRY_BYTES`].
pub fn format_append_entry(format: &str, source: &str, text: &str, ctx: &UtilityContext) -> String {
    let raw = match format {
        "plain" => sanitize_single_line(text),
        "csv" => format!(
            "{},{},{},{}",
            csv_escape(&ctx.time_hms),
            csv_escape(source),
            csv_escape(&ctx.speaker),
            csv_escape(text),
        ),
        "jsonl" => json!({
            "time": ctx.time_hms,
            "source": source,
            "speaker": ctx.speaker,
            "lang": ctx.language,
            "text": text,
        })
        .to_string(),
        _ => {
            let line = sanitize_single_line(text);
            if ctx.time_hms.is_empty() {
                line
            } else {
                format!("{} {}", ctx.time_hms, line)
            }
        }
    };
    let bounded = truncate_utf8_bytes(&raw, MAX_APPEND_ENTRY_BYTES.saturating_sub(1));
    format!("{bounded}\n")
}

/// Appends one formatted line to a strictly confined file under `managed_root`.
pub fn append_local_file_entry(
    managed_root: &Path,
    relative_file: &str,
    format: &str,
    source: &str,
    text: &str,
    ctx: &UtilityContext,
) -> Result<PathBuf, &'static str> {
    let target = resolve_confined_append_path(managed_root, relative_file)?;
    let entry = format_append_entry(format, source, text, ctx);

    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = opts
        .open(&target)
        .map_err(|_| "failed to open local append file")?;
    let meta = file
        .metadata()
        .map_err(|_| "failed to inspect local append file")?;
    if !meta.is_file() {
        return Err("target path is not a regular file");
    }
    if meta.len().saturating_add(entry.len() as u64) > MAX_APPEND_FILE_BYTES {
        return Err("local append file reached maximum size limit");
    }
    file.write_all(entry.as_bytes())
        .map_err(|_| "failed to write local append entry")?;
    Ok(target)
}

// ------------------------------------------------------------------------- core.osc_send

/// Validates that `host` targets ONLY loopback (`127.0.0.0/8`, `::1`, `"localhost"`) or an
/// explicit private LAN IP literal (RFC 1918 IPv4 or IPv6 ULA `fc00::/7`).
///
/// Rejects public IP addresses, arbitrary hostnames (no DNS lookup), broadcast, multicast,
/// link-local, CGNAT, and unspecified addresses.
pub fn validate_local_osc_host(host: &str) -> Result<IpAddr, &'static str> {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.chars().count() > OSC_HOST_MAX_CHARS {
        return Err("oscHost must be 1..=64 characters");
    }
    if trimmed.eq_ignore_ascii_case("localhost") {
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    let ip: IpAddr = trimmed
        .parse()
        .map_err(|_| "oscHost must be `localhost` or a literal loopback/LAN IP address")?;
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() {
                return Ok(IpAddr::V4(v4));
            }
            if v4.is_private()
                && !v4.is_broadcast()
                && !v4.is_unspecified()
                && !v4.is_multicast()
                && !v4.is_link_local()
            {
                return Ok(IpAddr::V4(v4));
            }
            Err("oscHost must be loopback (127.0.0.0/8) or a private LAN IPv4 address (RFC 1918)")
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return Ok(IpAddr::V6(v6));
            }
            // IPv6 Unique Local Address (fc00::/7), excluding multicast/link-local/mapped/global.
            let is_ula = (v6.segments()[0] & 0xfe00) == 0xfc00;
            if is_ula && !v6.is_unspecified() && !v6.is_multicast() {
                return Ok(IpAddr::V6(v6));
            }
            Err("oscHost must be loopback (::1) or a private LAN IPv6 ULA address (fc00::/7)")
        }
    }
}

/// Validates an OSC 1.0 address path for `core.osc_send`.
pub fn validate_osc_address(address: &str) -> Result<&str, &'static str> {
    let trimmed = address.trim();
    if trimmed.len() < 2 || trimmed.chars().count() > OSC_ADDRESS_MAX_CHARS {
        return Err("oscAddress must be 2..=128 characters");
    }
    if !trimmed.starts_with('/') {
        return Err("oscAddress must start with `/`");
    }
    if !trimmed.bytes().all(|b| {
        (0x21..=0x7E).contains(&b)
            && !matches!(b, b'*' | b'?' | b'[' | b']' | b'{' | b'}' | b'#' | b',')
    }) {
        return Err("oscAddress contains invalid OSC characters");
    }
    Ok(trimmed)
}

/// Encodes `text` as an OSC 1.0 UDP datagram using `value_type` (`"string"`, `"int"`, `"float"`,
/// or `"bool"`). Returns `None` if `text` cannot be parsed as the requested numeric/bool type.
pub fn encode_local_osc_datagram(address: &str, value_type: &str, text: &str) -> Option<Vec<u8>> {
    let addr = validate_osc_address(address).ok()?;
    let arg = match value_type {
        "int" => OscArg::Int(text.trim().parse::<i32>().ok()?),
        "float" => {
            let v = text.trim().parse::<f32>().ok()?;
            if !v.is_finite() {
                return None;
            }
            OscArg::Float(v)
        }
        "bool" => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "on" | "yes" => OscArg::Bool(true),
            "false" | "0" | "off" | "no" => OscArg::Bool(false),
            _ => return None,
        },
        _ => OscArg::String(truncate_utf8_bytes(text, MAX_OSC_STRING_BYTES).to_owned()),
    };
    Some(OscMessage::new(addr, vec![arg]).encode())
}

/// Sends a single OSC 1.0 UDP datagram strictly to a validated loopback or LAN IP address.
pub fn send_local_osc_message(
    host: &str,
    port: u16,
    address: &str,
    value_type: &str,
    text: &str,
) -> Result<bool, &'static str> {
    if port == 0 {
        return Err("oscPort must be in 1..=65535");
    }
    let ip = validate_local_osc_host(host)?;
    let Some(datagram) = encode_local_osc_datagram(address, value_type, text) else {
        return Ok(false);
    };
    let bind_addr: SocketAddr = match ip {
        IpAddr::V4(v4) if v4.is_loopback() => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        IpAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        IpAddr::V6(v6) if v6.is_loopback() => SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0),
        IpAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
    };
    let socket = UdpSocket::bind(bind_addr).map_err(|_| "failed to bind local OSC UDP socket")?;
    let _ = socket.set_broadcast(false);
    let _ = socket.set_nonblocking(true);
    let dest = SocketAddr::new(ip, port);
    socket
        .send_to(&datagram, dest)
        .map_err(|_| "failed to send local OSC UDP datagram")?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_adapters::osc::packet::decode_packet;

    #[test]
    fn append_file_name_rejects_traversal_absolute_paths_and_disallowed_extensions() {
        assert!(validate_append_file_name("notes.txt").is_ok());
        assert!(validate_append_file_name("sub/chat.csv").is_ok());
        assert!(validate_append_file_name("log.jsonl").is_ok());

        for bad in [
            "",
            "../escape.txt",
            "a/../b.txt",
            "/etc/passwd.txt",
            "C:\\temp\\notes.txt",
            "sub\\notes.txt",
            "script.sh",
            "app.exe",
            "noext",
            "a/b/c/d.txt",
            "bad\0.txt",
        ] {
            assert!(validate_append_file_name(bad).is_err(), "expected error for `{bad}`");
        }
    }

    #[test]
    fn append_local_file_writes_all_formats_and_rejects_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("append");
        let ctx = UtilityContext {
            speaker: "Alice".into(),
            language: "English".into(),
            time_hms: "12:34:56".into(),
        };

        let p_txt = append_local_file_entry(&root, "log.txt", "timestamped", "chat", "Hello\nworld", &ctx).unwrap();
        assert_eq!(fs::read_to_string(&p_txt).unwrap(), "12:34:56 Hello world\n");

        let p_csv = append_local_file_entry(&root, "log.csv", "csv", "chat", "say \"hi\"", &ctx).unwrap();
        assert_eq!(
            fs::read_to_string(&p_csv).unwrap(),
            "\"12:34:56\",\"chat\",\"Alice\",\"say \"\"hi\"\"\"\n"
        );

        let p_jsonl = append_local_file_entry(&root, "log.jsonl", "jsonl", "chat", "hello", &ctx).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_str(fs::read_to_string(&p_jsonl).unwrap().trim()).unwrap();
        assert_eq!(parsed["time"], "12:34:56");
        assert_eq!(parsed["speaker"], "Alice");
        assert_eq!(parsed["text"], "hello");

        #[cfg(unix)]
        {
            let outside = dir.path().join("outside.txt");
            fs::write(&outside, "secret").unwrap();
            std::os::unix::fs::symlink(&outside, root.join("link.txt")).unwrap();
            assert!(append_local_file_entry(&root, "link.txt", "plain", "chat", "x", &ctx).is_err());
        }
    }

    #[test]
    fn local_osc_host_allows_loopback_and_private_lan_only() {
        for ok in [
            "localhost",
            "127.0.0.1",
            "127.0.0.2",
            "::1",
            "10.0.0.5",
            "172.16.4.12",
            "192.168.1.42",
            "fd12:3456:789a::1",
        ] {
            assert!(validate_local_osc_host(ok).is_ok(), "expected ok for `{ok}`");
        }
        for bad in [
            "",
            "example.com",
            "8.8.8.8",
            "1.1.1.1",
            "100.64.0.1",
            "169.254.169.254",
            "224.0.0.1",
            "255.255.255.255",
            "0.0.0.0",
            "2001:4860:4860::8888",
            "fe80::1",
            "ff02::1",
            "::",
            "::ffff:127.0.0.1",
            "http://127.0.0.1:9000",
        ] {
            assert!(validate_local_osc_host(bad).is_err(), "expected err for `{bad}`");
        }
    }

    #[test]
    fn local_osc_sends_real_osc_packets_over_loopback_udp() {
        let rx = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        rx.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        let port = rx.local_addr().unwrap().port();

        assert_eq!(
            send_local_osc_message("127.0.0.1", port, "/astarot/msg", "string", "hello osc"),
            Ok(true)
        );
        let mut buf = [0u8; 2048];
        let (n, _) = rx.recv_from(&mut buf).unwrap();
        let msgs = decode_packet(&buf[..n]).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].address, "/astarot/msg");
        assert_eq!(msgs[0].args, vec![OscArg::String("hello osc".into())]);

        assert_eq!(
            send_local_osc_message("localhost", port, "/avatar/parameters/Wave", "bool", "true"),
            Ok(true)
        );
        let (n, _) = rx.recv_from(&mut buf).unwrap();
        let msgs = decode_packet(&buf[..n]).unwrap();
        assert_eq!(msgs[0].args, vec![OscArg::Bool(true)]);

        // Invalid numeric parse skips cleanly without error.
        assert_eq!(
            send_local_osc_message("127.0.0.1", port, "/astarot/num", "int", "not-a-number"),
            Ok(false)
        );
        // External IP is unconditionally refused.
        assert!(send_local_osc_message("8.8.8.8", port, "/astarot/msg", "string", "nope").is_err());
    }
}
