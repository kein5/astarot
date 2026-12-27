//! The URL handling of Python's `urllib.parse` that the model downloads and the usage events
//! relied on: splitting, joining a redirect to its base and quoting. The connections themselves
//! are `astarot_net_transport`'s (#1343).

/// `urllib.parse.urlsplit`, with the parts `hostname`, `port`, `username` and `password`
/// derive from the network location.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Split {
    pub scheme: String,
    pub netloc: String,
    pub path: String,
    pub query: String,
    pub fragment: String,
}

/// A port that is not a number from 0 to 65535 (Python raises `ValueError` reading it).
#[derive(Debug, PartialEq)]
pub(crate) struct BadPort;

/// A network location that Python refuses to split (an unbalanced `[` or `]`).
#[derive(Debug, PartialEq)]
pub(crate) struct BadUrl;

const UNSAFE_BYTES: [char; 3] = ['\t', '\r', '\n'];

pub(crate) fn urlsplit(url: &str) -> Result<Split, BadUrl> {
    // Leading C0 controls and spaces go, and tabs and line breaks anywhere (WHATWG, as Python).
    let trimmed = url.trim_start_matches(|c: char| c <= ' ');
    let mut rest: String = trimmed.chars().filter(|c| !UNSAFE_BYTES.contains(c)).collect();
    let mut scheme = String::new();
    if let Some(colon) = rest.find(':') {
        let candidate = &rest[..colon];
        let mut chars = candidate.chars();
        if chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
            scheme = candidate.to_ascii_lowercase();
            rest = rest[colon + 1..].to_string();
        }
    }
    let mut netloc = String::new();
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        netloc = after[..end].to_string();
        rest = after[end..].to_string();
        if netloc.contains('[') != netloc.contains(']') {
            return Err(BadUrl);
        }
    }
    let mut fragment = String::new();
    if let Some(hash) = rest.find('#') {
        fragment = rest[hash + 1..].to_string();
        rest.truncate(hash);
    }
    let mut query = String::new();
    if let Some(mark) = rest.find('?') {
        query = rest[mark + 1..].to_string();
        rest.truncate(mark);
    }
    Ok(Split { scheme, netloc, path: rest, query, fragment })
}

impl Split {
    fn userinfo(&self) -> Option<&str> {
        self.netloc.rfind('@').map(|at| &self.netloc[..at])
    }

    /// The network location without the user information: what goes in the Host header.
    pub fn hostinfo(&self) -> &str {
        self.netloc.rfind('@').map_or(self.netloc.as_str(), |at| &self.netloc[at + 1..])
    }

    pub fn username(&self) -> Option<&str> {
        self.userinfo().map(|info| info.split_once(':').map_or(info, |(user, _)| user))
    }

    pub fn password(&self) -> Option<&str> {
        self.userinfo().and_then(|info| info.split_once(':').map(|(_, password)| password))
    }

    fn host_and_port(&self) -> (&str, &str) {
        let hostinfo = self.hostinfo();
        if let Some(inside) = hostinfo.strip_prefix('[') {
            let (host, after) = inside.split_once(']').unwrap_or((inside, ""));
            (host, after.split_once(':').map_or("", |(_, port)| port))
        } else {
            hostinfo.split_once(':').unwrap_or((hostinfo, ""))
        }
    }

    /// Lowercase, without brackets; `None` when empty.
    pub fn hostname(&self) -> Option<String> {
        let (host, _) = self.host_and_port();
        (!host.is_empty()).then(|| host.to_lowercase())
    }

