//! End-to-end integration tests for Sign in with ChatGPT (ChatGPT Plan direct translation).
//!
//! Uses a local in-process loopback mock OIDC / JWKS / Token / Models / Responses SSE server
//! with an ephemeral P-256 signing key. Nothing leaves this PC and no real account is used.

mod common;

use astarot_core::config::secrets::MemoryStore;
use astarot_core::controller::Services;
use astarot_core::controller::messages::{OCR, SPEAKER};
use astarot_core::controller::messages::plan::node_values::NodeValue;
use astarot_translation::http::{self, Response};
use astarot_translation::siwc::{self, SiwcEndpoints, test_signer::EphemeralSigner};
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

struct MockSiwcServer {
    signer: EphemeralSigner,
    jwks: Value,
    issuer: String,
    grant_direct_scope: AtomicBool,
    responses_status: Mutex<u16>,
    responses_calls: AtomicUsize,
    responses_gate: Mutex<Option<Arc<std::sync::Barrier>>>,
    revoked_tokens: Mutex<Vec<String>>,
    seen_responses_bodies: Mutex<Vec<Value>>,
    next_nonce: Mutex<String>,
    sub: Mutex<String>,
}

impl MockSiwcServer {
    fn new(base: &str) -> Arc<Self> {
        let signer = EphemeralSigner::generate("test-k1");
        let jwks = signer.jwks();
        Arc::new(Self {
            signer,
            jwks,
            issuer: base.to_string(),
            grant_direct_scope: AtomicBool::new(true),
            responses_status: Mutex::new(200),
            responses_calls: AtomicUsize::new(0),
            responses_gate: Mutex::new(None),
            revoked_tokens: Mutex::new(Vec::new()),
            seen_responses_bodies: Mutex::new(Vec::new()),
            next_nonce: Mutex::new(String::new()),
            sub: Mutex::new("user-test-sub-1".into()),
        })
    }

    fn sign_id_token(&self, client_id: &str, nonce: &str) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let claims = json!({
            "iss": self.issuer,
            "aud": client_id,
            "sub": *self.sub.lock().unwrap(),
            "nonce": nonce,
            "exp": now + 3600,
            "email": "tester@example.invalid",
        });
        self.signer.sign(&claims)
    }

    fn transport(self: &Arc<Self>) -> http::Transport {
        let server = Arc::clone(self);
        Arc::new(move |req, _timeouts| {
            let path = req.url.split("://").nth(1).and_then(|s| s.find('/').map(|i| &s[i..])).unwrap_or("");
            match (req.method, path) {
                ("GET", "/.well-known/jwks.json") => Ok(Response::new(200, serde_json::to_vec(&server.jwks).unwrap())),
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
                    let access = if grant_type == "refresh_token" { "refreshed-access-tok" } else { "initial-access-tok" };
                    let resp = json!({
                        "access_token": access,
                        "refresh_token": "refresh-tok-1",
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
                            { "slug": "internal-hidden", "display_name": "Hidden", "visibility": "hide" },
                            { "slug": "gpt-6.1-terra", "display_name": "GPT-6.1 Terra", "visibility": "list" },
                            { "slug": "gpt-6.1-sol", "display_name": "GPT-6.1 Sol", "visibility": "list" }
                        ]
                    });
                    Ok(Response::new(200, serde_json::to_vec(&resp).unwrap()))
                }
                ("POST", "/v1/responses") => {
                    server.responses_calls.fetch_add(1, Ordering::SeqCst);
                    if let Some(gate) = server.responses_gate.lock().unwrap().clone() {
                        gate.wait();
                        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                        while std::time::Instant::now() < deadline {
                            if req.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
                                return Err(http::HttpError::Cancelled);
                            }
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    }
                    let status = *server.responses_status.lock().unwrap();
                    let body: Value = serde_json::from_slice(req.body.as_deref().unwrap_or_default()).unwrap();
                    server.seen_responses_bodies.lock().unwrap().push(body);
                    if status != 200 {
                        return Ok(Response::new(status, b"{}".to_vec()));
                    }
                    let sse = concat!(
                        "event: response.output_text.delta\n",
                        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Translated via ChatGPT Plan\"}\n\n",
                        "event: response.completed\n",
                        "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n"
                    );
                    Ok(Response::new(200, sse.as_bytes().to_vec()))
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
            let port: u16 = redirect_uri.split(':').nth(2).unwrap().split('/').next().unwrap().parse().unwrap();
            std::thread::spawn(move || {
                let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                let req = format!(
                    "GET /auth/callback?state={state}&code=auth-code-1&client_id=issued-cid-42 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
                );
                stream.write_all(req.as_bytes()).unwrap();
            });
            Ok(())
        })
    }
}

