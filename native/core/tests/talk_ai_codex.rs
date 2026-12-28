//! End-to-end integration tests for Talk AI's 5th provider: local `codex app-server` over stdio
//! (Issue #3038, ADR-043, Stage 2).
//!
//! Every test runs against the local `fake-codex-core` child process over real OS stdio pipes and
//! fake audio/screen services so the suite runs deterministically on Linux and Windows without a
//! real Codex binary, account, network access, or microphone.

mod common;

use astarot_core::controller::messages::{MIC, OCR, SPEAKER};
use astarot_core::controller::talk_ai::{BgrImage, ScreenReader};
use astarot_talk_ai::codex::ChildSpawnConfig;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const FAKE_CODEX: &str = env!("CARGO_BIN_EXE_fake-codex-core");

fn wait_until(desc: &str, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(cond(), "timed out waiting for: {desc}");
}

struct OneFrameScreen;
impl ScreenReader for OneFrameScreen {
    fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
        Ok(Some(BgrImage {
            width: 8,
            height: 8,
            data: vec![64; 8 * 8 * 3],
        }))
    }
}

fn setup_with_fake_codex(
    scenario: &'static str,
    pid_file: Option<PathBuf>,
    inject_openai_key: bool,
) -> Setup {
    let mut setup = Setup::default();
    setup.services.talk_ai.screen = Arc::new(|_, _| Ok(Box::new(OneFrameScreen)));
    setup.services.talk_ai.codex_spawn = Arc::new(move || {
        let mut args = vec!["--scenario".to_string(), scenario.to_string()];
        if let Some(ref p) = pid_file {
            args.push("--pid-file".to_string());
            args.push(p.to_string_lossy().into_owned());
        }
        let base_env = if inject_openai_key {
            let mut env: Vec<(String, String)> = std::env::vars().collect();
            env.push((
                "OPENAI_API_KEY".to_string(),
                "sk-must-never-reach-codex-child".to_string(),
            ));
            Some(env)
        } else {
            None
        };
        ChildSpawnConfig {
            program: PathBuf::from(FAKE_CODEX),
            args,
            working_dir: None,
            base_env,
            extra_env: Vec::new(),
        }
    });
    setup
}

fn enable_codex(ui: &Ui, workdir: &Path, permission: &str) {
    ui.ok(
        "/set/data/experimental_features",
        Some(json!({ "talk_ai_conversation": true, "talk_ai_codex": true })),
    );
    ui.ok("/set/data/talk_ai_provider", Some(json!("codex")));
    ui.ok("/set/data/talk_ai_codex_consent", Some(json!(true)));
    ui.ok(
        "/set/data/talk_ai_codex_working_dir",
        Some(json!(workdir.to_string_lossy())),
    );
    ui.ok("/set/data/talk_ai_codex_permission", Some(json!(permission)));
}

fn start_codex(ui: &Ui, workdir: &Path, permission: &str) -> Value {
    ui.request(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "codex",
            "destination": "stdio://codex-app-server",
            "indicator_visible": true,
            "consent": {
                "audio": true,
                "codex": {
                    "working_dir": workdir.to_string_lossy(),
                    "permission": permission,
                }
            }
        })),
    )
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    // kill(pid, 0) returns 0 if the process exists (not yet reaped).
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == STILL_ACTIVE as u32
    }
}

