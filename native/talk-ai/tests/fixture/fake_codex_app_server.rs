//! Stand-in `codex app-server --listen stdio://` child process for protocol contract tests.
//!
//! Speaks NDJSON JSON-RPC 2.0 over stdin/stdout (omitting the optional `"jsonrpc"` member on
//! server responses and notifications, matching `codex-cli 0.177.3`). Controlled by a single
//! `--scenario <name>` CLI argument.

use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

fn send(stdout: &mut io::StdoutLock<'_>, value: &Value) {
    let line = serde_json::to_string(value).expect("serialize frame");
    writeln!(stdout, "{line}").expect("write frame");
    stdout.flush().expect("flush frame");
}

fn read_json(lines: &mut io::Lines<io::StdinLock<'_>>) -> Option<Value> {
    for line in lines.by_ref() {
        let line = line.ok()?;
        if line.trim().is_empty() {
            continue;
        }
        return serde_json::from_str(&line).ok();
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let scenario = args
        .windows(2)
        .find(|w| w[0] == "--scenario")
        .map(|w| w[1].as_str())
        .unwrap_or("full-flow");
    if let Some(pid_file) = args.windows(2).find(|w| w[0] == "--pid-file").map(|w| &w[1]) {
        let _ = std::fs::write(pid_file, std::process::id().to_string());
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut lines = stdin.lock().lines();
    let mut out = stdout.lock();

    let mut initialized_seen = false;
    let mut active_turn: Option<String> = None;

    while let Some(msg) = read_json(&mut lines) {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "initialize" => {
                // Verify OPENAI_API_KEY was stripped by StdioChildTransport when requested.
                if scenario == "assert-no-openai-key" && std::env::var_os("OPENAI_API_KEY").is_some()
                {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32099, "message": "OPENAI_API_KEY leaked" }
                        }),
                    );
                    return;
                }
                send(
                    &mut out,
                    &json!({
                        "id": id,
                        "result": {
                            "userAgent": "codex-cli/0.177.3-mock",
                            "codexHome": "/mock/codex-home",
                            "platformFamily": "unix",
                            "platformOs": "linux"
                        }
                    }),
                );
            }
            "initialized" => {
                initialized_seen = true;
            }
            "account/read" => {
                if !initialized_seen {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32600, "message": "not initialized" }
                        }),
                    );
                    continue;
                }
                let result = match scenario {
                    "billing-api-key" => json!({
                        "account": { "type": "apiKey" },
                        "userId": null,
                        "requiresOpenaiAuth": true
                    }),
                    "billing-signed-out" => json!({
                        "account": null,
                        "userId": null,
                        "requiresOpenaiAuth": true
                    }),
                    "billing-bedrock" => json!({
                        "account": { "type": "amazonBedrock", "usesCodexManagedCredentials": false },
                        "userId": null,
                        "requiresOpenaiAuth": false
                    }),
                    _ => json!({
                        "account": {
                            "type": "chatgpt",
                            "email": null,
                            "planType": "plus",
                            "workspaceName": null
                        },
                        "userId": null,
                        "requiresOpenaiAuth": true
                    }),
                };
                send(&mut out, &json!({ "id": id, "result": result }));
            }
            "account/rateLimits/read" => {
                let blocked = scenario == "rate-limited";
                send(
                    &mut out,
                    &json!({
                        "id": id,
                        "result": {
                            "ordinaryUsageAllowed": !blocked,
                            "rateLimits": {
                                "limitId": "codex",
                                "limitName": "Codex",
                                "normalModelSlug": null,
                                "primary": {
                                    "usedPercent": if blocked { 100.0 } else { 12.5 },
                                    "resetsAt": 1798500000
                                },
                                "secondary": null,
                                "credits": null,
                                "individualLimit": null,
                                "spendControlReached": false,
                                "planType": "plus",
                                "rateLimitReachedType": if blocked { json!("primary") } else { Value::Null }
                            },
                            "rateLimitsByLimitId": null,
                            "rateLimitResetCredits": null,
                            "accountId": null,
                            "rateLimitUpsell": null
                        }
                    }),
                );
            }
            "thread/start" => {
                // Enforce the ADR-043 contract: approvalsReviewer MUST be pinned to "user".
                if params.get("approvalsReviewer").and_then(Value::as_str) != Some("user") {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32602, "message": "approvalsReviewer must be user" }
                        }),
                    );
                    continue;
                }
                if params.get("ephemeral").and_then(Value::as_bool) != Some(false) {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32602, "message": "ephemeral must be false" }
                        }),
                    );
                    continue;
                }
                send(
                    &mut out,
                    &json!({
                        "id": id,
                        "result": {
                            "thread": { "id": "thr_01" },
                            "model": "gpt-5-codex",
                            "modelProvider": "openai",
                            "serviceTier": null,
                            "disabledPluginIds": [],
                            "cwd": params.get("cwd").cloned().unwrap_or_else(|| json!("/workspace")),
                            "instructionSources": [],
                            "approvalPolicy": params.get("approvalPolicy").cloned().unwrap_or_else(|| json!("on-request")),
                            "approvalsReviewer": "user"
                        }
                    }),
                );
            }
            "turn/start" => {
                if params.get("approvalsReviewer").and_then(Value::as_str) != Some("user") {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32602, "message": "approvalsReviewer must be user" }
                        }),
                    );
                    continue;
                }
                if params
                    .get("sandboxPolicy")
                    .and_then(|s| s.get("networkAccess"))
                    .and_then(Value::as_bool)
                    != Some(false)
                {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32602, "message": "networkAccess must be false" }
                        }),
                    );
                    continue;
                }

                let turn_id = "turn_01";
                active_turn = Some(turn_id.to_string());
                send(
                    &mut out,
                    &json!({
                        "id": id,
                        "result": {
                            "turn": {
                                "id": turn_id,
                                "clientTurnId": null,
                                "rootTurnId": null,
                                "items": [],
                                "itemsView": "full",
                                "status": "inProgress",
                                "error": null,
                                "startedAt": 1798490000,
                                "completedAt": null,
                                "durationMs": null
                            }
                        }
                    }),
                );

                send(
                    &mut out,
                    &json!({
                        "method": "turn/started",
                        "params": {
                            "threadId": "thr_01",
                            "turn": { "id": turn_id, "status": "inProgress" }
                        }
                    }),
                );

                match scenario {
                    "crash-mid-turn" => {
                        return;
                    }
                    "turn-failed" => {
                        send(
                            &mut out,
                            &json!({
                                "method": "error",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "willRetry": false,
                                    "error": {
                                        "message": "Usage limit reached",
                                        "codexErrorInfo": "usageLimitExceeded",
                                        "additionalDetails": null
                                    }
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "method": "turn/completed",
                                "params": {
                                    "threadId": "thr_01",
                                    "turn": {
                                        "id": turn_id,
                                        "status": "failed",
                                        "error": {
                                            "message": "Usage limit reached",
                                            "codexErrorInfo": "usageLimitExceeded",
                                            "additionalDetails": null
                                        }
                                    }
                                }
                            }),
                        );
                    }
                    "approval-and-input" => {
                        // 1. Plan update
                        send(
                            &mut out,
                            &json!({
                                "method": "turn/plan/updated",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "explanation": "Inspect and edit config",
                                    "plan": [
                                        { "step": "Read repository files", "status": "completed" },
                                        { "step": "Run test suite", "status": "inProgress" }
                                    ]
                                }
                            }),
                        );
                        // 2. Waiting on command execution approval
                        send(
                            &mut out,
                            &json!({
                                "method": "thread/status/changed",
                                "params": {
                                    "threadId": "thr_01",
                                    "status": {
                                        "type": "active",
                                        "activeFlags": ["waitingOnApproval"]
                                    }
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "id": "srv_cmd_1",
                                "method": "item/commandExecution/requestApproval",
                                "params": {
                                    "kind": "command",
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "itemId": "item_cmd_1",
                                    "command": "cargo test",
                                    "cwd": "/workspace",
                                    "reason": "Run unit tests"
                                }
                            }),
                        );
                        let cmd_reply = read_json(&mut lines).expect("command approval reply");
                        let decision = cmd_reply["result"]["decision"].as_str().unwrap_or("");
                        if decision != "accept" && decision != "decline" && decision != "cancel" {
                            send(
                                &mut out,
                                &json!({
                                    "method": "turn/completed",
                                    "params": {
                                        "threadId": "thr_01",
                                        "turn": {
                                            "id": turn_id,
                                            "status": "failed",
                                            "error": {
                                                "message": "non-single-use decision rejected",
                                                "codexErrorInfo": "badRequest"
                                            }
                                        }
                                    }
                                }),
                            );
                            continue;
                        }

                        // 3. File change approval
                        send(
                            &mut out,
                            &json!({
                                "id": 901,
                                "method": "item/fileChange/requestApproval",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "itemId": "item_file_1",
                                    "startedAtMs": 1798490001000i64,
                                    "reason": "Update docs",
                                    "grantRoot": "/workspace"
                                }
                            }),
                        );
                        let _file_reply = read_json(&mut lines).expect("file approval reply");

                        // 4. Permissions escalation approval (declined)
                        send(
                            &mut out,
                            &json!({
                                "id": 902,
                                "method": "item/permissions/requestApproval",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "itemId": "item_perm_1",
                                    "environmentId": null,
                                    "startedAtMs": 1798490002000i64,
                                    "cwd": "/workspace",
                                    "reason": "Network access",
                                    "permissions": {}
                                }
                            }),
                        );
                        let _perm_reply = read_json(&mut lines).expect("permissions reply");

                        // 5. MCP elicitation (declined)
                        send(
                            &mut out,
                            &json!({
                                "id": "srv_mcp_1",
                                "method": "mcpServer/elicitation/request",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "serverName": "external-mcp",
                                    "environmentId": null,
                                    "mode": "url",
                                    "message": "Authorize external tool",
                                    "url": "https://example.invalid/auth",
                                    "elicitationId": "el_1"
                                }
                            }),
                        );
                        let mcp_reply = read_json(&mut lines).expect("mcp reply");
                        assert_eq!(mcp_reply["result"]["action"], "decline");

                        // 6. Waiting on user input (includes one regular and one secret question)
                        send(
                            &mut out,
                            &json!({
                                "method": "thread/status/changed",
                                "params": {
                                    "threadId": "thr_01",
                                    "status": {
                                        "type": "active",
                                        "activeFlags": ["waitingOnUserInput"]
                                    }
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "id": "srv_input_1",
                                "method": "item/tool/requestUserInput",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "itemId": "item_q_1",
                                    "isBlocking": true,
                                    "autoResolutionMs": null,
                                    "questions": [
                                        {
                                            "id": "q_target",
                                            "header": "Target",
                                            "question": "Which format should be generated?",
                                            "isOther": false,
                                            "isSecret": false,
                                            "options": [
                                                { "label": "JSON", "description": "JSON output" },
                                                { "label": "TOML", "description": "TOML output" }
                                            ]
                                        },
                                        {
                                            "id": "q_pass",
                                            "header": "Passphrase",
                                            "question": "Enter signing passphrase",
                                            "isOther": false,
                                            "isSecret": true,
                                            "options": null
                                        }
                                    ]
                                }
                            }),
                        );
                        let input_reply = read_json(&mut lines).expect("user input reply");
                        assert_eq!(
                            input_reply["result"]["answers"]["q_target"]["answers"][0],
                            "JSON"
                        );

                        // 7. Back to active, emit item/delta/completed, finish turn
                        send(
                            &mut out,
                            &json!({
                                "method": "thread/status/changed",
                                "params": {
                                    "threadId": "thr_01",
                                    "status": { "type": "active", "activeFlags": [] }
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "method": "item/started",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "item": { "id": "msg_1", "type": "agentMessage" }
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "method": "item/agentMessage/delta",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "itemId": "msg_1",
                                    "delta": "Finished updating the files."
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "method": "item/completed",
                                "params": {
                                    "threadId": "thr_01",
                                    "turnId": turn_id,
                                    "item": {
                                        "id": "msg_1",
                                        "type": "agentMessage",
                                        "text": "Finished updating the files."
                                    }
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "method": "account/rateLimits/updated",
                                "params": {
                                    "rateLimits": {
                                        "limitId": "codex",
                                        "primary": { "usedPercent": 91.0, "resetsAt": 1798500000 },
                                        "spendControlReached": false,
                                        "rateLimitReachedType": null
                                    }
                                }
                            }),
                        );
                        send(
                            &mut out,
                            &json!({
                                "method": "turn/completed",
                                "params": {
                                    "threadId": "thr_01",
                                    "turn": {
                                        "id": turn_id,
                                        "status": "completed",
                                        "error": null
                                    }
                                }
                            }),
                        );
                    }
                    // For "steer-and-interrupt" or "non-steerable", keep the turn open so the
                    // client can send `turn/steer` or `turn/interrupt`.
                    _ => {}
                }
            }
            "turn/steer" => {
                let expected = params.get("expectedTurnId").and_then(Value::as_str);
                if scenario == "non-steerable" {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": {
                                "code": -32001,
                                "message": "active turn is not steerable",
                                "data": {
                                    "codexErrorInfo": {
                                        "activeTurnNotSteerable": { "turnKind": "review" }
                                    }
                                }
                            }
                        }),
                    );
                } else if expected == active_turn.as_deref() {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "result": { "turnId": expected.unwrap_or("turn_01") }
                        }),
                    );
                } else {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32602, "message": "expectedTurnId mismatch" }
                        }),
                    );
                }
            }
            "turn/interrupt" => {
                let turn_id = params
                    .get("turnId")
                    .and_then(Value::as_str)
                    .unwrap_or("turn_01");
                active_turn = None;
                send(&mut out, &json!({ "id": id, "result": {} }));
                send(
                    &mut out,
                    &json!({
                        "method": "turn/completed",
                        "params": {
                            "threadId": "thr_01",
                            "turn": {
                                "id": turn_id,
                                "status": "interrupted",
                                "error": null
                            }
                        }
                    }),
                );
            }
            _ => {
                if let Some(id) = id {
                    send(
                        &mut out,
                        &json!({
                            "id": id,
                            "error": { "code": -32601, "message": "method not found" }
                        }),
                    );
                }
            }
        }
    }
}