#[test]
fn chatgpt_plan_sign_in_translates_own_speech_blocks_other_speech_and_signs_out_cleanly() {
    let base = "http://127.0.0.1:19999";
    let mock = MockSiwcServer::new(base);
    let vault = MemoryStore::new();
    let ui = Ui::with(Setup {
        services: Services::default().with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
            s.translation.transport = mock.transport();
            s.translation.siwc_endpoints = SiwcEndpoints::all_at(base);
            s.translation.open_browser = mock.browser_hook();
            s.secret_store = vault.system_source();
        }),
        ..Setup::default()
    });
    ui.ready();

    // 1. Consent is required before signing in.
    let refused = ui.request("/run/chatgpt_plan_sign_in", None);
    assert_eq!(refused["status"], 400);
    assert_eq!(error_code(&refused), "CHATGPT_PLAN_CONSENT_REQUIRED");

    // 2. Confirm consent and sign in.
    assert_eq!(ui.ok("/set/data/chatgpt_plan_consent", Some(json!(true))), true);
    let status = ui.ok("/run/chatgpt_plan_sign_in", None);
    assert_eq!(status["signed_in"], true);
    assert_eq!(status["has_direct_scope"], true);
    assert_eq!(status["selected_model"], "gpt-6.1-terra");
    assert_eq!(status["models"].as_array().unwrap().len(), 2);
    assert_eq!(status["usage_url"], siwc::USAGE_SETTINGS_URL);

    // Tokens must be in the OS secret store, NEVER in config.json!
    let config_file = std::fs::read_to_string(ui.dir.join("config.json")).unwrap_or_default();
    assert!(!config_file.contains("initial-access-tok"), "access token leaked to config.json");
    assert!(!config_file.contains("refresh-tok-1"), "refresh token leaked to config.json");
    assert!(
        vault.snapshot().values().any(|v| v.contains("initial-access-tok")),
        "tokens must be stored in OS secret store"
    );

    // Select ChatGPT_Plan and enable translation.
    ui.ok(
        "/set/data/selected_translation_engines",
        Some(json!({ "1": "ChatGPT_Plan", "2": "ChatGPT_Plan", "3": "ChatGPT_Plan" })),
    );
    ui.ok("/set/data/llm_translation_instructions", Some(json!("Common casual style")));
    ui.ok("/set/enable/translation", None);

    // Apply per-node custom instructions on tx.send to verify 2-layer inheritance + safety wrapper.
    let core = ui.backend.core();
    let mut plan = core.default_project().duplicate("SIWC own speech".into());
    let send = plan.graph.nodes.iter_mut().find(|n| n.id == "tx.send").unwrap();
    assert!(send.set_own(&NodeValue::TranslationInstructions("Keep VRChat terms".into())));
    let saved = core.save_project(plan).unwrap();
    ui.ok("/set/disable/translation", None);
    assert!(core.activate_workflow(saved, core.revoke_delivery()));
    ui.ok("/set/enable/translation", None);

    // 3. Own speech (Chat) translates via Responses SSE with fixed safety wrapper + low effort.
    let sent = ui.ok("/run/send_message_box", Some(json!({ "id": "own1", "message": "こんにちは" })));
    assert_eq!(sent["translations"][0]["message"], "Translated via ChatGPT Plan");
    assert_eq!(mock.responses_calls.load(Ordering::SeqCst), 1);
    let body = mock.seen_responses_bodies.lock().unwrap()[0].clone();
    assert_eq!(body["store"], false);
    assert_eq!(body["stream"], true);
    assert_eq!(body["reasoning"]["effort"], "low");
    assert!(body["instructions"].as_str().unwrap().contains("Do NOT call any tools"));
    assert!(body["instructions"].as_str().unwrap().contains("Keep VRChat terms"));
    assert!(body["input"][0]["content"].as_str().unwrap().contains("<source_text>\nこんにちは\n</source_text>"));

    // 4. Other people's speech (Speaker / OCR) is strictly blocked: ZERO requests sent!
    core.process_message(&SPEAKER, "Someone else talking", Some("English"), None, None, None);
    core.process_message(&OCR, "Chat bubble from other user", Some("English"), None, None, None);
    assert_eq!(
        mock.responses_calls.load(Ordering::SeqCst),
        1,
        "Speaker and OCR must never send requests to ChatGPT Plan"
    );

    // 5. HTTP 429 halts further calls without retry.
    *mock.responses_status.lock().unwrap() = 429;
    let _ = ui.ok("/run/send_message_box", Some(json!({ "id": "own2", "message": "次" })));
    assert_eq!(mock.responses_calls.load(Ordering::SeqCst), 2, "must not auto-retry on 429");
    let status_after_429 = ui.ok("/get/data/chatgpt_plan_status", None);
    assert_eq!(status_after_429["rate_limited"], true);

    // 6. Sign-out revokes refresh token and deletes tokens from OS secret store.
    let after_out = ui.ok("/run/chatgpt_plan_sign_out", None);
    assert_eq!(after_out["signed_in"], false);
    assert_eq!(mock.revoked_tokens.lock().unwrap().len(), 1);
    assert!(
        !vault.snapshot().values().any(|v| v.contains("initial-access-tok")),
        "tokens must be removed on sign-out"
    );
    ui.stop();
}

