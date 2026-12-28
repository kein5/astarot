//! Folders the user asks to open: the settings and log folders (`openFilepathConfigFile`,
//! `openFilepathLogs`), and the folder the term dictionary is written out to (#792).
//!
//! Up to 0.5 this also counted and removed, on request, the Whisper weights 0.2 and earlier
//! downloaded (`/get/data/old_whisper_weights`, `/run/delete_old_whisper_weights`). That screen
//! went in 0.6.0 (#288); the folder `<data>/weights/whisper` is no longer looked at.

use super::routes::{Builder, OPEN};
use super::{Core, ok, ok_true};
use crate::errors::UiErrorCode;
use crate::protocol::Reply;
use serde_json::json;
use astarot_translation::http::{Cancel, Deadline, HttpError, Request, Timeouts, Transport, Url};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;
use crate::config::keys;

/// Where the term dictionary is written out: a folder of its own beside the settings.
fn exports_dir(core: &Core) -> PathBuf {
    core.config().environment().state_dir.join("exports")
}

/// Shows a folder in the system's file manager.
pub(crate) fn open_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(not(windows))]
    let program = "xdg-open";
    let mut command = std::process::Command::new(program);
    // Under the AppImage, the file manager gets the host's environment, not the GUI's (#924, item 22).
    astarot_app_identity::appimage::restore_host_environment(&mut command);
    let mut child = command.arg(path).spawn()?;
    // Waited for on a thread of its own: a child nobody waits for stays a zombie on Linux until
    // the app ends, one more for every click.
    let _ = std::thread::Builder::new().name("open_folder_wait".into()).spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The most a dictionary read from a URL may have: room for the largest dictionary the core keeps
/// (#2049).
const MAX_VOCABULARY_DOWNLOAD: usize = 3 * 1024 * 1024;
/// How many redirects a dictionary's URL may take (a shared file's link often redirects once).
const MAX_VOCABULARY_REDIRECTS: usize = 3;
/// The longest URL taken, a redirect's too, in UTF-16 units as the settings page's field counts its
/// `maxLength`: as many as the field
/// lets the user type. It keeps the request's head to a few KB (8 KB at most in UTF-8), which a new connection's send buffer takes at once, so
/// that writing it never waits past the fetch's time (the timer cancels only reads and connects).
const MAX_VOCABULARY_URL: usize = 2048;
/// How long reading a dictionary from a URL may take, its redirects included.
const VOCABULARY_FETCH_TIME: Duration = Duration::from_secs(20);

/// Where a redirect leads: an absolute URL, or a path on the same host. Anything else (a path
/// relative to the page) is not followed.
fn redirect_target(from: &str, location: &str) -> Option<String> {
    let lowered = location.to_ascii_lowercase();
    if lowered.starts_with("https://") || lowered.starts_with("http://") {
        return Some(location.to_string());
    }
    let base = Url::parse(from).ok()?;
    let scheme = if base.tls { "https" } else { "http" };
    if let Some(rest) = location.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    location.starts_with('/').then(|| format!("{scheme}://{}{location}", base.host_header()))
}

/// Whether a URL's host is on this PC or the LAN ([`crate::net_policy::is_local_host`]); `None` for
/// a URL the client cannot read.
fn local(url: &str) -> Option<bool> {
    Url::parse(url).ok().map(|url| crate::net_policy::is_local_host(&url.host))
}

/// The text of the dictionary file at `url` (#2049), or the code the settings page says the
/// failure by. Each URL, a redirect's too, must pass the rule of the API addresses
/// ([`crate::net_policy::validate_api_url`]): HTTPS, or HTTP on this PC and the LAN, no user info,
/// no query parameter that looks like a secret. A server on the internet cannot send the core on to
/// this PC or the LAN: a redirect from a public host to a local one is not followed, as the user
/// chose only the public address. The text is UTF-8 (a byte order mark is dropped)
/// of at most [`MAX_VOCABULARY_DOWNLOAD`] bytes, and no more is read; a web page is refused, since
/// its markup would read as terms.
pub(crate) fn fetch_vocabulary_text(transport: &Transport, url: &str) -> Result<String, UiErrorCode> {
    fetch_vocabulary_within(transport, url, VOCABULARY_FETCH_TIME)
}

