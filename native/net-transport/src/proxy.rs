//! The proxy that requests to the internet go through: speech recognition's (decision 15 (4) in
//! `docs/records/core-integration.md`), translation's (item 18, from 0.7.0), the talk AI's and
//! the app update's. Python's requests and httpx found it with `urllib.request.getproxies`: the
//! `*_proxy` environment variables, or, when none of them is set, the user's Internet Settings on
//! Windows. A host of this PC or the LAN never goes through it (`network_policy.api_http_client`
//! turned `trust_env` off for them).
//!
//! Only an HTTP proxy can be used: HTTPS goes through it with `CONNECT`, with
//! `Proxy-Authorization: Basic` from the user info of the proxy's URL. An `https://` or SOCKS
//! proxy fails the request (Python could use an `https://` one).
//!
//! The settings are read again for each request, as requests read them.

use crate::url::{host_and_port, is_local_host, is_refused_character, Url};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::IpAddr;

/// A proxy to go through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proxy {
    /// `http://[user:password@]host[:port]` (port 80 when none is given).
    Http {
        host: String,
        port: u16,
        /// The value of `Proxy-Authorization` (`Basic ...`), from the user info.
        authorization: Option<String>,
    },
    /// A proxy this client cannot use (`https://`, `socks5://`, ...) or cannot read: the
    /// request fails instead of going around it.
    Unsupported,
}

/// What the proxy settings say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The proxy of HTTPS: `https_proxy`, else `all_proxy` (the registry's `https=`).
    https: Option<String>,
    bypass: Bypass,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Bypass {
    #[default]
    Nothing,
    /// `no_proxy`: `*`, names (the name and the names under it), addresses and address ranges.
    Environment(Vec<String>),
    /// `ProxyOverride`: `<local>` (a name without a dot) and wildcard patterns.
    Registry(Vec<String>),
}

impl Settings {
    /// The settings now: the environment, else on Windows the Internet Settings.
    pub fn current() -> Settings {
        let variables = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
        match Settings::from_environment(variables) {
            Some(settings) => settings,
            None => registry().unwrap_or_default(),
        }
    }

    /// `getproxies_environment`: every `*_proxy` variable with a value, the lower-case names
    /// winning (an empty lower-case one removes the other). `None` when there is none, which is
    /// when Windows looks in the registry.
    pub fn from_environment(variables: impl IntoIterator<Item = (String, String)>) -> Option<Settings> {
        let variables: Vec<(String, String)> = variables.into_iter().collect();
        let mut proxies = BTreeMap::new();
        for (name, value) in &variables {
            let lower = name.to_ascii_lowercase();
            if let Some(scheme) = lower.strip_suffix("_proxy").filter(|_| !value.is_empty()) {
                proxies.insert(scheme.to_string(), value.clone());
            }
        }
        for (name, value) in &variables {
            if let Some(scheme) = name.strip_suffix("_proxy").filter(|_| name.to_ascii_lowercase() == *name) {
                if value.is_empty() {
                    proxies.remove(scheme);
                } else {
                    proxies.insert(scheme.to_string(), value.clone());
                }
            }
        }
        if proxies.is_empty() {
            return None;
        }
        let bypass = proxies
            .get("no")
            .map(|list| list.split(',').map(|entry| entry.trim().to_string()).filter(|entry| !entry.is_empty()).collect())
            .unwrap_or_default();
        Some(Settings { https: proxies.get("https").or_else(|| proxies.get("all")).cloned(), bypass: Bypass::Environment(bypass) })
    }

    /// `getproxies_registry` and `proxy_bypass_registry`, from `ProxyServer` and
    /// `ProxyOverride` of a user whose `ProxyEnable` is on.
    pub fn from_registry(server: &str, exceptions: Option<&str>) -> Settings {
        let server = server.trim();
        let mut proxies = BTreeMap::new();
        let entries: Vec<(String, String)> = if server.contains(['=', ';']) {
            server
                .split(';')
                .filter_map(|entry| entry.split_once('='))
                .map(|(scheme, address)| (scheme.trim().to_ascii_lowercase(), address.trim().to_string()))
                .collect()
        } else {
            // One setting for every protocol.
            ["http", "https", "ftp"].iter().map(|scheme| (scheme.to_string(), server.to_string())).collect()
        };
        for (scheme, address) in entries {
            if address.is_empty() {
                continue;
            }
            let address = if address.contains("://") {
                address
            } else if scheme == "socks" {
                format!("socks://{address}")
            } else {
                // Windows proxies are HTTP unless they say otherwise.
                format!("http://{address}")
            };
            proxies.insert(scheme, address);
        }
        // A SOCKS proxy serves HTTPS when nothing else does (SOCKS4 by Windows' default).
        let https = proxies.get("https").cloned().or_else(|| proxies.get("socks").map(|socks| socks.replacen("socks://", "socks4://", 1)));
        let bypass = exceptions
            .map(|list| list.split(';').map(|entry| entry.trim().to_string()).filter(|entry| !entry.is_empty()).collect())
            .unwrap_or_default();
        Settings { https, bypass: Bypass::Registry(bypass) }
    }

    /// The proxy for an HTTPS request to `host` and `port`; `None` goes straight there.
    pub fn proxy_for(&self, host: &str, port: u16) -> Option<Proxy> {
        let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
        if is_local_host(&host) || self.bypassed(&host, port) {
            return None;
        }
        self.https.as_deref().map(parse)
    }

    fn bypassed(&self, host: &str, port: u16) -> bool {
        match &self.bypass {
            Bypass::Nothing => false,
            Bypass::Environment(entries) => entries.iter().any(|entry| environment_match(entry, host, port)),
            Bypass::Registry(entries) => entries.iter().any(|entry| registry_match(entry, host)),
        }
    }
}

/// Whether an entry of `no_proxy` sends a request to `host` (in lower case and without brackets)
/// and `port` straight. Besides the names of `proxy_bypass_environment`, an entry may be an
/// address or a range, as requests added (of IPv6 too), and may give a port, as Go's `httpproxy`
/// reads one ([`read_entry`]). `*` is for every host. An address is for that address, and a range
/// like `10.0.0.0/8` or `2001:db8::/32` for the addresses in it, never for a name. A name, with or
/// without a leading `.` or `*`, is for that name and the names under it, never for an address.
/// An address or a name with `:port` is for that port only, an IPv6 address then in brackets.
fn environment_match(entry: &str, host: &str, port: u16) -> bool {
    let entry = entry.to_ascii_lowercase();
    let at = |wanted: Option<u16>| wanted.is_none_or(|wanted| wanted == port);
    match (read_entry(&entry), host.parse::<IpAddr>()) {
        (Some(Entry::Everything), _) => true,
        (Some(Entry::Address(address, wanted)), Ok(host)) => address == host && at(wanted),
        (Some(Entry::Range(network, bits)), Ok(host)) => in_range(host, network, bits),
        (Some(Entry::Name(name, wanted)), Err(_)) => at(wanted) && (host == name || host.ends_with(&format!(".{name}"))),
        _ => false,
    }
}

/// What an entry of `no_proxy` names.
#[derive(Debug)]
enum Entry<'a> {
    /// `*`: every host.
    Everything,
    /// An address, and the port when the entry gives one.
    Address(IpAddr, Option<u16>),
    /// The addresses whose first `bits` bits are the network's.
    Range(IpAddr, u32),
    /// A name without its leading `*` and `.`, and the port when the entry gives one.
    Name(&'a str, Option<u16>),
}

