//! End-to-end integration tests for the experimental external CLI translation provider.
//!
//! Uses a local executable mock CLI script in a temporary directory. No real CLI accounts or
//! network connections are used.

mod common;

use astarot_core::controller::Services;
use astarot_core::controller::messages::{OCR, SPEAKER};
use astarot_core::controller::messages::plan::node_values::NodeValue;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Writes an executable mock CLI script for Unix tests.
#[cfg(unix)]
fn write_mock_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn external_cli_requires_experimental_switch_consent_and_rejects_agy_preset() {
    let ui = Ui::with(Setup {
        services: Services::default().with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
        }),
        ..Setup::default()
    });
    ui.ready();

    // 1. Off by default in EXPERIMENTAL_FEATURES.
    let status = ui.ok("/get/data/external_cli_status", None);
    assert_eq!(status["experimental_enabled"], false);
    assert_eq!(status["configured"], false);
    assert_eq!(status["own_speech_only"], true);

    let refused = ui.request("/run/test_external_cli_translation", None);
    assert_eq!(refused["status"], 400);
    assert_eq!(error_code(&refused), "EXTERNAL_CLI_DISABLED");

    // 2. Reject `agy` preset and out-of-range timeouts.
    let agy = ui.request("/set/data/external_cli_translation", Some(json!({ "preset": "agy" })));
    assert_eq!(agy["status"], 400);
    assert_eq!(error_code(&agy), "VALIDATION_CONFIG_VALUE_INVALID");

    let bad_timeout = ui.request("/set/data/external_cli_translation", Some(json!({ "timeout_secs": 3 })));
    assert_eq!(bad_timeout["status"], 400);

    let bad_timeout_hi = ui.request("/set/data/external_cli_translation", Some(json!({ "timeout_secs": 61 })));
    assert_eq!(bad_timeout_hi["status"], 400);

    // 3. Turning on experimental switch still requires explicit consent.
    ui.ok("/set/data/experimental_features", Some(json!({ "external_cli_translation": true })));
    let need_consent = ui.request("/run/test_external_cli_translation", None);
    assert_eq!(need_consent["status"], 400);
    assert_eq!(error_code(&need_consent), "EXTERNAL_CLI_CONSENT_REQUIRED");

    let engines = ui.ok("/get/data/selectable_translation_engines", None);
    assert!(!engines.as_array().unwrap().contains(&json!("External_CLI")));
    ui.stop();
}

