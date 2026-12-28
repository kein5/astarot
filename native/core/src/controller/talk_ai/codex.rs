//! Talk AI's 5th provider: local `codex app-server --listen stdio://` (Issue #3038, ADR-043).
//!
//! Safety and runtime boundaries enforced here:
//! - Gated behind `EXPERIMENTAL_FEATURES.talk_ai_codex` (requiring `talk_ai_conversation`) and
//!   two-stage consent (`TALK_AI_CODEX_CONSENT` plus per-start working-dir/permission confirmation).
//! - ASTAROT owns the child `codex app-server` process behind the abstract `SplitTransport` /
//!   `CodexConnection` layer, stripping `OPENAI_API_KEY` and other pay-per-token keys from the
//!   child environment and killing the child process tree immediately on Stop All, session stop,
//!   flag disable, consent revocation, or shutdown.
//! - Permission profile defaults to Level 0 (`read_only`, `networkAccess: false`). Level 1
//!   (`workspace_write`) restricts writes to one chosen folder with `approvalPolicy: "untrusted"`,
//!   pinned `approvalsReviewer: "user"`, and non-overridable safety instructions.
//! - Approvals (`accept`) require explicit UI action (`/set/data/talk_ai_codex_approval`); voice
//!   input during approval wait is limited to decline, cancel, or repeat. Secret user-input
//!   prompts (`isSecret: true`) reject voice input.
//! - On `apiKey` billing mode or signed-out state from `account/read`, start is refused and the
//!   user is notified by voice (when TTS is enabled) and UI status/answer.
//! - On quota/rate-limit errors, the session halts immediately with zero retries and zero paid
//!   fallback.
//! - Speech output runs on a dedicated worker with a three-level priority queue
//!   (`Urgent > Result > Progress`) that coalesces progress updates and sanitizes text before TTS.

use super::super::routes::{Builder, OPEN, WAIT};
use super::super::{Core, ok};
use super::{Provider, State, answers, avatar_cues, invalid};
use crate::config::keys;
use crate::errors::UiErrorCode;
use crate::protocol::Reply;
use crate::protocol::input::talk_ai::{
    TalkAiCodexApprovalRequest, TalkAiCodexInputTriggerInput, TalkAiCodexPermissionInput,
    TalkAiCodexUserInputRequest, TalkAiCodexWorkdirInput, TalkAiModelInput, TalkAiTurnRequest,
    TalkAiTurnSource, TalkSessionId,
};
use astarot_talk_ai::codex::connection::{CodexConnection, ConnectionEvent, SplitTransport};
use astarot_talk_ai::codex::speech::{SpeechItem, SpeechPriority, SpeechQueue};
use astarot_talk_ai::codex::task::{
    ApprovalKind, ApprovalVoiceAction, InputChannel, InputGuardError, NotificationOutcome,
    PendingApproval, PendingUserInput, QueuedNextTurn, RunningUtterance, ServerRequestAction,
    TaskTracker, classify_approval_voice, classify_running_utterance, compose_developer_instructions,
};
use astarot_talk_ai::codex::{
    BillingDisposition, ChildSpawnConfig, CodexError, CodexEvent, PermissionProfile, RequestId,
    ServerNotification, SingleUseDecision, SteerResult, ThreadStartConfig, TurnInput,
};
use astarot_talk_ai::{Event, RATE, Status};
use astarot_transcription::pcm;
use astarot_translation::http::Cancel;
use astarot_tts::CancelToken;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Catalog entry for the 5th Talk AI provider (ADR-043).
pub(super) const CODEX: Provider = Provider {
    id: "codex",
    name: "Codex",
};

/// Logical destination displayed in consent and catalog entries for stdio child transport.
pub(super) const DESTINATION: &str = "stdio://codex-app-server";

const START_RPC_TIMEOUT: Duration = Duration::from_secs(15);
const TURN_RPC_TIMEOUT: Duration = Duration::from_secs(30);
const PLAYBACK_FRAME_SAMPLES: usize = RATE as usize / 50;

/// Validated runtime settings captured at session start.
#[derive(Clone, Debug)]
pub(super) struct StartParams {
    pub working_dir: String,
    pub profile: PermissionProfile,
    pub model: Option<String>,
    pub user_instructions: String,
}

/// Public snapshot of the Codex Talk AI runtime state for `/get/data/talk_ai_codex_status` and
/// `/run/talk_ai_codex_status`.
#[derive(Clone, Debug)]
struct CodexSnapshot {
    session_id: Option<u64>,
    thread_id: Option<String>,
    task_state: &'static str,
    active_turn_id: Option<String>,
    queued_next_turn: bool,
    pending_approval: Option<PendingApproval>,
    pending_user_input: Option<PendingUserInput>,
    rate_limited: bool,
    rate_limit_resets_at: Option<i64>,
    last_error: Option<&'static str>,
}

impl Default for CodexSnapshot {
    fn default() -> Self {
        Self {
            session_id: None,
            thread_id: None,
            task_state: "idle",
            active_turn_id: None,
            queued_next_turn: false,
            pending_approval: None,
            pending_user_input: None,
            rate_limited: false,
            rate_limit_resets_at: None,
            last_error: None,
        }
    }
}

impl CodexSnapshot {
    fn from_tracker(
        session_id: u64,
        thread_id: Option<String>,
        tracker: &TaskTracker,
        rate_limited: bool,
        rate_limit_resets_at: Option<i64>,
        last_error: Option<&'static str>,
    ) -> Self {
        let state = tracker.state();
        Self {
            session_id: Some(session_id),
            thread_id,
            task_state: state.phase_name(),
            active_turn_id: state.active_turn_id().map(str::to_owned),
            queued_next_turn: tracker.has_queued_next_turn(),
            pending_approval: state.pending_approval().cloned(),
            pending_user_input: state.pending_user_input().cloned(),
            rate_limited,
            rate_limit_resets_at,
            last_error,
        }
    }

    fn to_json(&self, core: &Core) -> Value {
        let cfg = core.config();
        let enabled = cfg.read(keys::EXPERIMENTAL_FEATURES).talk_ai_codex_enabled();
        let consent = cfg.read(keys::TALK_AI_CODEX_CONSENT);
        let working_dir = cfg.read(keys::TALK_AI_CODEX_WORKDIR);
        let permission = cfg.read(keys::TALK_AI_CODEX_PERMISSION);
        let input_trigger = cfg.read(keys::TALK_AI_CODEX_INPUT_TRIGGER);
        let model = cfg.read(keys::TALK_AI_CODEX_MODEL);

        let pending_approval = self.pending_approval.as_ref().map(|p| {
            json!({
                "request_id": request_id_to_json(&p.request_id),
                "kind": p.kind.as_str(),
                "summary": p.summary,
                "command": p.command,
                "cwd": p.cwd,
                "reason": p.reason,
                "grant_root": p.grant_root,
            })
        });
        let pending_user_input = self.pending_user_input.as_ref().map(|p| {
            json!({
                "request_id": request_id_to_json(&p.request_id),
                "is_blocking": p.is_blocking,
                "has_secret": p.has_secret,
                "questions": p.questions.iter().map(|q| json!({
                    "id": q.id,
                    "header": q.header,
                    "question": q.question,
                    "is_other": q.is_other,
                    "is_secret": q.is_secret,
                    "option_labels": q.option_labels,
                })).collect::<Vec<_>>(),
            })
        });

        json!({
            "enabled": enabled,
            "consent": consent,
            "working_dir": working_dir,
            "permission": permission,
            "input_trigger": input_trigger,
            "model": model,
            "destination": DESTINATION,
            "session_id": self.session_id,
            "thread_id": self.thread_id,
            "task_state": self.task_state,
            "active_turn_id": self.active_turn_id,
            "queued_next_turn": self.queued_next_turn,
            "pending_approval": pending_approval,
            "pending_user_input": pending_user_input,
            "rate_limited": self.rate_limited,
            "rate_limit_resets_at": self.rate_limit_resets_at,
            "last_error": self.last_error,
        })
    }
}

fn request_id_to_json(id: &RequestId) -> Value {
    match id {
        RequestId::Number(n) => json!(n),
        RequestId::String(s) => json!(s),
    }
}

enum Command {
    Turn {
        text: String,
        channel: InputChannel,
        reply: mpsc::SyncSender<Result<Value, UiErrorCode>>,
    },
    CancelTurn {
        reply: mpsc::SyncSender<Result<bool, UiErrorCode>>,
    },
    NewThread {
        reply: mpsc::SyncSender<Result<Value, UiErrorCode>>,
    },
    ResolveApproval {
        request_id: RequestId,
        decision: SingleUseDecision,
        reply: mpsc::SyncSender<Result<Value, UiErrorCode>>,
    },
    ResolveUserInput {
        request_id: RequestId,
        answers: BTreeMap<String, Vec<String>>,
        reply: mpsc::SyncSender<Result<Value, UiErrorCode>>,
    },
    StageImage {
        jpeg: Vec<u8>,
    },
    InterruptSpeech,
    Stop,
}

