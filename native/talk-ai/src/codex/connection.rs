//! Full-duplex NDJSON JSON-RPC 2.0 connection over an abstract split transport (Issue #3038,
//! ADR-043).
//!
//! Separating the writer, reader thread, and closer handle allows:
//! - Concurrent server notifications and bidirectional approval/input requests while a turn runs.
//! - Immediate mid-turn `turn/steer` and `turn/interrupt` calls without blocking on `stdout`.
//! - Immediate termination on Stop All or session stop: calling [`CodexConnection::close`] drops
//!   `stdin` and invokes the transport closer (killing the child process tree), which immediately
//!   unblocks the reader thread with EOF and wakes any pending RPC call with
//!   [`CodexError::Disconnected`].

use super::{
    AccountKind, AccountStatus, CodexError, CodexErrorKind, CodexEvent, IncomingFrame,
    InitializeInfo, PermissionProfile, RateLimitsStatus, RequestId, SingleUseDecision, SteerResult,
    ThreadInfo, ThreadStartConfig, TurnInfo, TurnInput, TurnStatus, parse_incoming_frame,
    parse_rate_limits_response,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Abstract split transport parts for a full-duplex JSON-RPC connection (ADR-043, ★1).
///
/// The initial implementation wraps an ASTAROT-owned `codex app-server --listen stdio://` child
/// process. A Phase 2 shared-daemon transport (`unix://` / `ws://`) can supply its own writer,
/// reader, and closer without altering [`CodexConnection`], [`super::task::TaskTracker`], or
/// speech scheduling.
pub struct SplitTransport {
    pub writer: Box<dyn Write + Send>,
    pub reader: Box<dyn BufRead + Send>,
    pub closer: Arc<dyn Fn() + Send + Sync>,
}

/// Incoming stream events delivered by the reader thread to the session coordinator.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectionEvent {
    Event(CodexEvent),
    Disconnected,
    InvalidFrame,
    IoFailed,
}

type PendingMap = HashMap<RequestId, mpsc::SyncSender<Result<Value, CodexError>>>;

/// Full-duplex JSON-RPC 2.0 client over [`SplitTransport`].
pub struct CodexConnection {
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    closer: Arc<dyn Fn() + Send + Sync>,
    closed: AtomicBool,
    next_id: AtomicI64,
    pending: Arc<Mutex<PendingMap>>,
    reader_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl CodexConnection {
    /// Starts the background reader thread and returns the connection handle plus the stream of
    /// server notifications, server requests, and disconnect events.
    pub fn start(transport: SplitTransport) -> Result<(Arc<Self>, mpsc::Receiver<ConnectionEvent>), CodexError> {
        let SplitTransport {
            writer,
            mut reader,
            closer,
        } = transport;
        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));
        let (event_tx, event_rx) = mpsc::channel();

        let reader_pending = Arc::clone(&pending);
        let reader_handle = std::thread::Builder::new()
            .name("talk-ai-codex-reader".into())
            .spawn(move || {
                let mut buf = String::new();
                loop {
                    buf.clear();
                    match reader.read_line(&mut buf) {
                        Ok(0) => {
                            fail_all_pending(&reader_pending, CodexError::Disconnected);
                            let _ = event_tx.send(ConnectionEvent::Disconnected);
                            break;
                        }
                        Ok(_) => {
                            let line = buf.trim_end_matches(['\r', '\n']);
                            if line.trim().is_empty() {
                                continue;
                            }
                            let parsed = serde_json::from_str::<Value>(line)
                                .map_err(|_| CodexError::InvalidFrame)
                                .and_then(|v| parse_incoming_frame(&v));
                            match parsed {
                                Ok(IncomingFrame::Response { id, result }) => {
                                    let waiter = reader_pending
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .remove(&id);
                                    if let Some(tx) = waiter {
                                        let _ = tx.send(result);
                                    }
                                }
                                Ok(IncomingFrame::Event(event)) => {
                                    if event_tx.send(ConnectionEvent::Event(event)).is_err() {
                                        break;
                                    }
                                }
                                Err(_) => {
                                    fail_all_pending(&reader_pending, CodexError::InvalidFrame);
                                    let _ = event_tx.send(ConnectionEvent::InvalidFrame);
                                    break;
                                }
                            }
                        }
                        Err(_) => {
                            fail_all_pending(&reader_pending, CodexError::IoFailed);
                            let _ = event_tx.send(ConnectionEvent::IoFailed);
                            break;
                        }
                    }
                }
            })
            .map_err(|_| CodexError::SpawnFailed)?;

