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
    let host = host.strip_suffix('.').unwrap_or(&host);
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

/// Whether an address is a globally routable public IP (SSRF protection for external catalogs and
/// downloads, plugin stage 6b). Rejects loopback, RFC 1918, link-local, CGNAT (`100.64.0.0/10`),
/// unspecified, documentation, benchmarking, multicast, reserved/broadcast, IPv6 ULA, IPv4-mapped
/// IPv6 addresses wrapping non-public IPv4, and NAT64 (`64:ff9b::/96`) wrapping non-public IPv4.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            let non_public = o[0] == 0
                || o[0] == 10
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || o[0] == 127
                || (o[0] == 169 && o[1] == 254)
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 198 && (18..=19).contains(&o[1]))
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
                || o[0] >= 224;
            !non_public
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let s = v6.segments();
            // NAT64 well-known prefix 64:ff9b::/96 (RFC 6052) embeds an IPv4 address in the low 32 bits.
            if s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0 {
                let embedded = std::net::Ipv4Addr::new(
                    (s[6] >> 8) as u8,
                    (s[6] & 0xff) as u8,
                    (s[7] >> 8) as u8,
                    (s[7] & 0xff) as u8,
                );
                return is_public_ip(IpAddr::V4(embedded));
            }
            let non_public = v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
                || (s[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
                || (s[0] & 0xffc0) == 0xfec0 // Deprecated site-local fec0::/10
                || (s[0] == 0x2001 && s[1] == 0x0db8) // Documentation 2001:db8::/32
                || (s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0); // Discard 100::/64
            !non_public
        }
    }
}

/// Whether `url` is eligible for public HTTPS SSRF-safe fetching: `https` on port 443, with a
/// non-local host and (if the host is an IP literal) a globally routable public IP address.
pub fn is_public_https_url(url: &Url) -> bool {
    if !url.tls || url.port != 443 || url.host.is_empty() {
        return false;
    }
    let normalized = url.host.trim_end_matches('.');
    if normalized.is_empty() || is_local_host(&url.host) || normalized.to_ascii_lowercase().ends_with(".local") {
        return false;
    }
    if let Ok(ip) = normalized.parse::<IpAddr>() {
        return is_public_ip(ip);
    }
    true
}

/// Whether a host is this PC or the LAN (`network_policy.is_local_host`, plus `.local` names):
/// `localhost`, an address of [`is_local_ip`], or a `.local` name. Plain HTTP goes only to these.
/// A `.local` name is checked again when it is looked up: [`open_url`](crate::open_url) connects
/// over plain HTTP only to the addresses of [`is_local_ip`].
pub fn is_local_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().is_ok_and(|ip| is_local_ip(IpAddr::V6(ip)));
    }
    if host.strip_suffix('.').unwrap_or(host).eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(ip) => is_local_ip(ip),
        Err(_) => is_mdns_name(host),
    }
}

/// Whether a character may stand nowhere in a URL: whitespace or a control character, which
/// would end a request line or a header early, a backslash, where URL readers disagree (browsers
/// and urllib3 end the host at it), or `#`, which starts a fragment. [`Url::parse`] and the
/// proxy's URL (`proxy::parse`) refuse a URL that holds one.
pub(crate) fn is_refused_character(c: char) -> bool {
    c.is_whitespace() || c.is_control() || c == '\\' || c == '#'
}

/// The host and the port of an authority without user info, read as written (RFC 3986), with
/// `default` as the port when none is given. Brackets hold an IPv6 address and nothing else, and
/// only `:` and the port may follow them. Outside them the first colon starts the port, so that a
/// bare IPv6 address is refused rather than read with a part of it as the port. The port is
/// digits only, from 1 to 65535, and the host is not empty and holds no bracket. [`Url::parse`]
/// and the proxy's URL (`proxy::parse`) read their hosts and ports with it.
pub(crate) fn host_and_port(authority: &str, default: u16) -> Result<(&str, u16), InvalidUrl> {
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
        None | Some("") => default,
        // Digits only: `u16` would also read a sign.
        Some(text) if text.bytes().all(|b| b.is_ascii_digit()) => text.parse::<u16>().ok().filter(|p| *p != 0).ok_or(InvalidUrl)?,
        Some(_) => return Err(InvalidUrl),
    };
    if host.is_empty() || host.contains(['[', ']']) {
        return Err(InvalidUrl);
    }
    Ok((host, port))
}

