//! Observe each receiver on this core, including calls which send nothing.
//! A gated fake recognizer cannot send its final before the negative checks.
use super::*;
use crate::common::{Setup, Ui, fake_capture::{FakeCapture, Sound, speech}, net::eventually};
use crate::controller::messages::plan::files::{TXT, SRT, TRANSLATED};
use astarot_test_fakes::asr::FakeAsr;
use astarot_translation::fake::FakeProviders;
use std::net::UdpSocket;
use std::sync::mpsc::channel;

#[path = "../../../tests/common/caption_cases.rs"]
mod cases;
use cases::{CAPTION, CASES, Case, FINAL};

fn rows(ui: &Ui, mark: usize) -> Vec<Value> {
    let lines = ui.on(mark, CAPTION);
    let first = lines.first().map(|line| &line["result"]);
    lines.iter().map(|line| {
        let mut row = line["result"].clone();
        assert_eq!(line["status"], 200);
        assert_eq!(row["namespace"], first.unwrap()["namespace"]);
        assert_eq!(row["generation"], first.unwrap()["generation"]);
        assert!(row["namespace"].is_string() && row["generation"].is_u64());
        row["namespace"] = json!("test");
        row["generation"] = json!(1);
        row.as_object_mut().unwrap().retain(|key, _| matches!(key.as_str(),
            "source" | "state" | "text" | "generation" | "namespace" | "item_id" | "reason" | "outcome"));
        row
    }).collect()
}

fn logged(ui: &Ui) -> usize {
    ui.flush_log();
    let process = std::fs::read_to_string(ui.dir.join("logs/process.log")).unwrap();
    process.matches("こん").count()
}

// The real child process has its own integration test. Here the transport is
// the same loopback fake for every row. Give delivery the stricter caption-only
// session handle after checking the same grant, without starting a subprocess.
fn captions_only(core: &Arc<Core>, asr: &FakeAsr, capture: &FakeCapture) -> (Session, Delivery) {
    assert!(core.set_caption_permission(&core.caption_permission(), true));
    let generation = {
        let mut state = core.realtime().state();
        assert!(state.external(core.config().environment(), Source::Mic).unwrap());
        state.requested[0] = true;
        advance(&mut state, 0)
    };
    let options = Options {
        base_url: asr.base(),
        model: speechcpp::Model {
            id: "haas-ja".into(), languages: vec!["ja".into()], accepts_language: true,
            detects_language: false, options: Vec::new(),
        },
        language: "ja".into(), vocabulary: Vec::new(), silence_duration_ms: None,
        vad_threshold_percent: None, diarizes: false, limits: Default::default(), diagnostics: None,
    };
    let endpoint = Endpoint { cookie: 1, serial: 1, name: "alsa.mic".into(), media_class: "Audio/Source".into() };
    let session = Session::new(Source::Mic, options, endpoint, Arc::new((**capture).clone()));
    let view = session.clone().with_caption_child(|| panic!("delivery never opens a connection"));
    let delivery = core.realtime_delivery(Source::Mic, generation, &view, false, None, String::new(), None);
    session.start().unwrap();
    delivery.start().unwrap();
    (session, delivery)
}

fn expected_calls(case: Case) -> &'static [&'static str] {
    use Case::*;
    match case {
        Send => &["admit", "reserve", "confirm_check", "user_spoke", "filter", "file_original", "txt", "srt",
            "trace", "warm", "external", "file_translation", "translated_srt", "readings", "osc",
            "websocket", "conversation_log", "history", "history_write", "latency", "settled"],
        Confirm => &["admit", "reserve", "confirm_check", "filter", "settled"],
        Quiet => &["admit", "reserve", "settled"],
        Filter => &["admit", "reserve", "confirm_check", "filter", "filtered", "settled"],
        TranslationFailure => &["admit", "reserve", "confirm_check", "user_spoke", "filter", "file_original", "txt", "srt",
            "trace", "warm", "external", "local", "file_translation", "readings", "osc",
            "websocket", "conversation_log", "history", "latency", "settled"],
        CaptionsOnly => &["admit", "settled"],
        Listening => &["admit", "proxy_heard", "filter", "file_original", "trace", "file_translation",
            "readings", "websocket", "conversation_log", "history", "latency", "settled"],
        RouteStopped => &["admit", "reserve", "confirm_check", "user_spoke", "filter", "file_original",
            "trace", "file_translation", "readings", "osc", "websocket",
            "conversation_log", "history", "latency"],
        PluginApproved => &["admit", "reserve", "confirm_check", "user_spoke", "filter", "file_original",
            "trace", "file_translation", "readings", "plugin", "osc", "websocket",
            "conversation_log", "history", "latency", "settled"],
        PluginUnapproved => &["admit", "reserve", "confirm_check", "user_spoke", "filter", "file_original",
            "trace", "file_translation", "readings", "websocket", "conversation_log", "history", "latency", "settled"],
        Unfinished => &[],
    }
}

