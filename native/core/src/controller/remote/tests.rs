use super::*;
use crate::controller::translation::{LocalError, LocalSetup, LocalTranslation};

struct Silent;
impl crate::dispatch::Output for Silent {
    fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
    fn received(&self, _: &str, _: &Value) {}
    fn note(&self, _: &str) {}
}

#[derive(Default)]
struct Model(Mutex<Option<LocalSetup>>);

impl LocalTranslation for Model {
    fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
        *self.0.lock().unwrap() = Some(setup.clone());
        Ok(())
    }
    fn loaded(&self) -> Option<LocalSetup> {
        self.0.lock().unwrap().clone()
    }
    fn translate(&self, text: &str, source: &str, target: &str) -> Result<String, LocalError> {
        Ok(format!("{source}/{target}/{text}"))
    }
}
fn core(dir: &std::path::Path) -> Arc<Core> {
    use crate::config::{Config, Environment, Platform};
    let env = Environment {
        version: "0.0.0".into(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform: Platform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".into()),
    };
    let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
    Core::new(
        config,
        Arc::new(crate::log::Log::disabled()),
        Arc::new(Silent),
        crate::controller::Services::default()
            .with(|s| s.translation.local = Arc::new(|_| Arc::new(Model::default()))),
    )
}

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    (socket, listener.accept().unwrap().0)
}

