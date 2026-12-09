//! The URLs the crates connect to, and the network policy for them (`network_policy.py`): plain
//! HTTP goes only to this PC and the LAN, everything else over TLS.

use std::net::{IpAddr, Ipv6Addr};

/// A URL that [`Url::parse`] refuses: not `http` or `https`; with user info, a fragment, a
/// backslash, whitespace or a control character; with a host or a port it cannot read as written;
/// or plain HTTP to a host outside this PC and the LAN. It says nothing of the URL, which may
/// carry a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidUrl;

impl std::fmt::Display for InvalidUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("url_refused")
    }
}

impl std::error::Error for InvalidUrl {}

/// The parts of an absolute URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    /// The path and query, starting with `/`.
    pub target: String,
}

/// Whether an address is this PC or the LAN: loopback (`127.0.0.0/8`, `::1`), the private IPv4
/// ranges (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`), link-local (`169.254.0.0/16`,
/// `fe80::/10`) and IPv6 unique local addresses (`fc00::/7`).
pub fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 127
                || o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 169 && o[1] == 254)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            v6.is_loopback() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80
        }
    }
}

/// A multicast DNS name of the LAN (`name.local`, RFC 6762): one or more labels of letters,
/// digits and hyphens before `.local`.
fn is_mdns_name(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    let Some(name) = host.strip_suffix(".local") else { return false };
    !name.is_empty()
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Whether a host is this PC or the LAN (`network_policy.is_local_host`, plus `.local` names):
/// `localhost`, an address of [`is_local_ip`], or a `.local` name. Plain HTTP goes only to these.
/// A `.local` name is checked again when it is looked up: [`send`] connects over plain HTTP only
/// to the addresses of [`is_local_ip`].
pub fn is_local_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.to_ascii_lowercase().trim_end_matches('.') == "localhost" {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(ip) => is_local_ip(ip),
        Err(_) => is_mdns_name(host),
    }
}

impl Url {
    /// Parses `http(s)://host[:port][/path][?query]`. User info and fragments are refused, and
    /// plain HTTP only goes to a local host. Whitespace and control characters are refused
    /// anywhere, so that the host and the target go into a request line and a header as they are.
    pub fn parse(text: &str) -> Result<Url, InvalidUrl> {
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(InvalidUrl);
        }
        let (scheme, rest) = text.split_once("://").ok_or(InvalidUrl)?;
        let tls = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return Err(InvalidUrl),
        };
        if rest.contains('#') || rest.contains('\\') {
            return Err(InvalidUrl);
        }
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(end);
        if authority.is_empty() || authority.contains('@') {
            return Err(InvalidUrl);
        }
        // Brackets hold an IPv6 address and nothing else, and only `:` and the port may follow
        // them (RFC 3986). Outside them the first colon starts the port, so that a bare IPv6
        // address is refused rather than read with a part of it as the port.
        let (host, port) = match authority.strip_prefix('[') {
            Some(bracketed) => {
                let (host, after) = bracketed.split_once(']').ok_or(InvalidUrl)?;
                host.parse::<Ipv6Addr>().map_err(|_| InvalidUrl)?;
                (host, if after.is_empty() { None } else { Some(after.strip_prefix(':').ok_or(InvalidUrl)?) })
            }
            None => match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            },
        };
        let port = match port {
            None | Some("") => {
                if tls {
                    443
                } else {
                    80
                }
            }
            // Digits only: `u16` would also read a sign.
            Some(text) if text.bytes().all(|b| b.is_ascii_digit()) => text.parse::<u16>().ok().filter(|p| *p != 0).ok_or(InvalidUrl)?,
            Some(_) => return Err(InvalidUrl),
        };
        if host.is_empty() || host.contains(['[', ']']) || (!tls && !is_local_host(host)) {
            return Err(InvalidUrl);
        }
        let target = if target.starts_with('?') { format!("/{target}") } else { target.to_string() };
        let target = if target.is_empty() { "/".to_string() } else { target };
        Ok(Url { tls, host: host.to_string(), port, target })
    }

    /// The Host header value: the port only when it is not the scheme's own.
    pub fn host_header(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        let default = if self.tls { 443 } else { 80 };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_follow_the_network_policy() {
        let url = Url::parse("https://api.openai.com/v1/models").unwrap();
        assert_eq!((url.tls, url.host.as_str(), url.port, url.target.as_str()), (true, "api.openai.com", 443, "/v1/models"));
        let local = Url::parse("http://127.0.0.1:1234/v1").unwrap();
        assert_eq!((local.tls, local.port, local.target.as_str()), (false, 1234, "/v1"));
        assert_eq!(Url::parse("http://[::1]:8080").unwrap().host, "::1");
        assert_eq!(Url::parse("https://h.example?x=1").unwrap().target, "/?x=1");
        assert_eq!(Url::parse("http://[fd00::1]:2/").unwrap(), Url { tls: false, host: "fd00::1".into(), port: 2, target: "/".into() });
        for refused in [
            "http://example.com/v1", "https://user:pw@example.com/", "ftp://example.com/", "https://example.com:0/", "https://example.com/#x",
            // The properties below found these. They were read as port 443, as host fd00::1 with
            // port 2, as port 80, and as the hosts example.com and `127.0.0.1]`.
            "https://example.com:+443/", "http://fd00::1:2/", "http://[::1]8080/", "https://[example.com]/", "http://127.0.0.1]/",
            // Whitespace or a line break would end the request line or a header early.
            "https://example.com/a b", "http://localhost/x\r\nX-Injected: 1",
        ] {
            assert_eq!(Url::parse(refused), Err(InvalidUrl), "{refused}");
        }
        assert_eq!([Url::parse("https://h:443/").unwrap().host_header(), Url::parse("http://[::1]:8080/").unwrap().host_header()], ["h", "[::1]:8080"]);
    }

    #[test]
    fn the_lan_is_private_ranges_link_local_unique_local_and_local_names() {
        for local in [
            "localhost", "127.0.0.1", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.20", "169.254.1.1", "::1",
            "[fd12::1]", "fe80::1", "studio.local", "Studio-PC.local.", "a.b.local",
        ] {
            assert!(is_local_host(local), "{local}");
        }
        for public in [
            "example.com", "172.32.0.1", "100.64.0.1", "8.8.8.8", "2001:db8::1", "local", ".local", "-x.local", "a..local",
            "evil.local.example.com", "a_b.local",
        ] {
            assert!(!is_local_host(public), "{public}");
        }
        assert!(Url::parse("http://studio.local:1234/v1").is_ok());
    }

}