enum LoopMsg {
    Cmd(Command),
    Conn(ConnectionEvent),
}

/// Handle to a running Codex Talk AI session.
pub(super) struct Handle {
    tx: mpsc::Sender<LoopMsg>,
    session_cancel: Cancel,
    connection: Mutex<Option<Arc<CodexConnection>>>,
    snapshot: Mutex<CodexSnapshot>,
    staged_image: Arc<AtomicBool>,
    speech: Arc<SpeechWorker>,
}

impl Handle {
    /// Immediately terminates the session, cancels TTS, and kills the child process tree.
    pub(super) fn cancel(&self) {
        self.session_cancel.cancel();
        self.speech.shutdown();
        if let Some(conn) = self.connection.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            conn.close();
        }
        let _ = self.tx.send(LoopMsg::Cmd(Command::Stop));
    }

    /// Stops only the currently playing and queued TTS speech without cancelling the Codex task
    /// (ADR-043, Decision 4).
    pub(super) fn interrupt_speech(&self) {
        self.speech.interrupt_playback();
        let _ = self.tx.send(LoopMsg::Cmd(Command::InterruptSpeech));
    }

    pub(super) fn send_turn(&self, text: String, channel: InputChannel) -> Result<Value, UiErrorCode> {
        if self.session_cancel.is_cancelled() {
            return Err(UiErrorCode::TalkNotReady);
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(LoopMsg::Cmd(Command::Turn {
                text,
                channel,
                reply: reply_tx,
            }))
            .is_err()
        {
            return Err(UiErrorCode::TalkNotReady);
        }
        reply_rx
            .recv_timeout(TURN_RPC_TIMEOUT + Duration::from_secs(2))
            .unwrap_or(Err(UiErrorCode::TalkCodexDisconnected))
    }

    pub(super) fn cancel_turn(&self) -> Result<bool, UiErrorCode> {
        if self.session_cancel.is_cancelled() {
            return Err(UiErrorCode::TalkNotReady);
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(LoopMsg::Cmd(Command::CancelTurn { reply: reply_tx }))
            .is_err()
        {
            return Err(UiErrorCode::TalkNotReady);
        }
        reply_rx
            .recv_timeout(TURN_RPC_TIMEOUT + Duration::from_secs(2))
            .unwrap_or(Err(UiErrorCode::TalkCodexDisconnected))
    }

    pub(super) fn new_thread(&self) -> Result<Value, UiErrorCode> {
        if self.session_cancel.is_cancelled() {
            return Err(UiErrorCode::TalkNotReady);
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(LoopMsg::Cmd(Command::NewThread { reply: reply_tx }))
            .is_err()
        {
            return Err(UiErrorCode::TalkNotReady);
        }
        reply_rx
            .recv_timeout(TURN_RPC_TIMEOUT + Duration::from_secs(2))
            .unwrap_or(Err(UiErrorCode::TalkCodexDisconnected))
    }

    pub(super) fn resolve_approval(
        &self,
        request_id: RequestId,
        decision: SingleUseDecision,
    ) -> Result<Value, UiErrorCode> {
        if self.session_cancel.is_cancelled() {
            return Err(UiErrorCode::TalkNotReady);
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(LoopMsg::Cmd(Command::ResolveApproval {
                request_id,
                decision,
                reply: reply_tx,
            }))
            .is_err()
        {
            return Err(UiErrorCode::TalkNotReady);
        }
        reply_rx
            .recv_timeout(TURN_RPC_TIMEOUT + Duration::from_secs(2))
            .unwrap_or(Err(UiErrorCode::TalkCodexDisconnected))
    }

    pub(super) fn resolve_user_input(
        &self,
        request_id: RequestId,
        answers: BTreeMap<String, Vec<String>>,
    ) -> Result<Value, UiErrorCode> {
        if self.session_cancel.is_cancelled() {
            return Err(UiErrorCode::TalkNotReady);
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(LoopMsg::Cmd(Command::ResolveUserInput {
                request_id,
                answers,
                reply: reply_tx,
            }))
            .is_err()
        {
            return Err(UiErrorCode::TalkNotReady);
        }
        reply_rx
            .recv_timeout(TURN_RPC_TIMEOUT + Duration::from_secs(2))
            .unwrap_or(Err(UiErrorCode::TalkCodexDisconnected))
    }

    pub(super) fn stage_image(&self, jpeg: Vec<u8>) -> bool {
        if self.session_cancel.is_cancelled() {
            return false;
        }
        if self.tx.send(LoopMsg::Cmd(Command::StageImage { jpeg })).is_ok() {
            self.staged_image.store(true, Ordering::Release);
            true
        } else {
            false
        }
    }

    fn snapshot(&self) -> CodexSnapshot {
        self.snapshot.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_snapshot(&self, core: &Core, next: CodexSnapshot) {
        let payload = next.to_json(core);
        *self.snapshot.lock().unwrap_or_else(|e| e.into_inner()) = next;
        core.notify("talk_ai_codex_status", payload);
    }

    fn set_connection(&self, conn: Option<Arc<CodexConnection>>) {
        let mut guard = self.connection.lock().unwrap_or_else(|e| e.into_inner());
        if self.session_cancel.is_cancelled()
            && let Some(c) = &conn
        {
            c.close();
        }
        *guard = conn;
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.cancel();
    }
}

// ------------------------------------------------------------------------- Temp image storage

/// Private per-session temporary directory for single-shot screen images. Deleted on drop.
struct SessionImageStore {
    dir: Option<PathBuf>,
    staged_path: Option<PathBuf>,
    active_turn_path: Option<PathBuf>,
    seq: u64,
}

impl SessionImageStore {
    fn new() -> Self {
        Self {
            dir: None,
            staged_path: None,
            active_turn_path: None,
            seq: 0,
        }
    }

    fn stage(&mut self, jpeg: &[u8]) -> Option<String> {
        let dir = match &self.dir {
            Some(d) => d.clone(),
            None => {
                let path = std::env::temp_dir().join(format!("astarot-codex-{}", uuid::Uuid::new_v4()));
                let mut builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                builder.create(&path).ok()?;
                self.dir = Some(path.clone());
                path
            }
        };
        if let Some(old) = self.staged_path.take() {
            let _ = std::fs::remove_file(old);
        }
        self.seq += 1;
        let file_path = dir.join(format!("shot-{}.jpg", self.seq));
        let write_ok = {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            opts.open(&file_path)
                .and_then(|mut f| std::io::Write::write_all(&mut f, jpeg))
                .is_ok()
        };
        if !write_ok {
            let _ = std::fs::remove_file(&file_path);
            return None;
        }
        let path_str = file_path.to_string_lossy().into_owned();
        self.staged_path = Some(file_path);
        Some(path_str)
    }

    fn take_for_turn(&mut self) -> Option<String> {
        self.cleanup_active_turn();
        let path = self.staged_path.take()?;
        let path_str = path.to_string_lossy().into_owned();
        self.active_turn_path = Some(path);
        Some(path_str)
    }

    fn cleanup_active_turn(&mut self) {
        if let Some(path) = self.active_turn_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for SessionImageStore {
    fn drop(&mut self) {
        self.cleanup_active_turn();
        if let Some(path) = self.staged_path.take() {
            let _ = std::fs::remove_file(path);
        }
        if let Some(dir) = self.dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

// ------------------------------------------------------------------------- Priority speech worker

struct SpeechQueueState {
    queue: SpeechQueue,
    shutdown: bool,
    playing_priority: Option<SpeechPriority>,
    current_tts_cancel: Arc<CancelToken>,
}

struct SpeechWorker {
    sync: Arc<(Mutex<SpeechQueueState>, Condvar)>,
    state: Arc<Mutex<State>>,
    seq: AtomicU64,
}

impl SpeechWorker {
    fn start(
        core: Arc<Core>,
        state: Arc<Mutex<State>>,
        answers_said: Arc<Mutex<answers::Answers>>,
        cues: Arc<avatar_cues::Cues>,
        session_cancel: Cancel,
    ) -> Arc<Self> {
        let sync = Arc::new((
            Mutex::new(SpeechQueueState {
                queue: SpeechQueue::new(),
                shutdown: false,
                playing_priority: None,
                current_tts_cancel: Arc::new(CancelToken::default()),
            }),
            Condvar::new(),
        ));
        let worker = Arc::new(Self {
            sync: Arc::clone(&sync),
            state: Arc::clone(&state),
            seq: AtomicU64::new(1),
        });
        let worker_ref = Arc::clone(&worker);
        let _ = std::thread::Builder::new()
            .name("talk-ai-codex-speech".into())
            .spawn(move || {
                run_speech_loop(core, state, answers_said, cues, session_cancel, worker_ref);
            });
        worker
    }

    fn enqueue(&self, priority: SpeechPriority, tag: &'static str, text: &str) {
        let preempt_audio = {
            let (lock, cv) = &*self.sync;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if guard.shutdown {
                return;
            }
            let outcome = guard.queue.push(priority, tag, text);
            if outcome.enqueued {
                let preempt = outcome.preempt_progress
                    && guard.playing_priority == Some(SpeechPriority::Progress);
                if preempt {
                    guard.current_tts_cancel.cancel();
                }
                cv.notify_one();
                preempt
            } else {
                false
            }
        };
        if preempt_audio
            && let Some(audio) = self.state.lock().unwrap().audio.as_ref()
        {
            audio.interrupt();
        }
    }

    fn interrupt_playback(&self) {
        let (lock, cv) = &*self.sync;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.queue.clear();
        guard.current_tts_cancel.cancel();
        cv.notify_one();
    }

    fn shutdown(&self) {
        let (lock, cv) = &*self.sync;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.shutdown = true;
        guard.queue.clear();
        guard.current_tts_cancel.cancel();
        cv.notify_all();
    }
}

fn run_speech_loop(
    core: Arc<Core>,
    state: Arc<Mutex<State>>,
    answers_said: Arc<Mutex<answers::Answers>>,
    cues: Arc<avatar_cues::Cues>,
    session_cancel: Cancel,
    worker: Arc<SpeechWorker>,
) {
    let (lock, cv) = &*worker.sync;
    loop {
        let (item, tts_cancel): (SpeechItem, Arc<CancelToken>) = {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if guard.shutdown || session_cancel.is_cancelled() {
                    return;
                }
                if let Some(item) = guard.queue.pop() {
                    let token = Arc::new(CancelToken::default());
                    guard.playing_priority = Some(item.priority);
                    guard.current_tts_cancel = Arc::clone(&token);
                    break (item, token);
                }
                guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        };

        let seq = worker.seq.fetch_add(1, Ordering::Relaxed);
        let item_id = format!("codex_{}_{}", item.tag, seq);

        let started = answers_said.lock().unwrap().hear(&Event::AnswerStarted);
        tell_answer(&core, started);
        cues.hear(avatar_cues::Happening::Answering);
        cues.hear(avatar_cues::Happening::Transcript(item.text.clone()));
        let tx_notice = answers_said.lock().unwrap().hear(&Event::Transcript {
            item_id: item_id.clone(),
            text: item.text.clone(),
        });
        tell_answer(&core, tx_notice);

        let audio = state.lock().unwrap().audio.clone();
        if let (Some(audio), Some(voice)) = (audio, core.voice()) {
            speak_via_audio(voice, &audio, &cues, &item_id, &item.text, &tts_cancel, &session_cancel);
        }

        let done_status = if tts_cancel.is_set() || session_cancel.is_cancelled() {
            Status::Cancelled
        } else {
            Status::Completed
        };
        let done = answers_said.lock().unwrap().hear(&Event::AnswerDone { status: done_status });
        tell_answer(&core, done);
        cues.hear(avatar_cues::Happening::AnswerDone);

        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.playing_priority = None;
    }
}

fn speak_via_audio(
    voice: &super::super::voice::Voice,
    audio: &super::audio::Audio,
    cues: &avatar_cues::Cues,
    item_id: &str,
    text: &str,
    tts_cancel: &CancelToken,
    session_cancel: &Cancel,
) {
    let Some(frames) = voice.synthesize_for_talk_ai(text, tts_cancel) else {
        return;
    };
    let mut resampler: Option<(u32, u16, pcm::Resampler)> = None;
    let mut pending: Vec<i16> = Vec::new();
    let mut announced_audio = false;

    for frame in frames {
        if tts_cancel.is_set() || session_cancel.is_cancelled() {
            return;
        }
        let Ok(frame) = frame else {
            return;
        };
        let rate = frame.sample_rate();
        let channels = frame.channels();
        if rate == 0 || channels == 0 {
            continue;
        }
        let samples: Vec<i16> = frame
            .pcm()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b))
            .collect();
        let mono = pcm::to_mono(&samples, channels.into());
        if rate == RATE {
            pending.extend(mono);
        } else {
            if resampler
                .as_ref()
                .is_none_or(|(old_rate, old_ch, _)| (*old_rate, *old_ch) != (rate, channels))
            {
                resampler = Some((rate, channels, pcm::Resampler::new(rate, RATE)));
            }
            let (_, _, r) = resampler.as_mut().unwrap();
            pending.extend(pcm::to_i16(&r.process(&pcm::to_f32(&mono))));
        }
        for block in pending.as_chunks::<PLAYBACK_FRAME_SAMPLES>().0 {
            if tts_cancel.is_set() || session_cancel.is_cancelled() {
                return;
            }
            if !announced_audio {
                announced_audio = true;
                cues.hear(avatar_cues::Happening::AudioCame);
            }
            audio.push(item_id.to_owned(), pcm::bytes(block));
        }
        let consumed = pending.len() / PLAYBACK_FRAME_SAMPLES * PLAYBACK_FRAME_SAMPLES;
        pending.drain(..consumed);
    }
    if !pending.is_empty() && !tts_cancel.is_set() && !session_cancel.is_cancelled() {
        if !announced_audio {
            cues.hear(avatar_cues::Happening::AudioCame);
        }
        audio.push(item_id.to_owned(), pcm::bytes(&pending));
    }
}

fn tell_answer(core: &Core, answer: Option<Value>) {
    if let Some(mut answer) = answer {
        answer["desktop_caption"] = json!(core.captions_take_answers());
        core.notify(answers::NOTICE, answer);
    }
}

fn speak_local_startup_alert(
    core: &Core,
    voice: &super::super::voice::Voice,
    text: &str,
    tts_cancel: &CancelToken,
) {
    let Some(frames) = voice.synthesize_for_talk_ai(text, tts_cancel) else {
        return;
    };
    let voice_platform = &core.services().voice;
    let Ok(default_monitor) = voice_platform.default_monitor() else {
        return;
    };
    let Ok(mut output) = voice_platform.local_answer(&default_monitor, RATE, &[]) else {
        return;
    };
    let token = astarot_audio_routing::router::CancelToken::default();
    let mut resampler: Option<(u32, u16, pcm::Resampler)> = None;
    for frame in frames {
        if core.shutdown_requested() || tts_cancel.is_set() {
            break;
        }
        let Ok(frame) = frame else {
            break;
        };
        let rate = frame.sample_rate();
        let channels = frame.channels();
        if rate == 0 || channels == 0 {
            continue;
        }
        let samples: Vec<i16> = frame
            .pcm()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b))
            .collect();
        let mono = pcm::to_mono(&samples, channels.into());
        let pcm_out = if rate == RATE {
            mono
        } else {
            if resampler
                .as_ref()
                .is_none_or(|(old_rate, old_ch, _)| (*old_rate, *old_ch) != (rate, channels))
            {
                resampler = Some((rate, channels, pcm::Resampler::new(rate, RATE)));
            }
            let (_, _, r) = resampler.as_mut().unwrap();
            pcm::to_i16(&r.process(&pcm::to_f32(&mono)))
        };
        if output.write(&pcm::bytes(&pcm_out), &token).is_err() {
            break;
        }
    }
    let _ = output.close(true, &token);
}

/// Emits an urgent failure notice on `/run/talk_ai_answer` so the user sees (and hears when TTS
/// is active) why Codex refused to start or halted (ADR-043, Decisions 6 & ★7).
fn announce_failure(
    core: &Core,
    state: &Mutex<State>,
    answers_said: &Mutex<answers::Answers>,
    cues: &avatar_cues::Cues,
    text: &str,
) {
    let started = answers_said.lock().unwrap().hear(&Event::AnswerStarted);
    tell_answer(core, started);
    let tx_notice = answers_said.lock().unwrap().hear(&Event::Transcript {
        item_id: "codex_failure".into(),
        text: text.to_owned(),
    });
    tell_answer(core, tx_notice);

    let audio = state.lock().unwrap().audio.clone();
    if let Some(voice) = core.voice() {
        let tts_cancel = CancelToken::default();
        if let Some(audio) = audio {
            let session_cancel = Cancel::new();
            speak_via_audio(voice, &audio, cues, "codex_failure", text, &tts_cancel, &session_cancel);
        } else if !core.shutdown_requested() && !voice.muted() {
            // Startup refusal (e.g. apiKey billing rejected before `/set/enable/talk_ai_audio`):
            // speak the alert on the local headphones monitor if TTS is enabled, never on a shared
            // virtual microphone.
            speak_local_startup_alert(core, voice, text, &tts_cancel);
        }
    }

    let done = answers_said.lock().unwrap().hear(&Event::AnswerDone {
        status: Status::Completed,
    });
    tell_answer(core, done);
}

// ------------------------------------------------------------------------- Owned child spawning

/// Spawns `codex app-server --listen stdio://` as an ASTAROT-owned child process with an
/// allowlisted environment (stripping `OPENAI_API_KEY`) and OS process-tree termination on close.
fn spawn_owned_codex(config: &ChildSpawnConfig) -> Result<SplitTransport, CodexError> {
    let mut cmd = config.build_command();

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        #[cfg(target_os = "linux")]
        {
            let parent_pid = std::process::id() as libc::pid_t;
            // Runs between fork and exec: async-signal-safe calls only.
            unsafe {
                cmd.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::getppid() != parent_pid {
                        return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                    }
                    Ok(())
                });
            }
        }
        let mut child = cmd.spawn().map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                CodexError::NotInstalled
            } else {
                CodexError::SpawnFailed
            }
        })?;
        let pid = child.id() as libc::pid_t;
        let stdin = child.stdin.take().ok_or(CodexError::SpawnFailed)?;
        let stdout = child.stdout.take().ok_or(CodexError::SpawnFailed)?;
        let child = Arc::new(Mutex::new(child));
        let closer = Arc::new(move || {
            let mut guard = child.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(guard.try_wait(), Ok(None)) {
                // Kill the entire process group so grandchildren cannot survive Stop All.
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
                let _ = guard.kill();
                let deadline = Instant::now() + Duration::from_millis(500);
                while matches!(guard.try_wait(), Ok(None)) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        });
        Ok(SplitTransport {
            writer: Box::new(stdin),
            reader: Box::new(BufReader::new(stdout)),
            closer,
        })
    }

    #[cfg(windows)]
    {
        let owned = astarot_ops::process::OwnedChild::spawn(cmd).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                CodexError::NotInstalled
            } else {
                CodexError::SpawnFailed
            }
        })?;
        let stdin = owned.take_stdin().ok_or(CodexError::SpawnFailed)?;
        let stdout = owned.take_stdout().ok_or(CodexError::SpawnFailed)?;
        let owned = Arc::new(Mutex::new(Some(owned)));
        let closer = Arc::new(move || {
            // Dropping OwnedChild kills the child, reaps it, and closes the kill-on-close Job Object.
            let _ = owned.lock().unwrap_or_else(|e| e.into_inner()).take();
        });
        Ok(SplitTransport {
            writer: Box::new(stdin),
            reader: Box::new(BufReader::new(stdout)),
            closer,
        })
    }
}

