//! Realtime recognition session (`realtime/session.rs`): capture opening, streaming audio to
//! speech.cpp over WebSocket, vocabulary correction and echo suppression, utterance placement,
//! diarization, server faults, timeouts, mailbox overflow, and capture failures against the shared
//! `FakeCapture` and `FakeAsr` stand-ins.

mod common;

use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use astarot_test_fakes::asr::{FakeAsr, RealtimeFault};
use astarot_test_fakes::transcription_capture::{FakeCapture, speech};
use astarot_transcription::capture::{Code as CaptureCode, Source};
use astarot_transcription::realtime::session::MuteBoundary;
use astarot_transcription::realtime::{Code, Limits, Session};
use common::{diagnostics, endpoint, eventually_or, eventually_within, session_options};
use serde_json::{Value, json};
use tungstenite::Message;

fn wait_ready(session: &Session) {
    eventually_or(
        "session ready",
        || session.state() == "ready",
        || format!("state={} error={:?}", session.state(), session.error()),
    );
}

fn wait_failed(session: &Session, limit: Duration) -> Code {
    eventually_within(
        "session failed",
        limit,
        || session.state() == "failed",
        || format!("state={} error={:?}", session.state(), session.error()),
    );
    session.error().expect("failed session must carry an error code")
}

#[test]
fn mic_session_streams_audio_corrects_vocabulary_places_levels_and_records_diagnostics() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "ねこが鳴く".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    asr.behaviour.realtime_places.store(true, Ordering::SeqCst);

    let capture = FakeCapture::new();
    // At 16 kHz the fake's alternating tone survives 16 kHz -> 48 kHz -> 24 kHz resampling.
    capture.set_format(Source::Mic, 16000, 1);
    capture.hear(Source::Mic, &[speech(600)]);

    let (diag, log) = diagnostics();
    let mut options = session_options(&asr.base());
    options.vocabulary = vec!["猫=ねこ".into()];
    options.silence_duration_ms = Some(300);
    options.vad_threshold_percent = Some(60);
    options.diarizes = true; // Ordinary Mic input does not request diarization.
    options.diagnostics = Some(diag.clone());

    let session = Session::new(
        Source::Mic,
        options,
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture.clone()),
    );
    assert_eq!(session.source(), Source::Mic);
    assert!(session.diagnostics().is_some());
    session.start().unwrap();
    wait_ready(&session);

    let ns = session.namespace().expect("ready session has namespace");
    assert!(session.is_current(&ns));
    assert!(!session.is_current("other-namespace"));

    // Wait for loud audio blocks to reach the server, then trigger exactly one utterance so
    // `realtime_final=1` in diagnostics is deterministic.
    eventually_or(
        "audio blocks appended",
        || asr.appends.load(Ordering::SeqCst) >= 8,
        || format!("appends={}", asr.appends.load(Ordering::SeqCst)),
    );
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);

    // Collect partial and final updates.
    let mut updates = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(update) = session.pop_update(Duration::from_millis(100)) {
            let is_final = update.is_final;
            updates.push(update);
            if is_final {
                break;
            }
        }
    }
    let final_update = updates.iter().find(|u| u.is_final).expect("final update must arrive");
    assert_eq!(final_update.source, "mic");
    assert_eq!(final_update.namespace, ns);
    assert_eq!(final_update.text, "猫が鳴く", "dictionary correction applies to final");
    assert!(
        final_update.levels.iter().any(|&lvl| lvl >= 300),
        "placed utterance should carry loud block levels: {:?}",
        final_update.levels
    );
    assert!(final_update.received.is_some());

    // Check health snapshot while running.
    let health = session.health();
    assert_eq!(health["source"], "mic");
    assert_eq!(health["state"], "ready");
    assert_eq!(health["namespace"], ns);
    assert_eq!(health["error_code"], Value::Null);
    assert_eq!(health["capture_waiting"], false);
    assert!(health["level"].as_u64().is_some());

    // Verify server received configured turn_detection and no diarization for Mic.
    let turns = asr.turn_detection.lock().unwrap().clone();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["silence_duration_ms"], 300);
    assert_eq!(turns[0]["prefix_padding_ms"], 150);
    assert_eq!(turns[0]["threshold"], 0.6);
    assert_eq!(asr.diarization.lock().unwrap()[0], Value::Null);

    assert!(session.close(Duration::from_secs(2)));
    assert_eq!(session.state(), "closed");
    assert_eq!(session.error(), None);
    assert!(!session.is_current(&ns));
    assert!(session.pop_update(Duration::from_millis(20)).is_none());

    diag.flush(Some("mic"), "stop");
    let lines = log.lock().unwrap().clone();
    assert!(
        lines.iter().any(|l| l.contains("[utterance-summary][mic]") && l.contains("realtime_final=1")),
        "expected realtime final diagnostic summary, got {lines:?}"
    );
}