impl Url {
    /// Parses `http(s)://host[:port][/path][?query]`. User info and fragments are refused, and
    /// plain HTTP only goes to a local host. Whitespace, control characters and backslashes are
    /// refused anywhere ([`is_refused_character`]), so that the host and the target go into a
    /// request line and a header as they are.
    pub fn parse(text: &str) -> Result<Url, InvalidUrl> {
        if text.chars().any(is_refused_character) {
            return Err(InvalidUrl);
        }
        let (scheme, rest) = text.split_once("://").ok_or(InvalidUrl)?;
        let tls = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return Err(InvalidUrl),
        };
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(end);
        if authority.contains('@') {
            return Err(InvalidUrl);
        }
        let (host, port) = host_and_port(authority, if tls { 443 } else { 80 })?;
        if !tls && !is_local_host(host) {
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

    #[test]
    fn multiple_trailing_dots_and_malformed_brackets_are_refused() {
        for ok in ["localhost.", "LOCALHOST.", "studio.local.", "[::1]", "[fd12::1]", "[fe80::1]"] {
            assert!(is_local_host(ok), "{ok}");
        }
        for bad in [
            "localhost..", "LOCALHOST...", "studio.local..", "studio.local...",
            "[[127.0.0.1]]", "[127.0.0.1]", "[localhost]", "127.0.0.1]", "[127.0.0.1",
            "[studio.local]", "[[::1]]", "[::1", "::1]", "[2001:db8::1]",
        ] {
            assert!(!is_local_host(bad), "{bad}");
        }
        assert!(Url::parse("http://localhost./").is_ok());
        assert!(Url::parse("http://studio.local./").is_ok());
        assert_eq!(Url::parse("http://localhost../"), Err(InvalidUrl));
        assert_eq!(Url::parse("http://studio.local.../"), Err(InvalidUrl));
    }

    #[test]
    fn public_ip_and_https_url_block_ssrf_targets() {
        for blocked in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "100::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:10.0.0.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b::127.0.0.1",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(!is_public_ip(ip), "expected non-public IP: {blocked}");
        }
        for allowed in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "100.63.255.255",
            "100.128.0.1",
            "172.32.0.1",
            "2606:2800:220:1:248:1893:25c8:1946",
            "::ffff:93.184.216.34",
            "64:ff9b::93.184.216.34",
        ] {
            let ip: IpAddr = allowed.parse().unwrap();
            assert!(is_public_ip(ip), "expected public IP: {allowed}");
        }