// ------------------------------------------------------------------------- Session startup & worker

/// Validates saved Codex settings before starting a session.
pub(super) fn validate_start_params(core: &Core) -> Result<StartParams, UiErrorCode> {
    let workdir = core.config().read(keys::TALK_AI_CODEX_WORKDIR);
    if workdir.is_empty() || !Path::new(&workdir).is_dir() {
        return Err(UiErrorCode::TalkCodexWorkdirInvalid);
    }
    let permission = core.config().read(keys::TALK_AI_CODEX_PERMISSION);
    let profile = match permission.as_str() {
        "read_only" => PermissionProfile::ReadOnly,
        "workspace_write" => PermissionProfile::WorkspaceWrite {
            writable_root: workdir.clone(),
        },
        _ => return Err(UiErrorCode::TalkSettingsInvalid),
    };
    let model = core.config().read(keys::TALK_AI_CODEX_MODEL);
    let model = (!model.trim().is_empty()).then_some(model);
    let user_instructions = core.config().read(keys::TALK_AI_INSTRUCTIONS);
    Ok(StartParams {
        working_dir: workdir,
        profile,
        model,
        user_instructions,
    })
}

/// Starts the background worker for one Codex Talk AI session.
pub(super) fn start_session(
    core: &Arc<Core>,
    state: Arc<Mutex<State>>,
    answers_said: Arc<Mutex<answers::Answers>>,
    cues: Arc<avatar_cues::Cues>,
    params: StartParams,
    staged_image: Arc<AtomicBool>,
) -> Arc<Handle> {
    let (tx, rx) = mpsc::channel();
    let session_cancel = Cancel::new();
    let speech = SpeechWorker::start(
        Arc::clone(core),
        Arc::clone(&state),
        Arc::clone(&answers_said),
        Arc::clone(&cues),
        session_cancel.clone(),
    );
    let session_id = state.lock().unwrap().id;
    let initial_snapshot = CodexSnapshot {
        session_id: Some(session_id),
        ..CodexSnapshot::default()
    };
    let handle = Arc::new(Handle {
        tx: tx.clone(),
        session_cancel,
        connection: Mutex::new(None),
        snapshot: Mutex::new(initial_snapshot),
        staged_image,
        speech,
    });

    let worker_core = Arc::clone(core);
    let worker_handle = Arc::clone(&handle);
    let worker_state = Arc::clone(&state);
    let spawn_state = Arc::clone(&state);
    let spawn = std::thread::Builder::new()
        .name("talk-ai-codex".into())
        .spawn(move || {
            run_worker(
                worker_core,
                worker_handle,
                worker_state,
                answers_said,
                cues,
                params,
                tx,
                rx,
            );
        });
    if spawn.is_err() {
        let mut st = spawn_state.lock().unwrap();
        st.stop_media();
        st.phase = "failed";
        st.error = Some(UiErrorCode::TalkCodexUnavailable.as_str());
    }
    handle
}

