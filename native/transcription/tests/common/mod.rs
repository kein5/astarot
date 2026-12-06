//! Helpers shared by `native/transcription`'s integration tests: event-driven waiting with
//! failure diagnostics, test devices/endpoints, and session options.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use astarot_audio_routing::graph::Endpoint;
use astarot_audio_routing::identity::Device;
use astarot_transcription::diagnostics::Diagnostics;
use astarot_transcription::realtime::{Limits, Options};
use astarot_transcription::speechcpp;

/// Waits up to `limit` for `condition`, panicking with `explain()` if it does not happen.
pub fn eventually_within(
    what: &str,
    limit: Duration,
    mut condition: impl FnMut() -> bool,
    explain: impl FnOnce() -> String,
) {
    let deadline = Instant::now() + limit;
    while !condition() {
        if Instant::now() >= deadline {
            let state = explain();
            panic!(
                "{what} did not happen within {:.1}s{}{state}",
                limit.as_secs_f64(),
                if state.is_empty() { "" } else { "; " }
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits up to 5 s for `condition`, panicking with `explain()` if it does not happen.
pub fn eventually_or(what: &str, condition: impl FnMut() -> bool, explain: impl FnOnce() -> String) {
    eventually_within(what, Duration::from_secs(5), condition, explain);
}

/// Waits up to 5 s for `condition`.
pub fn eventually(what: &str, condition: impl FnMut() -> bool) {
    eventually_or(what, condition, String::new);
}

pub fn device(name: &str, endpoint_id: Option<&str>) -> Device {
    Device {
        name: name.into(),
        endpoint_id: endpoint_id.map(str::to_string),
        ..Device::default()
    }
}

pub fn endpoint(name: &str, media_class: &str) -> Endpoint {
    Endpoint { cookie: 7, serial: 100, name: name.into(), media_class: media_class.into() }
}

pub fn model(id: &str, languages: &[&str], options: &[&str]) -> speechcpp::Model {
    speechcpp::Model {
        id: id.into(),
        languages: languages.iter().map(|l| (*l).to_string()).collect(),
        accepts_language: true,
        detects_language: false,
        options: options.iter().map(|o| (*o).to_string()).collect(),
    }
}

pub fn session_options(base_url: &str) -> Options {
    Options {
        base_url: base_url.into(),
        model: model("haas-ja", &["ja"], &["keywords", "language"]),
        language: "ja".into(),
        vocabulary: Vec::new(),
        silence_duration_ms: None,
        vad_threshold_percent: None,
        diarizes: false,
        limits: Limits::default(),
        diagnostics: None,
    }
}

/// Diagnostics writing into an in-memory log vector.
pub fn diagnostics() -> (Diagnostics, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let diag = Diagnostics::new(Arc::new(move |line: &str| {
        sink.lock().unwrap().push(line.to_string());
    }));
    (diag, lines)
}
