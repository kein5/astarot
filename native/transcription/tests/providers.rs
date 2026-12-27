//! Cloud transcription provider discovery: listing OpenAI-compatible models, checking a Deepgram
//! API key, and listing Deepgram batch models against both in-memory transports and the shared
//! loopback `FakeAsr` server.

use std::sync::{Arc, Mutex};

use astarot_test_fakes::asr::{FakeAsr, KEY};
use astarot_transcription::providers::{
    CheckFailed, DISCOVERY, Endpoints, compatible_models, deepgram_key_valid, deepgram_models,
};
use astarot_translation::http::{HttpError, Request, Response, Timeouts, Transport, loopback_only};
use serde_json::{Value, json};

#[derive(Clone, Debug)]
struct Recorded {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    timeouts: Timeouts,
}

fn mock_transport(
    responder: impl Fn(&Request<'_>) -> Result<Response, HttpError> + Send + Sync + 'static,
) -> (Transport, Arc<Mutex<Vec<Recorded>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let transport: Transport = Arc::new(move |request: &Request<'_>, timeouts: Timeouts| {
        log.lock().unwrap().push(Recorded {
            method: request.method.to_string(),
            url: request.url.to_string(),
            headers: request.headers.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect(),
            timeouts,
        });
        responder(request)
    });
    (transport, seen)
}

fn json_response(status: u16, body: Value) -> Result<Response, HttpError> {
    Ok(Response::new(status, body.to_string().into_bytes()))
}

#[test]
fn compatible_models_filters_sorts_and_trims_base_url() {
    let payload = json!({
        "data": [
            { "id": "Whisper-Large-v3" },
            { "id": "llama-3.3-70b" },
            { "id": "gpt-4o-transcribe-diarize" },
            { "id": "WHISPER-DIARIZE" },
            { "id": "gpt-4o-transcribe" },
            { "id": "distil-whisper" },
            { "id": 123 },
            {}
        ]
    });
    let body = payload.clone();
    let (transport, seen) = mock_transport(move |_| json_response(200, body.clone()));

    let filtered = compatible_models(&transport, "http://127.0.0.1:9/v1/", "secret-key", true).unwrap();
    assert_eq!(filtered, vec!["Whisper-Large-v3", "distil-whisper", "gpt-4o-transcribe"]);

    let all = compatible_models(&transport, "http://127.0.0.1:9/custom/v1", "secret-key", false).unwrap();
    assert_eq!(
        all,
        vec![
            "WHISPER-DIARIZE",
            "Whisper-Large-v3",
            "distil-whisper",
            "gpt-4o-transcribe",
            "gpt-4o-transcribe-diarize",
            "llama-3.3-70b",
        ]
    );

    let recorded = seen.lock().unwrap();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, "GET");
    assert_eq!(recorded[0].url, "http://127.0.0.1:9/v1/models");
    assert_eq!(recorded[0].timeouts, DISCOVERY);
    assert!(recorded[0].headers.contains(&("Authorization".into(), "Bearer secret-key".into())));
    assert_eq!(recorded[1].url, "http://127.0.0.1:9/custom/v1/models");
}

#[test]
fn compatible_models_handles_empty_and_failure_arms() {
    let (empty, _) = mock_transport(|_| json_response(200, json!({ "data": [] })));
    assert_eq!(compatible_models(&empty, "http://127.0.0.1:9/v1", "k", true), Ok(Vec::new()));

    let (transport_err, _) = mock_transport(|_| Err(HttpError::Timeout));
    assert_eq!(compatible_models(&transport_err, "http://127.0.0.1:9/v1", "k", true), Err(CheckFailed));

    for status in [401, 403, 500] {
        let (http_err, _) = mock_transport(move |_| json_response(status, json!({ "data": [] })));
        assert_eq!(compatible_models(&http_err, "http://127.0.0.1:9/v1", "k", true), Err(CheckFailed));
    }

    let (bad_json, _) = mock_transport(|_| Ok(Response::new(200, b"not-json".to_vec())));
    assert_eq!(compatible_models(&bad_json, "http://127.0.0.1:9/v1", "k", true), Err(CheckFailed));

    let (no_data, _) = mock_transport(|_| json_response(200, json!({ "models": [] })));
    assert_eq!(compatible_models(&no_data, "http://127.0.0.1:9/v1", "k", true), Err(CheckFailed));

    let (non_array, _) = mock_transport(|_| json_response(200, json!({ "data": "bad" })));
    assert_eq!(compatible_models(&non_array, "http://127.0.0.1:9/v1", "k", true), Err(CheckFailed));
}

