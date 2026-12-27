//! End-to-end integration tests for Talk AI's 4th provider: ChatGPT Plan (Sign in with ChatGPT, Plan A).
//!
//! Uses a local in-process mock OIDC / JWKS / Token / Models / Responses SSE server with an
//! ephemeral ES256 signing key and a fake screen reader. Nothing leaves this PC and no real account
//! is used.

mod common;

use astarot_core::config::secrets::MemoryStore;
use astarot_core::controller::messages::{MIC, OCR, SPEAKER};
use astarot_core::controller::talk_ai::{BgrImage, ScreenReader};
use astarot_translation::http::{self, Response};
use astarot_translation::siwc::{self, SiwcEndpoints, test_signer::EphemeralSigner};
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::io::Write;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct MockSiwcServer {
    signer: EphemeralSigner,
    jwks: Value,
    issuer: String,
    grant_direct_scope: AtomicBool,
    responses_status: Mutex<u16>,
    responses_calls: AtomicUsize,
    responses_reply: Mutex<String>,
    revoked_tokens: Mutex<Vec<String>>,
    seen_responses_bodies: Mutex<Vec<Value>>,
    next_nonce: Mutex<String>,
}

impl MockSiwcServer {
    fn new(base: &str) -> Arc<Self> {
        let signer = EphemeralSigner::generate("talk-k1");
        let jwks = signer.jwks();
        Arc::new(Self {
            signer,
            jwks,
            issuer: base.to_string(),
            grant_direct_scope: AtomicBool::new(true),
            responses_status: Mutex::new(200),
            responses_calls: AtomicUsize::new(0),
            responses_reply: Mutex::new("Hello from ChatGPT Plan!".into()),
            revoked_tokens: Mutex::new(Vec::new()),
            seen_responses_bodies: Mutex::new(Vec::new()),
            next_nonce: Mutex::new(String::new()),
        })
    }

