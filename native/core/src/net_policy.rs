//! Which API URLs the user may save ([`src-python/models/network_policy.py`]).
//!
//! The check is local: no DNS and no request. Plain HTTP is allowed only to this PC and the LAN
//! ([`is_local_host`]: `localhost`, loopback, the private IPv4 ranges, link-local, IPv6 unique
//! local addresses and `.local` names); everything else needs HTTPS. A URL may not carry user
//! info, a fragment (a `#`, even with nothing after it), whitespace, a control character, a
//! backslash, port 0, a host in brackets that is not IPv6 or a query parameter whose name looks
//! like a secret.
//! When it connects, the HTTP client of `astarot_translation` also refuses plain HTTP to a name
//! that resolves outside this PC and the LAN.
//!
//! [`src-python/models/network_policy.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/network_policy.py

/// The saved URLs checked when the settings are read.
pub const CUSTOM_URL_KEYS: [&str; 4] = ["LMSTUDIO_URL", "OLLAMA_URL", "OPENAI_COMPATIBLE_URL", "TRANSCRIPTION_CUSTOM_URL"];

/// The rule of the HTTP client, so that a URL saved here is one it will use.
pub fn is_local_host(host: &str) -> bool {
    astarot_translation::http::is_local_host(host)
}

/// The parts of a URL as `urllib.parse.urlsplit` gives them, without the fragment.
struct Split<'a> {
    scheme: String,
    netloc: &'a str,
    query: &'a str,
}

fn urlsplit(url: &str) -> Option<Split<'_>> {
    let colon = url.find(':')?;
    let scheme = &url[..colon];
    let valid_scheme = scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme {
        return None;
    }
    let rest = &url[colon + 1..];
    let (netloc, after) = match rest.strip_prefix("//") {
        Some(rest) => {
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            (&rest[..end], &rest[end..])
        }
        None => ("", rest),
    };
    if netloc.contains('[') != netloc.contains(']') {
        return None;
    }
    let after = after.split_once('#').map_or(after, |(before, _)| before);
    let (_, query) = after.split_once('?').unwrap_or((after, ""));
    Some(Split { scheme: scheme.to_ascii_lowercase(), netloc, query })
}