#[test]
fn authenticated_requests_only_and_local_translation() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    for ip in [
        "100.64.0.1",
        "100.127.255.255",
        "0.0.0.0",
        "8.8.8.8",
        "[::]",
        "[::ffff:100.64.0.1]",
    ] {
        let addr = format!("{ip}:8080").parse().unwrap();
        assert_eq!(
            Server::start(core.clone(), addr, false)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = Server::activate(core.clone(), listener, false).unwrap();
    let key = server.key().to_owned();
    assert_eq!(key.len(), 64);
    let base = format!("http://{addr}/mt/v1");
    use astarot_translation::providers::{Access, Provider, Translation};
    let transport = astarot_translation::http::loopback_only();
    let model = core.remote_weight();
    let access = Access::at(&base).key(&key).model(&model);
    let provider = Provider::OpenAiCompatible;
    assert_eq!(
        provider.check(&transport, &access).unwrap(),
        [model.as_str()]
    );
    let request = Translation {
        text: "sample",
        source: "Japanese",
        target: "English",
        supported_languages: &[],
        history: &[],
        glossary: &[],
        temperature: None,
        instructions: "",
        speakers: &[],
    };
    assert_eq!(
        provider.translate(&transport, &access, &request).unwrap(),
        "ja/en/sample"
    );
    let ask = |line: &str, headers: &str, body: &str| {
        let mut socket = TcpStream::connect(addr).unwrap();
        socket.set_read_timeout(Some(WAIT)).unwrap();
        write!(
            socket,
            "{line} HTTP/1.1\r\nHost: {addr}\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        socket.read_to_string(&mut answer).unwrap();
        assert!(!answer.contains(&key));
        answer
    };
    let auth = format!("Authorization: Bearer {key}\r\n");
    for headers in [
        String::new(),
        format!("{auth}{auth}"),
        format!("Authorization: Bearer {}\r\n", uuid::Uuid::new_v4()),
    ] {
        for path in ["/asr/v1/realtime", "/tts/ja/health", "/mt/v1/models"] {
            assert!(ask(&format!("GET {path}"), &headers, "").starts_with("HTTP/1.1 401"));
        }
    }
    assert!(ask("GET /get/data/config", &auth, "").starts_with("HTTP/1.1 404"));
    assert!(
        ask(
            "POST /tts/multi/v1/audio/speech",
            &format!("{auth}Transfer-Encoding: chunked\r\n"),
            ""
        )
        .starts_with("HTTP/1.1 400")
    );
    assert!(ask("GET /mt/v1/models", &auth, "").contains(&core.remote_weight()));
    let prompt = astarot_translation::prompt::system_prompt(
        false,
        &[],
        "Japanese",
        "English",
        &[],
        &[],
        "",
        &[],
    );
    let mut body = json!({"model":core.remote_weight(),"messages":[{"role":"system","content":prompt},{"role":"user","content":"sample"}]});
    let chat = "POST /mt/v1/chat/completions";
    let answer = ask(chat, &auth, &body.to_string());
    assert!(answer.contains("ja/en/sample"), "{answer}");
    body["model"] = json!("other");
    assert!(ask(chat, &auth, &body.to_string()).starts_with("HTTP/1.1 503"));
    let mut idle = TcpStream::connect(addr).unwrap();
    idle.set_read_timeout(Some(WAIT)).unwrap();
    drop(server);
    match idle.read(&mut [0]) {
        Ok(n) => assert_eq!(n, 0),
        Err(e) => assert!(matches!(
            e.kind(),
            io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::NotConnected
        )),
    }
    let restart = |rotate| {
        Server::activate(
            core.clone(),
            TcpListener::bind("127.0.0.1:0").unwrap(),
            rotate,
        )
        .unwrap()
    };
    assert!(restart(false).key() == key);
    assert!(restart(true).key() != key);
}

#[test]
fn speech_only_goes_to_the_chosen_profile_without_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    for (path, profile) in [
        ("/tts/ja", Profile::Japanese),
        ("/tts/multi", Profile::Multilingual),
        ("/asr", Profile::Asr),
    ] {
        let (mut client, socket) = pair();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let ws = profile == Profile::Asr;
        let line = if ws {
            "GET /v1/realtime?model=test"
        } else {
            "POST /v1/audio/speech"
        };
        let (method, target) = line.split_once(' ').unwrap();
        let key = uuid::Uuid::new_v4().to_string();
        let pcm = r#"{"input":"test","response_format":"pcm"}"#;
        let post = format!("Content-Length: {}\r\n\r\n{pcm}", pcm.len());
        let extra = if ws {
            "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        } else {
            &post
        };
        write!(
            client,
            "{method} {path}{target} HTTP/1.1\r\nAuthorization: Bearer {key}\r\n{extra}"
        )
        .unwrap();
        thread::scope(|s| {
            s.spawn(|| {
                let conn = Connection {
                    client: socket,
                    upstream: Mutex::new(None),
                };
                serve(&core, &Run::default(), &conn, &key, |p| {
                    assert_eq!(profile, p);
                    Some(addr)
                })
                .unwrap();
            });
            listener.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + WAIT;
            let mut local = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e)
                        if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("no connection to the speech profile: {e}"),
                }
            };
            local.set_nonblocking(false).unwrap();
            local.set_read_timeout(Some(WAIT)).unwrap();
            let request = String::from_utf8(head(&local).unwrap()).unwrap();
            assert!(request.starts_with(line));
            assert!(!request.contains(&key));
            if ws {
                local
                    .write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
                    .unwrap();
                head(&client).unwrap();
                client.write_all(b"hi").unwrap();
            } else {
                local
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n")
                    .unwrap();
                head(&client).unwrap();
            }
            let mut bytes = [0; 2];
            local.read_exact(&mut bytes).unwrap();
            if ws {
                assert_eq!(&bytes, b"hi");
            } else {
                let mut rest = vec![0; pcm.len() - 2];
                local.read_exact(&mut rest).unwrap();
                assert_eq!([bytes.as_slice(), &rest].concat(), pcm.as_bytes());
            }
            local.write_all(b"ok").unwrap();
            client.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"ok");
            drop(local);
        });
    }
}

#[test]
fn routes_do_not_cross_profiles_or_accept_other_operations() {
    for prefix in ["/asr", "/tts/ja", "/tts/multi"] {
        for suffix in ["/health", "/v1/models"] {
            assert_eq!(
                route("GET", &format!("{prefix}{suffix}")).unwrap().1,
                suffix
            );
        }
    }
    for (verb, path) in [
        ("POST", "/asr/v1/audio/speech"),
        ("GET", "/tts/ja/v1/realtime"),
        ("GET", "/asr/v1/realtime?model=a&path=b"),
        ("GET", "/asr/../health"),
        ("GET", "/tts/ja/health?url=x"),
        ("POST", "/run/send_message"),
    ] {
        assert!(route(verb, path).is_none());
    }
    assert!(!speech_body(
        br#"{"input":"test","response_format":"pcm","file":"other"}"#
    ));
    assert!(!speech_body(br#"{"input":"test","response_format":"wav"}"#));
}
