//! Stop the real caption child while the microphone still awaits permission.
use astarot_audio_routing::graph::Endpoint;
use astarot_transcription::{
    capture::{Capture, CaptureError, CapturePlatform, Code, OnAudio, OnError, Source, Target},
    realtime::{Options, Session},
    speechcpp::Model,
};
use std::{
    io::{ErrorKind, Read},
    net::TcpListener,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tungstenite::Message;

const LIMIT: Duration = Duration::from_secs(5);

struct Permission {
    waiting: mpsc::Sender<()>,
    answer: Mutex<mpsc::Receiver<()>>,
}
impl CapturePlatform for Permission {
    fn open(
        &self,
        _: Source,
        _: &Target,
        _: Duration,
        _: OnAudio,
        _: OnError,
    ) -> Result<Box<dyn Capture>, CaptureError> {
        self.waiting.send(()).unwrap();
        let _ = self.answer.lock().unwrap().recv_timeout(LIMIT);
        Err(Code::AsrCaptureEndpointMissing.into())
    }
    fn endpoints(&self, _: Source) -> Result<Vec<(Endpoint, String)>, CaptureError> {
        unreachable!()
    }
    fn default_endpoint(&self, _: Source) -> Result<Endpoint, CaptureError> {
        unreachable!()
    }
}

#[test]
fn stop_disconnects_the_caption_worker_before_permission_returns() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (waiting, entered) = mpsc::channel();
    let (release, answer) = mpsc::channel();
    let options = Options {
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        model: Model {
            id: "m".into(),
            languages: vec!["ja".into()],
            accepts_language: true,
            detects_language: false,
            options: vec!["language".into()],
        },
        language: "ja".into(),
        vocabulary: vec![],
        silence_duration_ms: None,
        vad_threshold_percent: None,
        diarizes: false,
        limits: Default::default(),
        diagnostics: None,
    };
    let endpoint = Endpoint {
        cookie: 1,
        serial: 1,
        name: "mic".into(),
        media_class: "Audio/Source".into(),
    };
    let platform = Arc::new(Permission {
        waiting,
        answer: Mutex::new(answer),
    });
    let session = Session::new(Source::Mic, options, endpoint, platform).with_caption_child(|| {
        Ok(std::process::Command::new(env!(
            "CARGO_BIN_EXE_astarot-app"
        )))
    });
    session.start().unwrap();
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + LIMIT;
    let tcp = loop {
        match listener.accept() {
            Ok((tcp, _)) => break tcp,
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => panic!("caption worker did not connect: {e}"),
        }
    };
    tcp.set_nonblocking(false).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut ws = tungstenite::accept(tcp).unwrap();
    ws.send(Message::text(r#"{"type":"session.created"}"#))
        .unwrap();
    let mut update: serde_json::Value =
        serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(update["type"], "session.update");
    update["type"] = "session.updated".into();
    ws.send(Message::text(update.to_string())).unwrap();
    entered.recv_timeout(LIMIT).unwrap();
    session.request_stop();
    // No pending audio and no live socket, even with the capture thread held.
    match ws.get_mut().read(&mut [0]) {
        Ok(0) => {}
        Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
        other => panic!("worker connection survived stop or sent data: {other:?}"),
    }
    release.send(()).unwrap();
    assert!(session.close(LIMIT));
    assert_eq!((session.state(), session.error()), ("closed", None));
}
