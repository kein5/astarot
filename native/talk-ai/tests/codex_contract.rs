//! Protocol contract tests for `codex app-server` over stdio (Issue #3038, ADR-043).
//!
//! Every non-ignored test spawns the local `fake-codex-app-server` child process over real OS
//! stdio pipes so the suite runs deterministically on Linux and Windows without a Codex binary,
//! network access, or credentials.
//!
//! An opt-in `#[ignore]` live smoke test (`live_codex_app_server_handshake_and_billing_check`)
//! verifies the read-only handshake (`initialize`, `initialized`, `account/read`,
//! `account/rateLimits/read`) and `OPENAI_API_KEY` stripping against a locally installed `codex`
//! binary.

use astarot_talk_ai::codex::{
    AccountKind, BillingDisposition, ChildSpawnConfig, CodexClient, CodexError, CodexErrorKind,
    CodexEvent, PermissionProfile, ServerNotification, ServerRequest, SingleUseDecision,
    StdioChildTransport, SteerResult, ThreadStartConfig, ThreadStatus, TurnInput, TurnStatus,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

const FAKE_SERVER: &str = env!("CARGO_BIN_EXE_fake-codex-app-server");

fn spawn_mock(scenario: &str) -> CodexClient<StdioChildTransport> {
    let config = ChildSpawnConfig {
        program: PathBuf::from(FAKE_SERVER),
        args: vec!["--scenario".to_string(), scenario.to_string()],
        working_dir: None,
        base_env: None,
        extra_env: Vec::new(),
    };
    let transport = StdioChildTransport::spawn(&config).expect("spawn fake codex app-server");
    CodexClient::new(transport)
}

#[test]
fn session_start_approval_round_trip_user_input_and_completion() {
    let mut client = spawn_mock("approval-and-input");

    let init = client.initialize("astarot-test", "0.0.0").expect("initialize");
    assert_eq!(init.user_agent, "codex-cli/0.177.3-mock");

    let account = client.read_account().expect("account/read");
    assert_eq!(
        account.account,
        AccountKind::ChatGpt {
            plan_type: Some("plus".to_string())
        }
    );
    assert_eq!(account.billing_disposition(), BillingDisposition::SubscriptionAllowed);

    let limits = client.read_rate_limits().expect("account/rateLimits/read");
    assert_eq!(limits.ordinary_usage_allowed, Some(true));
    assert!(!limits.is_blocked());
    assert_eq!(limits.primary_used_percent, Some(12.5));

    let profile = PermissionProfile::WorkspaceWrite {
        writable_root: "/workspace".to_string(),
    };
    let thread = client
        .start_thread(&ThreadStartConfig {
            cwd: "/workspace".to_string(),
            profile: profile.clone(),
            model: None,
            developer_instructions: Some("Always ask before sending, purchasing, or deleting.".to_string()),
        })
        .expect("thread/start");
    assert_eq!(thread.thread_id, "thr_01");
    assert_eq!(thread.approvals_reviewer.as_deref(), Some("user"));
    assert_eq!(thread.approval_policy.as_deref(), Some("untrusted"));

    let turn = client
        .start_turn(
            &thread.thread_id,
            &[
                TurnInput::Text("Run the test suite and summarize.".to_string()),
                TurnInput::LocalImage {
                    path: "/tmp/single-shot.jpg".to_string(),
                },
            ],
            &profile,
        )
        .expect("turn/start");
    assert_eq!(turn.turn_id, "turn_01");
    assert_eq!(turn.status, TurnStatus::InProgress);

    let mut saw_started = false;
    let mut saw_plan = false;
    let mut saw_waiting_approval = false;
    let mut saw_waiting_user_input = false;
    let mut saw_secret_question = false;
    let mut saw_cmd_approval = false;
    let mut saw_file_approval = false;
    let mut saw_perm_approval = false;
    let mut saw_mcp_elicitation = false;
    let mut saw_delta = false;
    let mut saw_rate_limit_update = false;
    let mut completed_status = None;

    while completed_status.is_none() {
        match client.next_event().expect("next event") {
            CodexEvent::Notification(ServerNotification::TurnStarted { turn_id, .. }) => {
                assert_eq!(turn_id, "turn_01");
                saw_started = true;
            }
            CodexEvent::Notification(ServerNotification::TurnPlanUpdated { plan, .. }) => {
                assert_eq!(plan.len(), 2);
                saw_plan = true;
            }
            CodexEvent::Notification(ServerNotification::ThreadStatusChanged {
                status:
                    ThreadStatus::Active {
                        waiting_on_approval,
                        waiting_on_user_input,
                    },
                ..
            }) => {
                if waiting_on_approval {
                    saw_waiting_approval = true;
                }
                if waiting_on_user_input {
                    saw_waiting_user_input = true;
                }
            }
            CodexEvent::Request(ServerRequest::CommandExecutionApproval { id, params }) => {
                assert_eq!(params.command.as_deref(), Some("cargo test"));
                client
                    .respond_command_approval(&id, SingleUseDecision::Accept)
                    .expect("respond command approval");
                saw_cmd_approval = true;
            }
            CodexEvent::Request(ServerRequest::FileChangeApproval { id, params }) => {
                assert_eq!(params.grant_root.as_deref(), Some("/workspace"));
                client
                    .respond_file_change_approval(&id, SingleUseDecision::Decline)
                    .expect("respond file change approval");
                saw_file_approval = true;
            }
            CodexEvent::Request(ServerRequest::PermissionsApproval { id, params }) => {
                assert_eq!(params.reason.as_deref(), Some("Network access"));
                client
                    .respond_permissions_decline(&id)
                    .expect("decline permissions escalation");
                saw_perm_approval = true;
            }
            CodexEvent::Request(ServerRequest::McpElicitation { id, params }) => {
                assert_eq!(params.server_name, "external-mcp");
                assert_eq!(params.mode.as_deref(), Some("url"));
                client
                    .respond_mcp_elicitation_decline(&id)
                    .expect("decline mcp elicitation");
                saw_mcp_elicitation = true;
            }
            CodexEvent::Request(ServerRequest::UserInput { id, params }) => {
                assert!(params.is_blocking);
                assert_eq!(params.questions.len(), 2);
                assert!(!params.questions[0].is_secret);
                assert_eq!(params.questions[0].option_labels, vec!["JSON", "TOML"]);
                assert!(params.questions[1].is_secret);
                saw_secret_question = true;

                let mut answers = BTreeMap::new();
                answers.insert("q_target".to_string(), vec!["JSON".to_string()]);
                answers.insert("q_pass".to_string(), vec!["[entered-on-screen]".to_string()]);
                client
                    .respond_user_input(&id, &answers)
                    .expect("respond user input");
            }
            CodexEvent::Notification(ServerNotification::AgentMessageDelta { delta, .. }) => {
                assert_eq!(delta, "Finished updating the files.");
                saw_delta = true;
            }
            CodexEvent::Notification(ServerNotification::RateLimitsUpdated { rate_limits }) => {
                assert_eq!(rate_limits.primary_used_percent, Some(91.0));
                assert_eq!(rate_limits.ordinary_usage_allowed, None);
                saw_rate_limit_update = true;
            }
            CodexEvent::Notification(ServerNotification::TurnCompleted { status, error, .. }) => {
                assert!(error.is_none());
                completed_status = Some(status);
            }
            _ => {}
        }
    }

    assert!(saw_started);
    assert!(saw_plan);
    assert!(saw_waiting_approval);
    assert!(saw_waiting_user_input);
    assert!(saw_secret_question);
    assert!(saw_cmd_approval);
    assert!(saw_file_approval);
    assert!(saw_perm_approval);
    assert!(saw_mcp_elicitation);
    assert!(saw_delta);
    assert!(saw_rate_limit_update);
    assert_eq!(completed_status, Some(TurnStatus::Completed));

    client.close();
}

#[test]
fn turn_steer_and_interrupt_follow_expected_turn_id_contract() {
    let mut client = spawn_mock("steer-and-interrupt");
    client.initialize("astarot-test", "0.0.0").expect("initialize");

    let profile = PermissionProfile::ReadOnly;
    let thread = client
        .start_thread(&ThreadStartConfig {
            cwd: "/workspace".to_string(),
            profile: profile.clone(),
            model: None,
            developer_instructions: None,
        })
        .expect("thread/start");

    let turn = client
        .start_turn(
            &thread.thread_id,
            &[TurnInput::Text("Check crate layout.".to_string())],
            &profile,
        )
        .expect("turn/start");

    let steered = client
        .steer_turn(
            &thread.thread_id,
            &turn.turn_id,
            &[TurnInput::Text("Also inspect docs.".to_string())],
        )
        .expect("turn/steer");
    assert_eq!(
        steered,
        SteerResult::Steered {
            turn_id: turn.turn_id.clone()
        }
    );

    // Mismatched expectedTurnId is rejected by the server.
    let mismatch = client.steer_turn(
        &thread.thread_id,
        "wrong_turn_id",
        &[TurnInput::Text("Late follow-up".to_string())],
    );
    assert!(matches!(mismatch, Err(CodexError::RpcError { .. })));

    client
        .interrupt_turn(&thread.thread_id, &turn.turn_id)
        .expect("turn/interrupt");

    // Buffered `turn/started` arrives first, followed by `turn/completed` (interrupted).
    let mut statuses = Vec::new();
    while statuses.is_empty() {
        if let CodexEvent::Notification(ServerNotification::TurnCompleted { status, .. }) =
            client.next_event().expect("event")
        {
            statuses.push(status);
        }
    }
    assert_eq!(statuses, vec![TurnStatus::Interrupted]);
    client.close();
}

#[test]
fn non_steerable_turn_is_distinguished_for_next_turn_queuing() {
    let mut client = spawn_mock("non-steerable");
    client.initialize("astarot-test", "0.0.0").expect("initialize");

    let profile = PermissionProfile::ReadOnly;
    let thread = client
        .start_thread(&ThreadStartConfig {
            cwd: "/workspace".to_string(),
            profile: profile.clone(),
            model: None,
            developer_instructions: None,
        })
        .expect("thread/start");
    let turn = client
        .start_turn(
            &thread.thread_id,
            &[TurnInput::Text("Run review.".to_string())],
            &profile,
        )
        .expect("turn/start");

    let steered = client
        .steer_turn(
            &thread.thread_id,
            &turn.turn_id,
            &[TurnInput::Text("Check formatting too.".to_string())],
        )
        .expect("turn/steer returns NotSteerable");
    assert_eq!(steered, SteerResult::NotSteerable);
    client.close();
}

#[test]
fn account_read_detects_api_key_signed_out_and_other_billing_modes() {
    let mut api_key_client = spawn_mock("billing-api-key");
    api_key_client.initialize("astarot-test", "0.0.0").expect("init");
    let status = api_key_client.read_account().expect("account/read");
    assert_eq!(status.account, AccountKind::ApiKey);
    assert_eq!(status.billing_disposition(), BillingDisposition::ApiKeyRejected);
    api_key_client.close();

    let mut signed_out_client = spawn_mock("billing-signed-out");
    signed_out_client.initialize("astarot-test", "0.0.0").expect("init");
    let status = signed_out_client.read_account().expect("account/read");
    assert_eq!(status.account, AccountKind::Missing);
    assert_eq!(status.billing_disposition(), BillingDisposition::AuthRequired);
    signed_out_client.close();

    let mut bedrock_client = spawn_mock("billing-bedrock");
    bedrock_client.initialize("astarot-test", "0.0.0").expect("init");
    let status = bedrock_client.read_account().expect("account/read");
    assert_eq!(status.account, AccountKind::Other("amazonBedrock".to_string()));
    assert_eq!(status.billing_disposition(), BillingDisposition::UnsupportedAccount);
    bedrock_client.close();
}

#[test]
fn rate_limits_blocked_and_turn_failure_notifications_are_classified() {
    let mut limited = spawn_mock("rate-limited");
    limited.initialize("astarot-test", "0.0.0").expect("init");
    let limits = limited.read_rate_limits().expect("rateLimits/read");
    assert_eq!(limits.ordinary_usage_allowed, Some(false));
    assert!(limits.is_blocked());
    assert_eq!(limits.rate_limit_reached_type.as_deref(), Some("primary"));
    assert_eq!(limits.primary_resets_at, Some(1798500000));
    limited.close();

    let mut failing = spawn_mock("turn-failed");
    failing.initialize("astarot-test", "0.0.0").expect("init");
    let profile = PermissionProfile::ReadOnly;
    let thread = failing
        .start_thread(&ThreadStartConfig {
            cwd: "/workspace".to_string(),
            profile: profile.clone(),
            model: None,
            developer_instructions: None,
        })
        .expect("thread/start");
    let _ = failing
        .start_turn(&thread.thread_id, &[TurnInput::Text("Do work.".to_string())], &profile)
        .expect("turn/start");

    let mut saw_error_notif = false;
    let mut final_error_kind = None;
    while final_error_kind.is_none() {
        match failing.next_event().expect("event") {
            CodexEvent::Notification(ServerNotification::Error {
                will_retry, error, ..
            }) => {
                assert!(!will_retry);
                assert!(error.kind.is_quota_or_rate_limit());
                saw_error_notif = true;
            }
            CodexEvent::Notification(ServerNotification::TurnCompleted { status, error, .. }) => {
                assert_eq!(status, TurnStatus::Failed);
                final_error_kind = error.map(|e| e.kind);
            }
            _ => {}
        }
    }
    assert!(saw_error_notif);
    assert_eq!(final_error_kind, Some(CodexErrorKind::UsageLimitExceeded));
    failing.close();
}

#[test]
fn child_environment_strips_openai_api_key_and_detects_unexpected_exit() {
    // Pass OPENAI_API_KEY in base_env and assert the child process never receives it.
    let mut base_env: Vec<(String, String)> = std::env::vars().collect();
    base_env.push(("OPENAI_API_KEY".to_string(), "sk-must-never-reach-child".to_string()));
    let config = ChildSpawnConfig {
        program: PathBuf::from(FAKE_SERVER),
        args: vec!["--scenario".to_string(), "assert-no-openai-key".to_string()],
        working_dir: None,
        base_env: Some(base_env),
        extra_env: Vec::new(),
    };
    let transport = StdioChildTransport::spawn(&config).expect("spawn");
    let mut client = CodexClient::new(transport);
    client.initialize("astarot-test", "0.0.0").expect("OPENAI_API_KEY stripped");
    client.close();

    // Unexpected EOF mid-turn surfaces as CodexError::Disconnected.
    let mut crashing = spawn_mock("crash-mid-turn");
    crashing.initialize("astarot-test", "0.0.0").expect("init");
    let profile = PermissionProfile::ReadOnly;
    let thread = crashing
        .start_thread(&ThreadStartConfig {
            cwd: "/workspace".to_string(),
            profile: profile.clone(),
            model: None,
            developer_instructions: None,
        })
        .expect("thread/start");
    let _ = crashing
        .start_turn(&thread.thread_id, &[TurnInput::Text("Crash.".to_string())], &profile)
        .expect("turn/start");
    // Drain turn/started, then expect Disconnected on EOF.
    let first = crashing.next_event().expect("turn/started");
    assert!(matches!(
        first,
        CodexEvent::Notification(ServerNotification::TurnStarted { .. })
    ));
    let second = crashing.next_event();
    assert_eq!(second, Err(CodexError::Disconnected));
}

#[test]
fn missing_binary_reports_not_installed() {
    let config = ChildSpawnConfig {
        program: PathBuf::from("nonexistent-astarot-codex-binary-for-contract-test"),
        args: Vec::new(),
        working_dir: None,
        base_env: None,
        extra_env: Vec::new(),
    };
    let err = StdioChildTransport::spawn(&config).err();
    assert_eq!(err, Some(CodexError::NotInstalled));
}

#[test]
fn duplex_connection_handles_steer_interrupt_close_and_crash_cleanup() {
    use astarot_talk_ai::codex::connection::{CodexConnection, ConnectionEvent};
    use std::time::Duration;

    let timeout = Duration::from_secs(5);
    let config = ChildSpawnConfig {
        program: PathBuf::from(FAKE_SERVER),
        args: vec!["--scenario".to_string(), "steer-and-interrupt".to_string()],
        working_dir: None,
        base_env: None,
        extra_env: Vec::new(),
    };
    let split = StdioChildTransport::spawn_split(&config).expect("spawn split");
    let (conn, events) = CodexConnection::start(split).expect("start duplex connection");

    let init = conn.initialize("astarot-test", "0.0.0", timeout).expect("initialize");
    assert_eq!(init.user_agent, "codex-cli/0.177.3-mock");

    let profile = PermissionProfile::ReadOnly;
    let thread = conn
        .start_thread(
            &ThreadStartConfig {
                cwd: "/workspace".to_string(),
                profile: profile.clone(),
                model: None,
                developer_instructions: None,
            },
            timeout,
        )
        .expect("thread/start");

    let turn = conn
        .start_turn(
            &thread.thread_id,
            &[TurnInput::Text("Inspect crates.".to_string())],
            &profile,
            timeout,
        )
        .expect("turn/start");

    let steered = conn
        .steer_turn(
            &thread.thread_id,
            &turn.turn_id,
            &[TurnInput::Text("Check docs too.".to_string())],
            timeout,
        )
        .expect("turn/steer");
    assert_eq!(
        steered,
        SteerResult::Steered {
            turn_id: turn.turn_id.clone()
        }
    );

    conn.interrupt_turn(&thread.thread_id, &turn.turn_id, timeout)
        .expect("turn/interrupt");

    let mut interrupted = false;
    while !interrupted {
        match events.recv_timeout(timeout).expect("event") {
            ConnectionEvent::Event(CodexEvent::Notification(ServerNotification::TurnCompleted {
                status: TurnStatus::Interrupted,
                ..
            })) => {
                interrupted = true;
            }
            ConnectionEvent::Disconnected => panic!("unexpected disconnect"),
            _ => {}
        }
    }

    // Immediate close kills child and terminates the reader cleanly.
    conn.join_reader();
    assert!(conn.is_closed());
    assert_eq!(
        conn.read_account(timeout),
        Err(CodexError::Disconnected),
        "closed connection refuses further calls"
    );

    // Unexpected child crash surfaces Disconnected cleanly.
    let crash_config = ChildSpawnConfig {
        program: PathBuf::from(FAKE_SERVER),
        args: vec!["--scenario".to_string(), "crash-mid-turn".to_string()],
        working_dir: None,
        base_env: None,
        extra_env: Vec::new(),
    };
    let crash_split = StdioChildTransport::spawn_split(&crash_config).expect("spawn crash");
    let (crash_conn, crash_events) = CodexConnection::start(crash_split).expect("start crash");
    crash_conn.initialize("astarot-test", "0.0.0", timeout).expect("init");
    let thr = crash_conn
        .start_thread(
            &ThreadStartConfig {
                cwd: "/workspace".to_string(),
                profile: profile.clone(),
                model: None,
                developer_instructions: None,
            },
            timeout,
        )
        .expect("thread");
    let _ = crash_conn
        .start_turn(&thr.thread_id, &[TurnInput::Text("Crash.".to_string())], &profile, timeout)
        .expect("turn");
    let mut saw_disconnect = false;
    for _ in 0..8 {
        if let Ok(ConnectionEvent::Disconnected) = crash_events.recv_timeout(timeout) {
            saw_disconnect = true;
            break;
        }
    }
    assert!(saw_disconnect, "expected Disconnected after mid-turn crash");
    crash_conn.join_reader();
}

/// Live read-only smoke test against a locally installed `codex` binary (`codex app-server`).
///
/// Ignored by default so headless CI never depends on an external CLI or account. Run locally
/// with `cargo test -p astarot-talk-ai --test codex_contract -- --ignored --nocapture`.
#[test]
#[ignore = "requires a locally installed codex binary"]
fn live_codex_app_server_handshake_and_billing_check() {
    let mut base_env: Vec<(String, String)> = std::env::vars().collect();
    // Inject a dummy OPENAI_API_KEY into the parent map to prove StdioChildTransport strips it
    // before spawning the real `codex app-server`.
    base_env.push(("OPENAI_API_KEY".to_string(), "sk-dummy-must-be-stripped".to_string()));
    let mut config = ChildSpawnConfig::codex_stdio();
    config.base_env = Some(base_env);

    let transport = StdioChildTransport::spawn(&config).expect("spawn real codex app-server");
    let mut client = CodexClient::new(transport);

    let init = client
        .initialize("astarot-stage1-smoke", "0.0.0")
        .expect("live initialize");
    assert!(!init.user_agent.is_empty());

    let account = client.read_account().expect("live account/read");
    // Because OPENAI_API_KEY was stripped, the real server must not report apiKey billing from the
    // injected dummy variable.
    assert_ne!(
        account.account,
        AccountKind::ApiKey,
        "injected dummy OPENAI_API_KEY must not reach codex app-server"
    );

    let limits = client.read_rate_limits().expect("live account/rateLimits/read");
    assert!(
        limits.ordinary_usage_allowed.is_some() || limits.primary_used_percent.is_some(),
        "expected structured rate-limit fields from live codex app-server"
    );

    client.close();
}