        let conn = Arc::new(Self {
            writer: Mutex::new(Some(writer)),
            closer,
            closed: AtomicBool::new(false),
            next_id: AtomicI64::new(1),
            pending,
            reader_thread: Mutex::new(Some(reader_handle)),
        });
        Ok((conn, event_rx))
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Closes the writer, invokes the transport closer (killing any owned child process
    /// immediately), and wakes all in-flight RPC callers with [`CodexError::Disconnected`].
    pub fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        // Drop stdin first so well-behaved children see EOF immediately, then run the hard closer.
        self.writer.lock().unwrap_or_else(|e| e.into_inner()).take();
        (self.closer)();
        fail_all_pending(&self.pending, CodexError::Disconnected);
    }

    /// Joins the background reader thread after [`Self::close`] has been called.
    pub fn join_reader(&self) {
        self.close();
        if let Some(handle) = self.reader_thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.join();
        }
    }

    /// Runs `initialize` followed by `initialized`.
    pub fn initialize(
        &self,
        client_name: &str,
        client_version: &str,
        timeout: Duration,
    ) -> Result<InitializeInfo, CodexError> {
        let result = self.call(
            "initialize",
            Some(json!({
                "clientInfo": {
                    "name": client_name,
                    "version": client_version,
                },
                "capabilities": null,
            })),
            timeout,
        )?;
        self.send_notification("initialized", None)?;
        let user_agent = result
            .get("userAgent")
            .and_then(Value::as_str)
            .ok_or(CodexError::UnexpectedResponse { method: "initialize" })?
            .to_owned();
        Ok(InitializeInfo {
            user_agent,
            codex_home: result.get("codexHome").and_then(Value::as_str).map(str::to_owned),
            platform_family: result
                .get("platformFamily")
                .and_then(Value::as_str)
                .map(str::to_owned),
            platform_os: result.get("platformOs").and_then(Value::as_str).map(str::to_owned),
        })
    }

    /// Calls `account/read` without forcing a token refresh.
    pub fn read_account(&self, timeout: Duration) -> Result<AccountStatus, CodexError> {
        let result = self.call(
            "account/read",
            Some(json!({ "refreshToken": false })),
            timeout,
        )?;
        let requires_openai_auth = result
            .get("requiresOpenaiAuth")
            .and_then(Value::as_bool)
            .ok_or(CodexError::UnexpectedResponse { method: "account/read" })?;
        let account = match result.get("account") {
            None | Some(Value::Null) => AccountKind::Missing,
            Some(Value::Object(obj)) => match obj.get("type").and_then(Value::as_str) {
                Some("chatgpt") => AccountKind::ChatGpt {
                    plan_type: obj.get("planType").and_then(Value::as_str).map(str::to_owned),
                },
                Some("apiKey") => AccountKind::ApiKey,
                Some(other) => AccountKind::Other(other.to_owned()),
                None => return Err(CodexError::UnexpectedResponse { method: "account/read" }),
            },
            Some(_) => return Err(CodexError::UnexpectedResponse { method: "account/read" }),
        };
        Ok(AccountStatus {
            account,
            requires_openai_auth,
        })
    }

    /// Calls `account/rateLimits/read`.
    pub fn read_rate_limits(&self, timeout: Duration) -> Result<RateLimitsStatus, CodexError> {
        let result = self.call("account/rateLimits/read", None, timeout)?;
        parse_rate_limits_response(&result)
            .ok_or(CodexError::UnexpectedResponse { method: "account/rateLimits/read" })
    }

    /// Calls `thread/start`, always pinning `approvalsReviewer: "user"` and `ephemeral: false`.
    pub fn start_thread(
        &self,
        config: &ThreadStartConfig,
        timeout: Duration,
    ) -> Result<ThreadInfo, CodexError> {
        let mut params = Map::new();
        params.insert("cwd".into(), json!(config.cwd));
        params.insert("sandbox".into(), json!(config.profile.sandbox_mode()));
        params.insert("approvalPolicy".into(), json!(config.profile.approval_policy()));
        params.insert("approvalsReviewer".into(), json!("user"));
        params.insert("ephemeral".into(), json!(false));
        if let Some(model) = &config.model {
            params.insert("model".into(), json!(model));
        }
        if let Some(instructions) = &config.developer_instructions {
            params.insert("developerInstructions".into(), json!(instructions));
        }

        let result = self.call("thread/start", Some(Value::Object(params)), timeout)?;
        let thread_id = result
            .get("thread")
            .and_then(|t| t.get("id"))
            .and_then(Value::as_str)
            .ok_or(CodexError::UnexpectedResponse { method: "thread/start" })?
            .to_owned();
        Ok(ThreadInfo {
            thread_id,
            approvals_reviewer: result
                .get("approvalsReviewer")
                .and_then(Value::as_str)
                .map(str::to_owned),
            approval_policy: result
                .get("approvalPolicy")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    /// Calls `turn/start`, always pinning `approvalsReviewer: "user"` and the profile's sandbox policy.
    pub fn start_turn(
        &self,
        thread_id: &str,
        input: &[TurnInput],
        profile: &PermissionProfile,
        timeout: Duration,
    ) -> Result<TurnInfo, CodexError> {
        let items: Vec<Value> = input.iter().map(TurnInput::to_json).collect();
        let result = self.call(
            "turn/start",
            Some(json!({
                "threadId": thread_id,
                "input": items,
                "approvalPolicy": profile.approval_policy(),
                "approvalsReviewer": "user",
                "sandboxPolicy": profile.sandbox_policy_json(),
            })),
            timeout,
        )?;
        let turn = result
            .get("turn")
            .ok_or(CodexError::UnexpectedResponse { method: "turn/start" })?;
        let turn_id = turn
            .get("id")
            .and_then(Value::as_str)
            .ok_or(CodexError::UnexpectedResponse { method: "turn/start" })?
            .to_owned();
        let status = turn
            .get("status")
            .and_then(Value::as_str)
            .and_then(TurnStatus::parse)
            .ok_or(CodexError::UnexpectedResponse { method: "turn/start" })?;
        Ok(TurnInfo { turn_id, status })
    }

    /// Calls `turn/steer` with an `expectedTurnId` precondition.
    pub fn steer_turn(
        &self,
        thread_id: &str,
        expected_turn_id: &str,
        input: &[TurnInput],
        timeout: Duration,
    ) -> Result<SteerResult, CodexError> {
        let items: Vec<Value> = input.iter().map(TurnInput::to_json).collect();
        match self.call(
            "turn/steer",
            Some(json!({
                "threadId": thread_id,
                "expectedTurnId": expected_turn_id,
                "input": items,
            })),
            timeout,
        ) {
            Ok(result) => {
                let turn_id = result
                    .get("turnId")
                    .and_then(Value::as_str)
                    .ok_or(CodexError::UnexpectedResponse { method: "turn/steer" })?
                    .to_owned();
                Ok(SteerResult::Steered { turn_id })
            }
            Err(CodexError::RpcError {
                kind: Some(CodexErrorKind::ActiveTurnNotSteerable),
                ..
            }) => Ok(SteerResult::NotSteerable),
            Err(other) => Err(other),
        }
    }

    /// Calls `turn/interrupt` for an active turn.
    pub fn interrupt_turn(
        &self,
        thread_id: &str,
        turn_id: &str,
        timeout: Duration,
    ) -> Result<(), CodexError> {
        let _ = self.call(
            "turn/interrupt",
            Some(json!({
                "threadId": thread_id,
                "turnId": turn_id,
            })),
            timeout,
        )?;
        Ok(())
    }

    /// Responds to `item/commandExecution/requestApproval` with a single-use decision.
    pub fn respond_command_approval(
        &self,
        id: &RequestId,
        decision: SingleUseDecision,
    ) -> Result<(), CodexError> {
        self.send_response(id, json!({ "decision": decision.as_wire() }))
    }

    /// Responds to `item/fileChange/requestApproval` with a single-use decision.
    pub fn respond_file_change_approval(
        &self,
        id: &RequestId,
        decision: SingleUseDecision,
    ) -> Result<(), CodexError> {
        self.send_response(id, json!({ "decision": decision.as_wire() }))
    }

    /// Declines `item/permissions/requestApproval` with an empty turn-scoped grant.
    pub fn respond_permissions_decline(&self, id: &RequestId) -> Result<(), CodexError> {
        self.send_response(id, json!({ "permissions": {}, "scope": "turn" }))
    }

    /// Responds to `item/tool/requestUserInput` with answers keyed by question ID.
    pub fn respond_user_input(
        &self,
        id: &RequestId,
        answers: &BTreeMap<String, Vec<String>>,
    ) -> Result<(), CodexError> {
        let mut map = Map::new();
        for (question_id, list) in answers {
            map.insert(question_id.clone(), json!({ "answers": list }));
        }
        self.send_response(id, json!({ "answers": map }))
    }

    /// Declines `mcpServer/elicitation/request`.
    pub fn respond_mcp_elicitation_decline(&self, id: &RequestId) -> Result<(), CodexError> {
        self.send_response(
            id,
            json!({
                "action": "decline",
                "content": null,
                "_meta": null,
            }),
        )
    }

    /// Rejects an unknown server request with JSON-RPC `-32601` (Method not found).
    pub fn respond_method_not_found(&self, id: &RequestId) -> Result<(), CodexError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id.to_json(),
            "error": {
                "code": -32601,
                "message": "Method not supported by client",
            },
        });
        let line = serde_json::to_string(&payload).map_err(|_| CodexError::IoFailed)?;
        self.write_line(&line)
    }

    fn call(
        &self,
        method: &'static str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, CodexError> {
        if self.is_closed() {
            return Err(CodexError::Disconnected);
        }
        let id_num = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req_id = RequestId::Number(id_num);
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(req_id.clone(), tx);

        let mut payload = Map::new();
        payload.insert("jsonrpc".into(), json!("2.0"));
        payload.insert("id".into(), json!(id_num));
        payload.insert("method".into(), json!(method));
        if let Some(params) = params {
            payload.insert("params".into(), params);
        }
        let line = match serde_json::to_string(&Value::Object(payload)) {
            Ok(line) => line,
            Err(_) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&req_id);
                return Err(CodexError::IoFailed);
            }
        };
        if let Err(err) = self.write_line(&line) {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&req_id);
            return Err(err);
        }

        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&req_id);
                Err(CodexError::IoFailed)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CodexError::Disconnected),
        }
    }

    fn send_notification(&self, method: &str, params: Option<Value>) -> Result<(), CodexError> {
        let mut payload = Map::new();
        payload.insert("jsonrpc".into(), json!("2.0"));
        payload.insert("method".into(), json!(method));
        if let Some(params) = params {
            payload.insert("params".into(), params);
        }
        let line = serde_json::to_string(&Value::Object(payload)).map_err(|_| CodexError::IoFailed)?;
        self.write_line(&line)
    }

    fn send_response(&self, id: &RequestId, result: Value) -> Result<(), CodexError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id.to_json(),
            "result": result,
        });
        let line = serde_json::to_string(&payload).map_err(|_| CodexError::IoFailed)?;
        self.write_line(&line)
    }

    fn write_line(&self, line: &str) -> Result<(), CodexError> {
        let mut guard = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let writer = guard.as_mut().ok_or(CodexError::Disconnected)?;
        writer
            .write_all(line.as_bytes())
            .and_then(|_| writer.write_all(b"\n"))
            .and_then(|_| writer.flush())
            .map_err(|_| CodexError::Disconnected)
    }
}

impl Drop for CodexConnection {
    fn drop(&mut self) {
        self.close();
    }
}

fn fail_all_pending(pending: &Mutex<PendingMap>, err: CodexError) {
    let waiters: Vec<_> = pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain()
        .map(|(_, tx)| tx)
        .collect();
    for tx in waiters {
        let _ = tx.send(Err(err.clone()));
    }
}