#[test]
fn default_off_hides_codex_and_leaves_existing_talk_ai_unchanged() {
    let ui = Ui::with(Setup::default());

    // Default catalog has only the 4 existing providers.
    let catalog = ui.ok("/get/data/talk_ai_catalog", None);
    let ids: Vec<&str> = catalog
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["id"].as_str())
        .collect();
    assert_eq!(ids, vec!["openai", "vllm_omni", "gemini", "chatgpt_plan"]);

    // Selecting codex while talk_ai_codex is off is refused.
    let select_refused = ui.request("/set/data/talk_ai_provider", Some(json!("codex")));
    assert_eq!(error_code(&select_refused), "talk_codex_disabled");

    // Turning on talk_ai_codex alone while talk_ai_conversation is off keeps it disabled.
    ui.ok(
        "/set/data/experimental_features",
        Some(json!({ "talk_ai_conversation": false, "talk_ai_codex": true })),
    );
    let catalog_still_4 = ui.ok("/get/data/talk_ai_catalog", None);
    assert_eq!(catalog_still_4.as_array().unwrap().len(), 4);
    assert_eq!(
        error_code(&ui.request("/set/data/talk_ai_provider", Some(json!("codex")))),
        "talk_codex_disabled"
    );

    // Defaults of Codex settings: read_only (Level 0), manual trigger, consent false.
    let status = ui.ok("/get/data/talk_ai_codex_status", None);
    assert_eq!(status["enabled"], false);
    assert_eq!(status["consent"], false);
    assert_eq!(status["permission"], "read_only");
    assert_eq!(status["input_trigger"], "manual");
    assert_eq!(status["task_state"], "idle");

    // Full-access and auto-approve profiles are rejected at the IPC boundary.
    for bad in ["danger-full-access", "full_access", "never"] {
        let reply = ui.request("/set/data/talk_ai_codex_permission", Some(json!(bad)));
        assert_eq!(reply["status"], 400, "permission {bad} must be rejected");
    }

    ui.stop();
}

#[test]
fn two_stage_consent_workdir_and_start_gates_are_enforced() {
    let workdir = tempfile::tempdir().unwrap();
    let ui = Ui::with(setup_with_fake_codex("steer-and-interrupt", None, false));
    ui.ok(
        "/set/data/experimental_features",
        Some(json!({ "talk_ai_conversation": true, "talk_ai_codex": true })),
    );

    // Catalog now lists codex as the 5th provider.
    let catalog = ui.ok("/get/data/talk_ai_catalog", None);
    let codex_entry = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "codex")
        .expect("codex in catalog when enabled");
    assert_eq!(codex_entry["destination"], "stdio://codex-app-server");
    assert_eq!(codex_entry["vision_mode"], "single_shot");

    ui.ok("/set/data/talk_ai_provider", Some(json!("codex")));

    // 1. Missing persistent consent -> talk_codex_consent_required.
    let r = start_codex(&ui, workdir.path(), "read_only");
    assert_eq!(error_code(&r), "talk_codex_consent_required");

    ui.ok("/set/data/talk_ai_codex_consent", Some(json!(true)));
    ui.ok(
        "/set/data/talk_ai_codex_working_dir",
        Some(json!(workdir.path().to_string_lossy())),
    );

    // 2. Per-start consent mismatch (permission mismatch) -> talk_consent_required.
    let mismatch = start_codex(&ui, workdir.path(), "workspace_write");
    assert_eq!(error_code(&mismatch), "talk_consent_required");

    // 3. Missing consent.codex object -> talk_consent_required.
    let no_codex_consent = ui.request(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "codex",
            "destination": "stdio://codex-app-server",
            "indicator_visible": true,
            "consent": { "audio": true }
        })),
    );
    assert_eq!(error_code(&no_codex_consent), "talk_consent_required");

    // 4. Nonexistent working folder -> talk_codex_workdir_invalid.
    let missing_dir = workdir.path().join("does-not-exist");
    ui.ok(
        "/set/data/talk_ai_codex_working_dir",
        Some(json!(missing_dir.to_string_lossy())),
    );
    let invalid_dir = start_codex(&ui, &missing_dir, "read_only");
    assert_eq!(error_code(&invalid_dir), "talk_codex_workdir_invalid");

    ui.stop();
}