    fn sign_id_token(&self, client_id: &str, nonce: &str) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let claims = json!({
            "iss": self.issuer,
            "aud": client_id,
            "sub": "talk-user-sub-1",
            "nonce": nonce,
            "exp": now + 3600,
            "email": "talk-tester@example.invalid",
        });
        self.signer.sign(&claims)
    }

    fn transport(self: &Arc<Self>) -> http::Transport {
        let server = Arc::clone(self);
        Arc::new(move |req, _timeouts| {
            let path = req
                .url
                .split("://")
                .nth(1)
                .and_then(|s| s.find('/').map(|i| &s[i..]))
                .unwrap_or("");
            match (req.method, path) {
                ("GET", "/.well-known/jwks.json") => {
                    Ok(Response::new(200, serde_json::to_vec(&server.jwks).unwrap()))
                }
                ("POST", "/api/accounts/oauth/token") => {
                    let body = String::from_utf8_lossy(req.body.as_deref().unwrap_or_default());
                    let mut client_id = String::new();
                    let mut grant_type = String::new();
                    for pair in body.split('&') {
                        if let Some((k, v)) = pair.split_once('=') {
                            match k {
                                "client_id" => client_id = v.to_string(),
                                "grant_type" => grant_type = v.to_string(),
                                _ => {}
                            }
                        }
                    }
                    let scope = if server.grant_direct_scope.load(Ordering::SeqCst) {
                        "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"
                    } else {
                        "openid profile email offline_access"
                    };
                    let nonce = server.next_nonce.lock().unwrap().clone();
                    let id_token = server.sign_id_token(&client_id, &nonce);
                    let access = if grant_type == "refresh_token" {
                        "talk-refreshed-access-tok"
                    } else {
                        "talk-initial-access-tok"
                    };
                    let resp = json!({
                        "access_token": access,
                        "refresh_token": "talk-refresh-tok-1",
                        "id_token": id_token,
                        "scope": scope,
                        "expires_in": 3600,
                    });
                    Ok(Response::new(200, serde_json::to_vec(&resp).unwrap()))
                }
                ("POST", "/api/accounts/oauth/revoke") => {
                    let body = String::from_utf8_lossy(req.body.as_deref().unwrap_or_default()).into_owned();
                    server.revoked_tokens.lock().unwrap().push(body);
                    Ok(Response::new(200, b"{}".to_vec()))
                }
                ("GET", "/v1/models") => {
                    let resp = json!({
                        "models": [
                            { "slug": "hidden-model", "display_name": "Hidden", "visibility": "hide" },
                            { "slug": "gpt-6.1-terra", "display_name": "GPT-6.1 Terra", "visibility": "list" },
                            { "slug": "gpt-6.1-sol", "display_name": "GPT-6.1 Sol", "visibility": "list" }
                        ]
                    });
                    Ok(Response::new(200, serde_json::to_vec(&resp).unwrap()))
                }
                ("POST", "/v1/responses") => {
                    server.responses_calls.fetch_add(1, Ordering::SeqCst);
                    let status = *server.responses_status.lock().unwrap();
                    let body: Value = serde_json::from_slice(req.body.as_deref().unwrap_or_default()).unwrap();
                    server.seen_responses_bodies.lock().unwrap().push(body);
                    if status != 200 {
                        return Ok(Response::new(status, b"{}".to_vec()));
                    }
                    let reply = server.responses_reply.lock().unwrap().clone();
                    let delta = json!({ "type": "response.output_text.delta", "delta": reply });
                    let sse = format!(
                        "event: response.output_text.delta\ndata: {delta}\n\nevent: response.completed\ndata: {{\"type\":\"response.completed\",\"response\":{{\"status\":\"completed\"}}}}\n\n"
                    );
                    Ok(Response::new(200, sse.into_bytes()))
                }
                _ => Ok(Response::new(404, b"{}".to_vec())),
            }
        })
    }

    fn browser_hook(self: &Arc<Self>) -> Arc<dyn Fn(&str) -> Result<(), ()> + Send + Sync> {
        let server = Arc::clone(self);
        Arc::new(move |url: &str| {
            let query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
            let mut state = String::new();
            let mut nonce = String::new();
            let mut redirect_uri = String::new();
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    let decoded = v.replace("%3A", ":").replace("%2F", "/");
                    match k {
                        "state" => state = decoded,
                        "nonce" => nonce = decoded,
                        "redirect_uri" => redirect_uri = decoded,
                        _ => {}
                    }
                }
            }
            *server.next_nonce.lock().unwrap() = nonce;
            let port: u16 = redirect_uri
                .split(':')
                .nth(2)
                .unwrap()
                .split('/')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            std::thread::spawn(move || {
                let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                let req = format!(
                    "GET /auth/callback?state={state}&code=talk-code-1&client_id=talk-cid-42 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
                );
                stream.write_all(req.as_bytes()).unwrap();
            });
            Ok(())
        })
    }
}

struct CountingScreen {
    frames_read: Arc<AtomicUsize>,
}

impl ScreenReader for CountingScreen {
    fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
        self.frames_read.fetch_add(1, Ordering::SeqCst);
        Ok(Some(BgrImage {
            width: 4,
            height: 4,
            data: vec![120; 4 * 4 * 3],
        }))
    }
}