#[test]
fn speaker_session_enables_diarization_carries_speakers_and_tolerates_silence_stall() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "speaker line".into();
    *asr.behaviour.speakers.lock().unwrap() = json!([{ "speaker": "A", "start_ms": 0, "end_ms": 900 }]);
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);

    let capture = FakeCapture::new();
    capture.set_format(Source::Speaker, 48000, 2);
    capture.hear(Source::Speaker, &[speech(300)]);

    let mut options = session_options(&asr.base());
    options.diarizes = true;
    let session = Session::new(
        Source::Speaker,
        options,
        endpoint("alsa.out", "Audio/Sink"),
        Arc::new(capture.clone()),
    );
    session.start().unwrap();
    wait_ready(&session);
    eventually_or(
        "speaker audio appended",
        || asr.appends.load(Ordering::SeqCst) >= 4,
        || format!("appends={}", asr.appends.load(Ordering::SeqCst)),
    );
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);

    let mut final_update = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(u) = session.pop_update(Duration::from_millis(100))
            && u.is_final
        {
            final_update = Some(u);
            break;
        }
    }
    let final_update = final_update.expect("speaker final should arrive");
    assert_eq!(final_update.source, "speaker");
    assert_eq!(final_update.text, "speaker line");
    assert_eq!(final_update.speakers, vec!["A".to_string()]);
    assert_eq!(asr.diarization.lock().unwrap()[0], json!({}));

    // With `realtime_after == 0`, no second utterance is emitted so `pop_update` times out cleanly.
    assert!(session.pop_update(Duration::from_millis(40)).is_none());

    assert!(session.close(Duration::from_secs(2)));
    assert_eq!(session.state(), "closed");
}

#[test]
fn vocabulary_echo_drops_partial_and_clears_final_with_empty_final_diagnostic() {
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    asr.behaviour.realtime_reads_prompt.store(true, Ordering::SeqCst);

    let capture = FakeCapture::new();
    capture.hear(Source::Mic, &[speech(300)]);

    let (diag, log) = diagnostics();
    let mut options = session_options(&asr.base());
    // Model must advertise `prompt` so `request_options` sends the vocabulary hint as `prompt`.
    options.model.options = vec!["prompt".into(), "language".into()];
    options.vocabulary = vec![
        "ASTAROT".into(),
        "VRChat".into(),
        "Loray".into(),
        "Ayperos".into(),
        "Segal".into(),
        "PipeWire".into(),
        "WASAPI".into(),
        "OpenVR".into(),
    ];
    options.diagnostics = Some(diag.clone());

    let session = Session::new(
        Source::Mic,
        options,
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture),
    );
    session.start().unwrap();
    wait_ready(&session);
    eventually_or(
        "audio appended before single echo utterance",
        || asr.appends.load(Ordering::SeqCst) >= 4,
        || format!("appends={}", asr.appends.load(Ordering::SeqCst)),
    );
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);

    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(u) = session.pop_update(Duration::from_millis(100)) {
            let is_final = u.is_final;
            seen.push(u);
            if is_final {
                break;
            }
        }
    }
    // Partial echoing the vocabulary must be suppressed; final arrives with cleared text.
    assert!(seen.iter().all(|u| u.is_final), "echoing partial must not be emitted: {seen:?}");
    let final_u = seen.first().expect("cleared final must arrive");
    assert_eq!(final_u.text, "");

    assert!(session.close(Duration::from_secs(2)));
    diag.flush(Some("mic"), "stop");
    let lines = log.lock().unwrap().clone();
    assert!(
        lines.iter().any(|l| l.contains("[utterance-summary][mic]") && l.contains("realtime_empty_final=1")),
        "expected empty final diagnostic summary: {lines:?}"
    );
}