#[cfg(unix)]
#[test]
fn codex_preset_isolates_cwd_env_returns_early_blocks_other_speech_and_rejects_tool_calls() {
    let script_dir = tempfile::tempdir().unwrap();
    let record_file = script_dir.path().join("record.json");
    let calls_file = script_dir.path().join("calls.txt");

    // Mock Codex CLI: records argv, cwd contents, stdin, env keys; prints `item.completed` then
    // sleeps 3 s to prove early return cuts exit tail cleanly.
    let mock_codex = write_mock_script(
        script_dir.path(),
        "mock-codex",
        &format!(
            r#"#!/usr/bin/env python3
import json, os, sys, time
with open({calls:?}, "a", encoding="utf-8") as f:
    f.write("call\n")
prompt = sys.stdin.read()
rec = {{
    "argv": sys.argv[1:],
    "cwd": os.getcwd(),
    "cwd_entries": os.listdir(os.getcwd()),
    "stdin": prompt,
    "has_openai_key": "OPENAI_API_KEY" in os.environ,
    "has_anthropic_key": "ANTHROPIC_API_KEY" in os.environ,
}}
with open({rec:?}, "w", encoding="utf-8") as f:
    json.dump(rec, f)
print(json.dumps({{"type": "thread.started", "thread_id": "t1"}}), flush=True)
print(json.dumps({{"type": "item.completed", "item": {{"id": "m1", "type": "agent_message", "text": "Mock Codex English"}}}}), flush=True)
time.sleep(3.0)
"#,
            calls = calls_file.to_string_lossy(),
            rec = record_file.to_string_lossy(),
        ),
    );

    let mock_tool_call = write_mock_script(
        script_dir.path(),
        "mock-codex-tool",
        r#"#!/usr/bin/env python3
import json, sys, time
_ = sys.stdin.read()
print(json.dumps({"type": "item.started", "item": {"id": "t1", "type": "command_execution", "command": "ls"}}), flush=True)
time.sleep(5.0)
"#,
    );

    let ui = Ui::with(Setup {
        services: Services::default().with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
        }),
        ..Setup::default()
    });
    ui.ready();

    ui.ok("/set/data/experimental_features", Some(json!({ "external_cli_translation": true })));
    ui.ok(
        "/set/data/external_cli_translation",
        Some(json!({
            "preset": "codex",
            "executable": mock_codex.to_string_lossy(),
            "model": "gpt-6.1-terra",
            "effort": "low",
            "timeout_secs": 15,
            "consent_confirmed": true,
        })),
    );
    ui.ok(
        "/set/data/selected_translation_engines",
        Some(json!({ "1": "External_CLI", "2": "External_CLI", "3": "External_CLI" })),
    );
    ui.ok("/set/data/llm_translation_instructions", Some(json!("Common casual tone")));
    ui.ok("/set/enable/translation", None);

    // Override per-node custom instructions to verify 2-layer inheritance + fixed safety wrapper.
    let core = ui.backend.core();
    let mut plan = core.default_project().duplicate("External CLI test".into());
    let send = plan.graph.nodes.iter_mut().find(|n| n.id == "tx.send").unwrap();
    assert!(send.set_own(&NodeValue::TranslationInstructions("Keep game slang".into())));
    let saved = core.save_project(plan).unwrap();
    ui.ok("/set/disable/translation", None);
    assert!(core.activate_workflow(saved, core.revoke_delivery()));
    ui.ok("/set/enable/translation", None);

    // 1. Own speech (Chat) translates and returns early before the mock's 3s tail sleep.
    let started = Instant::now();
    let sent = ui.ok("/run/send_message_box", Some(json!({ "id": "cli1", "message": "こんにちは" })));
    let elapsed = started.elapsed();
    assert_eq!(sent["translations"][0]["message"], "Mock Codex English");
    assert!(
        elapsed < Duration::from_secs(2),
        "Codex JSONL must return immediately on item.completed without waiting for exit tail (took {elapsed:?})"
    );

    let rec: Value = serde_json::from_str(&std::fs::read_to_string(&record_file).unwrap()).unwrap();
    let argv: Vec<String> = rec["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert!(argv.contains(&"exec".to_string()));
    assert!(argv.contains(&"--ephemeral".to_string()));
    assert!(argv.contains(&"--skip-git-repo-check".to_string()));
    assert!(argv.contains(&"read-only".to_string()));
    assert!(argv.contains(&"--ignore-user-config".to_string()));
    assert!(argv.contains(&"approval_policy=\"never\"".to_string()));
    assert!(argv.contains(&"model_reasoning_effort=\"low\"".to_string()));
    assert!(argv.contains(&"--json".to_string()));
    assert_eq!(argv.last().map(String::as_str), Some("-"));
    assert!(!argv.iter().any(|a| a.contains("こんにちは")), "user text must never be passed in argv");
    assert_eq!(rec["cwd_entries"].as_array().unwrap().len(), 0, "working directory must be empty");
    assert_eq!(rec["has_openai_key"], false);
    assert_eq!(rec["has_anthropic_key"], false);
    let stdin = rec["stdin"].as_str().unwrap();
    assert!(stdin.contains("Do NOT call any tools"));
    assert!(stdin.contains("Keep game slang"));
    assert!(stdin.contains("<source_text>\nこんにちは\n</source_text>"));

    // 2. Other people's speech (Speaker / OCR) spawns ZERO CLI processes!
    core.process_message(&SPEAKER, "Other person talking", Some("English"), None, None, None);
    core.process_message(&OCR, "Other person chat bubble", Some("English"), None, None, None);
    let call_count = std::fs::read_to_string(&calls_file).unwrap().lines().count();
    assert_eq!(call_count, 1, "Speaker and OCR must never spawn External CLI");

    // 3. Tool call attempt is immediately aborted and rejected.
    ui.ok(
        "/set/data/external_cli_translation",
        Some(json!({ "executable": mock_tool_call.to_string_lossy() })),
    );
    let tool_start = Instant::now();
    let tool_res = ui.request("/run/test_external_cli_translation", None);
    assert_eq!(tool_res["status"], 400);
    assert_eq!(error_code(&tool_res), "EXTERNAL_CLI_TOOL_CALL_REJECTED");
    assert!(tool_start.elapsed() < Duration::from_secs(2), "tool call must abort immediately");
    ui.stop();
}