#[test]
fn api_key_billing_signed_out_missing_binary_and_openai_key_stripping() {
    let workdir = tempfile::tempdir().unwrap();

    // 1. apiKey billing is refused and announced via talk_ai_answer + talk_ai_status.
    {
        let pid_file = workdir.path().join("api_key.pid");
        let ui = Ui::with(setup_with_fake_codex(
            "billing-api-key",
            Some(pid_file.clone()),
            false,
        ));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("apiKey rejection", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed"
        });
        let status = ui.ok("/get/data/talk_ai_status", None);
        assert_eq!(status["error"], "talk_codex_api_key_rejected");
        let answers = ui.on(0, "/run/talk_ai_answer");
        assert!(
            answers.iter().any(|n| {
                n["result"]["text"]
                    .as_str()
                    .is_some_and(|t| t.contains("API key") && t.contains("subscription"))
            }),
            "expected spoken/UI notice explaining API key rejection, got: {answers:?}"
        );
        // Child process must be terminated and reaped after refusal.
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
        wait_until("apiKey child reaped", || !process_alive(pid));
        ui.stop();
    }

    // 2. Signed-out Codex account is refused with talk_codex_auth_required.
    {
        let ui = Ui::with(setup_with_fake_codex("billing-signed-out", None, false));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("auth required", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed"
        });
        assert_eq!(
            ui.ok("/get/data/talk_ai_status", None)["error"],
            "talk_codex_auth_required"
        );
        ui.stop();
    }

    // 3. Missing codex binary reports talk_codex_not_installed.
    {
        let mut setup = Setup::default();
        setup.services.talk_ai.codex_spawn = Arc::new(|| ChildSpawnConfig {
            program: PathBuf::from("nonexistent-astarot-codex-binary-for-core-test"),
            args: Vec::new(),
            working_dir: None,
            base_env: None,
            extra_env: Vec::new(),
        });
        let ui = Ui::with(setup);
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("not installed", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed"
        });
        assert_eq!(
            ui.ok("/get/data/talk_ai_status", None)["error"],
            "talk_codex_not_installed"
        );
        ui.stop();
    }

    // 4. OPENAI_API_KEY in parent environment is stripped before spawning child.
    {
        let ui = Ui::with(setup_with_fake_codex("assert-no-openai-key", None, true));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("ready with stripped key", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        ui.ok("/set/disable/talk_ai", None);
        ui.stop();
    }
}