#[test]
fn open_capture_maps_refusal_codes_holds_while_opening_and_handles_runtime_error() {
    let asr = FakeAsr::start();

    for (capture_code, expected) in [
        (CaptureCode::AsrCaptureStartTimeout, Code::AsrCaptureStartTimeout),
        (CaptureCode::AsrCaptureStreamCreateFailed, Code::AsrCaptureStreamCreateFailed),
        (CaptureCode::AsrCaptureEndpointMissing, Code::RealtimeCaptureFailed),
    ] {
        let capture = FakeCapture::new();
        capture.refuse_with("alsa.mic", capture_code);
        let session = Session::new(
            Source::Mic,
            session_options(&asr.base()),
            endpoint("alsa.mic", "Audio/Source"),
            Arc::new(capture),
        );
        session.start().unwrap();
        assert_eq!(wait_failed(&session, Duration::from_secs(5)), expected);
        assert!(session.close(Duration::from_secs(2)));
    }

    // Hold open, then release, then inject a runtime capture error.
    let capture = FakeCapture::new();
    capture.hold("alsa.mic");
    let session = Session::new(
        Source::Mic,
        session_options(&asr.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture.clone()),
    );
    session.start().unwrap();
    eventually_or(
        "websocket handshake completed while capture open is held",
        || asr.requested("GET /v1/realtime") >= 4,
        || format!("requests={:?}", *asr.requests.lock().unwrap()),
    );
    assert_eq!(session.state(), "starting");
    capture.let_go("alsa.mic");
    wait_ready(&session);

    capture.break_device(Source::Mic);
    // Must fail promptly from `on_error`, well before the 2s STALL_TIMEOUT.
    assert_eq!(wait_failed(&session, Duration::from_millis(700)), Code::RealtimeCaptureFailed);
    assert!(session.close(Duration::from_secs(2)));

    // Stopping while capture open is held ends the session as closed without going ready.
    let held_capture = FakeCapture::new();
    held_capture.hold("alsa.mic");
    let session_held = Session::new(
        Source::Mic,
        session_options(&asr.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(held_capture.clone()),
    );
    session_held.start().unwrap();
    eventually_or(
        "held session connected",
        || asr.requested("GET /v1/realtime") >= 5,
        || format!("requests={:?}", *asr.requests.lock().unwrap()),
    );
    session_held.request_stop();
    held_capture.let_go("alsa.mic");
    assert!(session_held.close(Duration::from_secs(2)));
    assert_eq!(session_held.state(), "closed");
    assert_eq!(session_held.error(), None);
}

/// The screens tell one wait for the microphone from the next by the namespace.
#[test]
fn a_microphone_opened_again_after_an_unmute_waits_under_a_new_namespace() {
    let asr = FakeAsr::start();
    let capture = FakeCapture::new();
    let boundary = Arc::<MuteBoundary>::default();
    let session = Session::with_boundary(
        Source::Mic,
        session_options(&asr.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture.clone()),
        Arc::clone(&boundary),
        |_| {},
    );
    session.start().unwrap();
    wait_ready(&session);
    let first = session.health();

    capture.hold("alsa.mic");
    boundary.advance();
    boundary.advance();
    eventually_or("the second open waits", || session.health()["capture_waiting"] == true, || session.health().to_string());
    let second = session.health();
    assert_eq!(second["state"], "ready");
    assert_ne!(second["namespace"], first["namespace"]);

    capture.let_go("alsa.mic");
    eventually_or("the wait ends", || session.health()["capture_waiting"] == false, || session.health().to_string());
    assert!(session.close(Duration::from_secs(2)));
}

#[test]
fn stale_capture_and_unreleasable_capture_fail_with_expected_codes() {
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);

    // Capture reporting audio older than `Limits::audio_age` (250 ms) triggers `invalid_capture`. A Linux
    // capture tells the refusal back as its own failure, which must not hide why it was refused.
    for tells in [false, true] {
        let stale_capture = FakeCapture::new();
        stale_capture.tell_refusals(Source::Mic, tells);
        stale_capture.set_captured_ago(Source::Mic, Some(Duration::from_millis(400)));
        let session = Session::new(
            Source::Mic,
            session_options(&asr.base()),
            endpoint("alsa.mic", "Audio/Source"),
            Arc::new(stale_capture),
        );
        session.start().unwrap();
        assert_eq!(wait_failed(&session, Duration::from_secs(5)), Code::RealtimeAudioLate, "tells its refusals: {tells}");
        assert!(session.close(Duration::from_secs(2)));
    }

    // Server drops connection while `capture.stop()` returns false -> `RealtimeCaptureStopFailed`.
    let asr_drop = FakeAsr::start();
    *asr_drop.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::Drop;
    let stuck_capture = FakeCapture::new();
    stuck_capture.fail_stop(Source::Mic, true);
    let session2 = Session::new(
        Source::Mic,
        session_options(&asr_drop.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(stuck_capture),
    );
    session2.start().unwrap();
    assert_eq!(wait_failed(&session2, Duration::from_secs(5)), Code::RealtimeCaptureStopFailed);
    assert!(session2.close(Duration::from_secs(2)));
}

#[test]
fn server_faults_and_utterance_timeouts_fail_with_expected_codes() {
    // 1. OtherModel: check_config rejects before opening capture.
    let asr = FakeAsr::start();
    *asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::OtherModel;
    let capture = FakeCapture::new();
    let session = Session::new(
        Source::Mic,
        session_options(&asr.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture.clone()),
    );
    session.start().unwrap();
    assert_eq!(wait_failed(&session, Duration::from_secs(5)), Code::RealtimeSessionFailed);
    assert!(capture.opened().is_empty(), "capture must not open if session.updated is rejected");

    // 2. Drop and Oversized after audio arrives -> RealtimeSessionFailed.
    for fault in [RealtimeFault::Drop, RealtimeFault::Oversized] {
        let asr = FakeAsr::start();
        *asr.behaviour.realtime_fault.lock().unwrap() = fault;
        let capture = FakeCapture::new();
        let session = Session::new(
            Source::Mic,
            session_options(&asr.base()),
            endpoint("alsa.mic", "Audio/Source"),
            Arc::new(capture),
        );
        session.start().unwrap();
        assert_eq!(wait_failed(&session, Duration::from_secs(5)), Code::RealtimeSessionFailed);
        assert!(session.close(Duration::from_secs(2)));
    }

    // 3. NeverFinish(0): first utterance times out at `Limits::first_result`.
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(3, Ordering::SeqCst);
    *asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(0);
    let mut options = session_options(&asr.base());
    options.limits = Limits {
        setup: Duration::from_secs(2),
        first_result: Duration::from_millis(120),
        pending: Duration::from_secs(5),
        ..Limits::default()
    };
    let session = Session::new(
        Source::Mic,
        options,
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(FakeCapture::new()),
    );
    session.start().unwrap();
    assert_eq!(wait_failed(&session, Duration::from_secs(5)), Code::RealtimeAsrTimeout);

    // 4. NeverFinish(1): first utterance succeeds, second times out at `Limits::pending` (1 s),
    // well below `Limits::first_result` (10 s) while giving loaded CI runners ample margin to read
    // the first final before the second times out.
    let asr2 = FakeAsr::start();
    asr2.behaviour.realtime_after.store(3, Ordering::SeqCst);
    *asr2.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(1);
    let mut options2 = session_options(&asr2.base());
    options2.limits = Limits {
        setup: Duration::from_secs(2),
        first_result: Duration::from_secs(10),
        pending: Duration::from_secs(1),
        ..Limits::default()
    };
    let session2 = Session::new(
        Source::Mic,
        options2,
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(FakeCapture::new()),
    );
    session2.start().unwrap();
    let first = eventually_find_final(&session2);
    assert_eq!(first, "こんにちは");
    assert_eq!(wait_failed(&session2, Duration::from_secs(4)), Code::RealtimeAsrTimeout);
}

fn eventually_find_final(session: &Session) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(u) = session.pop_update(Duration::from_millis(50))
            && u.is_final
        {
            return u.text;
        }
    }
    panic!("expected final update before timeout; state={} error={:?}", session.state(), session.error());
}