#[test]
fn deepgram_key_valid_checks_exact_200_status_and_headers() {
    let (ok, seen) = mock_transport(|_| json_response(200, json!({})));
    assert!(deepgram_key_valid(&ok, "http://127.0.0.1:9/deepgram/v1/", "dg-key"));
    let recorded = seen.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "GET");
    assert_eq!(recorded[0].url, "http://127.0.0.1:9/deepgram/v1/auth/token");
    assert_eq!(recorded[0].timeouts, DISCOVERY);
    assert!(recorded[0].headers.contains(&("Authorization".into(), "Token dg-key".into())));

    // Only HTTP 200 counts as valid; 201, 204, 401 and transport errors are rejected.
    for status in [201, 204, 401, 403, 500] {
        let (bad_status, _) = mock_transport(move |_| json_response(status, json!({})));
        assert!(!deepgram_key_valid(&bad_status, "http://127.0.0.1:9/deepgram/v1", "dg-key"), "status {status}");
    }
    let (err, _) = mock_transport(|_| Err(HttpError::Unreachable));
    assert!(!deepgram_key_valid(&err, "http://127.0.0.1:9/deepgram/v1", "dg-key"));
}

#[test]
fn deepgram_models_filters_batch_deduplicates_sorts_and_tolerates_errors() {
    let payload = json!({
        "stt": [
            { "name": "nova-3", "batch": true, "languages": ["en", 42, "ja"] },
            { "name": "nova-3", "batch": true, "languages": ["fr"] },
            { "name": "nova-2", "batch": true },
            { "name": "flux", "batch": false, "languages": ["en"] },
            { "name": "string-batch", "batch": "true", "languages": ["en"] },
            { "name": "", "batch": true, "languages": ["en"] },
            { "batch": true, "languages": ["en"] },
            { "name": "alpha", "batch": true, "languages": ["multi"] }
        ]
    });
    let (ok, seen) = mock_transport(move |_| json_response(200, payload.clone()));
    let models = deepgram_models(&ok, "http://127.0.0.1:9/deepgram/v1/", "dg-key");
    assert_eq!(
        models,
        vec![
            ("alpha".to_string(), vec!["multi".to_string()]),
            ("nova-2".to_string(), Vec::new()),
            ("nova-3".to_string(), vec!["en".to_string(), "ja".to_string()]),
        ]
    );
    let recorded = seen.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "GET");
    assert_eq!(recorded[0].url, "http://127.0.0.1:9/deepgram/v1/models");
    assert_eq!(recorded[0].timeouts, DISCOVERY);
    assert!(recorded[0].headers.contains(&("Authorization".into(), "Token dg-key".into())));

    // Transport error, non-2xx, invalid JSON, or missing `stt` all yield an empty list.
    let (err, _) = mock_transport(|_| Err(HttpError::Timeout));
    assert!(deepgram_models(&err, "http://127.0.0.1:9/deepgram/v1", "k").is_empty());

    let (http_err, _) = mock_transport(|_| json_response(500, json!({ "stt": [] })));
    assert!(deepgram_models(&http_err, "http://127.0.0.1:9/deepgram/v1", "k").is_empty());

    let (bad_json, _) = mock_transport(|_| Ok(Response::new(200, b"{".to_vec())));
    assert!(deepgram_models(&bad_json, "http://127.0.0.1:9/deepgram/v1", "k").is_empty());

    let (missing_stt, _) = mock_transport(|_| json_response(200, json!({ "data": [] })));
    assert!(deepgram_models(&missing_stt, "http://127.0.0.1:9/deepgram/v1", "k").is_empty());
}

#[test]
fn concurrent_asr_servers_keep_separate_ports_outside_the_default_dynamic_range() {
    let first = FakeAsr::start();
    let second = FakeAsr::start();
    assert_ne!(first.port, second.port);
    for port in [first.port, second.port] {
        assert!((13_000..16_000).contains(&port));
    }
}

#[test]
fn discovery_works_against_loopback_fake_asr() {
    let asr = FakeAsr::start();
    let endpoints = Endpoints::all_at(&asr.base());
    let transport = loopback_only();

    // Valid key lists filtered Groq/OpenAI models and all custom models.
    assert_eq!(
        compatible_models(&transport, &endpoints.openai, KEY, true).unwrap(),
        vec!["distil-whisper", "whisper-large-v3"]
    );
    assert_eq!(
        compatible_models(&transport, &endpoints.groq, KEY, false).unwrap(),
        vec!["distil-whisper", "gpt-4o-transcribe-diarize", "llama-3.3-70b", "whisper-large-v3"]
    );
    // Refused key fails with CheckFailed.
    assert_eq!(compatible_models(&transport, &endpoints.openai, "wrong-key", true), Err(CheckFailed));

    // Deepgram key validation and batch model listing.
    assert!(deepgram_key_valid(&transport, &endpoints.deepgram, KEY));
    assert!(!deepgram_key_valid(&transport, &endpoints.deepgram, "wrong-key"));
    assert_eq!(
        deepgram_models(&transport, &endpoints.deepgram, KEY),
        vec![
            ("nova-2".to_string(), vec!["multi".to_string()]),
            ("nova-3".to_string(), vec!["en".to_string(), "ja".to_string()]),
        ]
    );
}