#[test]
fn chatgpt_plan_sign_in_without_direct_scope_keeps_engine_disabled() {
    let base = "http://127.0.0.1:19998";
    let mock = MockSiwcServer::new(base);
    mock.grant_direct_scope.store(false, Ordering::SeqCst);
    let vault = MemoryStore::new();
    let ui = Ui::with(Setup {
        services: Services::default().with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
            s.translation.transport = mock.transport();
            s.translation.siwc_endpoints = SiwcEndpoints::all_at(base);
            s.translation.open_browser = mock.browser_hook();
            s.secret_store = vault.system_source();
        }),
        ..Setup::default()
    });
    ui.ready();
    ui.ok("/set/data/chatgpt_plan_consent", Some(json!(true)));
    let refused = ui.request("/run/chatgpt_plan_sign_in", None);
    assert_eq!(refused["status"], 400);
    assert_eq!(error_code(&refused), "AUTH_CHATGPT_PLAN_SCOPE_MISSING");

    let status = ui.ok("/get/data/chatgpt_plan_status", None);
    assert_eq!(status["signed_in"], true);
    assert_eq!(status["has_direct_scope"], false);
    let engines = ui.ok("/get/data/selectable_translation_engines", None);
    assert!(!engines.as_array().unwrap().contains(&json!("ChatGPT_Plan")));
    ui.stop();
}

#[test]
fn chatgpt_plan_503_preserves_credentials_and_stop_all_cancels_in_flight() {
    let base = "http://127.0.0.1:19997";
    let mock = MockSiwcServer::new(base);
    let vault = MemoryStore::new();
    let ui = Ui::with(Setup {
        services: Services::default().with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
            s.translation.transport = mock.transport();
            s.translation.siwc_endpoints = SiwcEndpoints::all_at(base);
            s.translation.open_browser = mock.browser_hook();
            s.secret_store = vault.system_source();
        }),
        ..Setup::default()
    });
    ui.ready();
    ui.ok("/set/data/chatgpt_plan_consent", Some(json!(true)));
    let status = ui.ok("/run/chatgpt_plan_sign_in", None);
    assert_eq!(status["signed_in"], true);

    ui.ok(
        "/set/data/selected_translation_engines",
        Some(json!({ "1": "ChatGPT_Plan", "2": "ChatGPT_Plan", "3": "ChatGPT_Plan" })),
    );
    ui.ok("/set/enable/translation", None);

    // 503 preserves credentials (does not clear tokens or force sign-out) and does not retry.
    *mock.responses_status.lock().unwrap() = 503;
    let _ = ui.ok("/run/send_message_box", Some(json!({ "id": "s503", "message": "一時障害" })));
    assert_eq!(mock.responses_calls.load(Ordering::SeqCst), 1, "must not auto-retry on 503");
    let status_after_503 = ui.ok("/get/data/chatgpt_plan_status", None);
    assert_eq!(status_after_503["signed_in"], true, "503 must preserve credentials");
    assert_eq!(status_after_503["rate_limited"], false);
    assert!(vault.snapshot().values().any(|v| v.contains("initial-access-tok")));

    // CT-17: Stop All cancels an in-flight SIWC request promptly.
    *mock.responses_status.lock().unwrap() = 200;
    let gate = Arc::new(std::sync::Barrier::new(2));
    *mock.responses_gate.lock().unwrap() = Some(Arc::clone(&gate));
    let core = ui.backend.core();
    let core_bg = Arc::clone(&core);
    let started = std::time::Instant::now();
    let handle = std::thread::spawn(move || {
        core_bg.translate_text(
            "ChatGPT_Plan",
            "",
            Some("Japanese"),
            "English",
            "United States",
            "止めて",
        )
    });
    gate.wait();
    core.revoke_delivery();
    let outcome = handle.join().unwrap().unwrap();
    assert!(!outcome.success, "cancelled request should not report translated");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1000),
        "Stop All must cancel in-flight SIWC request promptly"
    );
    ui.stop();
}
