//! Diagnostic cause logging for recorder capture failures.
//!
//! Kept in its own integration test binary so the process-wide `astarot_error_codes` sink is
//! owned by one test at a time (#1796).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astarot_audio_routing::graph::Endpoint;
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::{Code as RouteCode, Error as RouteError};
use astarot_error_codes::{CauseSink, Detail, DiagnosticCause};
use astarot_transcription::capture::{
    Capture, CaptureError, CapturePlatform, Code as CaptureCode, OnAudio, OnError, Source, Target,
};
use astarot_transcription::recorder::{Event, Failure, Recorder, Settings};

#[derive(Default)]
struct SinkLines {
    lines: Mutex<Vec<String>>,
    order: Mutex<Vec<&'static str>>,
    arrived: std::sync::Condvar,
}

impl SinkLines {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.lock().unwrap())
    }

    fn record_step(&self, step: &'static str) {
        self.order.lock().unwrap().push(step);
    }

    fn take_order(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.order.lock().unwrap())
    }

    fn wait_for_lines(&self, count: usize, timeout: Duration) -> Vec<String> {
        let guard = self.lines.lock().unwrap();
        let (mut guard, _) = self.arrived.wait_timeout_while(guard, timeout, |lines| lines.len() < count).unwrap();
        std::mem::take(&mut *guard)
    }
}

impl CauseSink for SinkLines {
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
        self.order.lock().unwrap().push("cause_reported");
        self.lines.lock().unwrap().push(format!("{code}: {cause}"));
        self.arrived.notify_all();
    }
}

struct DummyCapture;
impl Capture for DummyCapture {
    fn request_stop(&self) {}
    fn stop(&mut self) -> bool {
        true
    }
}

enum OpenPlan {
    Err(CaptureError),
    Ok,
    OkThenReadError(CaptureError),
}

struct ScriptedCapture {
    plans: Mutex<VecDeque<OpenPlan>>,
}

impl ScriptedCapture {
    fn new(plans: impl IntoIterator<Item = OpenPlan>) -> Self {
        Self { plans: Mutex::new(plans.into_iter().collect()) }
    }
}

impl CapturePlatform for ScriptedCapture {
    fn open(
        &self,
        _source: Source,
        _target: &Target,
        _timeout: Duration,
        _on_audio: OnAudio,
        mut on_error: OnError,
    ) -> Result<Box<dyn Capture>, CaptureError> {
        match self.plans.lock().unwrap().pop_front() {
            Some(OpenPlan::Err(err)) => Err(err),
            Some(OpenPlan::Ok) => Ok(Box::new(DummyCapture)),
            Some(OpenPlan::OkThenReadError(err)) => {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(10));
                    on_error(&err);
                });
                Ok(Box::new(DummyCapture))
            }
            None => Err(CaptureError::Route(RouteCode::AsrCaptureFailed.into())),
        }
    }

    fn endpoints(&self, _source: Source) -> Result<Vec<(Endpoint, String)>, CaptureError> {
        Ok(Vec::new())
    }

    fn default_endpoint(&self, _source: Source) -> Result<Endpoint, CaptureError> {
        Err(CaptureCode::RealtimeDefaultEndpointMissing.into())
    }
}

fn device(name: &str, endpoint_id: &str) -> Device {
    Device {
        name: name.to_owned(),
        endpoint_id: Some(endpoint_id.to_owned()),
        ..Device::default()
    }
}

fn settings() -> Settings {
    Settings {
        threshold: 300.0,
        automatic_threshold: false,
        record_timeout: 1.0,
        phrase_timeout: 1.0,
        max_phrases: 5,
        vad: None,
        diagnostics: None,
    }
}