#[allow(clippy::too_many_arguments)]
fn finish_session(
    core: &Core,
    state: &Mutex<State>,
    answers_said: &Mutex<answers::Answers>,
    cues: &avatar_cues::Cues,
    handle: &Handle,
    conn: Option<&CodexConnection>,
    failure: Option<&'static str>,
    failure_spoken: Option<&str>,
    rate_limited: bool,
    rate_limit_resets_at: Option<i64>,
) {
    if let Some(c) = conn {
        c.join_reader();
    }
    handle.set_connection(None);
    handle.speech.shutdown();
    handle.staged_image.store(false, Ordering::Release);

    if let Some(spoken) = failure_spoken {
        announce_failure(core, state, answers_said, cues, spoken);
    }

    let notices = answers_said.lock().unwrap().closed(false);
    for notice in notices {
        tell_answer(core, Some(notice));
    }
    cues.hear(avatar_cues::Happening::Closed);

    let session_id = state.lock().unwrap().id;
    let final_codex = CodexSnapshot {
        session_id: Some(session_id),
        thread_id: None,
        task_state: if failure.is_some() { "failed" } else { "idle" },
        active_turn_id: None,
        queued_next_turn: false,
        pending_approval: None,
        pending_user_input: None,
        rate_limited,
        rate_limit_resets_at,
        last_error: failure,
    };
    handle.set_snapshot(core, final_codex);

    let status = {
        let mut st = state.lock().unwrap();
        st.stop_media();
        if st.phase != "failed" {
            match failure {
                Some(code) => {
                    st.phase = "failed";
                    st.error = Some(code);
                }
                None => st.phase = "idle",
            }
        }
        st.status()
    };
    core.notify("talk_ai_status", status);
}