#[test]
fn approval_ui_only_secret_guard_single_shot_screen_and_full_completion() {
    let workdir = tempfile::tempdir().unwrap();
    let ui = Ui::with(setup_with_fake_codex("approval-and-input", None, false));
    enable_codex(&ui, workdir.path(), "workspace_write");

    let started = start_codex(&ui, workdir.path(), "workspace_write");
    assert_eq!(started["status"], 200);
    let session_id = started["result"]["session_id"].as_u64().unwrap();
    wait_until("codex ready", || {
        ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
    });

    // Continuous screen sharing is refused with talk_screen_single_shot_only.
    let cont_screen = ui.request(
        "/set/enable/talk_ai_screen",
        Some(json!({
            "session_id": session_id,
            "destination": "stdio://codex-app-server",
            "source": "window",
            "consent": { "screen": true },
            "indicator_visible": true
        })),
    );
    assert_eq!(error_code(&cont_screen), "talk_screen_single_shot_only");

    // Explicit single-shot screen capture succeeds when audio output is not shared.
    let shot = ui.ok(
        "/run/talk_ai_capture_screen_once",
        Some(json!({
            "session_id": session_id,
            "destination": "stdio://codex-app-server",
            "source": "window",
            "consent": { "screen": true },
            "indicator_visible": true
        })),
    );
    assert_eq!(shot["captured"], true);
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["pending_screen_shot"], true);

    // Start the turn; staged single-shot image is consumed.
    let turn = ui.ok(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "Run the test suite and summarize." })),
    );
    assert_eq!(turn["action"], "started");
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["pending_screen_shot"], false);

    // Wait for command execution approval request.
    wait_until("command approval pending", || {
        let s = ui.ok("/get/data/talk_ai_codex_status", None);
        s["task_state"] == "needs_input"
            && s["pending_approval"]["request_id"] == "srv_cmd_1"
    });

    // Voice cannot accept an approval request!
    let voice_accept = ui.request(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "はい", "source": "ptt" })),
    );
    assert_eq!(error_code(&voice_accept), "talk_codex_approval_ui_only");

    // Voice repeat keeps approval pending.
    let voice_repeat = ui.ok(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "もう一度", "source": "ptt" })),
    );
    assert_eq!(voice_repeat["action"], "repeated");

    // Session-wide grant is rejected at the IPC boundary.
    let session_grant = ui.request(
        "/set/data/talk_ai_codex_approval",
        Some(json!({
            "session_id": session_id,
            "request_id": "srv_cmd_1",
            "decision": "acceptForSession"
        })),
    );
    assert_eq!(session_grant["status"], 400);

    // Explicit UI single-use accept resolves command approval.
    let accepted = ui.ok(
        "/set/data/talk_ai_codex_approval",
        Some(json!({
            "session_id": session_id,
            "request_id": "srv_cmd_1",
            "decision": "accept"
        })),
    );
    assert_eq!(accepted["decision"], "accept");

    // Next arrives fileChange approval (id 901); voice decline IS permitted.
    wait_until("file change approval pending", || {
        let s = ui.ok("/get/data/talk_ai_codex_status", None);
        s["task_state"] == "needs_input" && s["pending_approval"]["request_id"] == 901
    });
    let voice_decline = ui.ok(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "拒否", "source": "ptt" })),
    );
    assert_eq!(voice_decline["action"], "declined");

    // Permissions escalation (902) and MCP elicitation (srv_mcp_1) are auto-declined,
    // advancing straight to the user-input request (srv_input_1, containing isSecret: true).
    wait_until("user input pending", || {
        let s = ui.ok("/get/data/talk_ai_codex_status", None);
        s["task_state"] == "needs_input"
            && s["pending_user_input"]["request_id"] == "srv_input_1"
    });
    let secret_status = ui.ok("/get/data/talk_ai_codex_status", None);
    assert_eq!(secret_status["pending_user_input"]["has_secret"], true);

    // Voice input is rejected for secret questions.
    let voice_secret = ui.request(
        "/set/data/talk_ai_turn",
        Some(json!({ "session_id": session_id, "text": "my-passphrase", "source": "ptt" })),
    );
    assert_eq!(error_code(&voice_secret), "talk_codex_secret_ui_only");

    // Explicit UI submission resolves user input and lets the turn finish.
    let submitted = ui.ok(
        "/set/data/talk_ai_codex_user_input",
        Some(json!({
            "session_id": session_id,
            "request_id": "srv_input_1",
            "answers": {
                "q_target": ["JSON"],
                "q_pass": ["secret-passphrase-never-logged"]
            }
        })),
    );
    assert_eq!(submitted["submitted"], true);

    wait_until("turn completed", || {
        ui.ok("/get/data/talk_ai_codex_status", None)["task_state"] == "done"
    });
    wait_until("completion answer spoken", || {
        ui.on(0, "/run/talk_ai_answer").iter().any(|n| {
            n["result"]["text"]
                .as_str()
                .is_some_and(|t| t.contains("Finished updating the files."))
        })
    });

    let log_path = ui.dir.join("logs").join("process.log");
    ui.ok("/set/disable/talk_ai", None);
    ui.stop();

    // Verify neither the secret user input nor command/conversation text was logged.
    if let Ok(log_text) = std::fs::read_to_string(&log_path) {
        assert!(!log_text.contains("secret-passphrase-never-logged"), "secret input leaked into process.log");
        assert!(!log_text.contains("Run the test suite and summarize."), "turn text leaked into process.log");
        assert!(!log_text.contains("Finished updating the files."), "answer text leaked into process.log");
    }
}