    pub fn port(&self) -> Result<Option<u16>, BadPort> {
        let (_, port) = self.host_and_port();
        if port.is_empty() {
            return Ok(None);
        }
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BadPort);
        }
        port.parse::<u32>().ok().filter(|p| *p <= 65535).map(|p| Some(p as u16)).ok_or(BadPort)
    }

    /// The request target: the path (or `/`) and the query, never the fragment.
    pub fn selector(&self) -> String {
        let path = if self.path.is_empty() { "/" } else { self.path.as_str() };
        if self.query.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{}", self.query)
        }
    }

    pub fn unsplit(&self) -> String {
        let mut url = String::new();
        if !self.scheme.is_empty() {
            url.push_str(&self.scheme);
            url.push(':');
        }
        if !self.netloc.is_empty() || self.scheme == "https" || self.scheme == "http" {
            url.push_str("//");
            url.push_str(&self.netloc);
        }
        url.push_str(&self.path);
        if !self.query.is_empty() {
            url.push('?');
            url.push_str(&self.query);
        }
        if !self.fragment.is_empty() {
            url.push('#');
            url.push_str(&self.fragment);
        }
        url
    }
}

/// `urllib.parse.quote(text, safe)`: UTF-8 bytes outside letters, digits, `_.-~` and `safe`
/// as `%XX`.
pub(crate) fn quote(text: &str, safe: &str) -> String {
    quote_bytes(text.as_bytes(), safe)
}

fn quote_bytes(bytes: &[u8], safe: &str) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || b"_.-~".contains(&b) || (b.is_ascii() && safe.as_bytes().contains(&b)) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What `urllib` does to a redirect target before following it: quote it as Latin-1 with every
/// ASCII punctuation mark left alone. A character beyond Latin-1 cannot be encoded (Python
/// raises `UnicodeEncodeError`).
pub(crate) fn quote_redirect(url: &str) -> Option<String> {
    const PUNCTUATION: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";
    let bytes = url.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect::<Option<Vec<u8>>>()?;
    Some(quote_bytes(&bytes, PUNCTUATION))
}

/// `urllib.parse.urljoin` for the forms a redirect takes.
pub(crate) fn urljoin(base: &str, reference: &str) -> Result<String, BadUrl> {
    if reference.is_empty() {
        return Ok(base.to_string());
    }
    let b = urlsplit(base)?;
    let r = urlsplit(reference)?;
    if !r.scheme.is_empty() && r.scheme != b.scheme {
        return Ok(reference.to_string());
    }
    let scheme = b.scheme.clone();
    if !r.netloc.is_empty() {
        return Ok(Split { scheme, path: remove_dot_segments(&r.path), ..r }.unsplit());
    }
    let (path, query) = if r.path.is_empty() {
        (b.path.clone(), if r.query.is_empty() { b.query.clone() } else { r.query.clone() })
    } else if r.path.starts_with('/') {
        (remove_dot_segments(&r.path), r.query.clone())
    } else {
        let directory = b.path.rfind('/').map_or("", |slash| &b.path[..=slash]);
        let merged = if directory.is_empty() && !b.netloc.is_empty() { format!("/{}", r.path) } else { format!("{directory}{}", r.path) };
        (remove_dot_segments(&merged), r.query.clone())
    };
    Ok(Split { scheme, netloc: b.netloc, path, query, fragment: r.fragment }.unsplit())
}