fn wait_until(cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for condition");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn chatgpt_plan_talk_ai_requires_opt_in_signs_in_converses_and_sends_single_shot_screen() {
    let base = "http://127.0.0.1:29991";
    let mock = MockSiwcServer::new(base);
    let vault = MemoryStore::new();
    let frames_read = Arc::new(AtomicUsize::new(0));
    let frames_counter = Arc::clone(&frames_read);

    let ui = Ui::with(Setup {
        services: Setup::default().services.with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
            s.translation.transport = mock.transport();
            s.translation.siwc_endpoints = SiwcEndpoints::all_at(base);
            s.translation.open_browser = mock.browser_hook();
            s.secret_store = vault.system_source();
            s.talk_ai.screen = Arc::new(move |_source, _stopped| {
                Ok(Box::new(CountingScreen {
                    frames_read: Arc::clone(&frames_counter),
                }))
            });
        }),
        ..Setup::default()
    });
    ui.ready();

    // 1. Catalog exposes ChatGPT Plan as the 4th provider without moving existing 3 providers.
    let catalog = ui.ok("/get/data/talk_ai_catalog", None);
    let rows = catalog.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["id"], "openai");
    assert_eq!(rows[1]["id"], "vllm_omni");
    assert_eq!(rows[2]["id"], "gemini");
    assert_eq!(rows[3]["id"], "chatgpt_plan");
    assert_eq!(rows[3]["vision_mode"], "single_shot");
    assert_eq!(rows[3]["destination"], format!("{base}/v1/responses"));

    // 2. Talk AI stays off by default until opted in under Experimental Features.
    ui.ok("/set/data/talk_ai_provider", Some(json!("chatgpt_plan")));
    let disabled = ui.request(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    assert_eq!(error_code(&disabled), "talk_disabled");

    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_conversation": true })));

    // 3. Starting before sign-in fails with talk_chatgpt_plan_auth_required.
    let unauth = ui.request(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    assert_eq!(error_code(&unauth), "talk_chatgpt_plan_auth_required");

    // 4. Sign-in requires Talk AI consent, opens browser PKCE flow, keeps tokens in OS store only,
    //    and does NOT silently turn on ChatGPT_Plan translation engine.
    let no_consent = ui.request("/run/talk_ai_chatgpt_plan_sign_in", None);
    assert_eq!(error_code(&no_consent), "CHATGPT_PLAN_CONSENT_REQUIRED");

    assert_eq!(ui.ok("/set/data/talk_ai_chatgpt_plan_consent", Some(json!(true))), true);
    let signed = ui.ok("/run/talk_ai_chatgpt_plan_sign_in", None);
    assert_eq!(signed["signed_in"], true);
    assert_eq!(signed["has_direct_scope"], true);
    assert_eq!(signed["selected_model"], "gpt-6.1-terra");
    assert_eq!(signed["usage_url"], siwc::USAGE_SETTINGS_URL);

    let saved_str = ui.saved_changes().to_string();
    assert!(!saved_str.contains("talk-initial-access-tok"), "access token leaked to config.json");
    assert!(!saved_str.contains("talk-refresh-tok-1"), "refresh token leaked to config.json");
    assert!(
        vault.snapshot().values().any(|v| v.contains("talk-initial-access-tok")),
        "tokens must live in OS credential store"
    );
    let translation_engines = ui.ok("/get/data/selectable_translation_engines", None);
    assert!(
        !translation_engines.as_array().unwrap().contains(&json!("ChatGPT_Plan")),
        "signing in from Talk AI must not silently enable ChatGPT Plan translation"
    );

    // 5. Start conversation with explicit consent + painted indicator -> transitions to ready.
    let started = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    let session_id = started["session_id"].as_u64().unwrap();
    wait_until(|| ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");

    // Enable audio playback + mic ASR routing.
    ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({ "session_id": session_id, "indicator_visible": true, "output": null })),
    );

    // 6. Continuous screen streaming is strictly refused on ChatGPT Plan.
    let continuous = ui.request(
        "/set/enable/talk_ai_screen",
        Some(json!({
            "session_id": session_id,
            "destination": format!("{base}/v1/responses"),
            "source": "window",
            "consent": { "screen": true },
            "indicator_visible": true
        })),
    );
    assert_eq!(error_code(&continuous), "talk_screen_single_shot_only");
    assert_eq!(frames_read.load(Ordering::SeqCst), 0);

    // 7. Explicit single-shot screen capture grabs exactly 1 frame and attaches it ONLY to the next turn.
    let shot = ui.ok(
        "/run/talk_ai_capture_screen_once",
        Some(json!({
            "session_id": session_id,
            "destination": format!("{base}/v1/responses"),
            "source": "window",
            "consent": { "screen": true },
            "indicator_visible": true
        })),
    );
    assert_eq!(shot["captured"], true);
    assert_eq!(frames_read.load(Ordering::SeqCst), 1, "must capture exactly 1 frame");
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["pending_screen_shot"], true);

    // Turn 1 via explicit text turn consumes the staged single-shot image.
    let before_answers = ui.on(0, "/run/talk_ai_answer").len();
    ui.ok(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "What is on my screen?" })),
    );
    wait_until(|| ui.on(0, "/run/talk_ai_answer").len() > before_answers);
    let answers = ui.on(0, "/run/talk_ai_answer");
    assert_eq!(answers.last().unwrap()["result"]["text"], "Hello from ChatGPT Plan!");
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["pending_screen_shot"], false);

    let first_body = mock.seen_responses_bodies.lock().unwrap()[0].clone();
    assert_eq!(first_body["store"], false);
    assert_eq!(first_body["stream"], true);
    assert_eq!(first_body["reasoning"]["effort"], "low");
    assert_eq!(first_body["input"][0]["content"][1]["type"], "input_image");
    for forbidden in ["temperature", "top_p", "top_logprobs", "max_output_tokens", "conversation", "previous_response_id"] {
        assert!(first_body.get(forbidden).is_none(), "must omit {forbidden}");
    }

    // 8. Turn 2 via user's own microphone ASR final carries Turn 1 history and NO image (not resent).
    *mock.responses_reply.lock().unwrap() = "Second reply!".into();
    let core = ui.backend.core();
    let before_turn2 = ui.on(0, "/run/talk_ai_answer").len();
    core.process_message(&SPEAKER, "OTHER_PERSON_SPEECH", Some("English"), None, None, None);
    core.process_message(&OCR, "OTHER_PERSON_OCR", Some("English"), None, None, None);
    assert_eq!(mock.responses_calls.load(Ordering::SeqCst), 1, "Speaker/OCR must never trigger Talk AI turns");

    core.process_message(&MIC, "Follow up question", Some("English"), None, None, None);
    wait_until(|| ui.on(0, "/run/talk_ai_answer").len() > before_turn2);
    assert_eq!(ui.on(0, "/run/talk_ai_answer").last().unwrap()["result"]["text"], "Second reply!");
    let second_body = mock.seen_responses_bodies.lock().unwrap()[1].clone();
    assert_eq!(second_body["input"].as_array().unwrap().len(), 3, "turn 1 user + assistant + turn 2 user");
    assert_eq!(second_body["input"][2], json!({ "role": "user", "content": "Follow up question" }));
    assert_eq!(frames_read.load(Ordering::SeqCst), 1, "still only 1 frame captured overall");

    // 9. Sign-out immediately ends the active ChatGPT Plan session, removes tokens, and revokes.
    let after_out = ui.ok("/run/talk_ai_chatgpt_plan_sign_out", None);
    assert_eq!(after_out["signed_in"], false);
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle");
    assert_eq!(mock.revoked_tokens.lock().unwrap().len(), 1);
    assert!(!vault.snapshot().values().any(|v| v.contains("talk-initial-access-tok")));
    ui.stop();
}