fn rate_limit_spoken_message(resets_at: Option<i64>) -> String {
    match resets_at {
        Some(ts) => format!(
            "Codex subscription usage limit reached (reset timestamp {ts}). Stopped without retrying or switching to a paid API."
        ),
        None => "Codex subscription usage limit reached. Stopped without retrying or switching to a paid API.".to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_worker(
    core: Arc<Core>,
    handle: Arc<Handle>,
    state: Arc<Mutex<State>>,
    answers_said: Arc<Mutex<answers::Answers>>,
    cues: Arc<avatar_cues::Cues>,
    params: StartParams,
    loop_tx: mpsc::Sender<LoopMsg>,
    loop_rx: mpsc::Receiver<LoopMsg>,
) {
    let session_id = state.lock().unwrap().id;
    let mut images = SessionImageStore::new();

    if handle.session_cancel.is_cancelled() {
        finish_session(&core, &state, &answers_said, &cues, &handle, None, None, None, false, None);
        return;
    }

    // 1. Spawn ASTAROT-owned `codex app-server --listen stdio://` child process.
    let spawn_cfg = (core.services().talk_ai.codex_spawn)();
    let split = match spawn_owned_codex(&spawn_cfg) {
        Ok(split) => split,
        Err(CodexError::NotInstalled) => {
            core.step("Talk AI (Codex): codex binary not found");
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                None,
                Some(UiErrorCode::TalkCodexNotInstalled.as_str()),
                Some("Codex CLI was not found on your PC. Install Codex and sign in first."),
                false,
                None,
            );
            return;
        }
        Err(_) => {
            core.step("Talk AI (Codex): failed to spawn codex app-server");
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                None,
                Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                Some("Codex could not be started."),
                false,
                None,
            );
            return;
        }
    };

    let (conn, conn_events) = match CodexConnection::start(split) {
        Ok(pair) => pair,
        Err(_) => {
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                None,
                Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                Some("Codex could not be started."),
                false,
                None,
            );
            return;
        }
    };
    handle.set_connection(Some(Arc::clone(&conn)));

    // Bridge incoming connection events into the unified session channel.
    let bridge_tx = loop_tx.clone();
    let _ = std::thread::Builder::new()
        .name("talk-ai-codex-bridge".into())
        .spawn(move || {
            while let Ok(ev) = conn_events.recv() {
                let terminal = !matches!(ev, ConnectionEvent::Event(_));
                if bridge_tx.send(LoopMsg::Conn(ev)).is_err() || terminal {
                    break;
                }
            }
        });

    // 2. Mandatory initialize / initialized handshake.
    let app_version = core.config().environment().version.clone();
    if let Err(err) = conn.initialize("astarot", &app_version, START_RPC_TIMEOUT) {
        if handle.session_cancel.is_cancelled() {
            finish_session(&core, &state, &answers_said, &cues, &handle, Some(&conn), None, None, false, None);
            return;
        }
        let code = if matches!(err, CodexError::Disconnected) {
            UiErrorCode::TalkCodexDisconnected.as_str()
        } else {
            UiErrorCode::TalkCodexUnavailable.as_str()
        };
        core.step("Talk AI (Codex): initialize handshake failed");
        finish_session(
            &core,
            &state,
            &answers_said,
            &cues,
            &handle,
            Some(&conn),
            Some(code),
            Some("Codex did not complete the startup handshake."),
            false,
            None,
        );
        return;
    }

    // 3. Billing & sign-in verification via `account/read` (ADR-043, ★7).
    let account = match conn.read_account(START_RPC_TIMEOUT) {
        Ok(acc) => acc,
        Err(_) => {
            if handle.session_cancel.is_cancelled() {
                finish_session(&core, &state, &answers_said, &cues, &handle, Some(&conn), None, None, false, None);
                return;
            }
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                Some(&conn),
                Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                Some("Could not read Codex account status."),
                false,
                None,
            );
            return;
        }
    };
    match account.billing_disposition() {
        BillingDisposition::SubscriptionAllowed => {}
        BillingDisposition::ApiKeyRejected => {
            core.step("Talk AI (Codex): refused apiKey billing mode (subscription required)");
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                Some(&conn),
                Some(UiErrorCode::TalkCodexApiKeyRejected.as_str()),
                Some(
                    "Codex is using API key billing, not a subscription plan. Start was refused to prevent pay-per-token charges.",
                ),
                false,
                None,
            );
            return;
        }
        BillingDisposition::AuthRequired => {
            core.step("Talk AI (Codex): refused signed-out account");
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                Some(&conn),
                Some(UiErrorCode::TalkCodexAuthRequired.as_str()),
                Some("Codex is not signed in. Please sign in to your Codex subscription account first."),
                false,
                None,
            );
            return;
        }
        BillingDisposition::UnsupportedAccount => {
            core.step("Talk AI (Codex): refused non-subscription account type");
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                Some(&conn),
                Some(UiErrorCode::TalkCodexApiKeyRejected.as_str()),
                Some("Codex is not signed into a ChatGPT subscription account. Start was refused."),
                false,
                None,
            );
            return;
        }
    }

    // 4. Quota check via `account/rateLimits/read` (ADR-043, Decision 6).
    let mut rate_limit_resets_at = match conn.read_rate_limits(START_RPC_TIMEOUT) {
        Ok(limits) => {
            let resets_at = limits.primary_resets_at;
            if limits.is_blocked() {
                core.step("Talk AI (Codex): subscription quota blocked at startup; zero retries");
                let msg = rate_limit_spoken_message(resets_at);
                finish_session(
                    &core,
                    &state,
                    &answers_said,
                    &cues,
                    &handle,
                    Some(&conn),
                    Some(UiErrorCode::TalkCodexRateLimited.as_str()),
                    Some(&msg),
                    true,
                    resets_at,
                );
                return;
            }
            resets_at
        }
        Err(_) => {
            if handle.session_cancel.is_cancelled() {
                finish_session(&core, &state, &answers_said, &cues, &handle, Some(&conn), None, None, false, None);
                return;
            }
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                Some(&conn),
                Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                Some("Could not read Codex quota status."),
                false,
                None,
            );
            return;
        }
    };

    // 5. Start one persistent thread (`ephemeral: false`, `approvalsReviewer: "user"`,
    //    non-overridable safety instructions).
    let thread_config = ThreadStartConfig {
        cwd: params.working_dir.clone(),
        profile: params.profile.clone(),
        model: params.model.clone(),
        developer_instructions: Some(compose_developer_instructions(&params.user_instructions)),
    };
    let thread = match conn.start_thread(&thread_config, START_RPC_TIMEOUT) {
        Ok(t) => t,
        Err(_) => {
            if handle.session_cancel.is_cancelled() {
                finish_session(&core, &state, &answers_said, &cues, &handle, Some(&conn), None, None, false, None);
                return;
            }
            finish_session(
                &core,
                &state,
                &answers_said,
                &cues,
                &handle,
                Some(&conn),
                Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                Some("Could not start a Codex thread in the selected folder."),
                false,
                rate_limit_resets_at,
            );
            return;
        }
    };
    // Defense in depth: refuse if the server ever overrode approvalsReviewer away from "user".
    if thread.approvals_reviewer.as_deref().is_some_and(|r| r != "user") {
        core.step("Talk AI (Codex): server did not pin approvalsReviewer to user; refusing session");
        finish_session(
            &core,
            &state,
            &answers_said,
            &cues,
            &handle,
            Some(&conn),
            Some(UiErrorCode::TalkCodexUnavailable.as_str()),
            Some("Codex did not accept user-gated approvals. Session refused for safety."),
            false,
            rate_limit_resets_at,
        );
        return;
    }

    if handle.session_cancel.is_cancelled() {
        finish_session(&core, &state, &answers_said, &cues, &handle, Some(&conn), None, None, false, None);
        return;
    }

    let mut thread_id = thread.thread_id;
    let mut tracker = TaskTracker::new();

    {
        let mut st = state.lock().unwrap();
        if st.phase == "failed" {
            drop(st);
            finish_session(&core, &state, &answers_said, &cues, &handle, Some(&conn), None, None, false, None);
            return;
        }
        st.phase = "ready";
        let status = st.status();
        drop(st);
        core.notify("talk_ai_status", status);
    }
    handle.set_snapshot(
        &core,
        CodexSnapshot::from_tracker(
            session_id,
            Some(thread_id.clone()),
            &tracker,
            false,
            rate_limit_resets_at,
            None,
        ),
    );
    cues.hear(avatar_cues::Happening::Ready);

    let publish = |tracker: &TaskTracker,
                   thread_id: &str,
                   rate_limited: bool,
                   resets_at: Option<i64>,
                   last_error: Option<&'static str>| {
        handle.set_snapshot(
            &core,
            CodexSnapshot::from_tracker(
                session_id,
                Some(thread_id.to_owned()),
                tracker,
                rate_limited,
                resets_at,
                last_error,
            ),
        );
    };

    // 6. Main event loop.
    while let Ok(msg) = loop_rx.recv() {
        if handle.session_cancel.is_cancelled() {
            break;
        }
        match msg {
            LoopMsg::Cmd(Command::Stop) => break,
            LoopMsg::Cmd(Command::InterruptSpeech) => {
                // Speech interruption only: active Codex task keeps running (ADR-043, Decision 4).
                let notice = answers_said.lock().unwrap().hear(&Event::StopPlayback);
                tell_answer(&core, notice);
                cues.hear(avatar_cues::Happening::Quiet);
            }
            LoopMsg::Cmd(Command::StageImage { jpeg }) => {
                if images.stage(&jpeg).is_some() {
                    handle.staged_image.store(true, Ordering::Release);
                    let status = state.lock().unwrap().status();
                    core.notify("talk_ai_status", status);
                }
            }
            LoopMsg::Cmd(Command::CancelTurn { reply }) => {
                let Some(turn_id) = tracker.state().active_turn_id().map(str::to_owned) else {
                    let _ = reply.send(Err(UiErrorCode::TalkNotReady));
                    continue;
                };
                tracker.clear_queued_next_turn();
                match conn.interrupt_turn(&thread_id, &turn_id, TURN_RPC_TIMEOUT) {
                    Ok(()) => {
                        handle.speech.enqueue(SpeechPriority::Urgent, "cancel", "Cancelling the current task.");
                        let _ = reply.send(Ok(true));
                    }
                    Err(CodexError::Disconnected) => {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                        tracker.mark_failed(UiErrorCode::TalkCodexDisconnected.as_str());
                        finish_session(
                            &core,
                            &state,
                            &answers_said,
                            &cues,
                            &handle,
                            Some(&conn),
                            Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                            Some("The connection to the local Codex session was lost."),
                            false,
                            rate_limit_resets_at,
                        );
                        return;
                    }
                    Err(_) => {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexUnavailable));
                    }
                }
            }
            LoopMsg::Cmd(Command::NewThread { reply }) => {
                if tracker.state().is_active() {
                    let _ = reply.send(Err(UiErrorCode::TalkTurnBusy));
                    continue;
                }
                match conn.start_thread(&thread_config, START_RPC_TIMEOUT) {
                    Ok(next) => {
                        if next.approvals_reviewer.as_deref().is_some_and(|r| r != "user") {
                            let _ = reply.send(Err(UiErrorCode::TalkCodexUnavailable));
                            finish_session(
                                &core,
                                &state,
                                &answers_said,
                                &cues,
                                &handle,
                                Some(&conn),
                                Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                                Some("Codex did not accept user-gated approvals. Session stopped."),
                                false,
                                rate_limit_resets_at,
                            );
                            return;
                        }
                        thread_id = next.thread_id;
                        tracker.reset_idle();
                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                        let _ = reply.send(Ok(json!({ "thread_id": thread_id })));
                    }
                    Err(CodexError::Disconnected) => {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                        finish_session(
                            &core,
                            &state,
                            &answers_said,
                            &cues,
                            &handle,
                            Some(&conn),
                            Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                            Some("The connection to the local Codex session was lost."),
                            false,
                            rate_limit_resets_at,
                        );
                        return;
                    }
                    Err(_) => {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexUnavailable));
                    }
                }
            }
            LoopMsg::Cmd(Command::ResolveApproval {
                request_id,
                decision,
                reply,
            }) => {
                match tracker.resolve_approval(&request_id, decision, InputChannel::Ui) {
                    Ok(kind) => {
                        let wire_res = match kind {
                            ApprovalKind::CommandExecution => {
                                conn.respond_command_approval(&request_id, decision)
                            }
                            ApprovalKind::FileChange => {
                                conn.respond_file_change_approval(&request_id, decision)
                            }
                        };
                        match wire_res {
                            Ok(()) => {
                                publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                                let _ = reply.send(Ok(json!({ "decision": decision.as_wire() })));
                            }
                            Err(_) => {
                                let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                                finish_session(
                                    &core,
                                    &state,
                                    &answers_said,
                                    &cues,
                                    &handle,
                                    Some(&conn),
                                    Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                                    Some("The connection to the local Codex session was lost."),
                                    false,
                                    rate_limit_resets_at,
                                );
                                return;
                            }
                        }
                    }
                    Err(InputGuardError::ApprovalAcceptUiOnly) => {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexApprovalUiOnly));
                    }
                    Err(InputGuardError::NoPendingRequest | InputGuardError::RequestIdMismatch) => {
                        let _ = reply.send(Err(UiErrorCode::TalkNotReady));
                    }
                    Err(InputGuardError::SecretInputUiOnly) => {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexSecretUiOnly));
                    }
                }
            }
            LoopMsg::Cmd(Command::ResolveUserInput {
                request_id,
                answers,
                reply,
            }) => {
                match tracker.resolve_user_input(&request_id, InputChannel::Ui) {
                    Ok(()) => match conn.respond_user_input(&request_id, &answers) {
                        Ok(()) => {
                            publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                            let _ = reply.send(Ok(json!({ "submitted": true })));
                        }
                        Err(_) => {
                            let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                            finish_session(
                                &core,
                                &state,
                                &answers_said,
                                &cues,
                                &handle,
                                Some(&conn),
                                Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                                Some("The connection to the local Codex session was lost."),
                                false,
                                rate_limit_resets_at,
                            );
                            return;
                        }
                    },
                    Err(InputGuardError::SecretInputUiOnly) => {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexSecretUiOnly));
                    }
                    Err(_) => {
                        let _ = reply.send(Err(UiErrorCode::TalkNotReady));
                    }
                }
            }
            LoopMsg::Cmd(Command::Turn {
                text,
                channel,
                reply,
            }) => {
                // Case A: waiting for approval confirmation (ADR-043, ★4).
                if let Some(pending) = tracker.state().pending_approval().cloned() {
                    if channel == InputChannel::Voice {
                        match classify_approval_voice(&text) {
                            ApprovalVoiceAction::Decline => {
                                if let Ok(kind) = tracker.resolve_approval(
                                    &pending.request_id,
                                    SingleUseDecision::Decline,
                                    InputChannel::Voice,
                                ) {
                                    let res = match kind {
                                        ApprovalKind::CommandExecution => conn
                                            .respond_command_approval(&pending.request_id, SingleUseDecision::Decline),
                                        ApprovalKind::FileChange => conn
                                            .respond_file_change_approval(&pending.request_id, SingleUseDecision::Decline),
                                    };
                                    if res.is_ok() {
                                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                                        handle.speech.enqueue(SpeechPriority::Urgent, "approval_decline", "Approval declined.");
                                        let _ = reply.send(Ok(json!({ "accepted": true, "action": "declined" })));
                                    } else {
                                        let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                                    }
                                }
                            }
                            ApprovalVoiceAction::Cancel => {
                                if let Ok(kind) = tracker.resolve_approval(
                                    &pending.request_id,
                                    SingleUseDecision::Cancel,
                                    InputChannel::Voice,
                                ) {
                                    let res = match kind {
                                        ApprovalKind::CommandExecution => conn
                                            .respond_command_approval(&pending.request_id, SingleUseDecision::Cancel),
                                        ApprovalKind::FileChange => conn
                                            .respond_file_change_approval(&pending.request_id, SingleUseDecision::Cancel),
                                    };
                                    if res.is_ok() {
                                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                                        handle.speech.enqueue(SpeechPriority::Urgent, "approval_cancel", "Approval cancelled.");
                                        let _ = reply.send(Ok(json!({ "accepted": true, "action": "cancelled" })));
                                    } else {
                                        let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                                    }
                                }
                            }
                            ApprovalVoiceAction::Repeat => {
                                handle.speech.enqueue(SpeechPriority::Urgent, "approval_repeat", &pending.summary);
                                let _ = reply.send(Ok(json!({ "accepted": true, "action": "repeated" })));
                            }
                            ApprovalVoiceAction::RequiresScreenAction => {
                                handle.speech.enqueue(
                                    SpeechPriority::Urgent,
                                    "approval_ui_only",
                                    "Approval must be confirmed on screen. You can say decline, cancel, or repeat.",
                                );
                                let _ = reply.send(Err(UiErrorCode::TalkCodexApprovalUiOnly));
                            }
                        }
                    } else {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexApprovalPending));
                    }
                    continue;
                }

                // Case B: waiting for structured user input (ADR-043, Decision 3).
                if let Some(pending) = tracker.state().pending_user_input().cloned() {
                    if pending.has_secret && channel == InputChannel::Voice {
                        handle.speech.enqueue(
                            SpeechPriority::Urgent,
                            "secret_ui_only",
                            "This input is secret and must be entered on screen.",
                        );
                        let _ = reply.send(Err(UiErrorCode::TalkCodexSecretUiOnly));
                    } else {
                        let _ = reply.send(Err(UiErrorCode::TalkCodexApprovalPending));
                    }
                    continue;
                }

                // Case C: active turn running -> local cancel/status or `turn/steer` (ADR-043, ★5).
                if let Some(active_turn_id) = tracker.state().active_turn_id().map(str::to_owned) {
                    match classify_running_utterance(&text) {
                        RunningUtterance::Cancel => {
                            tracker.clear_queued_next_turn();
                            match conn.interrupt_turn(&thread_id, &active_turn_id, TURN_RPC_TIMEOUT) {
                                Ok(()) => {
                                    handle.speech.enqueue(
                                        SpeechPriority::Urgent,
                                        "cancel",
                                        "Cancelling the current task.",
                                    );
                                    let _ = reply.send(Ok(json!({ "accepted": true, "action": "cancel" })));
                                }
                                Err(CodexError::Disconnected) => {
                                    let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                                    finish_session(
                                        &core,
                                        &state,
                                        &answers_said,
                                        &cues,
                                        &handle,
                                        Some(&conn),
                                        Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                                        Some("The connection to the local Codex session was lost."),
                                        false,
                                        rate_limit_resets_at,
                                    );
                                    return;
                                }
                                Err(_) => {
                                    let _ = reply.send(Err(UiErrorCode::TalkCodexUnavailable));
                                }
                            }
                        }
                        RunningUtterance::StatusQuery => {
                            let summary = tracker.local_status_summary();
                            handle.speech.enqueue(SpeechPriority::Urgent, "status", &summary);
                            let _ = reply.send(Ok(json!({ "accepted": true, "action": "status", "summary": summary })));
                        }
                        RunningUtterance::FollowUp(follow_up) => {
                            let img_path = images.take_for_turn();
                            if img_path.is_some() {
                                handle.staged_image.store(false, Ordering::Release);
                                let status = state.lock().unwrap().status();
                                core.notify("talk_ai_status", status);
                            }
                            let mut inputs = vec![TurnInput::Text(follow_up.clone())];
                            if let Some(ref p) = img_path {
                                inputs.push(TurnInput::LocalImage { path: p.clone() });
                            }
                            match conn.steer_turn(&thread_id, &active_turn_id, &inputs, TURN_RPC_TIMEOUT) {
                                Ok(SteerResult::Steered { turn_id }) => {
                                    let echo = format!("Added to the task: {follow_up}");
                                    handle.speech.enqueue(SpeechPriority::Urgent, "steer", &echo);
                                    let _ = reply.send(Ok(json!({
                                        "accepted": true,
                                        "action": "steered",
                                        "turn_id": turn_id,
                                    })));
                                }
                                Ok(SteerResult::NotSteerable) => {
                                    tracker.queue_next_turn(QueuedNextTurn {
                                        text: follow_up.clone(),
                                        image_path: img_path,
                                    });
                                    publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                                    let echo = format!("Queued for the next turn: {follow_up}");
                                    handle.speech.enqueue(SpeechPriority::Urgent, "queued", &echo);
                                    let _ = reply.send(Ok(json!({
                                        "accepted": true,
                                        "action": "queued_next_turn",
                                    })));
                                }
                                Err(CodexError::Disconnected) => {
                                    let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                                    finish_session(
                                        &core,
                                        &state,
                                        &answers_said,
                                        &cues,
                                        &handle,
                                        Some(&conn),
                                        Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                                        Some("The connection to the local Codex session was lost."),
                                        false,
                                        rate_limit_resets_at,
                                    );
                                    return;
                                }
                                Err(_) => {
                                    let _ = reply.send(Err(UiErrorCode::TalkCodexUnavailable));
                                }
                            }
                        }
                    }
                    continue;
                }

                // Case D: Idle / Done / Failed -> start a new turn.
                let img_path = images.take_for_turn();
                if img_path.is_some() {
                    handle.staged_image.store(false, Ordering::Release);
                    let status = state.lock().unwrap().status();
                    core.notify("talk_ai_status", status);
                }
                let mut inputs = vec![TurnInput::Text(text)];
                if let Some(p) = img_path {
                    inputs.push(TurnInput::LocalImage { path: p });
                }
                tracker.mark_accepted(None);
                publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                cues.hear(avatar_cues::Happening::TurnEnded);

                match conn.start_turn(&thread_id, &inputs, &params.profile, TURN_RPC_TIMEOUT) {
                    Ok(turn) => {
                        tracker.mark_running(turn.turn_id.clone());
                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                        handle.speech.enqueue(SpeechPriority::Progress, "accepted", "Starting your task.");
                        let _ = reply.send(Ok(json!({
                            "accepted": true,
                            "action": "started",
                            "turn_id": turn.turn_id,
                        })));
                    }
                    Err(CodexError::Disconnected) => {
                        images.cleanup_active_turn();
                        tracker.mark_failed(UiErrorCode::TalkCodexDisconnected.as_str());
                        let _ = reply.send(Err(UiErrorCode::TalkCodexDisconnected));
                        finish_session(
                            &core,
                            &state,
                            &answers_said,
                            &cues,
                            &handle,
                            Some(&conn),
                            Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                            Some("The connection to the local Codex session was lost."),
                            false,
                            rate_limit_resets_at,
                        );
                        return;
                    }
                    Err(_) => {
                        images.cleanup_active_turn();
                        tracker.mark_failed(UiErrorCode::TalkCodexUnavailable.as_str());
                        publish(
                            &tracker,
                            &thread_id,
                            false,
                            rate_limit_resets_at,
                            Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                        );
                        let _ = reply.send(Err(UiErrorCode::TalkCodexUnavailable));
                    }
                }
            }
            LoopMsg::Conn(ConnectionEvent::Event(CodexEvent::Request(req))) => {
                match tracker.on_server_request(req) {
                    ServerRequestAction::AwaitApproval(pending) => {
                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                        handle.speech.enqueue(
                            SpeechPriority::Urgent,
                            "approval",
                            &format!("{} Confirm on screen.", pending.summary),
                        );
                    }
                    ServerRequestAction::AwaitUserInput(pending) => {
                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                        let prompt = if pending.has_secret {
                            "Codex needs a secret input. Please enter it on screen.".to_owned()
                        } else if let Some(first) = pending.questions.first() {
                            format!("Codex asks: {}", first.question)
                        } else {
                            "Codex is waiting for your input on screen.".to_owned()
                        };
                        handle.speech.enqueue(SpeechPriority::Urgent, "user_input", &prompt);
                    }
                    ServerRequestAction::AutoDeclinePermissions(id) => {
                        let _ = conn.respond_permissions_decline(&id);
                    }
                    ServerRequestAction::AutoDeclineMcpElicitation(id) => {
                        let _ = conn.respond_mcp_elicitation_decline(&id);
                    }
                    ServerRequestAction::RejectUnknown { id, .. } => {
                        let _ = conn.respond_method_not_found(&id);
                    }
                }
            }
            LoopMsg::Conn(ConnectionEvent::Event(CodexEvent::Notification(notif))) => {
                match &notif {
                    ServerNotification::RateLimitsUpdated { rate_limits } => {
                        if rate_limits.primary_resets_at.is_some() {
                            rate_limit_resets_at = rate_limits.primary_resets_at;
                        }
                        if rate_limits.is_blocked() {
                            // ADR-043 Decision 6: stop immediately with zero retries and zero paid fallback.
                            images.cleanup_active_turn();
                            tracker.mark_failed(UiErrorCode::TalkCodexRateLimited.as_str());
                            let msg = rate_limit_spoken_message(rate_limit_resets_at);
                            finish_session(
                                &core,
                                &state,
                                &answers_said,
                                &cues,
                                &handle,
                                Some(&conn),
                                Some(UiErrorCode::TalkCodexRateLimited.as_str()),
                                Some(&msg),
                                true,
                                rate_limit_resets_at,
                            );
                            return;
                        }
                    }
                    ServerNotification::Error { error, .. } if error.kind.is_quota_or_rate_limit() => {
                        images.cleanup_active_turn();
                        tracker.mark_failed(UiErrorCode::TalkCodexRateLimited.as_str());
                        let msg = rate_limit_spoken_message(rate_limit_resets_at);
                        finish_session(
                            &core,
                            &state,
                            &answers_said,
                            &cues,
                            &handle,
                            Some(&conn),
                            Some(UiErrorCode::TalkCodexRateLimited.as_str()),
                            Some(&msg),
                            true,
                            rate_limit_resets_at,
                        );
                        return;
                    }
                    _ => {}
                }

                match tracker.on_notification(&notif) {
                    NotificationOutcome::None => {
                        if matches!(notif, ServerNotification::TurnStarted { .. }) {
                            publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                        }
                    }
                    NotificationOutcome::Progress(text) => {
                        handle.speech.enqueue(SpeechPriority::Progress, "progress", &text);
                    }
                    NotificationOutcome::Completed { summary } => {
                        images.cleanup_active_turn();
                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                        let spoken = summary
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Codex task completed.");
                        handle.speech.enqueue(SpeechPriority::Result, "done", spoken);

                        // Dispatch single-slot queued follow-up if one was held for the next turn.
                        if let Some(queued) = tracker.take_queued_next_turn() {
                            let mut inputs = vec![TurnInput::Text(queued.text)];
                            if let Some(p) = queued.image_path {
                                inputs.push(TurnInput::LocalImage { path: p });
                            }
                            tracker.mark_accepted(None);
                            publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                            match conn.start_turn(&thread_id, &inputs, &params.profile, TURN_RPC_TIMEOUT) {
                                Ok(turn) => {
                                    tracker.mark_running(turn.turn_id);
                                    publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                                }
                                Err(_) => {
                                    tracker.mark_failed(UiErrorCode::TalkCodexUnavailable.as_str());
                                    publish(
                                        &tracker,
                                        &thread_id,
                                        false,
                                        rate_limit_resets_at,
                                        Some(UiErrorCode::TalkCodexUnavailable.as_str()),
                                    );
                                }
                            }
                        }
                    }
                    NotificationOutcome::Interrupted => {
                        images.cleanup_active_turn();
                        publish(&tracker, &thread_id, false, rate_limit_resets_at, None);
                        handle.speech.enqueue(SpeechPriority::Result, "interrupted", "Task cancelled.");
                    }
                    NotificationOutcome::Failed {
                        error_code,
                        is_quota,
                    } => {
                        images.cleanup_active_turn();
                        if is_quota {
                            let msg = rate_limit_spoken_message(rate_limit_resets_at);
                            finish_session(
                                &core,
                                &state,
                                &answers_said,
                                &cues,
                                &handle,
                                Some(&conn),
                                Some(UiErrorCode::TalkCodexRateLimited.as_str()),
                                Some(&msg),
                                true,
                                rate_limit_resets_at,
                            );
                            return;
                        }
                        publish(&tracker, &thread_id, false, rate_limit_resets_at, Some(error_code));
                        handle.speech.enqueue(
                            SpeechPriority::Result,
                            "failed",
                            "The Codex task failed.",
                        );
                    }
                }
            }
            LoopMsg::Conn(ConnectionEvent::Disconnected | ConnectionEvent::InvalidFrame | ConnectionEvent::IoFailed) => {
                images.cleanup_active_turn();
                if handle.session_cancel.is_cancelled() {
                    break;
                }
                core.step("Talk AI (Codex): child process disconnected unexpectedly");
                tracker.mark_failed(UiErrorCode::TalkCodexDisconnected.as_str());
                finish_session(
                    &core,
                    &state,
                    &answers_said,
                    &cues,
                    &handle,
                    Some(&conn),
                    Some(UiErrorCode::TalkCodexDisconnected.as_str()),
                    Some("The connection to the local Codex session was lost."),
                    false,
                    rate_limit_resets_at,
                );
                return;
            }
        }
    }

    images.cleanup_active_turn();
    finish_session(&core, &state, &answers_said, &cues, &handle, Some(&conn), None, None, false, rate_limit_resets_at);
}