#[test]
fn steer_local_status_speech_interrupt_cancel_turn_new_thread_and_non_steerable_queue() {
    let workdir = tempfile::tempdir().unwrap();

    // Part 1: steer, local status, speech-only interrupt, cancel turn, new thread.
    {
        let ui = Ui::with(setup_with_fake_codex("steer-and-interrupt", None, false));
        enable_codex(&ui, workdir.path(), "read_only");
        let started = start_codex(&ui, workdir.path(), "read_only");
        let session_id = started["result"]["session_id"].as_u64().unwrap();
        wait_until("ready", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });

        let turn = ui.ok(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "Check crate layout." })),
        );
        assert_eq!(turn["action"], "started");
        wait_until("running", || {
            ui.ok("/get/data/talk_ai_codex_status", None)["task_state"] == "running"
        });

        // Speech interrupt stops playback only; Codex task stays running!
        assert_eq!(
            ui.ok("/set/data/talk_ai_interrupt", Some(json!({ "session_id": session_id }))),
            true
        );
        assert_eq!(
            ui.ok("/get/data/talk_ai_codex_status", None)["task_state"],
            "running"
        );

        // Local status query answers immediately without cancelling or steering.
        let status_q = ui.ok(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "進捗どう？", "source": "ptt" })),
        );
        assert_eq!(status_q["action"], "status");

        // Follow-up utterance steers via turn/steer and echoes confirmation.
        let steered = ui.ok(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "Also inspect docs.", "source": "ptt" })),
        );
        assert_eq!(steered["action"], "steered");
        wait_until("steer echo spoken", || {
            ui.on(0, "/run/talk_ai_answer").iter().any(|n| {
                n["result"]["text"]
                    .as_str()
                    .is_some_and(|t| t.contains("Also inspect docs."))
            })
        });

        // Starting a new thread while a turn is running is refused with talk_turn_busy.
        let busy_new = ui.request(
            "/set/data/talk_ai_codex_new_thread",
            Some(json!({ "session_id": session_id })),
        );
        assert_eq!(error_code(&busy_new), "talk_turn_busy");

        // Local cancel interrupts the active turn while keeping the session ready.
        let cancel = ui.ok(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "キャンセル", "source": "ptt" })),
        );
        assert_eq!(cancel["action"], "cancel");
        wait_until("turn interrupted", || {
            ui.ok("/get/data/talk_ai_codex_status", None)["task_state"] == "done"
        });
        assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "ready");

        // Now new_thread succeeds and resets task_state to idle.
        let new_thr = ui.ok(
            "/set/data/talk_ai_codex_new_thread",
            Some(json!({ "session_id": session_id })),
        );
        assert_eq!(new_thr["thread_id"], "thr_01");
        assert_eq!(ui.ok("/get/data/talk_ai_codex_status", None)["task_state"], "idle");

        ui.ok("/set/disable/talk_ai", None);
        ui.stop();
    }

    // Part 2: non-steerable turn holds follow-up in single-slot next-turn queue.
    {
        let ui = Ui::with(setup_with_fake_codex("non-steerable", None, false));
        enable_codex(&ui, workdir.path(), "read_only");
        let started = start_codex(&ui, workdir.path(), "read_only");
        let session_id = started["result"]["session_id"].as_u64().unwrap();
        wait_until("ready", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });

        ui.ok(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "Run review." })),
        );
        wait_until("running", || {
            ui.ok("/get/data/talk_ai_codex_status", None)["task_state"] == "running"
        });

        let queued = ui.ok(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "Check formatting too." })),
        );
        assert_eq!(queued["action"], "queued_next_turn");
        assert_eq!(
            ui.ok("/get/data/talk_ai_codex_status", None)["queued_next_turn"],
            true
        );

        ui.ok("/set/disable/talk_ai", None);
        ui.stop();
    }
}