/// [`fetch_vocabulary_text`] that ends within `time`, a body being read included: a timer cancels
/// the requests when the time is up, and a cancelled request ends within about 20 ms
/// ([`astarot_translation::http::Cancel`]), so that neither the connection nor the endpoint's lock
/// outlives it.
fn fetch_vocabulary_within(transport: &Transport, url: &str, time: Duration) -> Result<String, UiErrorCode> {
    if url.encode_utf16().count() > MAX_VOCABULARY_URL || crate::net_policy::validate_api_url(url, false).is_err() {
        return Err(UiErrorCode::RealtimeVocabularyUrlInvalid);
    }
    let cancel = Cancel::new();
    // The timer ends early when the fetch is over and `_done` is dropped.
    let (_done, over) = mpsc::channel::<()>();
    let timer = cancel.clone();
    std::thread::spawn(move || {
        if over.recv_timeout(time) == Err(mpsc::RecvTimeoutError::Timeout) {
            timer.cancel();
        }
    });
    let deadline = Deadline::after(time);
    let mut url = url.to_string();
    for _ in 0..=MAX_VOCABULARY_REDIRECTS {
        let timeouts = deadline.cut(Timeouts::all(10.0)).map_err(|_| UiErrorCode::RealtimeVocabularyFetchFailed)?;
        let mut request = Request::get(&url).cancellable(&cancel).max_body(MAX_VOCABULARY_DOWNLOAD);
        // Recompute this for every hop, including a local dictionary redirecting to a public host.
        request.nonlocal_https = local(&url) != Some(true);
        let response = transport(&request, timeouts).map_err(|error| match error {
            HttpError::Url => UiErrorCode::RealtimeVocabularyUrlInvalid,
            HttpError::TooLarge => UiErrorCode::RealtimeVocabularyTooLarge,
            _ => UiErrorCode::RealtimeVocabularyFetchFailed,
        })?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            // A redirect the rule refuses is the server's doing, not the address the user gave.
            let next = response.header("location").and_then(|location| redirect_target(&url, location.trim()));
            url = next
                .filter(|next| !(local(&url) == Some(false) && local(next) != Some(false)))
                .filter(|next| next.encode_utf16().count() <= MAX_VOCABULARY_URL && crate::net_policy::validate_api_url(next, false).is_ok())
                .ok_or(UiErrorCode::RealtimeVocabularyFetchFailed)?;
            continue;
        }
        if !response.ok() {
            return Err(UiErrorCode::RealtimeVocabularyFetchFailed);
        }
        if response.body.len() > MAX_VOCABULARY_DOWNLOAD {
            return Err(UiErrorCode::RealtimeVocabularyTooLarge);
        }
        let media = response.header("content-type").unwrap_or_default().to_ascii_lowercase();
        if media.contains("text/html") || media.contains("application/xhtml") {
            return Err(UiErrorCode::RealtimeVocabularyUnreadable);
        }
        let body = response.body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&response.body);
        return String::from_utf8(body.to_vec()).map_err(|_| UiErrorCode::RealtimeVocabularyUnreadable);
    }
    Err(UiErrorCode::RealtimeVocabularyFetchFailed)
}