// ------------------------------------------------------------------------- IPC handlers

fn status_payload(core: &Core) -> Value {
    let snapshot = {
        let session = core.talk_ai.lock().unwrap();
        session
            .codex
            .as_ref()
            .map(|h| h.snapshot())
            .unwrap_or_default()
    };
    snapshot.to_json(core)
}

fn set_consent(core: &Core, consent: Option<crate::protocol::input::StrictBool>) -> Reply {
    let Some(crate::protocol::input::StrictBool(accepted)) = consent else {
        return invalid(UiErrorCode::TalkSettingsInvalid.as_str());
    };
    if core.config().write(keys::TALK_AI_CODEX_CONSENT, accepted).is_err() {
        return Reply::status(500, "Internal error");
    }
    if !accepted {
        core.stop_talk_ai_codex();
    }
    ok(json!(accepted))
}

/// Dispatches `/set/data/talk_ai_turn` into an active Codex session.
pub(super) fn send_turn(core: &Core, request: TalkAiTurnRequest) -> Reply {
    let handle = {
        let session = core.talk_ai.lock().unwrap();
        let (Some(state), Some(handle)) = (&session.state, &session.codex) else {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        };
        let st = state.lock().unwrap();
        if st.phase != "ready" || request.session_id != Some(st.id) {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        }
        Arc::clone(handle)
    };
    let channel = match request.source {
        TalkAiTurnSource::Text => InputChannel::Ui,
        TalkAiTurnSource::Ptt => InputChannel::Voice,
    };
    match handle.send_turn(request.text, channel) {
        Ok(value) => ok(value),
        Err(code) if matches!(code, UiErrorCode::TalkCodexApprovalUiOnly | UiErrorCode::TalkCodexSecretUiOnly) => {
            invalid(code.as_str())
        }
        Err(code) => Reply::conflict(code.as_str()),
    }
}