/// Reads an entry of `no_proxy`, in lower case, as written. A bare IPv6 address is an address,
/// since its colons cannot be told from a port's. A range is an address, `/` and digits up to the
/// address's bits. Anything else is read as [`Url::parse`] reads a host and a port
/// ([`host_and_port`]): a port is digits from 1 to 65535, brackets hold an IPv6 address and
/// nothing else, and only `:` and the port may follow them. `None` for an entry that names
/// nothing, so that `example.com:+443`, `[2001:db8::1]:x` or `10.0.0.0/+8` is not read as some
/// other entry; a request it would have left out then goes through the proxy. So does an entry
/// that ends in `:`, which requests matched with nothing: a URL reads it as giving no port, which
/// here would leave out every port.
fn read_entry(entry: &str) -> Option<Entry<'_>> {
    if entry == "*" {
        return Some(Entry::Everything);
    }
    if entry.chars().any(is_refused_character) {
        return None;
    }
    if let Ok(address) = entry.parse::<IpAddr>() {
        return Some(Entry::Address(address, None));
    }
    if let Some((network, bits)) = entry.split_once('/') {
        let network = network.parse::<IpAddr>().ok()?;
        // Digits only: `u32` would also read a sign.
        let bits = Some(bits).filter(|bits| bits.bytes().all(|b| b.is_ascii_digit()))?.parse::<u32>().ok()?;
        return (bits <= if network.is_ipv4() { 32 } else { 128 }).then_some(Entry::Range(network, bits));
    }
    if entry.ends_with(':') {
        return None;
    }
    // `host_and_port` never reads a port of 0, so 0 stands for none.
    let (host, port) = host_and_port(entry, 0).ok()?;
    let port = Some(port).filter(|&port| port != 0);
    match host.parse::<IpAddr>() {
        Ok(address) => Some(Entry::Address(address, port)),
        Err(_) => {
            let name = host.trim_start_matches('*').trim_start_matches('.');
            (!name.is_empty()).then_some(Entry::Name(name, port))
        }
    }
}

/// Whether `address` is of the family of `network` and has its first `bits` bits, at most the
/// family's.
fn in_range(address: IpAddr, network: IpAddr, bits: u32) -> bool {
    match (address, network) {
        (IpAddr::V4(address), IpAddr::V4(network)) => {
            let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
            u32::from(address) & mask == u32::from(network) & mask
        }
        (IpAddr::V6(address), IpAddr::V6(network)) => {
            let mask = u128::MAX.checked_shl(128 - bits).unwrap_or(0);
            u128::from(address) & mask == u128::from(network) & mask
        }
        _ => false,
    }
}

/// An entry of `ProxyOverride`: `<local>` for a name without a dot, else a pattern where `*` is
/// any run of characters and `?` one, matched against the whole host in any case.
fn registry_match(entry: &str, host: &str) -> bool {
    if entry.eq_ignore_ascii_case("<local>") {
        return !host.contains('.');
    }
    wildcard(entry.to_ascii_lowercase().as_bytes(), host.as_bytes())
}

fn wildcard(pattern: &[u8], text: &[u8]) -> bool {
    let (mut pat, mut at) = (0, 0);
    let mut star = None;
    while at < text.len() {
        match pattern.get(pat) {
            Some(b'*') => {
                pat += 1;
                star = Some((pat, at));
            }
            Some(&byte) if byte == b'?' || byte == text[at] => {
                pat += 1;
                at += 1;
            }
            _ => {
                // The latest star can absorb any extra bytes an earlier star could consume.
                let Some((resume, end)) = star else { return false };
                pat = resume;
                at = end + 1;
                star = Some((resume, at));
            }
        }
    }
    pattern[pat..].iter().all(|&byte| byte == b'*')
}

/// Reads a proxy URL: `http://[user:password@]host[:port][/]`, or the same without `http://`.
/// The host and the port are read as [`Url::parse`] reads them (port 80 when none is given), so
/// that a port with a sign, a bare IPv6 address or a host in brackets that is not IPv6 is not
/// read as some other address. Whitespace around the URL is not part of it. Whitespace or a
/// control character inside it, a backslash or a fragment is refused, as [`Url::parse`] refuses
/// them: `a\@proxy` named the host `proxy` here and `a` to browsers, and `user#1@proxy` named the
/// host `user`.
pub fn parse(text: &str) -> Proxy {
    let text = text.trim();
    if text.chars().any(is_refused_character) {
        return Proxy::Unsupported;
    }
    let rest = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
        Some(_) => return Proxy::Unsupported,
        None => text,
    };
    let authority = &rest[..rest.find(['/', '?']).unwrap_or(rest.len())];
    let (user_info, address) = match authority.rsplit_once('@') {
        Some((user_info, address)) => (Some(user_info), address),
        None => (None, authority),
    };
    let Ok((host, port)) = host_and_port(address, 80) else { return Proxy::Unsupported };
    let authorization = user_info.map(|user_info| {
        let (user, password) = user_info.split_once(':').unwrap_or((user_info, ""));
        format!("Basic {}", base64(format!("{}:{}", percent_decoded(user), percent_decoded(password)).as_bytes()))
    });
    Proxy::Http { host: host.to_string(), port, authorization }
}

/// `%XX` escapes turned back into bytes; anything else as it is.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |value, (i, &byte)| value | u32::from(byte) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[(value >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `ProxyServer` and `ProxyOverride` of the user's Internet Settings, while `ProxyEnable` is on.
#[cfg(windows)]
fn registry() -> Option<Settings> {
    use std::ffi::c_void;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_DWORD, RRF_RT_REG_SZ, RegGetValueW};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let text = |name: &str| -> Option<String> {
        let name = wide(name);
        let mut size = 0u32;
        // SAFETY: the key and the name are NUL-terminated; a null buffer asks for the size.
        let status = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size)
        };
        if status != 0 || size == 0 {
            return None;
        }
        let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
        // SAFETY: the buffer holds `size` bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast::<c_void>(),
                &mut size,
            )
        };
        if status != 0 {
            return None;
        }
        let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    };
    let name = wide("ProxyEnable");
    let mut enabled = 0u32;
    let mut size = 4u32;
    // SAFETY: a DWORD (or 4 bytes of binary) into a u32.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_DWORD,
            std::ptr::null_mut(),
            (&mut enabled as *mut u32).cast::<c_void>(),
            &mut size,
        )
    };
    if status != 0 || enabled == 0 {
        return None;
    }
    let server = text("ProxyServer")?;
    Some(Settings::from_registry(&server, text("ProxyOverride").as_deref()))
}

#[cfg(not(windows))]
fn registry() -> Option<Settings> {
    None
}

/// The proxy the environment or Windows' Internet Settings name for `url`, read now: none for
/// plain HTTP, this PC, the LAN and the hosts the settings leave out.
pub fn system_proxy_for(url: &Url) -> Option<Proxy> {
    url.tls.then(|| Settings::current().proxy_for(&url.host, url.port)).flatten()
}

/// Why a proxy opened no tunnel.
#[derive(Debug)]
pub enum TunnelError {
    /// The authorization has a line break, which would end the request's head.
    Authorization,
    /// The proxy answered, but not with 2xx (a 407 for a refused authorization).
    Refused,
    /// The answer was not HTTP, longer than 16 KiB, or never came whole.
    Malformed,
    /// The connection failed or timed out.
    Io(io::Error),
}

