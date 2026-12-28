//! Talk AI's 4th provider: ChatGPT subscription plan via Sign in with ChatGPT (SIWC, Plan A).
//!
//! OpenAI's SIWC direct plan usage (`chatgpt.tokens.use.direct`) exposes `GET /v1/models` and
//! `POST /v1/responses` (`store: false`, `stream: true`) rather than `/v1/realtime`. This runtime
//! therefore drives turn-based multimodal conversation over `POST /v1/responses`:
//! - Auth & credentials reuse the shared SIWC OAuth 2.0 + PKCE (`S256`) flow and OS credential
//!   store (`CHATGPT_PLAN_TOKENS`, ADR-013) without ever reading or falling back to any paid API
//!   key (`TALK_AI/openai`, `TALK_AI/gemini`).
//! - Turns arrive either from the user's own microphone speech recognition (`TextSource::Mic` when
//!   audio is active) or explicit text input (`/set/data/talk_ai_turn`). Other people's speech and
//!   OCR are never routed here.
//! - Screen images are strictly single-shot per explicit user action
//!   (`/run/talk_ai_capture_screen_once`), consumed by the next turn only and cleared on stop.
//! - Replies are delivered to `/run/talk_ai_answer`, avatar cues, and (when TTS is available)
//!   synthesized through the user's configured TTS engine into the consented Talk AI audio output.
//! - HTTP 429 or SSE `rate_limit`/`quota` immediately stops the session with
//!   `talk_chatgpt_plan_rate_limited`, zero retries, and zero fallback to any paid API route.