#[test]
fn manual_trigger_default_opt_in_open_mic_own_speech_only_and_shared_output_refusal() {
    let workdir = tempfile::tempdir().unwrap();
    let ui = Ui::with(setup_with_fake_codex("steer-and-interrupt", None, false));
    enable_codex(&ui, workdir.path(), "read_only");

    let started = start_codex(&ui, workdir.path(), "read_only");
    let session_id = started["result"]["session_id"].as_u64().unwrap();
    wait_until("ready", || {
        ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
    });

    // Enable playback audio on default local headphones.
    ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({ "session_id": session_id, "indicator_visible": true })),
    );

    // 1. Default input_trigger is "manual": open-mic ASR final is NOT auto-dispatched to Codex.
    ui.backend
        .core()
        .process_message(&MIC, "thinking out loud", Some("English"), None, None, None);
    assert_eq!(
        ui.ok("/get/data/talk_ai_codex_status", None)["task_state"],
        "idle",
        "manual trigger must not auto-dispatch open-mic speech"
    );

    // 2. Speaker and OCR are never routed to Codex even when open_mic is enabled.
    // Stop and restart with open_mic enabled (changing trigger stops active session).
    ui.ok("/set/data/talk_ai_codex_input_trigger", Some(json!("open_mic")));
    let started2 = start_codex(&ui, workdir.path(), "read_only");
    let session_id2 = started2["result"]["session_id"].as_u64().unwrap();
    wait_until("ready open_mic", || {
        ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
    });
    ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({ "session_id": session_id2, "indicator_visible": true })),
    );

    ui.backend
        .core()
        .process_message(&SPEAKER, "other speaker message", Some("English"), None, None, None);
    ui.backend
        .core()
        .process_message(&OCR, "screen chat line", Some("English"), None, None, None);
    assert_eq!(
        ui.ok("/get/data/talk_ai_codex_status", None)["task_state"],
        "idle",
        "speaker and OCR must never dispatch Codex tasks"
    );

    // Own microphone utterance DOES dispatch when open_mic is explicitly enabled.
    ui.backend
        .core()
        .process_message(&MIC, "inspect Cargo.toml", Some("English"), None, None, None);
    wait_until("open_mic dispatched turn", || {
        ui.ok("/get/data/talk_ai_codex_status", None)["task_state"] == "running"
    });

    // Proxy conversation cannot start while Codex Talk AI is open (mutually exclusive).
    ui.ok(
        "/set/data/experimental_features",
        Some(json!({ "talk_ai_conversation": true, "talk_ai_codex": true, "talk_ai_proxy": true })),
    );
    let proxy_refused = ui.request(
        "/set/enable/talk_ai_proxy",
        Some(json!({
            "backend": "openai",
            "destination": "https://api.openai.com/v1",
            "consent": { "proxy": true },
            "virtual_mic_ack": true,
            "indicator_visible": true
        })),
    );
    assert_eq!(error_code(&proxy_refused), "talk_already_running");

    ui.ok("/set/disable/talk_ai", None);

    // 3. Single-shot screen capture is refused while speech output is shared to a virtual mic.
    let started3 = start_codex(&ui, workdir.path(), "read_only");
    let session_id3 = started3["result"]["session_id"].as_u64().unwrap();
    wait_until("ready for shared output check", || {
        ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
    });
    ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({
            "session_id": session_id3,
            "indicator_visible": true,
            "output": "CABLE Input (VB-Audio Virtual Cable)",
            "share_output": true
        })),
    );
    let shared_shot = ui.request(
        "/run/talk_ai_capture_screen_once",
        Some(json!({
            "session_id": session_id3,
            "destination": "stdio://codex-app-server",
            "source": "window",
            "consent": { "screen": true },
            "indicator_visible": true
        })),
    );
    assert_eq!(error_code(&shared_shot), "talk_vision_unavailable");

    ui.ok("/set/disable/talk_ai", None);
    ui.stop();
}

#[test]
fn quota_limit_halts_immediately_with_zero_retries_and_zero_paid_fallback() {
    let workdir = tempfile::tempdir().unwrap();

    // 1. Blocked at startup (`account/rateLimits/read`).
    {
        let ui = Ui::with(setup_with_fake_codex("rate-limited", None, false));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("startup rate limited", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed"
        });
        assert_eq!(
            ui.ok("/get/data/talk_ai_status", None)["error"],
            "talk_codex_rate_limited"
        );
        // Provider stays codex: never falls back to paid API.
        assert_eq!(ui.ok("/get/data/talk_ai_provider", None), "codex");
        ui.stop();
    }

    // 2. Mid-turn usageLimitExceeded halts session with zero retries and zero paid fallback.
    {
        let ui = Ui::with(setup_with_fake_codex("turn-failed", None, false));
        enable_codex(&ui, workdir.path(), "read_only");
        let started = start_codex(&ui, workdir.path(), "read_only");
        let session_id = started["result"]["session_id"].as_u64().unwrap();
        wait_until("ready", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        let _ = ui.request(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "Do work." })),
        );
        wait_until("mid-turn rate limited", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed"
        });
        assert_eq!(
            ui.ok("/get/data/talk_ai_status", None)["error"],
            "talk_codex_rate_limited"
        );
        assert_eq!(ui.ok("/get/data/talk_ai_provider", None), "codex");
        ui.stop();
    }
}