fn cancel_turn(core: &Core, session_id: TalkSessionId) -> Reply {
    let handle = {
        let session = core.talk_ai.lock().unwrap();
        let (Some(state), Some(handle)) = (&session.state, &session.codex) else {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        };
        let st = state.lock().unwrap();
        if st.phase != "ready" || session_id.0 != Some(st.id) {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        }
        Arc::clone(handle)
    };
    match handle.cancel_turn() {
        Ok(cancelled) => ok(json!(cancelled)),
        Err(code) => Reply::conflict(code.as_str()),
    }
}

fn new_thread(core: &Core, session_id: TalkSessionId) -> Reply {
    let handle = {
        let session = core.talk_ai.lock().unwrap();
        let (Some(state), Some(handle)) = (&session.state, &session.codex) else {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        };
        let st = state.lock().unwrap();
        if st.phase != "ready" || session_id.0 != Some(st.id) {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        }
        Arc::clone(handle)
    };
    match handle.new_thread() {
        Ok(value) => ok(value),
        Err(code) => Reply::conflict(code.as_str()),
    }
}

fn resolve_approval(core: &Core, request: Option<TalkAiCodexApprovalRequest>) -> Reply {
    let Some(request) = request else {
        return invalid(UiErrorCode::TalkSettingsInvalid.as_str());
    };
    let handle = {
        let session = core.talk_ai.lock().unwrap();
        let (Some(state), Some(handle)) = (&session.state, &session.codex) else {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        };
        let st = state.lock().unwrap();
        if st.phase != "ready" || request.session_id != st.id {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        }
        Arc::clone(handle)
    };
    match handle.resolve_approval(request.request_id, request.decision) {
        Ok(value) => ok(value),
        Err(code) if code == UiErrorCode::TalkCodexApprovalUiOnly => invalid(code.as_str()),
        Err(code) => Reply::conflict(code.as_str()),
    }
}