use super::super::routes::{Builder, OPEN, WAIT};
use super::super::{Core, error, ok};
use super::{Provider, State, answers, avatar_cues, invalid};
use crate::config::keys;
use crate::errors::{DiagnosticCause, UiErrorCode};
use crate::protocol::Reply;
use astarot_tts::CancelToken;
use astarot_talk_ai::{Event, RATE, Status};
use astarot_transcription::pcm;
use astarot_translation::http::Cancel;
use astarot_translation::siwc::{
    self, ConversationTurn, SiwcConversation, SiwcError, USAGE_SETTINGS_URL,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

/// Catalog entry for Plan A (4th Talk AI provider).
pub(super) const CHATGPT_PLAN: Provider = Provider {
    id: "chatgpt_plan",
    name: "ChatGPT Plan",
};

/// Maximum turns kept in memory for a single session (10 user/assistant exchanges).
const MAX_HISTORY_TURNS: usize = 20;
/// Maximum characters accepted in one explicit text turn.
pub(crate) const MAX_TURN_CHARS: usize = 4000;
/// PCM frame size pushed to Talk AI audio output: 20 ms at 24 kHz mono s16le.
const PLAYBACK_FRAME_SAMPLES: usize = RATE as usize / 50;

pub(super) fn destination(core: &Core) -> String {
    format!("{}/responses", core.translation.siwc.endpoints.api_base.trim_end_matches('/'))
}

pub(super) fn effective_model(core: &Core) -> String {
    let custom = core.config().read(keys::TALK_AI_CHATGPT_PLAN_MODEL);
    if !custom.trim().is_empty() {
        return custom;
    }
    if let Some(selected) = core.config().read(keys::SELECTED_CHATGPT_PLAN_MODEL)
        && !selected.trim().is_empty()
    {
        return selected;
    }
    core.config()
        .read(keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST)
        .into_iter()
        .find_map(|v| v.as_str().filter(|s| !s.trim().is_empty()).map(str::to_owned))
        .unwrap_or_default()
}

pub(super) fn consent_ok(core: &Core) -> bool {
    core.config().read(keys::TALK_AI_CHATGPT_PLAN_CONSENT)
        || core.config().read(keys::CHATGPT_PLAN_CONSENT)
}

enum Command {
    Turn { text: String },
    StageImage { jpeg: Vec<u8> },
    Interrupt,
    Stop,
}

/// Handle to a running ChatGPT Plan Talk AI session.
pub(super) struct Handle {
    tx: mpsc::Sender<Command>,
    session_cancel: Cancel,
    turn_cancel: Mutex<Cancel>,
    tts_cancel: Mutex<Arc<CancelToken>>,
    busy: AtomicBool,
    staged_image: Arc<AtomicBool>,
}

impl Handle {
    pub(super) fn cancel(&self) {
        self.session_cancel.cancel();
        self.turn_cancel.lock().unwrap().cancel();
        self.tts_cancel.lock().unwrap().cancel();
        let _ = self.tx.send(Command::Stop);
    }

    pub(super) fn interrupt(&self) {
        self.turn_cancel.lock().unwrap().cancel();
        self.tts_cancel.lock().unwrap().cancel();
        let _ = self.tx.send(Command::Interrupt);
    }

    pub(super) fn send_turn(&self, text: String) -> Result<(), UiErrorCode> {
        if self.session_cancel.is_cancelled() {
            return Err(UiErrorCode::TalkNotReady);
        }
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err(UiErrorCode::TalkTurnBusy);
        }
        if self.tx.send(Command::Turn { text }).is_err() {
            self.busy.store(false, Ordering::Release);
            return Err(UiErrorCode::TalkNotReady);
        }
        Ok(())
    }

    pub(super) fn stage_image(&self, jpeg: Vec<u8>) -> bool {
        if self.session_cancel.is_cancelled() {
            return false;
        }
        if self.tx.send(Command::StageImage { jpeg }).is_ok() {
            self.staged_image.store(true, Ordering::Release);
            true
        } else {
            false
        }
    }

    fn reset_turn_cancels(&self) -> (Cancel, Arc<CancelToken>) {
        let http = Cancel::new();
        let tts = Arc::new(CancelToken::default());
        *self.turn_cancel.lock().unwrap() = http.clone();
        *self.tts_cancel.lock().unwrap() = Arc::clone(&tts);
        if self.session_cancel.is_cancelled() {
            http.cancel();
            tts.cancel();
        }
        (http, tts)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn siwc_cause(err: SiwcError) -> DiagnosticCause {
    let cause = DiagnosticCause::new("talk_ai.chatgpt_plan", err.reason());
    match err {
        SiwcError::Status(status) => cause.with(crate::errors::Detail::HttpStatus(status)),
        _ => cause,
    }
}

fn detail_name(core: &Core) -> &'static str {
    match core.config().read(keys::TALK_AI_SCREEN_DETAIL).as_str() {
        "low" => "low",
        "high" => "high",
        _ => "auto",
    }
}

/// Starts the background worker for one ChatGPT Plan Talk AI session.
pub(super) fn start_session(
    core: &Arc<Core>,
    state: Arc<Mutex<State>>,
    answers_said: Arc<Mutex<answers::Answers>>,
    cues: Arc<avatar_cues::Cues>,
    instructions: String,
    staged_image: Arc<AtomicBool>,
) -> Arc<Handle> {
    let (tx, rx) = mpsc::channel();
    let handle = Arc::new(Handle {
        tx,
        session_cancel: Cancel::new(),
        turn_cancel: Mutex::new(Cancel::new()),
        tts_cancel: Mutex::new(Arc::new(CancelToken::default())),
        busy: AtomicBool::new(false),
        staged_image,
    });

    let worker_handle = Arc::clone(&handle);
    let worker_core = Arc::clone(core);
    let worker_state = Arc::clone(&state);
    let spawn_state = Arc::clone(&state);
    let spawn = std::thread::Builder::new()
        .name("talk-ai-chatgpt-plan".into())
        .spawn(move || {
            run_worker(worker_core, worker_handle, worker_state, answers_said, cues, instructions, rx);
        });
    if spawn.is_err() {
        let mut st = spawn_state.lock().unwrap();
        st.stop_media();
        st.phase = "failed";
        st.error = Some(UiErrorCode::TalkChatgptPlanUnavailable.as_str());
    }
    handle
}

fn tell_answer(core: &Core, answer: Option<Value>) {
    if let Some(mut answer) = answer {
        answer["desktop_caption"] = json!(core.captions_take_answers());
        core.notify(answers::NOTICE, answer);
    }
}

fn finish_session(
    core: &Core,
    state: &Mutex<State>,
    answers_said: &Mutex<answers::Answers>,
    cues: &avatar_cues::Cues,
    handle: &Handle,
    failure: Option<&'static str>,
) {
    handle.busy.store(false, Ordering::Release);
    handle.staged_image.store(false, Ordering::Release);
    let notices = answers_said.lock().unwrap().closed(false);
    for notice in notices {
        tell_answer(core, Some(notice));
    }
    cues.hear(avatar_cues::Happening::Closed);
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

fn map_error(core: &Core, err: SiwcError) -> Option<&'static str> {
    match err {
        SiwcError::Cancelled => None,
        SiwcError::RateLimited => {
            core.translation.siwc.set_rate_limited(true);
            core.step("Talk AI (ChatGPT Plan): usage limit reached; stopping without paid fallback");
            Some(UiErrorCode::TalkChatgptPlanRateLimited.as_str())
        }
        SiwcError::ServiceUnavailable => {
            core.step("Talk AI (ChatGPT Plan): service temporarily unavailable; credentials preserved");
            Some(UiErrorCode::TalkChatgptPlanUnavailable.as_str())
        }
        SiwcError::MissingDirectScope => Some(UiErrorCode::TalkChatgptPlanScopeMissing.as_str()),
        SiwcError::Unauthorized | SiwcError::Forbidden => Some(UiErrorCode::TalkChatgptPlanAuthRequired.as_str()),
        SiwcError::NoModels | SiwcError::UnknownModel => Some(UiErrorCode::TalkModelRequired.as_str()),
        other => {
            core.log().diagnostic(UiErrorCode::AuthChatgptPlanFailed, &siwc_cause(other));
            Some(UiErrorCode::TalkChatgptPlanUnavailable.as_str())
        }
    }
}

fn run_worker(
    core: Arc<Core>,
    handle: Arc<Handle>,
    state: Arc<Mutex<State>>,
    answers_said: Arc<Mutex<answers::Answers>>,
    cues: Arc<avatar_cues::Cues>,
    instructions: String,
    rx: mpsc::Receiver<Command>,
) {
    let (auth_gen, _shared_cancel) = core.translation.siwc.snapshot_auth();
    if handle.session_cancel.is_cancelled() {
        finish_session(&core, &state, &answers_said, &cues, &handle, None);
        return;
    }

    // Verify credentials (refreshing if near expiry) and resolve model before becoming ready.
    let tokens = match core.fresh_siwc_tokens_for(auth_gen, &handle.session_cancel, || consent_ok(&core)) {
        Ok(tokens) => tokens,
        Err(err) => {
            let code = map_error(&core, err);
            finish_session(&core, &state, &answers_said, &cues, &handle, code);
            return;
        }
    };
    let mut model = effective_model(&core);
    if model.is_empty() {
        match core.discover_siwc_models_for(auth_gen, &handle.session_cancel, &tokens.access_token, || consent_ok(&core)) {
            Ok(models) => {
                model = models.first().map(|m| m.slug.clone()).unwrap_or_default();
            }
            Err(err) => {
                let code = map_error(&core, err);
                finish_session(&core, &state, &answers_said, &cues, &handle, code);
                return;
            }
        }
    }
    if model.is_empty() {
        finish_session(
            &core,
            &state,
            &answers_said,
            &cues,
            &handle,
            Some(UiErrorCode::TalkModelRequired.as_str()),
        );
        return;
    }
    if handle.session_cancel.is_cancelled() {
        finish_session(&core, &state, &answers_said, &cues, &handle, None);
        return;
    }

    {
        let mut st = state.lock().unwrap();
        if st.phase == "failed" {
            return;
        }
        st.phase = "ready";
        let status = st.status();
        drop(st);
        core.notify("talk_ai_status", status);
    }
    cues.hear(avatar_cues::Happening::Ready);

    let mut history: Vec<ConversationTurn> = Vec::new();
    let mut pending_image: Option<Vec<u8>> = None;
    let mut turn_seq: u64 = 0;

    while let Ok(cmd) = rx.recv() {
        if handle.session_cancel.is_cancelled() {
            break;
        }
        match cmd {
            Command::Stop => break,
            Command::Interrupt => {
                let answer = answers_said.lock().unwrap().hear(&Event::StopPlayback);
                tell_answer(&core, answer);
                cues.hear(avatar_cues::Happening::Quiet);
                continue;
            }
            Command::StageImage { jpeg } => {
                // Keep at most one explicitly captured frame.
                pending_image = Some(jpeg);
                handle.staged_image.store(true, Ordering::Release);
                let status = state.lock().unwrap().status();
                core.notify("talk_ai_status", status);
                continue;
            }
            Command::Turn { text } => {
                // Consume the staged single-shot image on this turn only.
                let image = pending_image.take();
                if image.is_some() {
                    handle.staged_image.store(false, Ordering::Release);
                }
                let (turn_cancel, tts_cancel) = handle.reset_turn_cancels();
                if handle.session_cancel.is_cancelled() {
                    handle.busy.store(false, Ordering::Release);
                    break;
                }
                if core.translation.siwc.is_rate_limited() {
                    handle.busy.store(false, Ordering::Release);
                    finish_session(
                        &core,
                        &state,
                        &answers_said,
                        &cues,
                        &handle,
                        Some(UiErrorCode::TalkChatgptPlanRateLimited.as_str()),
                    );
                    return;
                }

                cues.hear(avatar_cues::Happening::TurnEnded);
                let started = answers_said.lock().unwrap().hear(&Event::AnswerStarted);
                tell_answer(&core, started);

                let mut current_tokens = match core.fresh_siwc_tokens_for(auth_gen, &turn_cancel, || consent_ok(&core)) {
                    Ok(t) => t,
                    Err(SiwcError::Cancelled) if !handle.session_cancel.is_cancelled() => {
                        let cancelled = answers_said.lock().unwrap().hear(&Event::AnswerDone { status: Status::Cancelled });
                        tell_answer(&core, cancelled);
                        cues.hear(avatar_cues::Happening::Stopped);
                        handle.busy.store(false, Ordering::Release);
                        continue;
                    }
                    Err(err) => {
                        let code = map_error(&core, err);
                        finish_session(&core, &state, &answers_said, &cues, &handle, code);
                        return;
                    }
                };

                let detail = detail_name(&core);
                let req = SiwcConversation {
                    model: &model,
                    instructions: &instructions,
                    history: &history,
                    user_text: &text,
                    image_jpeg: image.as_deref(),
                    image_detail: image.as_ref().map(|_| detail),
                    effort: "low",
                };
                let mut result = siwc::converse(
                    &core.translation.transport,
                    &core.translation.siwc.endpoints,
                    &current_tokens.access_token,
                    &req,
                    &turn_cancel,
                );
                // On 401 Unauthorized, perform one serialized refresh and try once more.
                // Never retry on 429, 503, or any inference failure.
                if result == Err(SiwcError::Unauthorized) && !turn_cancel.is_cancelled() && !handle.session_cancel.is_cancelled() {
                    match core.refresh_siwc_tokens_for(&current_tokens, auth_gen, &turn_cancel, || consent_ok(&core)) {
                        Ok(refreshed) => {
                            current_tokens = refreshed;
                            if !turn_cancel.is_cancelled() && !handle.session_cancel.is_cancelled() {
                                result = siwc::converse(
                                    &core.translation.transport,
                                    &core.translation.siwc.endpoints,
                                    &current_tokens.access_token,
                                    &req,
                                    &turn_cancel,
                                );
                            }
                        }
                        Err(err) => result = Err(err),
                    }
                }

                if handle.session_cancel.is_cancelled() {
                    handle.busy.store(false, Ordering::Release);
                    break;
                }

                match result {
                    Ok(reply_text) => {
                        turn_seq += 1;
                        let item_id = format!("chatgpt_plan_{turn_seq}");
                        history.push(ConversationTurn { role: "user", text });
                        history.push(ConversationTurn { role: "assistant", text: reply_text.clone() });
                        if history.len() > MAX_HISTORY_TURNS {
                            let overflow = history.len() - MAX_HISTORY_TURNS;
                            history.drain(..overflow);
                        }

                        cues.hear(avatar_cues::Happening::Answering);
                        cues.hear(avatar_cues::Happening::Transcript(reply_text.clone()));
                        let tx_notice = answers_said.lock().unwrap().hear(&Event::Transcript {
                            item_id: item_id.clone(),
                            text: reply_text.clone(),
                        });
                        tell_answer(&core, tx_notice);

                        // Speak the reply through the user's configured TTS engine into the
                        // consented Talk AI audio output when available.
                        let audio = state.lock().unwrap().audio.clone();
                        if let (Some(audio), Some(voice)) = (audio, core.voice()) {
                            speak_reply(&voice, &audio, &cues, &item_id, &reply_text, &tts_cancel, &handle.session_cancel);
                        }

                        let done_status = if tts_cancel.is_set() || turn_cancel.is_cancelled() {
                            Status::Cancelled
                        } else {
                            Status::Completed
                        };
                        let done_notice = answers_said.lock().unwrap().hear(&Event::AnswerDone { status: done_status });
                        tell_answer(&core, done_notice);
                        cues.hear(avatar_cues::Happening::AnswerDone);
                        handle.busy.store(false, Ordering::Release);
                    }
                    Err(SiwcError::Cancelled) => {
                        let cancelled = answers_said.lock().unwrap().hear(&Event::AnswerDone { status: Status::Cancelled });
                        tell_answer(&core, cancelled);
                        cues.hear(avatar_cues::Happening::Stopped);
                        handle.busy.store(false, Ordering::Release);
                    }
                    Err(err) => {
                        let code = map_error(&core, err);
                        finish_session(&core, &state, &answers_said, &cues, &handle, code);
                        return;
                    }
                }
            }
        }
    }

    finish_session(&core, &state, &answers_said, &cues, &handle, None);
}

pub(super) fn speak_reply(
    voice: &super::super::voice::Voice,
    audio: &super::audio::Audio,
    cues: &avatar_cues::Cues,
    item_id: &str,
    reply_text: &str,
    tts_cancel: &CancelToken,
    session_cancel: &Cancel,
) {
    let Some(frames) = voice.synthesize_for_talk_ai(reply_text, tts_cancel) else {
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
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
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
        for block in pending.chunks_exact(PLAYBACK_FRAME_SAMPLES) {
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

// ------------------------------------------------------------------------- IPC handlers

pub(super) fn status_payload(core: &Core) -> Value {
    let consent = core.config().read(keys::TALK_AI_CHATGPT_PLAN_CONSENT);
    let tokens = core.read_chatgpt_plan_tokens();
    let signed_in = tokens.is_some();
    let has_direct_scope = tokens.as_ref().is_some_and(|t| t.has_direct_scope());
    let email = tokens.as_ref().and_then(|t| t.email.clone());
    let custom_model = core.config().read(keys::TALK_AI_CHATGPT_PLAN_MODEL);
    let selected_model = effective_model(core);
    let rate_limited = core.translation.siwc.is_rate_limited();
    let models: Vec<Value> = {
        let cached = core.translation.siwc.cached_models();
        if !cached.is_empty() {
            cached
                .iter()
                .map(|m| json!({ "slug": m.slug, "display_name": m.display_name }))
                .collect()
        } else {
            core.config()
                .read(keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST)
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| json!({ "slug": s, "display_name": s })))
                .collect()
        }
    };
    json!({
        "consent": consent,
        "signed_in": signed_in,
        "has_direct_scope": has_direct_scope,
        "email": email,
        "selected_model": if selected_model.is_empty() { Value::Null } else { json!(selected_model) },
        "custom_model": custom_model,
        "models": models,
        "rate_limited": rate_limited,
        "usage_url": USAGE_SETTINGS_URL,
    })
}

pub(super) fn set_consent(core: &Core, consent: Option<crate::protocol::input::StrictBool>) -> Reply {
    let Some(crate::protocol::input::StrictBool(accepted)) = consent else {
        return invalid(UiErrorCode::TalkSettingsInvalid.as_str());
    };
    if core.config().write(keys::TALK_AI_CHATGPT_PLAN_CONSENT, accepted).is_err() {
        return Reply::status(500, "Internal error");
    }
    if !accepted {
        core.stop_talk_ai_chatgpt_plan();
    }
    ok(json!(accepted))
}

pub(super) fn sign_in(core: &Core) -> Reply {
    if !core.config().read(keys::TALK_AI_CHATGPT_PLAN_CONSENT) {
        return error(UiErrorCode::ChatgptPlanConsentRequired, Value::Null);
    }
    match core.run_siwc_sign_in_for(|| core.config().read(keys::TALK_AI_CHATGPT_PLAN_CONSENT)) {
        Ok(()) => ok(status_payload(core)),
        Err(SiwcError::MissingDirectScope) => {
            error(UiErrorCode::AuthChatgptPlanScopeMissing, Value::Null)
        }
        Err(err) => {
            core.step("Talk AI (ChatGPT Plan): sign-in did not complete");
            core.log().diagnostic(UiErrorCode::AuthChatgptPlanFailed, &siwc_cause(err));
            error(UiErrorCode::AuthChatgptPlanFailed, Value::Null)
        }
    }
}

pub(super) fn sign_out(core: &Core) -> Reply {
    core.perform_chatgpt_plan_sign_out();
    ok(status_payload(core))
}

pub(super) fn reset_limit(core: &Core) -> Reply {
    core.translation.siwc.set_rate_limited(false);
    ok(status_payload(core))
}

pub(super) fn send_turn(core: &Core, request: Option<crate::protocol::input::talk_ai::TalkAiTurnRequest>) -> Reply {
    let Some(request) = request else {
        return invalid(UiErrorCode::TalkTurnInvalid.as_str());
    };
    let is_codex = core.talk_ai.lock().unwrap().codex.is_some();
    if is_codex {
        return super::codex::send_turn(core, request);
    }
    let session = core.talk_ai.lock().unwrap();
    let (Some(state), Some(handle)) = (&session.state, &session.chatgpt_plan) else {
        return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
    };
    let st = state.lock().unwrap();
    if st.phase != "ready" || request.session_id != Some(st.id) {
        return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
    }
    let handle = Arc::clone(handle);
    drop(st);
    drop(session);
    match handle.send_turn(request.text) {
        Ok(()) => ok(json!({ "accepted": true })),
        Err(code) => Reply::conflict(code.as_str()),
    }
}

pub(super) fn add(b: &mut Builder<'_>) {
    use crate::protocol::input::talk_ai::TalkAiModelInput;
    b.with("/get/data/talk_ai_chatgpt_plan_status", OPEN, |core, _| ok(status_payload(core)));
    b.command("/set/data/talk_ai_chatgpt_plan_consent", WAIT, |core, consent| set_consent(core, consent));
    b.get("/get/data/talk_ai_chatgpt_plan_model", OPEN, keys::TALK_AI_CHATGPT_PLAN_MODEL);
    b.command("/set/data/talk_ai_chatgpt_plan_model", OPEN, |core, model: Option<TalkAiModelInput>| {
        super::store_typed(core, keys::TALK_AI_CHATGPT_PLAN_MODEL, model.map(|v| json!(v.0)))
    });
    b.with("/run/talk_ai_chatgpt_plan_sign_in", WAIT, |core, _| sign_in(core));
    b.with("/run/talk_ai_chatgpt_plan_sign_out", WAIT, |core, _| sign_out(core));
    b.with("/run/talk_ai_chatgpt_plan_reset_limit", WAIT, |core, _| reset_limit(core));
    b.command("/set/data/talk_ai_turn", OPEN, |core, request| send_turn(core, request));
}