#[test]
fn chatgpt_plan_429_stops_without_retrying_or_falling_back_to_paid_api() {
    let base = "http://127.0.0.1:29992";
    let mock = MockSiwcServer::new(base);
    let vault = MemoryStore::new();

    // Stand up a local listener standing in for the paid OpenAI Realtime endpoint to prove
    // zero fallback connections ever happen when ChatGPT Plan hits HTTP 429.
    let paid_listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    paid_listener.set_nonblocking(true).unwrap();
    let paid_url: &'static str = Box::leak(format!("ws://{}/v1/realtime", paid_listener.local_addr().unwrap()).into_boxed_str());
    let paid_connections = Arc::new(AtomicUsize::new(0));
    let paid_stop = Arc::new(AtomicBool::new(false));
    let paid_counter = Arc::clone(&paid_connections);
    let paid_stop_bg = Arc::clone(&paid_stop);
    let paid_thread = std::thread::spawn(move || {
        while !paid_stop_bg.load(Ordering::Acquire) {
            if paid_listener.accept().is_ok() {
                paid_counter.fetch_add(1, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    let ui = Ui::with(Setup {
        services: Setup::default().services.with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
            s.translation.transport = mock.transport();
            s.translation.siwc_endpoints = SiwcEndpoints::all_at(base);
            s.translation.open_browser = mock.browser_hook();
            s.secret_store = vault.system_source();
            s.talk_ai.cloud_url = paid_url;
        }),
        ..Setup::default()
    });
    ui.ready();
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_conversation": true })));

    // Even with a paid OpenAI API key configured, ChatGPT Plan must NEVER fall back to it.
    ui.ok("/set/data/talk_ai_auth_key", Some(json!("sk-paid-key-must-never-be-used")));
    ui.ok("/set/data/talk_ai_provider", Some(json!("chatgpt_plan")));
    ui.ok("/set/data/talk_ai_chatgpt_plan_consent", Some(json!(true)));
    let signed = ui.ok("/run/talk_ai_chatgpt_plan_sign_in", None);
    assert_eq!(signed["signed_in"], true);

    let started = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    let session_id = started["session_id"].as_u64().unwrap();
    wait_until(|| ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");

    // Simulate quota exhaustion (HTTP 429).
    *mock.responses_status.lock().unwrap() = 429;
    ui.ok(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "Trigger quota limit" })),
    );
    wait_until(|| ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed");

    let failed = ui.ok("/get/data/talk_ai_status", None);
    assert_eq!(failed["error"], "talk_chatgpt_plan_rate_limited");
    assert_eq!(mock.responses_calls.load(Ordering::SeqCst), 1, "must not auto-retry on 429");
    assert_eq!(
        paid_connections.load(Ordering::SeqCst),
        0,
        "must NEVER fall back to paid OpenAI Realtime on 429"
    );
    assert_eq!(ui.ok("/get/data/talk_ai_provider", None), "chatgpt_plan", "provider must not switch automatically");

    // Credentials are preserved, and a new start stays blocked until explicit reset or re-sign-in.
    let status = ui.ok("/get/data/talk_ai_chatgpt_plan_status", None);
    assert_eq!(status["signed_in"], true);
    assert_eq!(status["rate_limited"], true);
    let blocked = ui.request(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    assert_eq!(error_code(&blocked), "talk_chatgpt_plan_rate_limited");

    // Explicit user reset clears the limit notice without touching any paid route.
    let reset = ui.ok("/run/talk_ai_chatgpt_plan_reset_limit", None);
    assert_eq!(reset["rate_limited"], false);
    assert_eq!(paid_connections.load(Ordering::SeqCst), 0);

    paid_stop.store(true, Ordering::Release);
    paid_thread.join().unwrap();
    ui.stop();
}

#[test]
fn chatgpt_plan_503_preserves_credentials_and_missing_scope_blocks_start() {
    let base = "http://127.0.0.1:29993";
    let mock = MockSiwcServer::new(base);
    let vault = MemoryStore::new();

    let ui = Ui::with(Setup {
        services: Setup::default().services.with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
            s.translation.transport = mock.transport();
            s.translation.siwc_endpoints = SiwcEndpoints::all_at(base);
            s.translation.open_browser = mock.browser_hook();
            s.secret_store = vault.system_source();
        }),
        ..Setup::default()
    });
    ui.ready();
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_conversation": true })));
    ui.ok("/set/data/talk_ai_provider", Some(json!("chatgpt_plan")));
    ui.ok("/set/data/talk_ai_chatgpt_plan_consent", Some(json!(true)));

    // 1. Missing direct scope blocks starting a Talk AI session.
    mock.grant_direct_scope.store(false, Ordering::SeqCst);
    let refused = ui.request("/run/talk_ai_chatgpt_plan_sign_in", None);
    assert_eq!(error_code(&refused), "AUTH_CHATGPT_PLAN_SCOPE_MISSING");
    let start_refused = ui.request(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    assert_eq!(error_code(&start_refused), "talk_chatgpt_plan_scope_missing");

    // 2. Grant direct scope, sign in, and verify HTTP 503 preserves credentials with zero retries.
    mock.grant_direct_scope.store(true, Ordering::SeqCst);
    ui.ok("/run/talk_ai_chatgpt_plan_sign_in", None);
    let started = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    let session_id = started["session_id"].as_u64().unwrap();
    wait_until(|| ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");

    *mock.responses_status.lock().unwrap() = 503;
    ui.ok(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "Temporary outage test" })),
    );
    wait_until(|| ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed");
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["error"], "talk_chatgpt_plan_unavailable");
    assert_eq!(mock.responses_calls.load(Ordering::SeqCst), 1, "must not auto-retry on 503");

    let status = ui.ok("/get/data/talk_ai_chatgpt_plan_status", None);
    assert_eq!(status["signed_in"], true, "503 must preserve credentials");
    assert_eq!(status["rate_limited"], false);
    assert!(vault.snapshot().values().any(|v| v.contains("talk-initial-access-tok")));
    ui.stop();
}