#[test]
fn recorder_open_and_read_failures_report_wasapi_hresult_causes() {
    let lines = Arc::new(SinkLines::default());
    astarot_error_codes::set_cause_sink(Arc::clone(&lines) as Arc<dyn CauseSink>);
    let noop_events: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(|_| {});

    // 1. E_ACCESSDENIED (0x80070005) on all candidates -> deduplicated single HRESULT entry.
    let e_accessdenied: i32 = -2147024891;
    let access_denied = RouteError::caused(
        RouteCode::AsrCaptureStreamCreateFailed,
        DiagnosticCause::new("audio_routing.wasapi_capture", "initialize_failed").with(Detail::OsError(e_accessdenied)),
    );
    let platform = ScriptedCapture::new([
        OpenPlan::Err(CaptureError::Route(access_denied.clone())),
        OpenPlan::Err(CaptureError::Route(access_denied.clone())),
    ]);
    let candidates = [device("Mic A", "{a}"), device("Mic B", "{b}")];
    let err = Recorder::start(&platform, Source::Mic, &candidates, settings(), None, false, None, Arc::clone(&noop_events))
        .err()
        .expect("all candidates failed");
    assert_eq!(err.failure, Failure::OPEN);
    // Start must not synchronously write to the sink before returning to the caller.
    assert!(lines.take().is_empty());
    err.report_causes();
    assert_eq!(
        lines.take(),
        vec!["AUDIO_OPEN_ERROR: audio_routing.wasapi_capture: initialize_failed (os error -2147024891)"]
    );

    // 2. Distinct causes across candidates (missing endpoint HRESULT vs access denied HRESULT) -> both kept in order.
    let e_notfound: i32 = -2147023728;
    let not_found = RouteError::caused(
        RouteCode::AsrCaptureEndpointMissing,
        DiagnosticCause::new("audio_routing.wasapi_capture", "get_device_failed").with(Detail::OsError(e_notfound)),
    );
    let platform = ScriptedCapture::new([
        OpenPlan::Err(CaptureError::Route(not_found)),
        OpenPlan::Err(CaptureError::Route(access_denied.clone())),
    ]);
    let err = Recorder::start(&platform, Source::Mic, &candidates, settings(), None, false, None, Arc::clone(&noop_events))
        .err()
        .expect("all candidates failed");
    assert_eq!(err.failure, Failure::OPEN);
    assert!(lines.take().is_empty());
    err.report_causes();
    assert_eq!(
        lines.take(),
        vec![
            "AUDIO_OPEN_ERROR: audio_routing.wasapi_capture: get_device_failed (os error -2147023728)",
            "AUDIO_OPEN_ERROR: audio_routing.wasapi_capture: initialize_failed (os error -2147024891)",
        ]
    );

    // 3. Fallback candidate succeeds -> no AUDIO_OPEN_ERROR diagnostic line is emitted.
    let platform = ScriptedCapture::new([
        OpenPlan::Err(CaptureError::Route(access_denied)),
        OpenPlan::Ok,
    ]);
    let mut recorder = Recorder::start(&platform, Source::Mic, &candidates, settings(), None, false, None, Arc::clone(&noop_events))
        .expect("second candidate should open");
    assert!(lines.take().is_empty());
    recorder.stop();

    // 4. Plain CaptureError without OS detail records the fixed capture code name.
    let platform = ScriptedCapture::new([OpenPlan::Err(CaptureError::Own(CaptureCode::AsrCaptureEndpointMissing))]);
    let err = Recorder::start(&platform, Source::Mic, &candidates[..1], settings(), None, false, None, Arc::clone(&noop_events))
        .err()
        .expect("single candidate failed");
    assert_eq!(err.failure, Failure::OPEN);
    assert!(lines.take().is_empty());
    err.report_causes();
    assert_eq!(
        lines.take(),
        vec!["AUDIO_OPEN_ERROR: transcription.recorder.capture: asr_capture_endpoint_missing"]
    );

    // 5. Empty candidate list records no_candidates.
    let platform = ScriptedCapture::new([]);
    let err = Recorder::start(&platform, Source::Mic, &[], settings(), None, false, None, Arc::clone(&noop_events))
        .err()
        .expect("no candidates");
    assert_eq!(err.failure, Failure::OPEN);
    assert!(lines.take().is_empty());
    err.report_causes();
    assert_eq!(lines.take(), vec!["AUDIO_OPEN_ERROR: transcription.recorder.capture: no_candidates"]);

    // 6. Mid-stream read error carrying a WASAPI HRESULT cause reports Event::Failed BEFORE
    // writing AUDIO_READ_ERROR to the diagnostic sink (error-convention ordering).
    let _ = lines.take_order();
    let audclnt_invalidated: i32 = -2004287484; // AUDCLNT_E_DEVICE_INVALIDATED (0x88890004)
    let read_err = RouteError::caused(
        RouteCode::AsrCaptureStreamDisconnected,
        DiagnosticCause::new("audio_routing.wasapi_capture", "get_buffer_failed").with(Detail::OsError(audclnt_invalidated)),
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let order_sink = Arc::clone(&lines);
    let on_event: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |ev| {
        if let Event::Failed(f) = ev {
            order_sink.record_step("event_failed");
            let _ = tx.send(f);
        }
    });
    let platform = ScriptedCapture::new([OpenPlan::OkThenReadError(CaptureError::from(read_err))]);
    let mut recorder = Recorder::start(&platform, Source::Mic, &candidates[..1], settings(), None, false, None, on_event)
        .expect("capture opened");
    let failed = rx.recv_timeout(Duration::from_secs(2)).expect("read failure event");
    assert_eq!(failed, Failure::READ);
    let reported = lines.wait_for_lines(1, Duration::from_secs(2));
    recorder.stop();
    assert_eq!(
        reported,
        vec!["AUDIO_READ_ERROR: audio_routing.wasapi_capture: get_buffer_failed (os error -2004287484)"]
    );
    assert_eq!(lines.take_order(), vec!["event_failed", "cause_reported"]);
}