fn remove_dot_segments(path: &str) -> String {
    if !path.split('/').any(|segment| segment == "." || segment == "..") {
        return path.to_string();
    }
    let segments: Vec<&str> = path.split('/').collect();
    let mut out: Vec<&str> = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        let last = index + 1 == segments.len();
        match *segment {
            "." => {
                if last {
                    out.push("");
                }
            }
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                if last {
                    out.push("");
                }
            }
            other => out.push(other),
        }
    }
    let joined = out.join("/");
    if path.starts_with('/') && !joined.starts_with('/') {
        format!("/{joined}")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_python() {
        let s = urlsplit("HTTPS://User:Pw@HuggingFace.co:443/a/b?x=1#frag").unwrap();
        assert_eq!((s.scheme.as_str(), s.netloc.as_str(), s.path.as_str(), s.query.as_str(), s.fragment.as_str()), ("https", "User:Pw@HuggingFace.co:443", "/a/b", "x=1", "frag"));
        assert_eq!((s.username(), s.password(), s.hostname().as_deref(), s.port()), (Some("User"), Some("Pw"), Some("huggingface.co"), Ok(Some(443))));
        let at = urlsplit("https://@huggingface.co/x").unwrap();
        assert_eq!((at.username(), at.password()), (Some(""), None));
        assert_eq!(urlsplit("https://h:99999/").unwrap().port(), Err(BadPort));
        assert_eq!(urlsplit("https://h:x/").unwrap().port(), Err(BadPort));
        assert_eq!(urlsplit("https://h:/").unwrap().port(), Ok(None));
        let v6 = urlsplit("http://[::1]:8080/v1").unwrap();
        assert_eq!((v6.hostname().as_deref(), v6.port()), (Some("::1"), Ok(Some(8080))));
        assert_eq!(urlsplit("http://[::1/v1"), Err(BadUrl));
        let bare = urlsplit("not a url").unwrap();
        assert_eq!((bare.scheme.as_str(), bare.hostname()), ("", None));
        // Tabs and line breaks are removed anywhere, leading spaces and controls dropped.
        assert_eq!(urlsplit(" \x01https://h\n.co/x").unwrap().netloc, "h.co");
    }

    #[test]
    fn joins_and_quotes_redirects_like_urllib() {
        let base = "https://huggingface.co/owner/model/resolve/rev/file.gguf";
        assert_eq!(urljoin(base, "https://us.aws.cdn.hf.co/x?a=b").unwrap(), "https://us.aws.cdn.hf.co/x?a=b");
        assert_eq!(urljoin(base, "/api/resolve-cache/models/x?y=1").unwrap(), "https://huggingface.co/api/resolve-cache/models/x?y=1");
        assert_eq!(urljoin(base, "//cdn-lfs.huggingface.co/p").unwrap(), "https://cdn-lfs.huggingface.co/p");
        assert_eq!(urljoin(base, "other.gguf").unwrap(), "https://huggingface.co/owner/model/resolve/rev/other.gguf");
        assert_eq!(urljoin(base, "../x").unwrap(), "https://huggingface.co/owner/model/resolve/x");
        assert_eq!(quote_redirect("https://h/a b?c=ü").unwrap(), "https://h/a%20b?c=%FC");
        assert_eq!(quote_redirect("https://h/日本"), None);
        assert_eq!(quote("dir/rec file.onnx", "/"), "dir/rec%20file.onnx");
    }

    #[test]
    fn quote_and_quote_redirect_cover_boundaries_and_safe_chars() {
        assert_eq!(quote_redirect(""), Some(String::new()));
        assert_eq!(quote_redirect("https://h/\u{00ff}"), Some("https://h/%FF".to_string()));
        assert_eq!(quote_redirect("https://h/\u{0100}"), None);
        assert_eq!(quote_redirect("https://h/%20"), Some("https://h/%20".to_string()));
        assert_eq!(quote("a_b-c.d~e/f", ""), "a_b-c.d~e%2Ff");
        assert_eq!(quote("a:b/c?d", ":/"), "a:b/c%3Fd");
        assert_eq!(quote("あ", "あ"), "%E3%81%82");
    }

    #[test]
    fn remove_dot_segments_keeps_trailing_and_empty_segments() {
        assert_eq!(remove_dot_segments("/a/b/."), "/a/b/");
        assert_eq!(remove_dot_segments("/a/b/.."), "/a/");
        assert_eq!(remove_dot_segments("/../a"), "/a");
        assert_eq!(remove_dot_segments("/."), "/");
        assert_eq!(remove_dot_segments("/a//b/./c"), "/a//b/c");
        assert_eq!(remove_dot_segments("/a/.../b/%2e/./c"), "/a/.../b/%2e/c");
    }

    #[test]
    fn urlsplit_handles_schemes_delimiters_and_user_host_parts() {
        let plus = urlsplit("git+https://h\t.\rco/a\tb\rc").unwrap();
        assert_eq!((plus.scheme.as_str(), plus.netloc.as_str(), plus.path.as_str()), ("git+https", "h.co", "/abc"));
        assert_eq!(urlsplit("a-b.c+1://h/p").unwrap().scheme, "a-b.c+1");
        let digit = urlsplit("1http://h/p").unwrap();
        assert_eq!((digit.scheme.as_str(), digit.path.as_str()), ("", "1http://h/p"));

        let q = urlsplit("https://example.com?a=1").unwrap();
        assert_eq!((q.netloc.as_str(), q.path.as_str(), q.query.as_str()), ("example.com", "", "a=1"));
        let f = urlsplit("https://example.com#frag").unwrap();
        assert_eq!((f.netloc.as_str(), f.path.as_str(), f.fragment.as_str()), ("example.com", "", "frag"));
        assert_eq!(urlsplit("http://::1]/v1"), Err(BadUrl));

        assert_eq!(urlsplit("https://h:0/").unwrap().port(), Ok(Some(0)));
        assert_eq!(urlsplit("https://h:65535/").unwrap().port(), Ok(Some(65535)));
        assert_eq!(urlsplit("https://h:65536/").unwrap().port(), Err(BadPort));
        assert_eq!(urlsplit("https://h:+80/").unwrap().port(), Err(BadPort));
        assert_eq!(urlsplit("https://h:８０/").unwrap().port(), Err(BadPort));

        let multi_at = urlsplit("https://u@1:p@example.com:8443/p").unwrap();
        assert_eq!(multi_at.hostinfo(), "example.com:8443");
        assert_eq!((multi_at.username(), multi_at.password()), (Some("u@1"), Some("p")));
        assert_eq!((multi_at.hostname().as_deref(), multi_at.port()), (Some("example.com"), Ok(Some(8443))));
        let multi_colon = urlsplit("https://u:p:q@example.com/").unwrap();
        assert_eq!((multi_colon.username(), multi_colon.password()), (Some("u"), Some("p:q")));
        assert_eq!(urlsplit("http://[::1]junk/").unwrap().port(), Ok(None));
        assert_eq!(urlsplit("http://[::1]:80:90/").unwrap().port(), Err(BadPort));

        let empty_pw = urlsplit("https://user:@example.com/").unwrap();
        assert_eq!((empty_pw.username(), empty_pw.password()), (Some("user"), Some("")));
        let both_empty = urlsplit("https://:@example.com/").unwrap();
        assert_eq!((both_empty.username(), both_empty.password()), (Some(""), Some("")));
        let no_user = urlsplit("https://example.com/").unwrap();
        assert_eq!((no_user.username(), no_user.password()), (None, None));
    }

    #[test]
    fn selector_unsplit_and_urljoin_cover_empty_parts() {
        assert_eq!(urlsplit("https://h").unwrap().selector(), "/");
        assert_eq!(urlsplit("https://h?k=v#f").unwrap().selector(), "/?k=v");
        assert_eq!(urlsplit("https://h/p?k=v#f").unwrap().selector(), "/p?k=v");

        assert_eq!(urlsplit("//cdn.example.com/p?q=1#f").unwrap().unsplit(), "//cdn.example.com/p?q=1#f");
        assert_eq!(urlsplit("/a/b?q=1#f").unwrap().unsplit(), "/a/b?q=1#f");
        assert_eq!(urlsplit("https:///p").unwrap().unsplit(), "https:///p");
        assert_eq!(urlsplit("mailto:user@example.com").unwrap().unsplit(), "mailto:user@example.com");

        assert_eq!(urljoin("https://h/a/b?x=1#old", "").unwrap(), "https://h/a/b?x=1#old");
        assert_eq!(urljoin("https://h/a/b?x=1#old", "#new").unwrap(), "https://h/a/b?x=1#new");
        assert_eq!(urljoin("https://h/a/b?x=1#old", "?y=2").unwrap(), "https://h/a/b?y=2");
        assert_eq!(urljoin("https://h", "file.bin").unwrap(), "https://h/file.bin");
        assert_eq!(urljoin("https://h/a/b", "http://other/x").unwrap(), "http://other/x");
        assert_eq!(urljoin("https://h/a", "//cdn.h/x/../y").unwrap(), "https://cdn.h/y");
        assert_eq!(urljoin("https://h/a", "https://[::1/x"), Err(BadUrl));
    }
}