fn resolve_user_input(core: &Core, request: Option<TalkAiCodexUserInputRequest>) -> Reply {
    let Some(request) = request else {
        return invalid(UiErrorCode::TalkSettingsInvalid.as_str());
    };
    let handle = {
        let session = core.talk_ai.lock().unwrap();
        let (Some(state), Some(handle)) = (&session.state, &session.codex) else {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        };
        let st = state.lock().unwrap();
        if st.phase != "ready" || request.session_id != st.id {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        }
        Arc::clone(handle)
    };
    match handle.resolve_user_input(request.request_id, request.answers) {
        Ok(value) => ok(value),
        Err(code) if code == UiErrorCode::TalkCodexSecretUiOnly => invalid(code.as_str()),
        Err(code) => Reply::conflict(code.as_str()),
    }
}

pub(super) fn add(b: &mut Builder<'_>) {
    b.with("/get/data/talk_ai_codex_status", OPEN, |core, _| ok(status_payload(core)));
    b.command("/set/data/talk_ai_codex_consent", WAIT, |core, consent| set_consent(core, consent));
    b.get("/get/data/talk_ai_codex_working_dir", OPEN, keys::TALK_AI_CODEX_WORKDIR);
    b.command("/set/data/talk_ai_codex_working_dir", OPEN, |core, dir: Option<TalkAiCodexWorkdirInput>| {
        super::store_typed(core, keys::TALK_AI_CODEX_WORKDIR, dir.map(|v| json!(v.0)))
    });
    b.get("/get/data/talk_ai_codex_permission", OPEN, keys::TALK_AI_CODEX_PERMISSION);
    b.command("/set/data/talk_ai_codex_permission", OPEN, |core, perm: Option<TalkAiCodexPermissionInput>| {
        super::store_typed(core, keys::TALK_AI_CODEX_PERMISSION, perm.map(|v| json!(v.0)))
    });
    b.get("/get/data/talk_ai_codex_input_trigger", OPEN, keys::TALK_AI_CODEX_INPUT_TRIGGER);
    b.command("/set/data/talk_ai_codex_input_trigger", OPEN, |core, trig: Option<TalkAiCodexInputTriggerInput>| {
        super::store_typed(core, keys::TALK_AI_CODEX_INPUT_TRIGGER, trig.map(|v| json!(v.0)))
    });
    b.get("/get/data/talk_ai_codex_model", OPEN, keys::TALK_AI_CODEX_MODEL);
    b.command("/set/data/talk_ai_codex_model", OPEN, |core, model: Option<TalkAiModelInput>| {
        super::store_typed(core, keys::TALK_AI_CODEX_MODEL, model.map(|v| json!(v.0)))
    });
    b.command("/set/data/talk_ai_codex_cancel_turn", OPEN, |core, session_id| {
        cancel_turn(core, session_id)
    });
    b.command("/set/data/talk_ai_codex_new_thread", OPEN, |core, session_id| {
        new_thread(core, session_id)
    });
    b.command("/set/data/talk_ai_codex_approval", OPEN, |core, request| {
        resolve_approval(core, request)
    });
    b.command("/set/data/talk_ai_codex_user_input", OPEN, |core, request| {
        resolve_user_input(core, request)
    });
}