/// Asks the proxy on `stream` for a tunnel to `host:port` (`CONNECT`), with `authorization` as
/// its `Proxy-Authorization`. The answer is read a byte at a time, so that nothing of the tunnel
/// is read as part of it.
pub fn tunnel(stream: &mut (impl Read + Write), host: &str, port: u16, authorization: Option<&str>) -> Result<(), TunnelError> {
    let target = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let mut head = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nUser-Agent: ASTAROT\r\n");
    if let Some(authorization) = authorization {
        if authorization.contains(['\r', '\n']) {
            return Err(TunnelError::Authorization);
        }
        head.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(TunnelError::Io)?;
    stream.flush().map_err(TunnelError::Io)?;
    let mut answer = Vec::new();
    let mut byte = [0u8; 1];
    while !answer.ends_with(b"\r\n\r\n") {
        if answer.len() > 16 * 1024 || stream.read(&mut byte).map_err(TunnelError::Io)? == 0 {
            return Err(TunnelError::Malformed);
        }
        answer.push(byte[0]);
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut response = httparse::Response::new(&mut headers);
    match response.parse(&answer) {
        Ok(httparse::Status::Complete(_)) if response.code.is_some_and(|code| (200..300).contains(&code)) => Ok(()),
        Ok(httparse::Status::Complete(_)) => Err(TunnelError::Refused),
        _ => Err(TunnelError::Malformed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_hex_digits_escape_a_proxy_credential_byte() {
        assert_eq!(percent_decoded("%+a%+0%2b%4A"), "%+a%+0+J");
    }

    #[test]
    fn registry_patterns_retry_only_the_latest_star() {
        assert!(registry_match("**a*b?c*", "aaabbc"));
        assert!(!registry_match("a*b?c", "abc"));
        assert!(!registry_match(&format!("{}b", "*a".repeat(32)), &"a".repeat(64)));
    }

    fn environment(pairs: &[(&str, &str)]) -> Option<Settings> {
        Settings::from_environment(pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())))
    }

    fn http(host: &str, port: u16) -> Option<Proxy> {
        Some(Proxy::Http { host: host.into(), port, authorization: None })
    }

    #[test]
    fn the_environment_is_read_as_urllib_read_it() {
        // Nothing set: Windows then looks in the registry.
        assert_eq!(environment(&[("PATH", "/usr/bin")]), None);
        assert_eq!(environment(&[("HTTPS_PROXY", "")]), None);
        let upper = environment(&[("HTTPS_PROXY", "http://upper:8080")]).unwrap();
        assert_eq!(upper.proxy_for("api.openai.com", 443), http("upper", 8080));
        // The lower-case name wins, and an empty one removes the other.
        let both = environment(&[("HTTPS_PROXY", "http://upper:8080"), ("https_proxy", "lower:3128")]).unwrap();
        assert_eq!(both.proxy_for("api.openai.com", 443), http("lower", 3128));
        let removed = environment(&[("HTTPS_PROXY", "http://upper:8080"), ("https_proxy", ""), ("ALL_PROXY", "all:1")]).unwrap();
        assert_eq!(removed.proxy_for("api.openai.com", 443), http("all", 1));
        // HTTP_PROXY alone is not for HTTPS, and keeps the registry out.
        let plain = environment(&[("HTTP_PROXY", "http://plain:80")]).unwrap();
        assert_eq!(plain.proxy_for("api.openai.com", 443), None);
        let only_no_proxy = environment(&[("NO_PROXY", "example.com")]).unwrap();
        assert_eq!(only_no_proxy.proxy_for("api.openai.com", 443), None);
    }

    #[test]
    fn this_pc_the_lan_and_no_proxy_go_straight() {
        let settings = environment(&[
            ("HTTPS_PROXY", "http://proxy:8080"),
            ("NO_PROXY", " .internal.example, deepgram.com:443, 203.0.113.0/24, 198.51.100.7,api.groq.com:8443"),
        ])
        .unwrap();
        for host in ["localhost", "127.0.0.1", "192.168.1.20", "[::1]", "studio.local"] {
            assert_eq!(settings.proxy_for(host, 443), None, "{host}");
        }
        for (host, port) in [
            ("internal.example", 443),
            ("asr.internal.example", 443),
            ("api.deepgram.com", 443),
            ("203.0.113.9", 443),
            ("198.51.100.7", 443),
            ("api.groq.com", 8443),
        ] {
            assert_eq!(settings.proxy_for(host, port), None, "{host}:{port}");
        }
        for (host, port) in [("api.openai.com", 443), ("notinternal.example", 443), ("api.groq.com", 443), ("203.0.114.1", 443)] {
            assert_eq!(settings.proxy_for(host, port), http("proxy", 8080), "{host}:{port}");
        }
        let everything = environment(&[("HTTPS_PROXY", "http://proxy:8080"), ("no_proxy", "*")]).unwrap();
        assert_eq!(everything.proxy_for("api.openai.com", 443), None);
        // An address with a port is for that port only, an IPv6 one in brackets.
        let ports = environment(&[("HTTPS_PROXY", "http://proxy:8080"), ("NO_PROXY", "[2001:db8::1]:8443, 203.0.113.7:8443")]).unwrap();
        for host in ["[2001:db8::1]", "203.0.113.7"] {
            assert_eq!(ports.proxy_for(host, 8443), None, "{host}");
            assert_eq!(ports.proxy_for(host, 443), http("proxy", 8080), "{host}");
        }
    }

    #[test]
    fn no_proxy_entries_name_what_they_say() {
        for (entry, host, port) in [
            ("[2001:db8::1]:8443", "2001:db8::1", 8443),
            ("2001:DB8::1", "2001:db8::1", 443),
            ("203.0.113.7:08443", "203.0.113.7", 8443),
            ("*.example.com:443", "api.example.com", 443),
            ("2001:db8::/32", "2001:db8:ffff::1", 443),
            ("2001:db8::/127", "2001:db8::1", 443),
            ("203.0.113.0/024", "203.0.113.9", 443),
        ] {
            assert!(environment_match(entry, host, port), "{entry} {host}:{port}");
        }
        // None of these names the host and port. The properties below catch each of them. Before
        // the entries were read as written, a signed port was read as the port, whatever came
        // after `]:` (nothing too) as no port, a signed length as the length, brackets without
        // their pair or around IPv4 as an address, an address as the end of a name, and a space
        // as part of a name.
        for (entry, host, port) in [
            ("example.com:+443", "example.com", 443),
            ("[2001:db8::1]:8443", "2001:db8::1", 443),
            ("[2001:db8::1]:x", "2001:db8::1", 443),
            ("203.0.113.7:8443", "203.0.113.7", 443),
            ("203.0.113.0/+24", "203.0.113.9", 443),
            ("[2001:db8::1", "2001:db8::1", 443),
            ("2001:db8::1]", "2001:db8::1", 443),
            ("[[2001:db8::1]]", "2001:db8::1", 443),
            ("[203.0.113.7]", "203.0.113.7", 443),
            ("203.0.113.7", "x.203.0.113.7", 443),
            ("exa mple.com", "exa mple.com", 443),
            ("[2001:db8::1]:", "2001:db8::1", 443),
            ("example.com:", "example.com", 443),
            ("203.0.113.7:", "203.0.113.7", 443),
            ("2001:db8::/32", "2001:db9::1", 443),
            ("2001:db8::/128", "2001:db8::1", 443),
            ("203.0.113.0/33", "203.0.113.9", 443),
        ] {
            assert!(!environment_match(entry, host, port), "{entry} {host}:{port}");
        }
    }

    #[test]
    fn the_internet_settings_are_read_as_urllib_read_them() {
        let one = Settings::from_registry("proxy.corp:8080", Some("<local>;*.corp.example;10.*"));
        assert_eq!(one.proxy_for("api.openai.com", 443), http("proxy.corp", 8080));
        for host in ["intranet", "files.corp.example", "FILES.CORP.EXAMPLE", "10.1.2.3"] {
            assert_eq!(one.proxy_for(host, 443), None, "{host}");
        }
        assert_eq!(one.proxy_for("corp.example.com", 443), http("proxy.corp", 8080));
        let each = Settings::from_registry("http=web:80;https=secure:443", None);
        assert_eq!(each.proxy_for("api.openai.com", 443), http("secure", 443));
        let web_only = Settings::from_registry("http=web:80", None);
        assert_eq!(web_only.proxy_for("api.openai.com", 443), None);
        // SOCKS serves HTTPS when nothing else does; this client cannot use it.
        let socks = Settings::from_registry("socks=socks.corp:1080", None);
        assert_eq!(socks.proxy_for("api.openai.com", 443), Some(Proxy::Unsupported));
    }

    #[test]
    fn lowercase_env_proxy_wins_even_before_uppercase() {
        let both = environment(&[("https_proxy", "lower:3128"), ("HTTPS_PROXY", "http://upper:8080")]).unwrap();
        assert_eq!(both.proxy_for("api.openai.com", 443), http("lower", 3128));
    }

    #[test]
    fn registry_single_server_trims_surrounding_whitespace() {
        let trimmed = Settings::from_registry(" proxy.corp:8080 ", None);
        assert_eq!(trimmed.proxy_for("api.openai.com", 443), http("proxy.corp", 8080));
    }

    #[test]
    fn proxy_urls_give_the_address_and_the_authorization() {
        assert_eq!(parse("http://proxy:3128"), Proxy::Http { host: "proxy".into(), port: 3128, authorization: None });
        assert_eq!(parse("proxy.corp"), Proxy::Http { host: "proxy.corp".into(), port: 80, authorization: None });
        assert_eq!(parse("HTTP://[fd00::1]:8080/"), Proxy::Http { host: "fd00::1".into(), port: 8080, authorization: None });
        assert_eq!(
            parse("http://user:p%40ss%3Aword@proxy:8080"),
            Proxy::Http { host: "proxy".into(), port: 8080, authorization: Some(format!("Basic {}", base64(b"user:p@ss:word"))) }
        );
        assert_eq!(base64(b"user:p@ss:word"), "dXNlcjpwQHNzOndvcmQ=");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        // The port of a URL: `:` alone is the default. Whitespace around the URL is not part of it.
        assert_eq!(parse("http://proxy:"), Proxy::Http { host: "proxy".into(), port: 80, authorization: None });
        assert_eq!(parse(" http://proxy:8080\n"), Proxy::Http { host: "proxy".into(), port: 8080, authorization: None });
        for unusable in [
            "https://proxy:443", "socks5://proxy:1080", "socks4://proxy:1080", "http://:8080", "http://proxy:0", "http://proxy:x",
            // The properties below catch each of these. They were read as port 8080, as host
            // fd00::1 with port 8080, as host `fd00:` with port 1, as the hosts example.com,
            // `proxy]` and `pro xy`, as the host proxy with a user `a\`, and as the host user on
            // port 80.
            "http://proxy:+8080", "http://fd00::1:8080", "fd00::1", "http://[example.com]:8080", "http://proxy]:8080",
            "http://pro xy:8080", "http://a\\@proxy:8080", "http://user#1@proxy:8080",
        ] {
            assert_eq!(parse(unusable), Proxy::Unsupported, "{unusable}");
        }
    }

    mod properties {
        use std::net::{Ipv4Addr, Ipv6Addr};

        use proptest::collection::vec;
        use proptest::prelude::*;
        use proptest::sample::{select, Index};

        use super::super::*;

        /// Standard base64 (RFC 4648, with `=` padding) read back, written apart from [`base64`]:
        /// the bytes, or `None` for text that is not the one way to write them.
        fn unbase64(text: &str) -> Option<Vec<u8>> {
            const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let body = text.trim_end_matches('=');
            let padding = text.len() - body.len();
            if !text.len().is_multiple_of(4) || padding > 2 {
                return None;
            }
            let mut bits = String::new();
            for byte in body.bytes() {
                let value = TABLE.iter().position(|&c| c == byte)?;
                bits.push_str(&format!("{value:06b}"));
            }
            // The bits past the last whole byte fill the last character, are zeros, and are two
            // for each `=`.
            let whole = bits.len() / 8 * 8;
            if bits[whole..].contains('1') || bits.len() - whole != padding * 2 {
                return None;
            }
            Some((0..whole).step_by(8).map(|at| u8::from_str_radix(&bits[at..at + 8], 2).unwrap()).collect())
        }

        /// Upper case where `bits` has a 1.
        fn mixed_case(text: &str, bits: u64) -> String {
            text.chars()
                .enumerate()
                .map(|(i, c)| if bits >> (i % 64) & 1 == 1 { c.to_ascii_uppercase() } else { c })
                .collect()
        }

        /// A host as a proxy URL writes it, and as [`Proxy::Http`] holds it: a name, an IPv4
        /// address, or an IPv6 address in brackets, in any case.
        fn host() -> impl Strategy<Value = (String, String)> {
            let name = vec("[a-zA-Z0-9]([a-zA-Z0-9-]{0,10}[a-zA-Z0-9])?", 1..4).prop_map(|labels| {
                let name = labels.join(".");
                (name.clone(), name)
            });
            let v4 = any::<Ipv4Addr>().prop_map(|ip| (ip.to_string(), ip.to_string()));
            let v6 = (any::<Ipv6Addr>(), any::<u64>()).prop_map(|(ip, case)| {
                let text = mixed_case(&ip.to_string(), case);
                (format!("[{text}]"), text)
            });
            prop_oneof![name, v4, v6]
        }

        /// A host no proxy URL may hold in brackets: a name or an IPv4 address.
        fn not_ipv6() -> impl Strategy<Value = String> {
            prop_oneof![
                vec("[a-zA-Z0-9]([a-zA-Z0-9-]{0,10}[a-zA-Z0-9])?", 1..4).prop_map(|labels| labels.join(".")),
                any::<Ipv4Addr>().prop_map(|ip| ip.to_string()),
            ]
        }

        /// What follows the host: nothing, `:` alone, or `:` and a port of 1 to 65535, at times
        /// with leading zeros.
        fn port() -> impl Strategy<Value = (String, Option<u16>)> {
            let number = prop_oneof![1..=u16::MAX, select(vec![1, 79, 80, 81, 443, 3128, 8080, u16::MAX])];
            prop_oneof![
                Just((String::new(), None)),
                Just((":".to_string(), None)),
                (number, 0..3usize).prop_map(|(port, zeros)| (format!(":{}{port}", "0".repeat(zeros)), Some(port))),
            ]
        }

        /// The bytes of a user name or a password as a URL writes them: those that can stand as
        /// they are where `raw` has a 1, and every other byte as `%XX` in either case. RFC 3986
        /// lets unreserved characters and sub-delims stand, and `:` in a password. `@` and
        /// brackets stand too, as urllib3 and browsers read them: the address starts after the
        /// last `@`.
        fn written(bytes: &[u8], colon: bool, raw: u64, upper: bool) -> String {
            bytes
                .iter()
                .enumerate()
                .map(|(i, &byte)| {
                    let stands = byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=@[]".contains(&byte) || (colon && byte == b':');
                    match (stands && raw >> (i % 64) & 1 == 1, upper) {
                        (true, _) => char::from(byte).to_string(),
                        (false, true) => format!("%{byte:02X}"),
                        (false, false) => format!("%{byte:02x}"),
                    }
                })
                .collect()
        }

        /// A byte of a user name or a password: any byte, but most often one a URL has to write
        /// as `%XX` or one that stands as it is.
        fn secret_byte() -> impl Strategy<Value = u8> {
            prop_oneof![1 => any::<u8>(), 3 => select(b"azAZ09-._~!$&'()*+,;=:@/?#[]%\\ \t\r\n\x00\x7f".to_vec())]
        }

        /// User info as a URL writes it, and `user:password` as `Proxy-Authorization` should
        /// carry it (a missing password as an empty one).
        fn user_info() -> impl Strategy<Value = (String, String)> {
            (vec(secret_byte(), 0..8), proptest::option::of(vec(secret_byte(), 0..8)), any::<u64>(), any::<bool>()).prop_map(
                |(user, password, raw, upper)| {
                    let mut text = written(&user, false, raw, upper);
                    if let Some(password) = &password {
                        text.push(':');
                        text.push_str(&written(password, true, raw.rotate_left(17), upper));
                    }
                    let password = password.as_deref().map(String::from_utf8_lossy).unwrap_or_default();
                    (text, format!("{}:{password}", String::from_utf8_lossy(&user)))
                },
            )
        }

        /// A path of a few segments, and a query, after the address.
        const TAIL: &str = "(/[A-Za-z0-9._~!$&'()*+,;=:@%-]{0,6}){0,2}(\\?[A-Za-z0-9._~!$&'()*+,;=:@%/?-]{0,8})?";

        /// The parts of a proxy URL as it writes them, and what [`parse`] should give back.
        #[derive(Clone, Debug)]
        struct Parts {
            /// Whitespace before and after the URL, which is not part of it.
            padding: (&'static str, &'static str),
            /// `http://` in any case, or no scheme at all.
            scheme: &'static str,
            /// The user info as written (before `@`), and `user:password` decoded.
            user_info: Option<(String, String)>,
            /// The host as the URL writes it, and as [`Proxy::Http`] holds it.
            written: String,
            host: String,
            /// What follows the host (nothing, `:` alone, or `:` and the port), and the port it
            /// names.
            port_text: String,
            port: Option<u16>,
            tail: String,
        }

        impl Parts {
            /// What follows the scheme, up to the end of the address.
            fn authority(&self) -> String {
                let user_info = self.user_info.as_ref().map(|(written, _)| format!("{written}@")).unwrap_or_default();
                format!("{user_info}{}{}", self.written, self.port_text)
            }

            /// The URL without the whitespace around it.
            fn url(&self) -> String {
                format!("{}{}{}", self.scheme, self.authority(), self.tail)
            }

            fn text(&self) -> String {
                format!("{}{}{}", self.padding.0, self.url(), self.padding.1)
            }
        }

        fn parts() -> impl Strategy<Value = Parts> {
            let padding = || select(vec!["", "", " ", "\t", "\r\n"]);
            (
                (padding(), padding()),
                select(vec!["http://", "HTTP://", "Http://", ""]),
                proptest::option::of(user_info()),
                host(),
                port(),
                TAIL,
            )
                .prop_map(|(padding, scheme, user_info, (written, host), (port_text, port), tail)| Parts {
                    padding,
                    scheme,
                    user_info,
                    written,
                    host,
                    port_text,
                    port,
                    tail,
                })
                // Without a scheme, a `://` in the path would be read as the end of one.
                .prop_filter("no scheme, and a `://` in the path", |parts| !parts.scheme.is_empty() || !parts.url().contains("://"))
        }

        /// An address or nearly one: an IPv6 address (at times with a zone) or another host in
        /// brackets, or a host without them, then as often a port as something like one.
        fn nearly_an_address() -> impl Strategy<Value = String> {
            let after = || {
                prop_oneof![
                    select(vec!["", ":", ":80", ":0080"]),
                    select(vec![":+80", ":-1", ":0", ":65536", ":80:90", ":x", "x", "8080", "]", "]:80", "[", ".", ": 80"]),
                ]
            };
            let host = || prop_oneof![4 => host().prop_map(|(_, host)| host), 1 => Just(String::new())];
            let zone = select(vec!["", "", "%25eth0", "%eth0", "%"]);
            let bracketed = prop_oneof![(any::<Ipv6Addr>(), zone).prop_map(|(ip, zone)| format!("{ip}{zone}")), host()];
            prop_oneof![
                (bracketed, after()).prop_map(|(host, after)| format!("[{host}]{after}")),
                (host(), after()).prop_map(|(host, after)| format!("{host}{after}")),
            ]
        }

        /// Text that is often nearly a proxy URL (a scheme or none, user info or none, then an
        /// address or nearly one; or pieces of hosts, ports, brackets, user info, fragments,
        /// whitespace and control characters in any order), a URL made of parts, or any text.
        fn any_text() -> impl Strategy<Value = String> {
            let schemes = || select(vec!["http://", "HTTP://", "https://", "socks5://", "://", ""]);
            let piece = select(vec![
                "[", "]", ":", "::", "@", "/", "?", "#", "\\", ".", "-", "+", " ", "\t", "\r\n", "\u{0}", "\u{7f}", "\u{3000}", "%",
                "%3A", "%40", "0", "1", "80", "65536", "x", "user", "proxy", "127.0.0.1", "::1", "fd00::1", "example.com", "://",
            ]);
            let address = (schemes(), proptest::option::of(user_info()), nearly_an_address(), TAIL).prop_map(
                |(scheme, user_info, address, tail)| {
                    let user_info = user_info.map(|(written, _)| format!("{written}@")).unwrap_or_default();
                    format!("{scheme}{user_info}{address}{tail}")
                },
            );
            let pieces = (schemes(), vec(piece, 0..8)).prop_map(|(scheme, pieces)| format!("{scheme}{}", pieces.concat()));
            prop_oneof![3 => address, 2 => pieces, 1 => parts().prop_map(|parts| parts.text()), 1 => "(?s).{0,40}"]
        }

        proptest! {
            /// A proxy URL made of parts reads back as those parts: with or without `http://` in
            /// any case and whitespace around it, the host without its brackets, the port as
            /// written (leading zeros and all) or 80, and the user info, its `%XX` decoded, as
            /// `Basic` and base64 of `user:password`. Whatever follows the address is not read.
            #[test]
            fn a_proxy_url_reads_back_its_parts(parts in parts()) {
                let text = parts.text();
                let Proxy::Http { host, port, authorization } = parse(&text) else {
                    return Err(TestCaseError::fail(format!("{text:?} is refused")));
                };
                prop_assert_eq!(&host, &parts.host, "{:?}", text);
                prop_assert_eq!(port, parts.port.unwrap_or(80), "{:?}", text);
                let sent = authorization.map(|value| value.strip_prefix("Basic ").and_then(unbase64));
                prop_assert_eq!(sent, parts.user_info.map(|(_, decoded)| Some(decoded.into_bytes())), "{:?}", text);
            }

            /// Each `%XX` (in either case) is the byte it names, and anything else stays as it
            /// is, a `%` without two hex digits after it too, as urllib's `unquote` reads them; the
            /// bytes are then read as UTF-8, a broken sequence as U+FFFD. The text is written so
            /// that no `%` it keeps runs into hex digits.
            #[test]
            fn a_percent_escape_is_its_byte_and_anything_else_stays(
                pieces in vec(prop_oneof![
                    (any::<u8>(), any::<bool>()).prop_map(|(byte, upper)| {
                        (if upper { format!("%{byte:02X}") } else { format!("%{byte:02x}") }, vec![byte])
                    }),
                    select(vec!["%", "%g", "%4", "%zz", "x%", "g", "@", ":", "+", "é", "%%"])
                        .prop_map(|text| (text.to_string(), text.as_bytes().to_vec())),
                ], 0..10),
            ) {
                let text: String = pieces.iter().map(|(text, _)| text.as_str()).collect();
                let bytes: Vec<u8> = pieces.iter().flat_map(|(_, bytes)| bytes.iter().copied()).collect();
                prop_assert_eq!(percent_decoded(&text), String::from_utf8_lossy(&bytes), "{:?}", text);
            }

            /// A proxy URL is refused, whatever else it holds, for whitespace or a control
            /// character inside it, a backslash or a fragment anywhere (as [`Url::parse`] refuses
            /// them), a scheme other than `http`, an IPv6 address outside brackets, whose colons
            /// cannot be told from the port's, a host in brackets that is not an IPv6 address, a
            /// bracket in a host without them, or anything but `:` and the port after them.
            #[test]
            fn what_the_rules_forbid_is_unsupported(
                parts in parts(),
                odd in select(vec![' ', '\t', '\r', '\n', '\u{0}', '\u{7f}', '\u{85}', '\u{3000}']),
                mark in select(vec!['\\', '#']),
                place in any::<Index>(),
                scheme in "[a-zA-Z][a-zA-Z0-9+.-]{0,7}",
                ip in any::<Ipv6Addr>(),
                name in not_ipv6(),
                bracket in select(vec!['[', ']']),
                after in select(vec!["x", "8080", "]", ".", "]:80", "[", "-1", "%25eth0"]),
                which in 0..7u8,
            ) {
                let url = parts.url();
                let rest = format!("{}{}", parts.authority(), parts.tail);
                let text = match which {
                    // Inside the URL: whitespace at either end is not part of it.
                    0 => {
                        prop_assume!(url.len() > 1);
                        let at = 1 + place.index(url.len() - 1);
                        format!("{}{odd}{}", &url[..at], &url[at..])
                    }
                    1 => {
                        let at = place.index(url.len() + 1);
                        format!("{}{mark}{}", &url[..at], &url[at..])
                    }
                    2 => {
                        prop_assume!(!scheme.eq_ignore_ascii_case("http"));
                        format!("{scheme}://{rest}")
                    }
                    3 => format!("{}{ip}{}{}", parts.scheme, parts.port_text, parts.tail),
                    4 => format!("{}[{name}]{}{}", parts.scheme, parts.port_text, parts.tail),
                    5 => {
                        let at = place.index(name.len() + 1);
                        format!("{}{}{bracket}{}{}{}", parts.scheme, &name[..at], &name[at..], parts.port_text, parts.tail)
                    }
                    _ => format!("{}[{ip}]{after}{}", parts.scheme, parts.tail),
                };
                prop_assert_eq!(parse(&text), Proxy::Unsupported, "{:?}", text);
            }

            /// A port is read only from digits, leading zeros and all, whose value is 1 to 65535,
            /// as [`Url::parse`] reads one. A sign, a space, a letter or a value out of range is
            /// refused.
            #[test]
            fn a_port_is_digits_from_1_to_65535(
                port in prop_oneof![
                    "[0-9]{1,7}",
                    "[+-][0-9]{1,5}",
                    "[0-9a-fx_+ -]{1,6}",
                    select(vec!["0", "00", "1", "65535", "65536", "080", "0x50", "+80", " 80", "80 "]).prop_map(str::to_string),
                ],
                scheme in select(vec!["http://", ""]),
            ) {
                let text = format!("{scheme}proxy:{port}/");
                let value = port.parse::<u32>().ok().filter(|value| port.bytes().all(|b| b.is_ascii_digit()) && (1..=65535).contains(value));
                let read = match parse(&text) {
                    Proxy::Http { port, .. } => Some(u32::from(port)),
                    Proxy::Unsupported => None,
                };
                prop_assert_eq!(read, value, "{:?}", text);
            }

            /// Whatever the text, a proxy that is read is the address as written: every character
            /// up to the path is read, the host is in brackets exactly when it is an IPv6 address
            /// and has no bracket of its own, then comes nothing, `:` alone, or `:` and the digits
            /// of the port, and the URL holds no whitespace, control character, backslash or
            /// fragment. An authorization comes from user info and from nothing else, and the
            /// address written back reads the same.
            #[test]
            fn whatever_is_read_is_the_address_as_written(text in any_text()) {
                let Proxy::Http { host, port, authorization } = parse(&text) else { return Ok(()) };
                let url = text.trim();
                prop_assert!(!url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '#'), "{:?}", text);
                let rest = match url.split_once("://") {
                    Some((scheme, rest)) => {
                        prop_assert!(scheme.eq_ignore_ascii_case("http"), "{:?}", text);
                        rest
                    }
                    None => url,
                };
                let authority = &rest[..rest.find(['/', '?']).unwrap_or(rest.len())];
                let (user_info, address) = match authority.rsplit_once('@') {
                    Some((user_info, address)) => (Some(user_info), address),
                    None => (None, authority),
                };
                prop_assert_eq!(authorization.is_some(), user_info.is_some(), "{:?}", text);
                let ipv6 = host.parse::<Ipv6Addr>().is_ok();
                prop_assert!(!host.is_empty() && (ipv6 || !host.contains([':', '[', ']'])), "{:?} reads the host {:?}", text, host);
                let written = if ipv6 { format!("[{host}]") } else { host.clone() };
                let after = address.strip_prefix(written.as_str());
                prop_assert!(after.is_some(), "{:?} reads the host {:?}", text, host);
                let after = after.unwrap_or_default();
                let digits = after.strip_prefix(':');
                prop_assert!(after.is_empty() || digits.is_some(), "{:?} leaves {:?} unread", text, after);
                match digits.filter(|digits| !digits.is_empty()) {
                    None => prop_assert_eq!(port, 80, "{:?}", text),
                    Some(digits) => prop_assert!(
                        digits.bytes().all(|b| b.is_ascii_digit()) && digits.parse::<u32>() == Ok(u32::from(port)) && port != 0,
                        "{:?} reads the port {}", text, port
                    ),
                }
                prop_assert_eq!(parse(&format!("http://{written}:{port}")), Proxy::Http { host, port, authorization: None }, "{:?}", text);
            }
        }

        /// The bits of an address, first to last.
        fn bits_of(address: IpAddr) -> Vec<bool> {
            let octets = match address {
                IpAddr::V4(v4) => v4.octets().to_vec(),
                IpAddr::V6(v6) => v6.octets().to_vec(),
            };
            octets.iter().flat_map(|octet| (0..8).rev().map(move |at| octet >> at & 1 == 1)).collect()
        }

        /// `address` with the bit `first` turned over and the bits after it taken from `rest`:
        /// an address that first differs from it at that bit.
        fn turned_over_at(address: IpAddr, first: usize, rest: u128) -> IpAddr {
            let mut bits = bits_of(address);
            bits[first] = !bits[first];
            for (at, bit) in bits.iter_mut().enumerate().skip(first + 1) {
                *bit = rest >> (at % 128) & 1 == 1;
            }
            let octets: Vec<u8> = bits.chunks(8).map(|bits| bits.iter().fold(0, |octet, &bit| octet << 1 | u8::from(bit))).collect();
            match address {
                IpAddr::V4(_) => IpAddr::from(<[u8; 4]>::try_from(octets).unwrap()),
                IpAddr::V6(_) => IpAddr::from(<[u8; 16]>::try_from(octets).unwrap()),
            }
        }

        /// Whether two addresses are of one family and have the same first `length` bits.
        fn share_first_bits(a: IpAddr, b: IpAddr, length: u32) -> bool {
            a.is_ipv4() == b.is_ipv4() && bits_of(a).get(..length as usize).is_some_and(|first| first == &bits_of(b)[..length as usize])
        }

        /// An IPv6 address as [`Ipv6Addr`] writes it, or with all eight groups and their leading
        /// zeros, in any case.
        fn written_v6(address: Ipv6Addr, full: bool, case: u64) -> String {
            let text = if full { address.segments().map(|segment| format!("{segment:04x}")).join(":") } else { address.to_string() };
            mixed_case(&text, case)
        }

        /// An address of either family, more often IPv6.
        fn address() -> impl Strategy<Value = IpAddr> {
            prop_oneof![1 => any::<Ipv4Addr>().prop_map(IpAddr::V4), 2 => any::<Ipv6Addr>().prop_map(IpAddr::V6)]
        }

        /// A name in lower case, as [`Settings::proxy_for`] passes a host, that is not an
        /// address.
        fn lower_name() -> impl Strategy<Value = String> {
            vec("[a-z0-9]([a-z0-9-]{0,6}[a-z0-9])?", 1..4)
                .prop_map(|labels| labels.join("."))
                .prop_filter("an address", |name| name.parse::<IpAddr>().is_err())
        }

        /// What an entry of `no_proxy` names, apart from how [`environment_match`] reads it.
        #[derive(Clone, Debug)]
        enum Named {
            Everything,
            /// An address, for any port or for one.
            Address(IpAddr, Option<u16>),
            /// The addresses that share the network's first bits, as many as the length says.
            Range(IpAddr, u32),
            /// A name and the names under it, for any port or for one.
            Name(String, Option<u16>),
        }

        impl Named {
            /// Whether a request to `host` (in lower case and without brackets) and `port` goes
            /// straight.
            fn covers(&self, host: &str, port: u16) -> bool {
                let at = |wanted: Option<u16>| wanted.is_none_or(|wanted| wanted == port);
                match (self, host.parse::<IpAddr>()) {
                    (Named::Everything, _) => true,
                    (Named::Address(address, wanted), Ok(host)) => *address == host && at(*wanted),
                    (Named::Range(network, length), Ok(host)) => share_first_bits(*network, host, *length),
                    (Named::Name(name, wanted), Err(_)) => at(*wanted) && (host == name || host.ends_with(&format!(".{name}"))),
                    _ => false,
                }
            }
        }

        /// What follows an address or a name in an entry: nothing, or `:` and a port of 1 to
        /// 65535, at times with leading zeros.
        fn entry_port() -> impl Strategy<Value = (String, Option<u16>)> {
            let number = prop_oneof![1..=u16::MAX, select(vec![1, 80, 443, 8443, u16::MAX])];
            prop_oneof![
                Just((String::new(), None)),
                (number, 0..3usize).prop_map(|(port, zeros)| (format!(":{}{port}", "0".repeat(zeros)), Some(port))),
            ]
        }

        /// An entry of `no_proxy` as written, in any case, and what it names: `*`; an IPv4
        /// address, then nothing or `:` and a port; an IPv6 address bare, or in
        /// brackets with the same after it; a range of either family, its length at times with
        /// leading zeros; or a name after nothing, `.`, `*` or both, with the same after it as an
        /// IPv4 address.
        fn entry() -> impl Strategy<Value = (String, Named)> {
            let v4 = (any::<Ipv4Addr>(), entry_port())
                .prop_map(|(address, (after, port))| (format!("{address}{after}"), Named::Address(IpAddr::V4(address), port)));
            let v6 = (any::<Ipv6Addr>(), any::<bool>(), any::<u64>(), proptest::option::of(entry_port())).prop_map(|(address, full, case, port)| {
                let written = written_v6(address, full, case);
                match port {
                    Some((after, port)) => (format!("[{written}]{after}"), Named::Address(IpAddr::V6(address), port)),
                    None => (written, Named::Address(IpAddr::V6(address), None)),
                }
            });
            let range = (address(), any::<Index>(), 0..3usize, any::<bool>(), any::<u64>()).prop_map(|(network, length, zeros, full, case)| {
                let length = length.index(bits_of(network).len() + 1) as u32;
                let written = match network {
                    IpAddr::V4(v4) => v4.to_string(),
                    IpAddr::V6(v6) => written_v6(v6, full, case),
                };
                (format!("{written}/{}{length}", "0".repeat(zeros)), Named::Range(network, length))
            });
            let name = (select(vec!["", ".", "*", "*.", "**."]), lower_name(), entry_port(), any::<u64>())
                .prop_map(|(lead, name, (after, port), case)| (mixed_case(&format!("{lead}{name}{after}"), case), Named::Name(name, port)));
            prop_oneof![1 => Just(("*".to_string(), Named::Everything)), 2 => v4, 3 => v6, 3 => range, 3 => name]
        }

        /// Hosts near what an entry names: its address, one that first differs from it at any
        /// bit and ones that differ just inside and just outside a range, the other family's
        /// form of it, and a name that ends in it; its name, a name under it, one that runs into
        /// it and one that goes on after it; and any address and any name.
        fn near(named: &Named, at: Index, rest: u128, other: IpAddr, label: &str) -> Vec<String> {
            let mut hosts = vec![other.to_string(), format!("{label}.example")];
            match named {
                Named::Address(address, _) | Named::Range(address, _) => {
                    let bits = bits_of(*address).len();
                    hosts.push(address.to_string());
                    hosts.push(turned_over_at(*address, at.index(bits), rest).to_string());
                    if let Named::Range(_, length) = named {
                        let length = *length as usize;
                        hosts.extend((length > 0).then(|| turned_over_at(*address, length - 1, rest).to_string()));
                        hosts.extend((length < bits).then(|| turned_over_at(*address, length, rest).to_string()));
                    }
                    match address {
                        IpAddr::V4(v4) => hosts.extend([v4.to_ipv6_mapped().to_string(), format!("{label}.{v4}")]),
                        IpAddr::V6(v6) => hosts.extend(v6.to_ipv4_mapped().map(|v4| v4.to_string())),
                    }
                }
                Named::Name(name, _) => hosts.extend([name.clone(), format!("{label}.{name}"), format!("{label}{name}"), format!("{name}.{label}")]),
                Named::Everything => {}
            }
            hosts
        }

        /// Text that is often nearly an entry of `no_proxy` (something before an address or a
        /// name, and pieces of ports, brackets, ranges, zones, whitespace and control characters
        /// after it), or any text; and the host it was built around.
        fn nearly_an_entry() -> impl Strategy<Value = (String, String)> {
            let host = || prop_oneof![lower_name(), any::<Ipv4Addr>().prop_map(|ip| ip.to_string()), any::<Ipv6Addr>().prop_map(|ip| ip.to_string())];
            let before = select(vec!["", "", "[", "[[", "*", ".", "*.", ":", "/", " ", "x"]);
            let piece = select(vec![
                "]", "]]", ":", "::", ":443", ":0443", ":+443", ":-443", ":0", ":65536", ":x", "/", "/0", "/24", "/024", "/+24", "/-1",
                "/33", "/129", "/64", " ", "\t", "\u{0}", "\u{85}", "%eth0", "%25", "x", ".", "*", "[", "#", "\\", "@", "?",
            ]);
            prop_oneof![
                4 => (before, host(), vec(piece, 0..4)).prop_map(|(before, host, pieces)| (format!("{before}{host}{}", pieces.concat()), host)),
                1 => ("(?s).{0,24}", host()),
            ]
        }

        /// Fails unless `entry` names `host` and `port` as written: `*`; for an address, a range
        /// of its family whose length is digits up to the family's bits and whose first bits are
        /// the address's, the IPv6 address bare, or the address (an IPv6 one in brackets, an IPv4
        /// one not) then nothing or `:` and the digits of `port`; for a name, `*` and `.` before a
        /// name that is not an address and has no bracket, for that name or one under it, then
        /// the same as after an address. The entry has no whitespace, control character,
        /// backslash or `#`.
        fn named_as_written(entry: &str, host: &str, port: u16) -> Result<(), TestCaseError> {
            let entry = entry.to_ascii_lowercase();
            if entry == "*" {
                return Ok(());
            }
            prop_assert!(!entry.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '#'), "{:?}", entry);
            let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
            let at_port = |after: &str| {
                after.is_empty() || after.strip_prefix(':').is_some_and(|text| digits(text) && text.parse::<u32>() == Ok(u32::from(port)))
            };
            let (written, after) = entry.split_at(entry.find(':').unwrap_or(entry.len()));
            match host.parse::<IpAddr>() {
                Ok(address) => match entry.split_once('/') {
                    Some((network, length)) => {
                        prop_assert!(digits(length), "{:?}", entry);
                        let length = length.parse::<u32>().unwrap_or(u32::MAX);
                        let network = network.parse::<IpAddr>();
                        prop_assert!(network.is_ok_and(|network| share_first_bits(network, address, length)), "{:?} holds {}", entry, host);
                    }
                    None if address.is_ipv6() && !entry.starts_with('[') => prop_assert_eq!(entry.parse::<IpAddr>(), Ok(address), "{:?}", entry),
                    None if address.is_ipv6() => {
                        let (inside, after) = entry[1..].split_once(']').unwrap_or(("", "?"));
                        prop_assert!(inside.parse::<IpAddr>() == Ok(address) && at_port(after), "{:?} names {}:{}", entry, host, port);
                    }
                    None => prop_assert!(written.parse::<IpAddr>() == Ok(address) && at_port(after), "{:?} names {}:{}", entry, host, port),
                },
                Err(_) => {
                    let name = written.trim_start_matches('*').trim_start_matches('.');
                    prop_assert!(written.parse::<IpAddr>().is_err() && !name.is_empty() && !name.contains(['[', ']', '/']), "{:?}", entry);
                    prop_assert!(at_port(after) && (host == name || host.ends_with(&format!(".{name}"))), "{:?} names {}:{}", entry, host, port);
                }
            }
            Ok(())
        }

        proptest! {
            /// An entry of `no_proxy` names what it says, as written: `*` every host; an address
            /// (an IPv6 one bare or in brackets) that address and a range the addresses that
            /// share its first bits, never a name; a name, after any `*` and `.` before it, that
            /// name and the names under it, never an address; and with `:` and a port only that
            /// port.
            #[test]
            fn an_entry_names_what_it_says(
                (written, named) in entry(),
                at in any::<Index>(),
                rest in any::<u128>(),
                other in address(),
                label in "[a-z0-9]{1,5}",
                port in 1..=u16::MAX,
            ) {
                let given = match named {
                    Named::Address(_, Some(port)) | Named::Name(_, Some(port)) => port,
                    _ => 443,
                };
                for host in near(&named, at, rest, other, &label) {
                    for port in [given, port] {
                        prop_assert_eq!(environment_match(&written, &host, port), named.covers(&host, port), "{:?} for {}:{}", written, host, port);
                    }
                }
            }

            /// A range holds the addresses of its family whose first bits, as many as its length
            /// says, are its network's, whatever the network's other bits are: an address that
            /// first differs from the network at a bit before that is outside, and one that
            /// first differs at that bit or after it is inside. The length is read from digits,
            /// leading zeros and all.
            #[test]
            fn a_range_holds_the_addresses_that_share_its_first_bits(
                network in address(),
                length in any::<Index>(),
                first in any::<Index>(),
                at_the_edge in any::<bool>(),
                rest in any::<u128>(),
                zeros in 0..3usize,
            ) {
                let bits = bits_of(network).len();
                let length = length.index(bits + 1);
                // Where the host first differs: anywhere, or a bit before, at or after the length.
                let first = if at_the_edge { (length + first.index(3)).saturating_sub(1).min(bits - 1) } else { first.index(bits) };
                let host = turned_over_at(network, first, rest);
                let entry = format!("{network}/{}{length}", "0".repeat(zeros));
                prop_assert_eq!(environment_match(&entry, &host.to_string(), 443), first >= length, "{} for {}", entry, host);
                prop_assert!(environment_match(&entry, &network.to_string(), 443), "{}", entry);
            }

            /// An entry names nothing, whatever else it holds, for a `:` with no port after it or a
            /// port with a sign, of 0, above 65535 or with anything but digits; a bracket around anything but an IPv6 address, a
            /// bracket without its pair, or anything but `:` and a port after one; a range whose
            /// length has a sign, is empty, holds anything but digits or is longer than its
            /// address, or a range in brackets or with a port; an IPv6 zone; or whitespace, a
            /// control character, a backslash or `#` anywhere, even for a host that holds the
            /// same.
            #[test]
            fn an_entry_the_rules_forbid_names_nothing(
                (valid, named) in entry(),
                v4 in any::<Ipv4Addr>(),
                v6 in any::<Ipv6Addr>(),
                name in lower_name(),
                port in 1..=u16::MAX,
                sign in select(vec!["+", "-"]),
                bad_port in select(vec!["", "0", "00", "65536", "99999", "x", "8o", "0x50", "1e3", "80:90", "80]", "[80]", "80/8"]),
                bad_length in select(vec!["+8", "-8", "", "x", "8x", "0x8", "8/8", "8:443", "8]"]),
                over in prop_oneof![1..4u32, 1..1000u32],
                bracketed in select(vec![
                    "[{v6}", "{v6}]", "[[{v6}]]", "[{v6}]]", "[{v6}]x", "[{v6}].", "[{v6}]{port}", "[{v6}]:{port}]", "{name}]", "[{name}",
                    "[{name}]", "[{v4}]", "[{v4}]:{port}", "[{name}]:{port}", "[]", "[]:{port}", "[{v6}]/{length}", "{v4}/{length}:{port}",
                ]),
                zone in select(vec!["{v6}%eth0", "[{v6}%25eth0]", "[{v6}%1]:{port}", "{v6}%"]),
                odd in select(vec![' ', '\t', '\r', '\n', '\u{0}', '\u{7f}', '\u{85}', '\u{3000}', '\\', '#']),
                place in any::<Index>(),
                which in 0..8u8,
            ) {
                let fill = |pattern: &str| {
                    pattern
                        .replace("{v6}", &v6.to_string())
                        .replace("{v4}", &v4.to_string())
                        .replace("{name}", &name)
                        .replace("{port}", &port.to_string())
                        .replace("{length}", &(over % 33).to_string())
                };
                let at = place.index(name.len() + 1);
                let odd_name = format!("{}{odd}{}", &name[..at], &name[at..]);
                let address_or_name = [name.clone(), v4.to_string(), format!("[{v6}]")];
                let base = &address_or_name[place.index(3)];
                let (network, bits) = if over % 2 == 0 { (v4.to_string(), 32) } else { (v6.to_string(), 128) };
                let entry = match which {
                    0 => format!("{base}:{sign}{port}"),
                    1 => format!("{base}:{bad_port}"),
                    2 => fill(bracketed),
                    3 => format!("{network}/{bad_length}"),
                    4 => format!("{network}/{}", bits + over),
                    5 => fill(zone),
                    6 => odd_name.clone(),
                    _ => {
                        let at = place.index(valid.len() + 1);
                        format!("{}{odd}{}", &valid[..at], &valid[at..])
                    }
                };
                let mut hosts = near(&named, place, 0, IpAddr::V4(v4), "x");
                hosts.extend([name.clone(), format!("x.{name}"), v4.to_string(), v6.to_string(), odd_name.clone(), format!("x.{odd_name}")]);
                for host in &hosts {
                    for port in [port, 443, 80] {
                        prop_assert!(!environment_match(&entry, host, port), "{:?} for {}:{}", entry, host, port);
                    }
                }
            }

            /// Whatever the text, an entry that sends a request straight names its host and its
            /// port as written ([`named_as_written`]).
            #[test]
            fn whatever_an_entry_matches_it_names_as_written(
                (entry, host) in nearly_an_entry(),
                at in any::<Index>(),
                rest in any::<u128>(),
            ) {
                let mut hosts = vec![host.clone(), format!("x.{host}")];
                if let Ok(address) = host.parse::<IpAddr>() {
                    hosts.push(turned_over_at(address, at.index(bits_of(address).len()), rest).to_string());
                }
                for host in &hosts {
                    for port in [443, 8443, 1, 65535] {
                        if environment_match(&entry, host, port) {
                            named_as_written(&entry, host, port)?;
                        }
                    }
                }
            }
        }
    }
}