#[test]
fn mailbox_overflow_fails_with_realtime_updates_overflow() {
    let asr = FakeAsr::start();
    // Emit partial + final on every single audio block (2 updates per 20 ms) without draining.
    asr.behaviour.realtime_after.store(1, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = Session::new(
        Source::Mic,
        session_options(&asr.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture),
    );
    session.start().unwrap();
    assert_eq!(wait_failed(&session, Duration::from_secs(5)), Code::RealtimeUpdatesOverflow);
    assert!(session.close(Duration::from_secs(2)));
}

#[test]
fn mid_stream_session_updated_rejection_fails_session() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let Ok(mut ws) = tungstenite::accept(stream) else { return };
        let _ = ws.send(Message::text(json!({ "event_id": "e1", "type": "session.created" }).to_string()));
        let mut rejected_sent = false;
        while let Ok(Message::Text(text)) = ws.read() {
            let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
            match v["type"].as_str() {
                Some("session.update") => {
                    let mut sess = v["session"].clone();
                    sess["audio"]["input"]["diarization"] = Value::Null;
                    let _ = ws.send(Message::text(
                        json!({ "event_id": "e2", "type": "session.updated", "session": sess }).to_string(),
                    ));
                }
                Some("input_audio_buffer.append") if !rejected_sent => {
                    rejected_sent = true;
                    let bad = json!({
                        "event_id": "e3",
                        "type": "session.updated",
                        "session": {
                            "type": "transcription",
                            "audio": { "input": { "transcription": { "model": "wrong" } } }
                        }
                    });
                    let _ = ws.send(Message::text(bad.to_string()));
                }
                _ => {}
            }
        }
    });

    let session = Session::new(
        Source::Mic,
        session_options(&base),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(FakeCapture::new()),
    );
    session.start().unwrap();
    assert_eq!(wait_failed(&session, Duration::from_secs(5)), Code::RealtimeSessionFailed);
    assert!(session.close(Duration::from_secs(2)));
}

