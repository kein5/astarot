//! Bilingual EN/JA contract tests for `astarot-cli` (ADR-029, PR 7).
//!
//! Verifies `--lang en|ja`, live `UI_LANGUAGE` inheritance, and invariant English `schema`,
//! `error.code`, enum values, and exit codes across languages.

use astarot_core::backend::{Backend, Options, Sink};
use astarot_core::config::{Environment, Platform, keys, secrets::MemoryStore};
use astarot_core::controller::live::transport::LiveIpcHost;
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn start_live_backend(dir: &Path) -> Backend {
    let env = Environment {
        version: "0.11.0-test".into(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform: Platform::current(),
        compute_devices: vec![json!({"device": "cpu", "device_index": 0, "device_name": "CPU"})],
        devices: None,
        websocket_token: Some("test-ws-token".into()),
    };
    let mut options = Options::new(env);
    options.services.secret_store = Arc::new(|_| MemoryStore::new());
    let backend = Backend::start(
        options,
        Sink {
            line: Arc::new(|_| {}),
            exit: Arc::new(|_| {}),
        },
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !backend.is_ready() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    backend
}

fn cli_env(dir: &Path, args: &[&str], env_lang: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .env("LC_ALL", env_lang)
        .env("LANG", env_lang)
        .arg("--config-dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("run astarot-cli")
}

fn parse_json(out: &Output) -> Value {
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("invalid JSON ({e}):\nstdout: {text}\nstderr: {}", String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn live_mcp_help_excludes_json_in_both_languages() {
    let dir = tempfile::tempdir().unwrap();
    for (lang, warning) in [("en", "do not use --json"), ("ja", "--jsonは付けないでください")] {
        let help = cli_env(dir.path(), &["--lang", lang, "--help"], "en_US.UTF-8");
        let text = String::from_utf8_lossy(&help.stdout);
        assert!(text.lines().any(|line| line.trim_start().starts_with("live mcp") && line.contains(warning)));
        let out = cli_env(dir.path(), &["--lang", lang, "--mode", "live", "--json", "live", "mcp"], "en_US.UTF-8");
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(parse_json(&out)["error"]["code"], "Usage");
    }
}

#[test]
fn help_and_pre_connect_errors_localize_while_codes_and_exit_codes_stay_invariant() {
    let dir = tempfile::tempdir().unwrap();

    // --help localizes between English and Japanese.
    let help_en = cli_env(dir.path(), &["--lang", "en", "--help"], "en_US.UTF-8");
    let help_ja = cli_env(dir.path(), &["--lang", "ja", "--help"], "en_US.UTF-8");
    assert_eq!(help_en.status.code(), Some(0));
    assert_eq!(help_ja.status.code(), Some(0));
    let en_text = String::from_utf8_lossy(&help_en.stdout);
    let ja_text = String::from_utf8_lossy(&help_ja.stdout);
    assert!(en_text.contains("Exit codes:"));
    assert!(ja_text.contains("終了コード:"));

    // Usage error (exit 2) honors --lang even before command dispatch.
    let usage_en = cli_env(dir.path(), &["--lang", "en", "--json", "--unknown-flag"], "en_US.UTF-8");
    let usage_ja = cli_env(dir.path(), &["--lang", "ja", "--json", "--unknown-flag"], "en_US.UTF-8");
    assert_eq!(usage_en.status.code(), Some(2));
    assert_eq!(usage_ja.status.code(), Some(2));
    let u_en = parse_json(&usage_en);
    let u_ja = parse_json(&usage_ja);
    assert_eq!(u_en["schema"], json!("astarot-cli-2"));
    assert_eq!(u_ja["schema"], json!("astarot-cli-2"));
    assert_eq!(u_en["error"]["code"], json!("Usage"));
    assert_eq!(u_ja["error"]["code"], json!("Usage"));
    assert_ne!(u_en["error"]["message"], u_ja["error"]["message"]);
    assert!(u_ja["error"]["message"].as_str().unwrap().contains("引数"));

    // Pre-connect LiveUnavailable error (exit 5) keeps code & exit invariant while localizing message.
    let live_en = cli_env(dir.path(), &["--lang", "en", "--mode", "live", "--json", "live", "status"], "en_US.UTF-8");
    let live_ja = cli_env(dir.path(), &["--lang", "ja", "--mode", "live", "--json", "live", "status"], "en_US.UTF-8");
    assert_eq!(live_en.status.code(), Some(5));
    assert_eq!(live_ja.status.code(), Some(5));
    let l_en = parse_json(&live_en);
    let l_ja = parse_json(&live_ja);
    assert_eq!(l_en["error"]["code"], json!("LiveUnavailable"));
    assert_eq!(l_ja["error"]["code"], json!("LiveUnavailable"));
    assert!(l_ja["error"]["message"].as_str().unwrap().contains("ライブモード"));

    // Environment locale LC_ALL=ja_JP.UTF-8 selects Japanese when --lang is omitted.
    let env_ja = cli_env(dir.path(), &["--json", "plan", "show", "id:999"], "ja_JP.UTF-8");
    assert_eq!(env_ja.status.code(), Some(3));
    let e_ja = parse_json(&env_ja);
    assert_eq!(e_ja["error"]["code"], json!("NotFound"));
    assert!(e_ja["error"]["message"].as_str().unwrap().contains("見つかりません"));
}

#[test]
fn live_mode_inherits_connected_app_ui_language_and_keeps_machine_fields_english() {
    let dir = tempfile::tempdir().unwrap();
    let backend = start_live_backend(dir.path());
    let core = backend.core();
    core.config().write(keys::UI_LANGUAGE, "ja".to_owned()).unwrap();
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH, true)
        .unwrap();
    let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
    assert!(host.sync().unwrap());

    // App UI_LANGUAGE is "ja", host env is en_US.UTF-8, --lang is omitted -> Japanese error message.
    core.live().update_editor_state(Some(0), true);
    let dirty_auto = cli_env(
        dir.path(),
        &["--mode", "live", "--json", "plan", "apply", "default"],
        "en_US.UTF-8",
    );
    assert_eq!(dirty_auto.status.code(), Some(4));
    let d_auto = parse_json(&dirty_auto);
    assert_eq!(d_auto["schema"], json!("astarot-cli-2"));
    assert_eq!(d_auto["error"]["code"], json!("EditorDirty"));
    assert!(d_auto["error"]["message"].as_str().unwrap().contains("未保存"));

    // Explicit --lang en overrides the connected app's Japanese UI_LANGUAGE.
    let dirty_en = cli_env(
        dir.path(),
        &["--lang", "en", "--mode", "live", "--json", "plan", "apply", "default"],
        "ja_JP.UTF-8",
    );
    assert_eq!(dirty_en.status.code(), Some(4));
    let d_en = parse_json(&dirty_en);
    assert_eq!(d_en["error"]["code"], json!("EditorDirty"));
    assert!(d_en["error"]["message"].as_str().unwrap().contains("unsaved"));

    // WorkflowBusy keeps invariant error.code and details.reasons enum while localizing message.
    core.config().write(keys::ENABLE_TRANSLATION, true).unwrap();
    let busy_ja = cli_env(
        dir.path(),
        &["--mode", "live", "--json", "plan", "apply", "default"],
        "en_US.UTF-8",
    );
    let busy_en = cli_env(
        dir.path(),
        &["--lang", "en", "--mode", "live", "--json", "plan", "apply", "default"],
        "en_US.UTF-8",
    );
    assert_eq!(busy_ja.status.code(), Some(5));
    assert_eq!(busy_en.status.code(), Some(5));
    let b_ja = parse_json(&busy_ja);
    let b_en = parse_json(&busy_en);
    assert_eq!(b_ja["error"]["code"], b_en["error"]["code"]);
    assert_eq!(b_ja["error"]["details"], b_en["error"]["details"]);
    assert!(b_ja["error"]["message"].as_str().unwrap().contains("稼働中"));

    host.stop();
    backend.kill_and_wait(Duration::from_secs(3));
}