        for ok in [
            "https://example.org/catalog.json",
            "https://github.com/kein5/astarot/releases/download/v0.11.0/p.astarot-plugin",
            "https://example.org:443/index.json",
            "https://93.184.216.34/index.json",
        ] {
            let parsed = Url::parse(ok).unwrap();
            assert!(is_public_https_url(&parsed), "expected allowed URL: {ok}");
        }
        for bad in [
            "http://localhost/index.json",
            "http://127.0.0.1/index.json",
            "https://localhost/index.json",
            "https://127.0.0.1/index.json",
            "https://10.0.0.1/index.json",
            "https://169.254.169.254/latest/meta-data/",
            "https://100.64.0.1/index.json",
            "https://[::1]/index.json",
            "https://[::ffff:127.0.0.1]/index.json",
            "https://printer.local/index.json",
            "https://example.org:8443/index.json",
        ] {
            let parsed = Url::parse(bad).unwrap();
            assert!(!is_public_https_url(&parsed), "expected blocked URL: {bad}");
        }
    }

    mod properties {
        use std::net::{Ipv4Addr, Ipv6Addr};

        use proptest::collection::vec;
        use proptest::prelude::*;
        use proptest::sample::{select, Index};

        use super::super::*;

        /// The networks of this PC and the LAN, as `network_policy.py` listed them.
        const NETWORKS: [(&str, u32); 8] = [
            ("127.0.0.0", 8),
            ("10.0.0.0", 8),
            ("172.16.0.0", 12),
            ("192.168.0.0", 16),
            ("169.254.0.0", 16),
            ("::1", 128),
            ("fc00::", 7),
            ("fe80::", 10),
        ];

        /// An address as a number, and its width in bits.
        fn number(ip: IpAddr) -> (u128, u32) {
            match ip {
                IpAddr::V4(v4) => (u32::from(v4).into(), 32),
                IpAddr::V6(v6) => (v6.into(), 128),
            }
        }

        fn address_of(value: u128, width: u32) -> IpAddr {
            if width == 32 {
                IpAddr::V4(Ipv4Addr::from(value as u32))
            } else {
                IpAddr::V6(Ipv6Addr::from(value))
            }
        }

        /// Every bit of an address of that width.
        fn all(width: u32) -> u128 {
            u128::MAX >> (128 - width)
        }

        /// The bits of a network's prefix.
        fn prefix(width: u32, bits: u32) -> u128 {
            all(width) >> (width - bits) << (width - bits)
        }

        /// Whether an address is in one of [`NETWORKS`]: its first bits are the network's.
        fn in_networks(ip: IpAddr) -> bool {
            let (value, width) = number(ip);
            NETWORKS.iter().any(|(network, bits)| {
                let (network, network_width) = number(network.parse().unwrap());
                network_width == width && (value ^ network) & prefix(width, *bits) == 0
            })
        }

        /// A network of [`NETWORKS`]: its address as a number, its width and its prefix's bits.
        fn network() -> impl Strategy<Value = (u128, u32, u32)> {
            select(NETWORKS.to_vec()).prop_map(|(network, bits)| {
                let (value, width) = number(network.parse().unwrap());
                (value, width, bits)
            })
        }

        /// Any address (IPv4-mapped IPv6 ones included), any address of a listed network, and,
        /// most often, a network's first or last address or the one just outside it, where a
        /// wrong bound or mask would show.
        fn address() -> impl Strategy<Value = IpAddr> {
            let inside = (network(), any::<u128>()).prop_map(|((value, width, bits), host)| {
                let prefix = prefix(width, bits);
                address_of(value & prefix | host & all(width) & !prefix, width)
            });
            let edge = (network(), any::<bool>(), any::<bool>()).prop_map(|((value, width, bits), last, outside)| {
                let prefix = prefix(width, bits);
                let (end, step) = if last { (value | all(width) & !prefix, 1) } else { (value & prefix, -1) };
                address_of(end.wrapping_add_signed(if outside { step } else { 0 }) & all(width), width)
            });
            prop_oneof![1 => any::<IpAddr>(), 1 => inside, 3 => edge]
        }

        /// Upper case where `bits` has a 1.
        fn mixed_case(text: &str, bits: u64) -> String {
            text.chars()
                .enumerate()
                .map(|(i, c)| if bits >> (i % 64) & 1 == 1 { c.to_ascii_uppercase() } else { c })
                .collect()
        }

        /// A label of a host name: letters, digits and inner hyphens, 1 to 63 of them.
        fn label() -> impl Strategy<Value = String> {
            "[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?"
        }

        /// A label no name under `local` may have: empty, of 64 characters (one past the limit),
        /// with a hyphen at an end, or with a character other than a letter, a digit or a hyphen.
        fn bad_label() -> impl Strategy<Value = String> {
            prop_oneof![
                Just(String::new()),
                "[a-zA-Z0-9]{64}",
                "-[a-zA-Z0-9-]{0,5}",
                "[a-zA-Z0-9-]{0,5}-",
                "[a-zA-Z0-9-]{0,3}[_*@ é][a-zA-Z0-9-]{0,3}",
            ]
        }

        /// A host as a URL writes it, as [`Url`] holds it, and whether it is this PC or the LAN:
        /// an address (IPv6 in brackets) in any case, or a name in any case, with or without the
        /// root's dot.
        fn host() -> impl Strategy<Value = (String, String, bool)> {
            let address = (address(), any::<u64>()).prop_map(|(ip, case)| {
                let text = mixed_case(&ip.to_string(), case);
                let written = if ip.is_ipv6() { format!("[{text}]") } else { text.clone() };
                (written, text, in_networks(ip))
            });
            let last = select(vec!["localhost", "local", "lan", "example", "com"]);
            let name = (vec(label(), 0..3), last, any::<u64>(), any::<bool>()).prop_map(|(mut labels, last, case, dot)| {
                let local = if labels.is_empty() { last == "localhost" } else { last == "local" };
                labels.push(last.to_string());
                let name = mixed_case(&labels.join("."), case) + if dot { "." } else { "" };
                (name.clone(), name, local)
            });
            prop_oneof![address, name]
        }

        /// What follows the host: nothing, `:` alone, or `:` and a port of 1 to 65535, at times
        /// with leading zeros and often next to a scheme's own.
        fn port() -> impl Strategy<Value = (String, Option<u16>)> {
            let number = prop_oneof![1..=u16::MAX, select(vec![1, 79, 80, 81, 442, 443, 444, u16::MAX])];
            prop_oneof![
                Just((String::new(), None)),
                Just((":".to_string(), None)),
                (number, 0..3usize).prop_map(|(port, zeros)| (format!(":{}{port}", "0".repeat(zeros)), Some(port))),
            ]
        }

        /// The parts of a URL as it writes them, and what [`Url::parse`] should give back.
        #[derive(Clone, Debug)]
        struct Parts {
            scheme: &'static str,
            /// The host as the URL writes it, and as [`Url`] holds it.
            written: String,
            host: String,
            /// Whether the host is this PC or the LAN, by [`in_networks`] or by its name.
            local: bool,
            /// What follows the host (nothing, `:` alone, or `:` and the port), and the port it
            /// names.
            port_text: String,
            port: Option<u16>,
            path: String,
            query: String,
        }

        impl Parts {
            fn tls(&self) -> bool {
                self.scheme.eq_ignore_ascii_case("https")
            }

            /// What follows `://`.
            fn rest(&self) -> String {
                format!("{}{}{}{}", self.written, self.port_text, self.path, self.query)
            }

            fn text(&self) -> String {
                format!("{}://{}", self.scheme, self.rest())
            }

            fn url(&self) -> Url {
                let tls = self.tls();
                let target = if self.path.is_empty() { format!("/{}", self.query) } else { format!("{}{}", self.path, self.query) };
                Url { tls, host: self.host.clone(), port: self.port.unwrap_or(if tls { 443 } else { 80 }), target }
            }
        }

        /// A path of a few segments, and a query, as a URL may write them.
        const PATH: &str = "(/[A-Za-z0-9._~!$&'()*+,;=:@%-]{0,6}){0,3}";
        const QUERY: &str = "(\\?[A-Za-z0-9._~!$&'()*+,;=:@%/?-]{0,8})?";

        fn parts() -> impl Strategy<Value = Parts> {
            (select(vec!["http", "https", "HTTP", "Https", "hTTpS"]), host(), port(), PATH, QUERY)
                .prop_map(|(scheme, (written, host, local), (port_text, port), path, query)| Parts {
                    scheme,
                    written,
                    host,
                    local,
                    port_text,
                    port,
                    path,
                    query,
                })
        }

        /// A host as [`Url`] would hold it (an IPv6 address without its brackets), or nothing.
        fn bare_host() -> impl Strategy<Value = String> {
            prop_oneof![4 => host().prop_map(|(_, host, _)| host), 1 => Just(String::new())]
        }

        /// An authority or nearly one: an IPv6 address or another host in brackets, or a host
        /// without them, then as often a port as something like one.
        fn nearly_an_authority() -> impl Strategy<Value = String> {
            let after = || {
                prop_oneof![
                    select(vec!["", ":", ":80", ":0080"]),
                    select(vec![":+80", ":0", ":65536", ":80:90", ":x", "x", "8080", "]", "]:80", "[", "."]),
                ]
            };
            let bracketed = prop_oneof![any::<Ipv6Addr>().prop_map(|ip| ip.to_string()), bare_host()];
            prop_oneof![
                (bracketed, after()).prop_map(|(host, after)| format!("[{host}]{after}")),
                (bare_host(), after()).prop_map(|(host, after)| format!("{host}{after}")),
            ]
        }

        /// Text that is often nearly a URL (a scheme and `://`, then an authority or nearly one,
        /// or pieces of hosts, ports, paths, brackets, user info, fragments, whitespace and
        /// control characters in any order), a URL made of parts, or any text at all.
        fn any_text() -> impl Strategy<Value = String> {
            let piece = select(vec![
                "[", "]", ":", "::", "@", "/", "?", "#", "\\", ".", "-", "+", " ", "\t", "\r\n", "\u{7f}", "\u{3000}", "%20", "0",
                "1", "80", "443", "65536", "x", "local", "localhost", "LocalHost", "studio.local", "127.0.0.1", "10.0.0.1",
                "172.31.255.255", "172.32.0.0", "8.8.8.8", "::1", "fd00::1", "fe80::1", "::ffff:10.0.0.1", "example.com",
            ]);
            let schemes = || select(vec!["http", "https", "HTTPS", "ftp", ""]);
            let authority = (select(vec!["http", "https", "HTTPS"]), nearly_an_authority(), PATH, QUERY)
                .prop_map(|(scheme, authority, path, query)| format!("{scheme}://{authority}{path}{query}"));
            let pieces = (schemes(), vec(piece, 0..8)).prop_map(|(scheme, pieces)| format!("{scheme}://{}", pieces.concat()));
            prop_oneof![3 => authority, 2 => pieces, 1 => parts().prop_map(|parts| parts.text()), 1 => "(?s).{0,40}"]
        }

        proptest! {
            /// An address is local exactly when it is in one of the networks `network_policy.py`
            /// listed, compared bit by bit with the network's prefix. `is_local_ip` reads octets
            /// and masks of the first group instead, so a wrong bound or mask shows at the first
            /// or last address of a network or next to it. An IPv4-mapped IPv6 address is in no
            /// listed network, as in Python.
            #[test]
            fn an_address_is_local_only_in_the_listed_networks(ip in address()) {
                prop_assert_eq!(is_local_ip(ip), in_networks(ip), "{}", ip);
            }

            /// An address is as local as a host however it is written: as Rust writes it, in
            /// upper case, and an IPv6 one in brackets or with every group written out. The rule
            /// is about the address, and a host comes as the user wrote it.
            #[test]
            fn an_address_is_as_local_however_it_is_written(ip in address()) {
                let text = ip.to_string();
                let mut forms = vec![text.clone(), text.to_ascii_uppercase()];
                if let IpAddr::V6(v6) = ip {
                    forms.push(format!("[{text}]"));
                    forms.push(v6.segments().map(|group| format!("{group:04x}")).join(":"));
                }
                for form in forms {
                    prop_assert_eq!(is_local_host(&form), is_local_ip(ip), "{}", form);
                }
            }

            /// A name is local only as `localhost`, or as a name under `local` whose every label
            /// is letters, digits and inner hyphens, 1 to 63 of them; in any case, and with or
            /// without the root's dot. A name that holds `local` or `localhost` anywhere else is
            /// public, and plain HTTP must never go to it.
            #[test]
            fn a_name_is_local_only_as_localhost_or_under_local(
                labels in vec(prop_oneof![3 => label().prop_map(|l| (l, true)), 1 => bad_label().prop_map(|l| (l, false))], 0..4),
                last in prop_oneof![2 => Just("local".to_string()), 1 => Just("localhost".to_string()), 1 => label()],
                case in any::<u64>(),
                dot in any::<bool>(),
            ) {
                let mut name: Vec<&str> = labels.iter().map(|(label, _)| label.as_str()).collect();
                name.push(&last);
                let name = name.join(".");
                prop_assume!(name.parse::<IpAddr>().is_err());
                let local = if labels.is_empty() {
                    last.eq_ignore_ascii_case("localhost")
                } else {
                    last.eq_ignore_ascii_case("local") && labels.iter().all(|(_, good)| *good)
                };
                let written = mixed_case(&name, case) + if dot { "." } else { "" };
                prop_assert_eq!(is_local_host(&written), local, "{}", written);
            }

            /// A URL made of parts reads back as those parts: the scheme in any case, the host
            /// without its brackets, the port as written (leading zeros and all) or the scheme's
            /// own, and the target with `/` before a query or alone. Plain HTTP is refused exactly
            /// when the host is outside this PC and the LAN.
            #[test]
            fn a_url_reads_back_its_parts(parts in parts()) {
                let expected = if parts.tls() || parts.local { Ok(parts.url()) } else { Err(InvalidUrl) };
                prop_assert_eq!(Url::parse(&parts.text()), expected, "{}", parts.text());
            }

            /// A URL is refused, whatever else it holds, for user info (a secret in the URL), a
            /// fragment or a backslash anywhere (urllib and browsers read those differently), a
            /// scheme other than `http` and `https`, or an IPv6 address outside brackets, whose
            /// colons cannot be told from the port's.
            #[test]
            fn what_the_policy_forbids_is_refused(
                parts in parts(),
                user in "[a-z0-9]{0,4}(:[a-z0-9]{0,4})?",
                scheme in "[a-zA-Z][a-zA-Z0-9+.-]{0,7}",
                ip in any::<Ipv6Addr>(),
                place in any::<Index>(),
                which in 0..5u8,
            ) {
                let rest = parts.rest();
                let (before, after) = rest.split_at(place.index(rest.len() + 1));
                let text = match which {
                    0 => format!("{}://{user}@{rest}", parts.scheme),
                    1 => format!("{}://{before}#{after}", parts.scheme),
                    2 => format!("{}://{before}\\{after}", parts.scheme),
                    3 => {
                        prop_assume!(!scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https"));
                        format!("{scheme}://{rest}")
                    }
                    _ => format!("{}://{ip}{}{}{}", parts.scheme, parts.port_text, parts.path, parts.query),
                };
                prop_assert_eq!(Url::parse(&text), Err(InvalidUrl), "{}", text);
            }

            /// A port is read only from digits, leading zeros and all, whose value is 1 to 65535.
            /// A sign, a space, a letter or a value out of range is refused, as RFC 3986 and the
            /// core's check of the saved URLs (`net_policy`) have it.
            #[test]
            fn a_port_is_digits_from_1_to_65535(
                port in prop_oneof![
                    "[0-9]{1,7}",
                    "[+-][0-9]{1,5}",
                    "[0-9a-fx_+ -]{1,6}",
                    select(vec!["0", "00", "1", "65535", "65536", "080", "0x50", "+80", " 80", "80 "]).prop_map(str::to_string),
                ],
                tls in any::<bool>(),
            ) {
                let text = format!("{}://localhost:{port}/", if tls { "https" } else { "http" });
                let value = port.parse::<u32>().ok().filter(|value| port.bytes().all(|b| b.is_ascii_digit()) && (1..=65535).contains(value));
                prop_assert_eq!(Url::parse(&text).map(|url| u32::from(url.port)).ok(), value, "{}", text);
            }

            /// Whatever the text, a URL that is read keeps the network policy and can go into a
            /// request as it is: plain HTTP only to this PC and the LAN, a port other than 0, a
            /// host, a target that starts with `/`, and no whitespace or control character in the
            /// host or the target, where one would end the request line or a header early.
            /// Written back with its Host header, the URL reads the same, and the header is the
            /// one `http::host_header` writes.
            #[test]
            fn whatever_is_read_keeps_the_policy(text in any_text()) {
                let Ok(url) = Url::parse(&text) else { return Ok(()) };
                prop_assert!(url.tls || is_local_host(&url.host), "{:?}", text);
                prop_assert!(url.port != 0 && !url.host.is_empty() && url.target.starts_with('/'), "{:?}", text);
                let clean = |part: &str| !part.chars().any(|c| c.is_whitespace() || c.is_control());
                prop_assert!(clean(&url.host) && clean(&url.target), "{:?}", text);
                let (scheme, default) = if url.tls { ("https", 443) } else { ("http", 80) };
                let header = url.host_header();
                prop_assert_eq!(&header, &crate::http::host_header(&url.host, url.port, default), "{:?}", text);
                prop_assert_eq!(Url::parse(&format!("{scheme}://{header}{}", url.target)), Ok(url.clone()), "{:?}", text);
            }

            /// Every character before the path is read, so that no host or port is read other
            /// than as written: the authority is the host (in brackets exactly when it is an IPv6
            /// address, and with no bracket of its own), then nothing, `:` alone, or `:` and the
            /// digits of the port.
            #[test]
            fn every_character_of_the_authority_is_read(text in any_text()) {
                let Ok(url) = Url::parse(&text) else { return Ok(()) };
                let rest = &text[text.find("://").unwrap() + 3..];
                let authority = &rest[..rest.find(['/', '?']).unwrap_or(rest.len())];
                let ipv6 = url.host.parse::<Ipv6Addr>().is_ok();
                prop_assert!(ipv6 || !url.host.contains([':', '[', ']']), "{:?} reads the host {:?}", text, url.host);
                let host = if ipv6 { format!("[{}]", url.host) } else { url.host.clone() };
                let after = authority.strip_prefix(host.as_str());
                prop_assert!(after.is_some(), "{:?} reads the host {:?}", text, url.host);
                let after = after.unwrap_or_default();
                let port = after.strip_prefix(':');
                prop_assert!(after.is_empty() || port.is_some(), "{:?} leaves {:?} unread", text, after);
                match port.filter(|digits| !digits.is_empty()) {
                    None => prop_assert_eq!(url.port, if url.tls { 443 } else { 80 }, "{:?}", text),
                    Some(digits) => prop_assert!(
                        digits.bytes().all(|b| b.is_ascii_digit()) && digits.parse::<u32>() == Ok(u32::from(url.port)),
                        "{:?} reads the port {}", text, url.port
                    ),
                }
            }
        }
    }
}