#[test]
fn microphone_that_stalls_after_delivering_audio_fails_with_capture_failed() {
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = Session::new(
        Source::Mic,
        session_options(&asr.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture.clone()),
    );
    session.start().unwrap();
    wait_ready(&session);
    eventually_or(
        "first audio appended",
        || asr.appends.load(Ordering::SeqCst) >= 2,
        || format!("appends={}", asr.appends.load(Ordering::SeqCst)),
    );
    capture.stall(Source::Mic, true);
    assert_eq!(wait_failed(&session, Duration::from_secs(5)), Code::RealtimeCaptureFailed);
    assert!(session.close(Duration::from_secs(2)));
}

#[test]
fn microphone_that_never_delivers_audio_fails_with_start_timeout() {
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.stall(Source::Mic, true);
    let session = Session::new(
        Source::Mic,
        session_options(&asr.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture),
    );
    session.start().unwrap();
    wait_ready(&session);
    assert_eq!(wait_failed(&session, Duration::from_secs(8)), Code::AsrCaptureStartTimeout);
    assert!(session.close(Duration::from_secs(2)));
}

#[test]
fn verified_mic_binds_the_vad_audio_and_single_speaker_to_one_final() {
    use astarot_transcription::realtime::session::Verification;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Probe(Mutex<Option<(String, String, usize, bool)>>);
    impl Verification for Probe {
        fn start(&self, namespace: &str, item: &str, audio: Vec<i16>) {
            assert!(audio.iter().any(|v| *v != 0));
            *self.0.lock().unwrap() = Some((namespace.into(), item.into(), audio.len(), false));
        }
        fn single_speaker(&self, namespace: &str, item: &str) {
            let mut state = self.0.lock().unwrap();
            let (ns, id, _, alone) = state.as_mut().unwrap();
            assert_eq!((ns.as_str(), id.as_str()), (namespace, item));
            *alone = true;
        }
        fn matches(&self, namespace: &str, item: &str, _: &str) -> bool {
            self.0.lock().unwrap().as_ref().is_some_and(|(ns, id, len, alone)| {
                ns == namespace && id == item && (48000..=105 * 480).contains(len) && *alone
            })
        }
    }

    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "test".into();
    *asr.behaviour.speakers.lock().unwrap() = json!([{"speaker":"A","start_ms":0,"end_ms":2100}]);
    asr.behaviour.realtime_after.store(105, Ordering::SeqCst);
    asr.behaviour.realtime_places.store(true, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 16000, 1);
    capture.hear(Source::Mic, &[speech(2400)]);
    let mut options = session_options(&asr.base());
    options.diarizes = true;
    let session = Session::new(Source::Mic, options, endpoint("alsa.mic", "Audio/Source"), Arc::new(capture))
        .with_verification(Arc::new(Probe::default()));
    session.start().unwrap();
    wait_ready(&session);
    let deadline = Instant::now() + Duration::from_secs(6);
    let row = loop {
        assert!(Instant::now() < deadline, "no final from the fake server");
        if let Some(update) = session.pop_update(Duration::from_millis(100)) && update.is_final { break update; }
    };
    assert!(row.speakers.is_empty());
    assert_eq!(asr.diarization.lock().unwrap()[0], json!({}));
    assert!(session.verified(&row.namespace, &row.item_id, &row.text));
    assert!(!session.verified("other", &row.item_id, &row.text));
    assert!(session.close(Duration::from_secs(2)));
}