impl Core {
    /// `/run/export_vocabulary` (#792): the dictionary the settings page shows, written out as a
    /// file the page reads back (`voice_settings::vocabulary_file`). What is written is checked as
    /// a saved dictionary is; the answer names the file. Nothing of it reaches the log: the
    /// endpoint's name holds "vocabulary".
    fn export_vocabulary(&self, request: Option<crate::protocol::input::actions::VocabularyExportRequest>) -> Reply {
        let Some(crate::protocol::input::actions::VocabularyExportRequest(vocabulary)) = request else {
            // As a refused setting is answered (`realtime_asr.rs`): the code the settings page reads.
            return Reply::status(400, json!({ "error_code": UiErrorCode::RealtimeVocabularyInvalid.as_str() }));
        };
        let dir = exports_dir(self);
        let name = crate::local_time::vocabulary_export_name(&crate::local_time::now());
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join(&name), crate::voice_settings::vocabulary_file(&vocabulary)));
        match written {
            Ok(()) => ok(json!({ "file": name })),
            Err(_) => Reply::status(500, "Internal error"),
        }
    }

    /// `/run/fetch_vocabulary` (#2049): the text of a dictionary file at the URL the settings page
    /// gives (`{"url": "..."}`), which the page then reads as a file it picked
    /// (`importVocabulary`). The core fetches it, as the page's own rules let it reach only the
    /// core, and the core's network goes through the system's proxy. A refusal is a 400 with the
    /// code the page says it by. Neither the URL nor the text reaches the log: the endpoint's name
    /// holds "vocabulary".
    pub(crate) fn fetch_vocabulary(&self, request: crate::protocol::input::actions::VocabularyFetchRequest) -> Reply {
        match fetch_vocabulary_text(&self.services().translation.transport, &request.url) {
            Ok(text) => ok(json!({ "text": text })),
            Err(code) => Reply::status(400, json!({ "error_code": code.as_str() })),
        }
    }

    pub(crate) fn open_folder_reply(&self, path: &Path) -> Reply {
        match (self.services().open_folder)(path) {
            Ok(()) => ok_true(),
            // Python let a failed start raise: 500.
            Err(_) => Reply::status(500, "Internal error"),
        }
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.get("/get/data/path_config", OPEN, keys::PATH_CONFIG);
    b.with("/run/open_filepath_config_file", OPEN, |core, _| core.open_folder_reply(&core.config().environment().state_dir));
    b.with("/run/open_filepath_logs", OPEN, |core, _| core.open_folder_reply(&core.conversation_log_directory()));
    b.command("/run/export_vocabulary", OPEN, |core, request| core.export_vocabulary(request));
    b.command("/run/fetch_vocabulary", OPEN, |core, request| core.fetch_vocabulary(request));
    // The folder is made when it is asked for before anything was written out.
    b.with("/run/open_filepath_vocabulary_exports", OPEN, |core, _| {
        let dir = exports_dir(core);
        let _ = std::fs::create_dir_all(&dir);
        core.open_folder_reply(&dir)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_translation::http::Response;
    use std::sync::{Arc, Mutex};

    /// A network that answers each URL from `answers` and keeps the URLs it was asked for.
    fn network(answers: Vec<(&'static str, Response)>) -> (Transport, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        let transport: Transport = Arc::new(move |request: &Request<'_>, _: Timeouts| {
            seen.lock().unwrap().push(request.url.to_string());
            answers.iter().find(|(url, _)| *url == request.url).map(|(_, answer)| answer.clone()).ok_or(HttpError::Unreachable)
        });
        (transport, asked)
    }

    fn text(status: u16, media: &str, body: &[u8]) -> Response {
        Response { status, headers: vec![("content-type".into(), media.into())], body: body.to_vec() }
    }

    fn moved(to: &str) -> Response {
        Response { status: 302, headers: vec![("location".into(), to.into())], body: Vec::new() }
    }

    #[test]
    fn a_dictionary_file_is_read_as_utf8_text() {
        let (transport, _) = network(vec![
            ("https://example.com/terms.txt", text(200, "text/plain; charset=utf-8", "\u{feff}猫丸=ねこまる\n# note\n".as_bytes())),
            ("https://example.com/any", text(200, "application/octet-stream", b"Quest")),
        ]);
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/terms.txt").unwrap(), "猫丸=ねこまる\n# note\n");
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/any").unwrap(), "Quest");
    }

    #[test]
    fn an_address_the_api_rule_refuses_is_not_asked() {
        let (transport, asked) = network(vec![]);
        for url in ["", "example.com/terms.txt", "http://example.com/terms.txt", "ftp://example.com/terms.txt",
            "https://user:pw@example.com/terms.txt", "https://example.com/terms.txt?token=1"] {
            assert_eq!(fetch_vocabulary_text(&transport, url), Err(UiErrorCode::RealtimeVocabularyUrlInvalid), "{url}");
        }
        // Longer than the settings page's field lets the user type.
        let long = format!("https://example.com/{}", "a".repeat(MAX_VOCABULARY_URL));
        assert_eq!(fetch_vocabulary_text(&transport, &long), Err(UiErrorCode::RealtimeVocabularyUrlInvalid));
        assert!(asked.lock().unwrap().is_empty());
        // Counted as the field counts its length (UTF-16 units): 720 of them in 2,120 bytes are asked,
        // and 1,100 emoji are 2,220 units, over the limit though they are 1,120 characters.
        let emoji = format!("https://example.com/{}", "😀".repeat(1100));
        assert_eq!(fetch_vocabulary_text(&transport, &emoji), Err(UiErrorCode::RealtimeVocabularyUrlInvalid));
        let kana = format!("https://example.com/{}", "あ".repeat(700));
        assert_eq!(fetch_vocabulary_text(&transport, &kana), Err(UiErrorCode::RealtimeVocabularyFetchFailed));
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_failure_a_web_page_and_a_large_or_unreadable_answer_are_told_apart() {
        let large = vec![b'a'; MAX_VOCABULARY_DOWNLOAD + 1];
        let (transport, _) = network(vec![
            ("https://example.com/missing", text(404, "text/plain", b"not found")),
            ("https://example.com/page", text(200, "text/html; charset=utf-8", b"<a href=\"x\">")),
            ("https://example.com/large", text(200, "text/plain", &large)),
            ("https://example.com/sjis", text(200, "text/plain", b"\x94\x4c=\x82\xcb\x82\xb1")),
        ]);
        let fetched = |url| fetch_vocabulary_text(&transport, url);
        assert_eq!(fetched("https://example.com/missing"), Err(UiErrorCode::RealtimeVocabularyFetchFailed));
        assert_eq!(fetched("https://example.com/nowhere"), Err(UiErrorCode::RealtimeVocabularyFetchFailed));
        assert_eq!(fetched("https://example.com/page"), Err(UiErrorCode::RealtimeVocabularyUnreadable));
        assert_eq!(fetched("https://example.com/large"), Err(UiErrorCode::RealtimeVocabularyTooLarge));
        assert_eq!(fetched("https://example.com/sjis"), Err(UiErrorCode::RealtimeVocabularyUnreadable));
        // As large as a file the page reads is taken.
        let (transport, _) = network(vec![("https://example.com/full", text(200, "text/plain", &large[1..]))]);
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/full").map(|t| t.len()), Ok(MAX_VOCABULARY_DOWNLOAD));
    }

    #[test]
    fn redirects_are_followed_a_few_times_each_under_the_same_rule() {
        let (transport, asked) = network(vec![
            ("https://example.com/s/1", moved("/raw/1")),
            ("https://example.com/raw/1", moved("https://cdn.example.net/1.txt")),
            ("https://cdn.example.net/1.txt", text(200, "text/plain", b"Quest")),
            ("https://example.com/plain", moved("http://example.org/1.txt")),
            ("https://example.com/loop", moved("https://example.com/loop")),
            ("https://example.com/relative", moved("1.txt")),
        ]);
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/s/1").unwrap(), "Quest");
        assert_eq!(*asked.lock().unwrap(), ["https://example.com/s/1", "https://example.com/raw/1", "https://cdn.example.net/1.txt"]);
        // Plain HTTP to a public host is refused after a redirect too, and is not asked.
        asked.lock().unwrap().clear();
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/plain"), Err(UiErrorCode::RealtimeVocabularyFetchFailed));
        assert_eq!(*asked.lock().unwrap(), ["https://example.com/plain"]);
        asked.lock().unwrap().clear();
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/loop"), Err(UiErrorCode::RealtimeVocabularyFetchFailed));
        assert_eq!(asked.lock().unwrap().len(), MAX_VOCABULARY_REDIRECTS + 1);
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/relative"), Err(UiErrorCode::RealtimeVocabularyFetchFailed));
    }

    #[test]
    fn the_body_is_read_up_to_the_limit_and_over_it_is_too_large() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        let transport: Transport = Arc::new(move |request: &Request<'_>, _: Timeouts| {
            seen.lock().unwrap().push(request.max_body);
            Err(HttpError::TooLarge)
        });
        assert_eq!(fetch_vocabulary_text(&transport, "https://example.com/huge.txt"), Err(UiErrorCode::RealtimeVocabularyTooLarge));
        assert_eq!(*asked.lock().unwrap(), [Some(MAX_VOCABULARY_DOWNLOAD)]);
    }

    #[test]
    fn the_whole_fetch_ends_in_its_time_even_while_a_body_trickles_in() {
        // A server that sends its body a byte at a time never lets one read wait out its timeout;
        // the fetch's timer cancels the request instead.
        let transport: Transport = Arc::new(|request: &Request<'_>, _: Timeouts| {
            let cancel = request.cancel.clone().expect("the fetch's requests can be cancelled");
            let started = std::time::Instant::now();
            while !cancel.is_cancelled() && started.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(if cancel.is_cancelled() { HttpError::Cancelled } else { HttpError::Timeout })
        });
        let started = std::time::Instant::now();
        let fetched = fetch_vocabulary_within(&transport, "https://example.com/slow.txt", Duration::from_millis(150));
        assert_eq!(fetched, Err(UiErrorCode::RealtimeVocabularyFetchFailed));
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(140) && took < Duration::from_secs(3), "{took:?}");
    }

    #[test]
    fn dictionary_requests_check_public_names_on_every_hop() {
        let transport: Transport = Arc::new(|request, _| {
            match request.url {
                "http://localhost/start" => {
                    assert!(!request.nonlocal_https);
                    Ok(moved("https://example.com/a"))
                }
                "https://example.com/a" => {
                    assert!(request.nonlocal_https);
                    Ok(moved("https://example.org/b"))
                }
                "https://example.org/b" => {
                    assert!(request.nonlocal_https);
                    Ok(text(200, "text/plain", b"word"))
                }
                _ => panic!("unexpected hop"),
            }
        });
        for start in ["http://localhost/start", "https://example.com/a"] {
            assert_eq!(fetch_vocabulary_text(&transport, start).unwrap(), "word");
        }
    }

    #[test]
    fn a_public_server_cannot_redirect_to_this_pc_or_the_lan() {
        let (transport, asked) = network(vec![
            ("https://example.com/a", moved("https://192.168.1.20/admin")),
            ("https://example.com/b", moved("http://127.0.0.1:8080/")),
            ("https://example.com/c", moved("https://[::1]/")),
            ("http://192.168.1.20/a", moved("http://192.168.1.21/terms.txt")),
            ("http://192.168.1.21/terms.txt", text(200, "text/plain", b"Quest")),
        ]);
        for url in ["https://example.com/a", "https://example.com/b", "https://example.com/c"] {
            asked.lock().unwrap().clear();
            assert_eq!(fetch_vocabulary_text(&transport, url), Err(UiErrorCode::RealtimeVocabularyFetchFailed), "{url}");
            assert_eq!(*asked.lock().unwrap(), [url], "the local address is not asked");
        }
        // An address the user gave on the LAN may lead on within it.
        assert_eq!(fetch_vocabulary_text(&transport, "http://192.168.1.20/a").unwrap(), "Quest");
    }

    #[test]
    fn a_redirect_target_keeps_the_scheme_and_host_of_a_path() {
        assert_eq!(redirect_target("https://example.com:8443/a", "/b?c=1").as_deref(), Some("https://example.com:8443/b?c=1"));
        assert_eq!(redirect_target("http://[::1]:8080/a", "/b").as_deref(), Some("http://[::1]:8080/b"));
        assert_eq!(redirect_target("https://example.com/a", "//cdn.example.net/b").as_deref(), Some("https://cdn.example.net/b"));
        assert_eq!(redirect_target("https://example.com/a", "HTTPS://cdn.example.net/b").as_deref(), Some("HTTPS://cdn.example.net/b"));
        assert_eq!(redirect_target("https://example.com/a", "b"), None);
    }

    #[test]
    fn open_folder_reply_delegates_to_injected_service_port() {
        let dir = tempfile::tempdir().unwrap();
        let env = crate::config::Environment {
            version: "0.0.0".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: crate::config::Platform::current(),
            compute_devices: vec![crate::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = crate::config::Config::open_with(env, crate::config::secrets::MemoryStore::new());
        let opened = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let seen = Arc::clone(&opened);
        let services = super::super::Services::default().with(|s| {
            s.open_folder = Arc::new(move |path| {
                seen.lock().unwrap().push(path.to_path_buf());
                if path.ends_with("fail") {
                    Err(std::io::Error::other("synthetic failure"))
                } else {
                    Ok(())
                }
            });
        });
        let core = super::super::Core::new(
            config,
            Arc::new(crate::log::Log::disabled()),
            Arc::new(super::super::test_support::Silent),
            services,
        );
        let ok_path = dir.path().join("ok");
        let fail_path = dir.path().join("fail");
        assert_eq!(core.open_folder_reply(&ok_path).status, 200);
        assert_eq!(core.open_folder_reply(&fail_path).status, 500);
        assert_eq!(*opened.lock().unwrap(), vec![ok_path, fail_path]);
    }
}