/// `hostname` and `port` of a netloc without user info; `Err` where Python raises. Brackets hold
/// an IPv6 address and nothing else, only `:` and the port may follow them, and a host outside
/// them has no bracket (RFC 3986). The HTTP client reads a URL by the same rule
/// (`astarot_net_transport::url::Url::parse`), so that a URL saved here is one it can use. Python
/// also takes an IPvFuture or a zone ID in the brackets, which the client cannot read. The host is
/// lowered in ASCII only, as the client compares it. Python lowers in Unicode, which turns the
/// Kelvin sign (U+212A) into `k`, so that `http://\u{212a}.local/` passed here as a `.local` name
/// the client refuses.
fn host_and_port(hostinfo: &str) -> Result<(String, Option<u32>), ()> {
    let (host, port) = if let Some(bracketed) = hostinfo.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']').ok_or(())?;
        host.parse::<std::net::Ipv6Addr>().map_err(|_| ())?;
        (host, if after.is_empty() { None } else { Some(after.strip_prefix(':').ok_or(())?) })
    } else {
        match hostinfo.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (hostinfo, None),
        }
    };
    if host.contains(['[', ']']) {
        return Err(());
    }
    let port = match port {
        None | Some("") => None,
        Some(text) => {
            if !text.chars().all(|c| c.is_ascii_digit()) {
                return Err(());
            }
            let value: u32 = text.parse().map_err(|_| ())?;
            if value > 65535 {
                return Err(());
            }
            Some(value)
        }
    };
    Ok((host.to_ascii_lowercase(), port))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.replace('+', " ").into_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(byte) = hex {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const SECRET_WORDS: [&str; 7] = ["key", "token", "secret", "password", "auth", "credential", "signature"];

/// A URL [`validate_api_url`] refuses. It is no code: each caller answers with the code of its
/// own setting (#1796).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidUrl;

/// Whether a character may stand nowhere in a saved URL: whitespace, a control character (DEL and
/// U+0080 to U+009F as well as those below U+0020), a backslash, or `#`, which starts a fragment
/// even when nothing follows it. The HTTP client refuses a URL that holds one when it connects
/// (`astarot_net_transport::url::is_refused_character`), so that a URL saved here is one it can
/// use. Python refused only whitespace and characters below U+0020, and a fragment only when it
/// was not empty.
fn is_refused_character(c: char) -> bool {
    c.is_whitespace() || c.is_control() || c == '\\' || c == '#'
}

/// `validate_api_url`. `allow_empty` accepts `""` (no URL saved).
pub fn validate_api_url(url: &str, allow_empty: bool) -> Result<(), InvalidUrl> {
    const INVALID: InvalidUrl = InvalidUrl;
    if allow_empty && url.is_empty() {
        return Ok(());
    }
    if url.is_empty() || url.chars().any(is_refused_character) {
        return Err(INVALID);
    }
    let parts = urlsplit(url).ok_or(INVALID)?;
    if parts.scheme != "http" && parts.scheme != "https" {
        return Err(INVALID);
    }
    if parts.netloc.contains('@') {
        return Err(INVALID);
    }
    let (host, port) = host_and_port(parts.netloc).map_err(|_| INVALID)?;
    if host.is_empty() || port == Some(0) {
        return Err(INVALID);
    }
    if parts.scheme == "http" && !is_local_host(&host) {
        return Err(INVALID);
    }
    for field in parts.query.split('&').filter(|f| !f.is_empty()) {
        let key = percent_decode(field.split_once('=').map_or(field, |(k, _)| k));
        let normalized: String = key.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect();
        if SECRET_WORDS.iter().any(|word| normalized.contains(word)) || normalized == "sig" || normalized == "code" {
            return Err(INVALID);
        }
    }
    Ok(())
}

/// Whether a URL points at the user's own machine (`localhost` or a loopback address). A check
/// sent there leaves nothing on the network, so the start-up may run it for every engine (#457).
pub fn is_loopback_url(url: &str) -> bool {
    let Some(parts) = urlsplit(url) else { return false };
    let Ok((host, _)) = host_and_port(parts.netloc) else { return false };
    let host = host.strip_suffix('.').unwrap_or(&host);
    if host == "localhost" {
        return true;
    }
    host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// `valid_saved_api_url`: a URL that may stay in the settings, or `""`.
pub fn valid_saved_api_url(value: &serde_json::Value) -> bool {
    value.as_str().is_some_and(|url| validate_api_url(url, true).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_python_rules() {
        for ok in [
            "", "https://api.openai.com/v1", "http://127.0.0.1:1234/v1", "http://localhost:11434", "http://192.168.1.20:1234/v1",
            "http://[::1]:8080/v1", "https://api.example.com/v1?model=x", "http://LOCALHOST./v1", "http://10.1.2.3",
            "http://studio.local:1234/v1", "http://[fd00::5]:11434", "http://169.254.10.2:8080",
        ] {
            assert!(validate_api_url(ok, true).is_ok(), "{ok}");
        }
        for bad in [
            "http://example.com/v1", "https://user:pw@api.example.com/v1", "https://api.example.com/v1?api_key=x",
            "https://api.example.com/v1#frag", "ftp://x", "https://api.example.com:0/v1", "https://a b", "https://a\\b",
            "https://api.example.com/v1?Access-Token=1", "https://x/?sig=1", "https://x/?code=1", "https:///v1",
            "https://[::1/v1", "https://api.example.com:99999/", "https://api.example.com:12a/", "http://172.32.0.1",
            "http://100.64.0.1:11434", "http://studio.local.example.com/v1", "http://[2001:db8::1]:1234",
        ] {
            assert!(validate_api_url(bad, true).is_err(), "{bad}");
        }
        assert!(validate_api_url("", false).is_err());
    }

    /// The HTTP client refuses these when it connects (PR #2015): a bracketed host that is not
    /// IPv6, text after `]` without `:`, and a bracket outside a bracketed host. Before, they were
    /// saved and then read as another port or host, or refused only at the connection.
    #[test]
    fn brackets_hold_an_ipv6_address_and_only_a_port_follows_them() {
        for ok in [
            "http://[::1]/v1", "http://[::1]:/v1", "http://[FD00::5]:11434", "https://[2001:db8::1]:443/v1",
            "https://[::ffff:192.0.2.1]/v1",
        ] {
            assert!(validate_api_url(ok, false).is_ok(), "{ok}");
        }
        for bad in [
            "http://[::1]x/", "http://[::1]8080/", "https://[example.com]/", "http://[127.0.0.1]/",
            "https://[]/", "https://[v1.fe80::1]/", "https://[fe80::1%25eth0]/", "https://[::1]:80:90/",
            "https://a[b]/", "https://[::1][::2]/", "https://x[::1]/", "https://[[::1]]/",
        ] {
            assert!(validate_api_url(bad, true).is_err(), "{bad}");
            assert!(!valid_saved_api_url(&serde_json::json!(bad)), "{bad}");
        }
        assert!(!is_loopback_url("http://[127.0.0.1]/"));
    }

    /// The HTTP client refuses these when it connects: DEL and the C1 control characters, a `#`
    /// with nothing after it, and over plain HTTP a name with a Kelvin sign (U+212A), which is a
    /// `.local` name only when lowered in Unicode. Before, they were saved and then refused only at
    /// the connection.
    #[test]
    fn what_the_client_refuses_is_not_saved() {
        for bad in [
            "https://api.example.com/v1\u{7f}", "https://api.example.com/\u{80}v1", "https://api.example.com\u{9f}/v1",
            "https://api.example.com/v1\u{8d}", "http://localhost:11434/#", "https://api.example.com/v1#", "https://api.example.com#",
            "http://\u{212a}.local/", "http://ma\u{212a}er.local:1234/v1",
        ] {
            assert!(validate_api_url(bad, true).is_err(), "{bad:?}");
            assert!(!valid_saved_api_url(&serde_json::json!(bad)), "{bad:?}");
            assert!(astarot_translation::http::Url::parse(bad).is_err(), "{bad:?}");
        }
        // Over HTTPS any name goes, and the client reads it.
        assert!(validate_api_url("https://\u{212a}.local/", false).is_ok());
    }

    #[test]
    fn tells_a_loopback_url() {
        for local in ["http://127.0.0.1:1234/v1", "http://localhost:11434", "http://LOCALHOST./v1", "http://[::1]:8080/v1", "http://127.8.0.1"] {
            assert!(is_loopback_url(local), "{local}");
        }
        for remote in [
            "http://localhost../", "http://LOCALHOST...:8080", "http://127.0.0.1../",
            "http://192.168.1.20:1234/v1", "https://api.openai.com/v1", "http://studio.local:1234", "", "localhost",
        ] {
            assert!(!is_loopback_url(remote), "{remote}");
        }
    }

    #[test]
    fn percent_encoded_secret_query_keys_are_refused() {
        assert!(validate_api_url("https://api.example.com/v1?%61pi%5Fkey=1", false).is_err());
        assert!(validate_api_url("https://api.example.com/v1?%63%6f%64%65=1", false).is_err());
        assert!(validate_api_url("https://api.example.com/v1?%73%69%67=1", false).is_err());
        assert!(validate_api_url("https://api.example.com/v1?co%39de=1", false).is_ok());
    }

    #[test]
    fn max_valid_port_65535_is_accepted() {
        assert!(validate_api_url("https://api.example.com:65535/v1", false).is_ok());
    }

    #[test]
    fn valid_saved_api_url_accepts_empty_string_and_rejects_non_string() {
        assert!(valid_saved_api_url(&serde_json::json!("")));
        assert!(valid_saved_api_url(&serde_json::json!("https://api.example.com/v1")));
        assert!(!valid_saved_api_url(&serde_json::json!(123)));
    }

    #[test]
    fn scheme_starting_with_digit_is_not_loopback() {
        assert!(!is_loopback_url("1http://localhost/"));
    }

    // Properties (#550): a URL that may be saved is one the HTTP client reads when it connects, and
    // without a query the check refuses only what the client refuses. The two read URLs apart, so
    // that a rule changed on one side alone shows here.
    mod properties {
        use super::super::*;
        use astarot_translation::http::Url;
        use proptest::collection::vec;
        use proptest::prelude::*;
        use proptest::sample::{select, Index};

        /// A path of a few segments, and a query, as a URL may write them.
        const PATH: &str = "(/[A-Za-z0-9._~!$&'()*+,;=:@%-]{0,6}){0,3}";
        const QUERY: &str = "(\\?[A-Za-z0-9._~!$&'()*+,;=:@%/?-]{0,8})?";

        /// Characters the client refuses (whitespace, control characters, `\` and `#`), others it
        /// reads as written, and ones that split a URL into its parts.
        const ODD: [&str; 20] = [
            "\u{7f}", "\u{80}", "\u{85}", "\u{9f}", "\u{0}", "\t", " ", "\u{a0}", "\u{3000}", "#", "\\", "\u{200b}", "\u{212a}",
            "\u{130}", "@", "[", "]", ":", "?", "/",
        ];

        /// A URL made of parts: a scheme in any case, a host of this PC, the LAN or elsewhere (an
        /// IPv6 address in brackets) or nearly a host, a port or something like one, a path, a
        /// query and at times a fragment, empty or not.
        fn made() -> impl Strategy<Value = String> {
            let scheme = select(vec!["http", "https", "HTTPS", "Http", "ftp"]);
            let host = prop_oneof![
                3 => select(vec![
                    "localhost", "LOCALHOST.", "127.0.0.1", "10.1.2.3", "192.168.1.20", "172.32.0.1", "[::1]", "[FD00::5]",
                    "[2001:db8::1]", "studio.local", "Studio.LOCAL.", "\u{212a}.local", "example.com", "api.openai.com",
                ]),
                1 => select(vec![
                    "", "a[b]", "x[::1]", "[::1]x", "[example.com]", "[127.0.0.1]", "[fe80::1%25eth0]", "user@example.com",
                    "u:p@localhost", "a\\b", "fd00::1", "localhost\u{7f}",
                ]),
            ];
            let port = select(vec!["", ":", ":443", ":0443", ":1234", ":0", ":65536", ":+80", ":x"]);
            let fragment = select(vec!["", "", "", "#", "#top"]);
            (scheme, host, port, PATH, QUERY, fragment)
                .prop_map(|(scheme, host, port, path, query, fragment)| format!("{scheme}://{host}{port}{path}{query}{fragment}"))
        }

        /// A made URL, one with an odd character put anywhere in it, pieces of URLs in any order
        /// after a scheme, or any text at all.
        fn text() -> impl Strategy<Value = String> {
            let spoiled = (made(), select(ODD.to_vec()), any::<Index>()).prop_map(|(url, odd, at)| {
                let bounds: Vec<usize> = url.char_indices().map(|(i, _)| i).chain([url.len()]).collect();
                let at = bounds[at.index(bounds.len())];
                format!("{}{odd}{}", &url[..at], &url[at..])
            });
            let piece = select(
                ODD.iter()
                    .copied()
                    .chain(["::", ".", "-", "+", "%20", "0", "80", "x", "localhost", "local", ".local", "127.0.0.1", "::1", "fd00::1", "example.com"])
                    .collect::<Vec<_>>(),
            );
            let scheme = select(vec!["http://", "https://", "HTTPS://", "http:", "http:/", ""]);
            let pieces = (scheme, vec(piece, 0..8)).prop_map(|(scheme, pieces)| format!("{scheme}{}", pieces.concat()));
            prop_oneof![3 => made(), 3 => spoiled, 2 => pieces, 1 => "(?s).{0,40}"]
        }

        proptest! {
            // A rule that differs shows only for a few of the hosts and schemes, so many cases run:
            // 4096, or more when PROPTEST_CASES asks. They take well under a second.
            #![proptest_config(ProptestConfig { cases: ProptestConfig::default().cases.max(4096), ..ProptestConfig::default() })]

            /// A URL that may be saved is one the client reads when it connects: over TLS exactly
            /// when the scheme is `https`, to the host and the port the check read, and over plain
            /// HTTP only to this PC or the LAN.
            #[test]
            fn a_url_that_may_be_saved_is_one_the_client_reads(text in text()) {
                if validate_api_url(&text, false).is_ok() {
                    let read = Url::parse(&text);
                    prop_assert!(read.is_ok(), "{:?}", text);
                    let url = read.unwrap();
                    let parts = urlsplit(&text).unwrap();
                    let (host, port) = host_and_port(parts.netloc).unwrap();
                    prop_assert_eq!(url.tls, parts.scheme == "https", "{:?}", text);
                    prop_assert_eq!(url.host.to_ascii_lowercase(), host, "{:?}", text);
                    prop_assert_eq!(Some(u32::from(url.port)), port.or(Some(if url.tls { 443 } else { 80 })), "{:?}", text);
                    prop_assert!(url.tls || is_local_host(&url.host), "{:?}", text);
                }
            }

            /// Without a query, a URL the client reads may be saved: the check's one rule of its
            /// own is the query name that looks like a secret.
            #[test]
            fn without_a_query_the_check_refuses_only_what_the_client_refuses(text in text()) {
                if !text.contains('?') && Url::parse(&text).is_ok() {
                    prop_assert!(validate_api_url(&text, false).is_ok(), "{:?}", text);
                }
            }
        }
    }
}