#[test]
fn child_process_cleanup_on_stop_flag_off_consent_revoke_shutdown_and_crash() {
    let workdir = tempfile::tempdir().unwrap();

    // 1. Clean stop via `/set/disable/talk_ai` kills and reaps the child immediately.
    {
        let pid_file = workdir.path().join("stop.pid");
        let ui = Ui::with(setup_with_fake_codex(
            "steer-and-interrupt",
            Some(pid_file.clone()),
            false,
        ));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("ready", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
        assert!(process_alive(pid), "child must be alive while session is ready");

        ui.ok("/set/disable/talk_ai", None);
        assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle");
        wait_until("child terminated after disable", || !process_alive(pid));
        ui.stop();
    }

    // 2. Turning off `talk_ai_codex` while `talk_ai_conversation` stays on stops and kills child.
    {
        let pid_file = workdir.path().join("flag_off.pid");
        let ui = Ui::with(setup_with_fake_codex(
            "steer-and-interrupt",
            Some(pid_file.clone()),
            false,
        ));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("ready", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();

        ui.ok(
            "/set/data/experimental_features",
            Some(json!({ "talk_ai_conversation": true, "talk_ai_codex": false })),
        );
        assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle");
        wait_until("child terminated on flag off", || !process_alive(pid));
        ui.stop();
    }

    // 3. Revoking `TALK_AI_CODEX_CONSENT` stops and kills child.
    {
        let pid_file = workdir.path().join("consent_off.pid");
        let ui = Ui::with(setup_with_fake_codex(
            "steer-and-interrupt",
            Some(pid_file.clone()),
            false,
        ));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("ready", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();

        ui.ok("/set/data/talk_ai_codex_consent", Some(json!(false)));
        assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle");
        wait_until("child terminated on consent revoke", || !process_alive(pid));
        ui.stop();
    }

    // 4. Core shutdown (Stop All / app exit) kills and reaps child.
    {
        let pid_file = workdir.path().join("shutdown.pid");
        let ui = Ui::with(setup_with_fake_codex(
            "steer-and-interrupt",
            Some(pid_file.clone()),
            false,
        ));
        enable_codex(&ui, workdir.path(), "read_only");
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("ready", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();

        ui.stop();
        wait_until("child terminated on core shutdown", || !process_alive(pid));
    }

    // 5. Abnormal child crash mid-turn cleans up state, reaps process, and allows fresh restart.
    {
        let pid_file = workdir.path().join("crash.pid");
        let crashed_once = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&crashed_once);
        let pid_for_spawn = pid_file.clone();
        let mut setup = Setup::default();
        setup.services.talk_ai.codex_spawn = Arc::new(move || {
            let scenario = if !flag.swap(true, Ordering::AcqRel) {
                "crash-mid-turn"
            } else {
                "steer-and-interrupt"
            };
            ChildSpawnConfig {
                program: PathBuf::from(FAKE_CODEX),
                args: vec![
                    "--scenario".to_string(),
                    scenario.to_string(),
                    "--pid-file".to_string(),
                    pid_for_spawn.to_string_lossy().into_owned(),
                ],
                working_dir: None,
                base_env: None,
                extra_env: Vec::new(),
            }
        });
        let ui = Ui::with(setup);
        enable_codex(&ui, workdir.path(), "read_only");
        let started = start_codex(&ui, workdir.path(), "read_only");
        let session_id = started["result"]["session_id"].as_u64().unwrap();
        wait_until("ready before crash", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        let crash_pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();

        let _ = ui.request(
            "/set/data/talk_ai_turn",
            Some(json!({ "session_id": session_id, "text": "Crash now." })),
        );
        wait_until("disconnected after crash", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed"
        });
        assert_eq!(
            ui.ok("/get/data/talk_ai_status", None)["error"],
            "talk_codex_disconnected"
        );
        wait_until("crashed child reaped", || !process_alive(crash_pid));

        // Restarting cleanly succeeds with a new child process.
        assert_eq!(start_codex(&ui, workdir.path(), "read_only")["status"], 200);
        wait_until("ready after restart", || {
            ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready"
        });
        let restart_pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
        assert_ne!(restart_pid, crash_pid);

        ui.ok("/set/disable/talk_ai", None);
        wait_until("restarted child terminated", || !process_alive(restart_pid));
        ui.stop();
    }
}