fn chatbox_texts(socket: &UdpSocket) -> Vec<String> {
    use astarot_adapters::osc::{OscArg, decode_packet};
    socket.set_nonblocking(true).unwrap();
    let mut texts = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        match socket.recv_from(&mut buffer) {
            Ok((size, _)) => for message in decode_packet(&buffer[..size]).unwrap() {
                if let ("/chatbox/input", Some(OscArg::String(text))) = (message.address.as_str(), message.args.first()) {
                    texts.push(text.clone());
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return texts,
            Err(err) => panic!("{err}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PreviewMode { Off, Ready, Refused }

fn check_case(case: Case, mode: PreviewMode) {
    use Case::*;
    let listening = case == Listening;
    let source = if listening { Source::Speaker } else { Source::Mic };
    let asr = FakeAsr::start();
    let (release, gate) = channel();
    *asr.behaviour.text.lock().unwrap() = FINAL.to_owned();
    *asr.behaviour.realtime_final_gate.lock().unwrap() = Some(gate);
    asr.behaviour.realtime_hears_sound.store(true, Ordering::SeqCst);
    asr.behaviour.realtime_places.store(true, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    capture.set_format(source, 16000, 1);
    let chatbox = UdpSocket::bind(("127.0.0.2", 0)).unwrap();
    let providers = FakeProviders::start();
    let key = format!("{}:fx", "d".repeat(36));
    providers.key("/deepl-free", &key);
    let saved = json!({
        "AUTH_KEYS": {"DeepL_API": key},
        "OSC_IP_ADDRESS": "127.0.0.2", "OSC_PORT": chatbox.local_addr().unwrap().port(),
        // The user has turned sending to the chatbox on.
        "SEND_MESSAGE_TO_VRC": true,
        "MIC_CONFIRM_BEFORE_SEND": matches!(case, Confirm | Filter | Quiet),
        "MIC_WORD_FILTER": if case == Filter { vec!["ちは"] } else { vec![] },
        "ENABLE_CLIPBOARD": true, "LOGGER_FEATURE": true,
        "OVERLAY_LARGE_LOG": false, "OVERLAY_SMALL_LOG": true,
        "CONVERT_MESSAGE_TO_HIRAGANA": true, "CONVERT_MESSAGE_TO_ROMAJI": true,
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] }
        }
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Linux, ..Setup::default() };
    setup.services.ops.telemetry_forced_off = Arc::new(|| true);
    setup.services.transcription.capture = capture.factory();
    setup.services.transcription.caption_plan = case == RouteStopped;
    let copied = Arc::new(Mutex::new(Vec::new()));
    let copies = copied.clone();
    setup.services.messages.clipboard = Arc::new(move |text| {
        copies.lock().unwrap().push(text.to_owned());
        true
    });
    setup.services.translation.endpoints = astarot_translation::providers::Endpoints::all_at(&providers.url());
    setup.services.translation.local = Arc::new(|_| Arc::new(crate::controller::translation::NoLocalTranslation));
    let ui = Ui::with(setup);
    ui.ready();
    let core = ui.backend.core();
    let speech_calls = Arc::new(Mutex::new(Vec::new()));
    let spoken = speech_calls.clone();
    let small = Arc::new(Mutex::new(Vec::new()));
    let shown = small.clone();
    core.set_message_hooks(Some(Arc::new(move |event| {
        shown.lock().unwrap().push((event.log, event.message.clone()));
        Ok(())
    })), Some(Arc::new(move |event| {
        spoken.lock().unwrap().push((event.stage, event.message.clone()));
        Ok(())
    })));
    if matches!(case, Send | TranslationFailure) {
        let mut engines = ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("DeepL_API");
        ui.ok("/set/data/selected_translation_engines", Some(engines));

        let mut project = core.default_project().duplicate("Captions".into());
        project.graph.nodes.iter_mut().find(|node| node.id == "out.chatbox").unwrap().confirm_consent();
        project.set_route_enabled("mic_chatbox", true).unwrap();
        for format in [TXT, SRT, TRANSLATED] { project.set_file_output_enabled(0, format, true).unwrap(); }
        let project = core.save_project(project).unwrap();
        assert!(core.select_project(project.clone(), core.revoke_delivery()));
        assert_eq!(ui.ok("/set/enable/translation", None), true);
        if case == TranslationFailure { providers.fail("/deepl-free", 403); }
        core.start_files(&project, &ui.dir, core.delivery_epoch()).unwrap();
    }
    if matches!(case, PluginApproved | PluginUnapproved) {
        let mut p = core.default_project().duplicate("Mic plugin".into());
        p.graph = Default::default();
        let mic = p.graph.add_node("core.mic", [0, 0]).unwrap();
        let asr = p.graph.add_node("core.asr", [200, 0]).unwrap();
        let plugin = p.graph.add_node("core.plugin", [400, 0]).unwrap();
        let sink = p.graph.add_node("core.chatbox", [600, 0]).unwrap();
        p.graph.connect_ports(&mic, "audio", &asr, "audio").unwrap();
        p.graph.connect_ports(&asr, "text", &plugin, "text").unwrap();
        p.graph.connect_ports(&plugin, "text", &sink, "text").unwrap();
        p.graph.nodes.iter_mut().find(|n| n.id == sink).unwrap().confirm_consent();
        p.graph.set_node_enabled(&sink, true).unwrap();
        core.install_plugin(None, None).unwrap().bind(&mut p, &plugin).unwrap();
        let mut p = core.save_project(p).unwrap();
        let grant = core.plugin_proposal(&p, &plugin).unwrap();
        if case == PluginApproved {
            core.approve_plugin(&mut p, &grant).unwrap();
            p = core.save_project(p).unwrap();
        }
        assert!(core.select_project(p, core.revoke_delivery()));
    }
    let endpoint = if listening { "/set/enable/transcription_receive" } else { "/set/enable/transcription_send" };
    let mut stream_release = None;
    let child = if mode != PreviewMode::Off {
        let other = FakeAsr::start();
        *other.behaviour.text.lock().unwrap() = "こん別文".into();
        other.behaviour.realtime_hears_sound.store(true, Ordering::SeqCst);
        let (tx, rx) = channel();
        *other.behaviour.realtime_final_gate.lock().unwrap() = Some(rx);
        if mode == PreviewMode::Ready { stream_release = Some(tx); }
        let generation = {
            let mut state = core.realtime().state();
            state.requested[0] = true;
            advance(&mut state, 0)
        };
        let options = Options {
            base_url: asr.base(),
            model: speechcpp::Model {
                id: "Haas-ja-v1.5".into(), languages: vec!["ja".into()], accepts_language: true,
                detects_language: false, options: Vec::new(),
            },
            language: "ja".into(), vocabulary: Vec::new(), silence_duration_ms: None,
            vad_threshold_percent: None, diarizes: false, limits: Default::default(), diagnostics: None,
        };
        let endpoint = Endpoint { cookie: 1, serial: 1, name: "alsa.mic".into(), media_class: "Audio/Source".into() };
        let session = Session::new(Source::Mic, options, endpoint, Arc::new((*capture).clone()));
        let delivery = core.realtime_delivery(Source::Mic, generation, &session, false, None, String::new(), None);
        let (started, attempted) = channel();
        let session = session.with_preview(&delivery, move |_| {
            started.send(()).unwrap();
            if mode == PreviewMode::Refused {
                return Err("preview_insufficient_memory");
            }
            Ok((other.base(), Box::new(())))
        });
        session.start().unwrap();
        delivery.start().unwrap();
        eventually("preview attempted", || attempted.try_recv().is_ok());
        if mode == PreviewMode::Ready {
            eventually("second socket configured", || session.preview_active());
        }
        Some((session, delivery))
    } else if case == CaptionsOnly {
        Some(captions_only(core, &asr, &capture))
    } else {
        assert_eq!(ui.ok(endpoint, None), true);
        None
    };
    eventually("fake capture", || capture.running(source) == 1);
    if case == RouteStopped {
        assert!(core.stop_planned_mic_captions());
    }
    assert_eq!(logged(&ui), 0);
    let mark = ui.lines().len();
    core.messages.receivers.lock().unwrap().clear();
    let sound = if case == Quiet { Sound { level: 600, duration: Duration::from_millis(650) } } else { speech(650) };
    capture.hear(source, &[Sound { level: 0, duration: Duration::from_millis(100) }, sound]);
    eventually("both previews consumed", || core.messages.receivers.lock().unwrap().iter().filter(|s| **s == "display_done").count() == 2);
    let mut previews = case.previews();
    if let Some(tx) = stream_release {
        eventually("both independent previews visible", || ui.on(mark, CAPTION).len() == 2);
        assert!(ui.on(mark, CAPTION).iter().all(|line| line["result"]["streaming"] == true));
        assert_eq!(rows(&ui, mark), previews);
        tx.send(()).unwrap();
        eventually("preview completion only retires the row", || ui.on(mark, CAPTION).len() == 3);
        let mut discarded = previews[0].clone();
        discarded["state"] = json!("discarded");
        discarded["text"] = json!("");
        previews.push(discarded);
    }
    assert_eq!(rows(&ui, mark), previews, "{case:?}");
    let before = std::mem::take(&mut *core.messages.receivers.lock().unwrap());
    let expected = if listening || matches!(case, RouteStopped | CaptionsOnly) {
        vec!["display_done", "display_done"]
    } else {
        vec!["user_spoke", "display_done", "user_spoke", "display_done"]
    };
    assert_eq!(before, expected, "{case:?}");
    assert!(small.lock().unwrap().is_empty());
    assert!(copied.lock().unwrap().is_empty());
    assert!(speech_calls.lock().unwrap().is_empty());
    assert!(chatbox_texts(&chatbox).is_empty());
    assert!(ui.on(mark, "/run/word_filter").is_empty());
    assert!(ui.on(mark, "/run/talk_ai_proxy_transcript").is_empty());
    assert!(ui.on(mark, "/run/transcription_send_mic_message").is_empty());
    assert_eq!(logged(&ui), 0, "{case:?}");
    if case == Unfinished {
        ui.ok("/set/disable/transcription_send", None);
        drop(release);
        assert_eq!(*core.messages.receivers.lock().unwrap(), expected_calls(case));
        assert!(chatbox_texts(&chatbox).is_empty());
        assert!(copied.lock().unwrap().is_empty());
        assert!(speech_calls.lock().unwrap().is_empty());
        assert_eq!(logged(&ui), 0);
        ui.stop();
        return;
    }
    release.send(()).unwrap();
    eventually("settled final", || core.messages.receivers.lock().unwrap().contains(if case == RouteStopped { &"latency" } else { &"settled" }));
    assert_eq!(rows(&ui, mark), previews.into_iter().chain(case.finals()).collect::<Vec<_>>(), "{case:?}");
    use crate::controller::messages::{OverlayLog, SpeechStage};
    if listening {
        eventually("small log", || !small.lock().unwrap().is_empty());
        assert_eq!(*small.lock().unwrap(), [(OverlayLog::Small, Some(FINAL.to_owned()))]);
    } else {
        assert!(small.lock().unwrap().is_empty());
    }
    let mic_sent = matches!(case, Send | TranslationFailure | RouteStopped | PluginApproved);
    let mic_processed = mic_sent || case == PluginUnapproved;
    let expected_speech = if mic_processed {
        vec![(SpeechStage::Original, FINAL.to_owned()), (SpeechStage::Translated, FINAL.to_owned())]
    } else { vec![] };
    assert_eq!(*speech_calls.lock().unwrap(), expected_speech, "{case:?}");
    let copies = copied.lock().unwrap().clone();
    assert_eq!(copies.len(), usize::from(mic_processed));
    assert!(copies.iter().all(|text| text.contains(FINAL) && !text.contains('…')));
    assert!(ui.on(mark, "/run/transcription_send_mic_message").is_empty());
    assert_eq!(ui.on(mark, "/run/word_filter").len(), usize::from(case == Filter));
    assert!(ui.on(mark, "/run/talk_ai_proxy_transcript").is_empty());
    let calls = core.messages.receivers.lock().unwrap().clone();
    assert_eq!(calls, expected_calls(case), "{case:?}");
    let sent = chatbox_texts(&chatbox);
    assert_eq!(sent.len(), usize::from(mic_sent), "{case:?}");
    assert!(sent.iter().all(|line| line.contains(FINAL) && !line.contains('…')), "{case:?}");
    if case == PluginApproved {
        assert!(sent[0].starts_with("[ASTAROT] "), "{sent:?}");
    }
    if let Some((session, delivery)) = child {
        assert!(delivery.close(Duration::from_secs(3)));
        assert!(session.close(Duration::from_secs(3)));
    }
    assert_eq!(logged(&ui), 0, "{case:?}");
    ui.stop();
}

#[test]
fn previews_reach_only_display_and_textless_interruption() {
    for &case in CASES {
        check_case(case, PreviewMode::Off);
    }
}

#[test]
fn independent_previews_and_their_completion_reach_no_message_receiver() {
    for case in [Case::Send, Case::PluginApproved] {
        check_case(case, PreviewMode::Ready);
    }
}


#[test]
fn refused_preview_keeps_ordinary_partials_and_final() {
    check_case(Case::Send, PreviewMode::Refused);
}