#[test]
fn chatgpt_plan_401_refreshes_once_and_masks_turn_text_in_process_log() {
    let base = "http://127.0.0.1:29994";
    let mock = MockSiwcServer::new(base);
    let vault = MemoryStore::new();
    let seen_auth: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_auth_bg = Arc::clone(&seen_auth);
    let base_transport = mock.transport();
    let first_401 = Arc::new(AtomicBool::new(true));
    let first_401_bg = Arc::clone(&first_401);

    let wrapped_transport: http::Transport = Arc::new(move |req, timeouts| {
        if req.url.ends_with("/v1/responses") {
            if let Some((_, auth)) = req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("authorization")) {
                seen_auth_bg.lock().unwrap().push(auth.clone());
            }
            if first_401_bg.swap(false, Ordering::SeqCst) {
                return Ok(Response::new(401, b"{}".to_vec()));
            }
        }
        base_transport(req, timeouts)
    });

    let ui = Ui::with(Setup {
        services: Setup::default().services.with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
            s.translation.transport = wrapped_transport;
            s.translation.siwc_endpoints = SiwcEndpoints::all_at(base);
            s.translation.open_browser = mock.browser_hook();
            s.secret_store = vault.system_source();
        }),
        ..Setup::default()
    });
    ui.ready();
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_conversation": true })));
    ui.ok("/set/data/talk_ai_provider", Some(json!("chatgpt_plan")));
    ui.ok("/set/data/talk_ai_chatgpt_plan_consent", Some(json!(true)));
    ui.ok("/run/talk_ai_chatgpt_plan_sign_in", None);

    let started = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "chatgpt_plan",
            "destination": format!("{base}/v1/responses"),
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    let session_id = started["session_id"].as_u64().unwrap();
    wait_until(|| ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");

    let before_answers = ui.on(0, "/run/talk_ai_answer").len();
    let secret_phrase = "SUPER_PRIVATE_CONVERSATION_PHRASE_42";
    ui.ok(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": secret_phrase })),
    );
    wait_until(|| ui.on(0, "/run/talk_ai_answer").len() > before_answers);

    let headers = seen_auth.lock().unwrap().clone();
    assert_eq!(headers, vec!["Bearer talk-initial-access-tok", "Bearer talk-refreshed-access-tok"]);
    assert!(vault.snapshot().values().any(|v| v.contains("talk-refreshed-access-tok")));

    // Conversation text must never be written to process.log.
    ui.backend.core().log().flush(Duration::from_secs(2));
    let log_path = ui.backend.core().config().environment().state_dir.join("logs/process.log");
    if let Ok(log_text) = std::fs::read_to_string(log_path) {
        assert!(!log_text.contains(secret_phrase), "turn text leaked to process.log");
        assert!(!log_text.contains("talk-initial-access-tok"), "access token leaked to process.log");
        assert!(!log_text.contains("talk-refreshed-access-tok"), "refreshed token leaked to process.log");
    }
    ui.stop();
}