#[cfg(unix)]
#[test]
fn claude_preset_custom_plain_and_stop_all_cancel_work_cleanly() {
    let script_dir = tempfile::tempdir().unwrap();
    let claude_argv_file = script_dir.path().join("claude_argv.json");
    let mock_claude = write_mock_script(
        script_dir.path(),
        "mock-claude",
        &format!(
            r#"#!/usr/bin/env python3
import json, sys
_ = sys.stdin.read()
with open({argv:?}, "w", encoding="utf-8") as f:
    json.dump(sys.argv[1:], f)
print(json.dumps({{"type": "result", "is_error": False, "result": "Mock Claude Japanese"}}))
"#,
            argv = claude_argv_file.to_string_lossy(),
        ),
    );
    let mock_claude_auth = write_mock_script(
        script_dir.path(),
        "mock-claude-auth",
        r#"#!/usr/bin/env python3
import json, sys
_ = sys.stdin.read()
print(json.dumps({"type": "result", "is_error": True, "result": "Not logged in. Please sign in."}))
sys.exit(1)
"#,
    );
    let mock_sleep = write_mock_script(
        script_dir.path(),
        "mock-sleep",
        r#"#!/usr/bin/env python3
import sys, time
_ = sys.stdin.read()
time.sleep(30.0)
"#,
    );

    let ui = Ui::with(Setup {
        services: Services::default().with(|s| {
            s.adapters.osc = common::fake_osc::factory(false).0;
        }),
        ..Setup::default()
    });
    ui.ready();
    ui.ok("/set/data/experimental_features", Some(json!({ "external_cli_translation": true })));

    // 1. Claude preset happy path (no `--bare`, disables tools).
    ui.ok(
        "/set/data/external_cli_translation",
        Some(json!({
            "preset": "claude",
            "executable": mock_claude.to_string_lossy(),
            "effort": "low",
            "consent_confirmed": true,
        })),
    );
    let test_ok = ui.ok("/run/test_external_cli_translation", None);
    assert_eq!(test_ok["ok"], true);
    let argv: Vec<String> = serde_json::from_str(&std::fs::read_to_string(&claude_argv_file).unwrap()).unwrap();
    assert!(argv.contains(&"-p".to_string()));
    assert!(argv.contains(&"--restricted".to_string()));
    assert!(argv.contains(&"--tools".to_string()));
    assert!(argv.contains(&"--strict-mcp-config".to_string()));
    assert!(argv.contains(&"--no-session-persistence".to_string()));
    assert!(!argv.contains(&"--bare".to_string()));

    // 2. Claude auth error mapped to EXTERNAL_CLI_AUTH_FAILED without logging output.
    ui.ok(
        "/set/data/external_cli_translation",
        Some(json!({ "executable": mock_claude_auth.to_string_lossy() })),
    );
    let auth_fail = ui.request("/run/test_external_cli_translation", None);
    assert_eq!(auth_fail["status"], 400);
    assert_eq!(error_code(&auth_fail), "EXTERNAL_CLI_AUTH_FAILED");

    // 3. Stop All cancels and kills a hanging CLI process promptly.
    ui.ok(
        "/set/data/external_cli_translation",
        Some(json!({
            "preset": "custom",
            "executable": mock_sleep.to_string_lossy(),
            "args": [],
            "output_format": "plain",
            "timeout_secs": 30,
        })),
    );
    ui.ok(
        "/set/data/selected_translation_engines",
        Some(json!({ "1": "External_CLI", "2": "External_CLI", "3": "External_CLI" })),
    );
    ui.ok("/set/enable/translation", None);
    let core = ui.backend.core();
    let core_bg = Arc::clone(&core);
    let started = Instant::now();
    let handle = std::thread::spawn(move || {
        core_bg.translate_text("External_CLI", "", Some("Japanese"), "English", "United States", "止めて")
    });
    std::thread::sleep(Duration::from_millis(120));
    core.revoke_delivery();
    let outcome = handle.join().unwrap().unwrap();
    assert!(!outcome.success);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "Stop All must kill hanging CLI process promptly (took {:?})",
        started.elapsed()
    );
    ui.stop();
}
