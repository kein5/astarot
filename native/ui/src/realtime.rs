//! In-process realtime audio pipeline controller bridging `astarot-core::Backend`,
//! `astarot-overlay` (`OverlayKind::Caption`), and the CPUI desktop UI (`SettingsApp`).
//!
//! Runs the exact same `astarot_core::Backend` state machine as `src-tauri` (microphone capture
//! -> VAD/ASR -> translation -> TTS / VRChat OSC chatbox / caption events) without spawning a
//! sidecar or modifying shipping Tauri behavior. Never auto-starts the microphone on launch.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use astarot_core::config::{Config, keys};
use astarot_core::controller::audio_devices::Source;
use astarot_core::dispatch::Dispatcher;
use astarot_core::{Backend, Options, Sink};
use astarot_overlay::{
    OverlayBackend, OverlayError, OverlayKind, OverlayManager, OverlayRect, OverlayWindowSpec,
};
use cpui::Waker;
use serde_json::{Value, json};

const DEFAULT_CAPTION_RECT: OverlayRect = OverlayRect {
    x: 120,
    y: 820,
    width: 960,
    height: 112,
};

const MAX_CAPTION_TITLE_CHARS: usize = 240;

/// Major lifecycle states of the in-process realtime voice pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealtimePhase {
    /// `Backend::start` is running `core.init()` on its background thread.
    Initializing,
    /// Core is initialized and ready; microphone capture is off.
    Idle,
    /// User requested start (`/set/enable/transcription_send`) and capture is opening.
    Starting,
    /// Microphone capture / recognition is active.
    Listening,
    /// At least one utterance has been translated and delivered through the pipeline.
    Translated,
    /// User requested stop (`/set/disable/transcription_send`) and core teardown is in progress.
    Stopping,
    /// Pipeline was explicitly stopped and acknowledged by core.
    Stopped,
    /// Pipeline encountered a device, engine, or output error.
    Error,
}

impl RealtimePhase {
    /// Short Japanese label displayed in the CPUI status readout.
    pub fn label_ja(self) -> &'static str {
        match self {
            Self::Initializing => "初期化中",
            Self::Idle => "待機",
            Self::Starting => "開始中",
            Self::Listening => "認識中",
            Self::Translated => "翻訳済み",
            Self::Stopping => "停止中",
            Self::Stopped => "停止",
            Self::Error => "エラー",
        }
    }
}

/// One enumerated microphone device option reported by `astarot-core::AudioDevices`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicDeviceOption {
    pub id: String,
    pub label: String,
}

/// Point-in-time snapshot of the realtime audio pipeline for UI rendering and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeSnapshot {
    pub ready: bool,
    pub phase: RealtimePhase,
    pub mic_active: bool,
    pub translation_enabled: bool,
    pub send_to_chatbox: bool,
    pub tts_enabled: bool,
    pub tts_generation: u64,
    pub caption_overlay_enabled: bool,
    pub caption_overlay_open: bool,
    pub caption_overlay_available: bool,
    pub caption_glyph_rendering: bool,
    pub caption_overlay_note: Option<String>,
    pub caption_updates: u64,
    pub auto_mic_select: bool,
    pub mic_selection_pending: bool,
    pub selected_mic_id: String,
    pub selected_mic_name: String,
    pub mic_options: Vec<MicDeviceOption>,
    pub latest_original: String,
    pub latest_translation: String,
    pub latest_caption: String,
    pub utterance_count: u64,
    pub mute_sync_notice: Option<String>,
    pub last_error: Option<String>,
    pub backend_exit_code: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingMicOp {
    AutoEnable,
    AutoDisable,
    ManualSelect(&'static str, Value),
}

struct SharedState {
    snapshot: RealtimeSnapshot,
    latest_caption_item_id: Option<String>,
    latest_caption_epoch: Option<u64>,
    pending_mic_op: Option<PendingMicOp>,
    mic_op_in_flight: bool,
    pending_start: bool,
    in_flight_starts: u64,
    stop_request_seq: u64,
    pending_stop_request_id: Option<String>,
    caption_overlay_request_seq: u64,
    pending_caption_overlay_request_id: Option<String>,
    core_mic_generation: Option<u64>,
    session_epoch: u64,
    accepting_speech: bool,
    waker: Option<Waker>,
}

impl SharedState {
    fn sync_mic_selection_pending(&mut self) {
        self.snapshot.mic_selection_pending =
            self.mic_op_in_flight || self.pending_mic_op.is_some();
    }
}

struct CaptionOverlayState {
    manager: Option<OverlayManager<Box<dyn OverlayBackend>>>,
    enabled: bool,
    enabled_seq: u64,
    session_active: bool,
    session_epoch: u64,
    font_path: Option<PathBuf>,
}

type CaptionOverlaySlot = Arc<Mutex<CaptionOverlayState>>;

/// In-process controller driving `astarot_core::Backend` and `astarot-overlay`'s Caption window.
pub struct RealtimeController {
    backend: Backend,
    state: Arc<Mutex<SharedState>>,
    caption_overlay: CaptionOverlaySlot,
    shutting_down: Arc<AtomicBool>,
}

impl RealtimeController {
    /// Starts the real `astarot_core::Backend` in-process and attaches an optional
    /// `astarot-overlay` backend for `OverlayKind::Caption`.
    ///
    /// Pass `overlay_backend = astarot_overlay::default_overlay_backend()` in production, or a
    /// fake/headless backend in tests. Never auto-starts the microphone.
    pub fn start(
        mut options: Options,
        overlay_backend: Result<Box<dyn OverlayBackend>, OverlayError>,
    ) -> Arc<Self> {
        let (overlay_manager, overlay_available, glyph_rendering, overlay_note) =
            match overlay_backend {
                Ok(backend) => {
                    let glyphs = backend.supports_caption_glyph_rendering();
                    (Some(OverlayManager::new(backend)), true, glyphs, None)
                }
                Err(err) => (None, false, false, Some(err.to_string())),
            };

        let initial = RealtimeSnapshot {
            ready: false,
            phase: RealtimePhase::Initializing,
            mic_active: false,
            translation_enabled: false,
            send_to_chatbox: false,
            tts_enabled: false,
            tts_generation: 0,
            caption_overlay_enabled: false,
            caption_overlay_open: false,
            caption_overlay_available: overlay_available,
            caption_glyph_rendering: glyph_rendering,
            caption_overlay_note: overlay_note,
            caption_updates: 0,
            auto_mic_select: true,
            mic_selection_pending: false,
            selected_mic_id: String::new(),
            selected_mic_name: String::new(),
            mic_options: Vec::new(),
            latest_original: String::new(),
            latest_translation: String::new(),
            latest_caption: String::new(),
            utterance_count: 0,
            mute_sync_notice: None,
            last_error: None,
            backend_exit_code: None,
        };

        let state = Arc::new(Mutex::new(SharedState {
            snapshot: initial,
            latest_caption_item_id: None,
            latest_caption_epoch: None,
            pending_mic_op: None,
            mic_op_in_flight: false,
            pending_start: false,
            in_flight_starts: 0,
            stop_request_seq: 0,
            pending_stop_request_id: None,
            caption_overlay_request_seq: 0,
            pending_caption_overlay_request_id: None,
            core_mic_generation: None,
            session_epoch: 0,
            accepting_speech: false,
            waker: None,
        }));
        let caption_overlay = Arc::new(Mutex::new(CaptionOverlayState {
            manager: overlay_manager,
            enabled: false,
            enabled_seq: 0,
            session_active: false,
            session_epoch: 0,
            font_path: None,
        }));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let sink_dispatcher: Arc<OnceLock<Weak<Dispatcher>>> = Arc::new(OnceLock::new());

        let line_state = Arc::clone(&state);
        let line_overlay = Arc::clone(&caption_overlay);
        let line_shutting_down = Arc::clone(&shutting_down);
        let line_dispatcher = Arc::clone(&sink_dispatcher);
        let exit_state = Arc::clone(&state);
        let exit_shutting_down = Arc::clone(&shutting_down);

        let sink = Sink {
            line: Arc::new(move |raw| {
                handle_backend_line(
                    &raw,
                    &line_state,
                    &line_overlay,
                    &line_shutting_down,
                    &line_dispatcher,
                );
            }),
            exit: Arc::new(move |code| {
                let waker = {
                    let mut guard = exit_state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.snapshot.backend_exit_code = Some(code);
                    guard.snapshot.ready = false;
                    guard.snapshot.mic_active = false;
                    if code != 0 && !exit_shutting_down.load(Ordering::SeqCst) {
                        guard.snapshot.phase = RealtimePhase::Error;
                        guard.snapshot.last_error = Some(format!(
                            "バックエンドが異常終了しました（終了コード: {code}）"
                        ));
                    }
                    guard.waker.clone()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            }),
        };

        // Revoke any queued `pending_start` synchronously the instant core detects VRChat mute-sync
        // loss (`osc.rs` calls `mic_mute.sync_lost` strictly before emitting `/set/disable/transcription_send`,
        // `/set/disable/vrc_mic_mute_sync`, or `/run/enable_osc_query`), so an in-flight mic
        // selection reply arriving between those notifications can never dispatch a stale Start.
        {
            let prev_sync_lost = Arc::clone(&options.services.adapters.mic_mute.sync_lost);
            let sync_lost_state = Arc::clone(&state);
            options.services.adapters.mic_mute.sync_lost = Arc::new(move || {
                prev_sync_lost();
                handle_mute_sync_lost(&sync_lost_state);
            });
        }

        let backend = Backend::start(options, sink);
        let _ = sink_dispatcher.set(Arc::downgrade(backend.dispatcher()));

        // Sync `tts_enabled` / `tts_generation` immediately when a bundled speech server stops or
        // crashes (`Voice::server_ended` disables TTS without emitting a push line). Registered
        // after `Backend::start` so it runs strictly after `Voice`'s own `on_end` listener.
        {
            let weak_dispatcher = Arc::downgrade(backend.dispatcher());
            let end_state = Arc::clone(&state);
            let end_shutting_down = Arc::clone(&shutting_down);
            backend.core().speech_servers().on_end(Arc::new(move |_| {
                if end_shutting_down.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(dispatcher) = weak_dispatcher.upgrade() {
                    let reply = dispatcher.call(Some("/get/data/voice_status"), &Value::Null);
                    if reply.status == 200 {
                        let waker = {
                            let mut guard =
                                end_state.lock().unwrap_or_else(|e| e.into_inner());
                            apply_voice_status(&mut guard.snapshot, &reply.result);
                            guard.waker.clone()
                        };
                        if let Some(waker) = waker {
                            waker.wake();
                        }
                    }
                }
            }));
        }

        // Seed persisted toggle values immediately from `Config` (available synchronously right
        // after `Backend::start` returns, before `core.init()` completes).
        {
            let cfg = backend.core().config();
            let overlay_desktop = cfg.read(keys::OVERLAY_DESKTOP);
            {
                let mut overlay = caption_overlay.lock().unwrap_or_else(|e| e.into_inner());
                overlay.enabled = overlay_desktop;
            }
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.translation_enabled = cfg.read(keys::ENABLE_TRANSLATION);
            guard.snapshot.send_to_chatbox = cfg.read(keys::SEND_MESSAGE_TO_VRC);
            guard.snapshot.caption_overlay_enabled = overlay_desktop;
            guard.snapshot.auto_mic_select = cfg.read(keys::AUTO_MIC_SELECT);
            guard.snapshot.selected_mic_id = cfg.read(keys::SELECTED_MIC_DEVICE_ID);
            guard.snapshot.selected_mic_name = cfg.read(keys::SELECTED_MIC_DEVICE);
        }

        Arc::new(Self {
            backend,
            state,
            caption_overlay,
            shutting_down,
        })
    }

    /// Underlying `astarot_core::Backend`.
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Underlying in-process `Config` shared with `SettingsApp`.
    pub fn config(&self) -> Arc<Config> {
        Arc::clone(self.backend.core().config())
    }

    /// Configures the preferred bundled/user TrueType font path used by the caption overlay's
    /// dedicated glyph rendering layer.
    pub fn set_caption_font_path(&self, path: Option<PathBuf>) {
        let mut overlay = self
            .caption_overlay
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        overlay.font_path = path;
    }

    /// Registers a CPUI `Waker` so background pipeline events trigger an immediate repaint.
    pub fn set_waker(&self, waker: Waker) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.waker = Some(waker);
    }

    /// Returns a cloned snapshot of the current realtime pipeline state.
    pub fn snapshot(&self) -> RealtimeSnapshot {
        let mut snap = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .clone();
        // Gate UI readiness on `Backend::is_ready()` so Start is never offered before
        // `dispatcher.open()` has opened `WAIT` endpoints or after backend shutdown begins.
        snap.ready = snap.ready && self.backend.is_ready();
        snap
    }

    /// Returns `true` when `core.init()` has completed and the backend has not begun shutting down.
    pub fn is_ready(&self) -> bool {
        self.backend.is_ready()
    }

    /// Waits up to `timeout` for `core.init()` to finish opening endpoints.
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        self.backend.wait_ready(timeout)
    }

    /// Refreshes enumerated microphone options directly from `Core::audio_devices()`.
    pub fn refresh_mic_devices(&self) {
        let audio = self.backend.core().audio_devices();
        let options_value = audio.options(Source::Mic);
        let options = parse_mic_options(&options_value);
        let cfg = self.backend.core().config();
        let selected_id = cfg.read(keys::SELECTED_MIC_DEVICE_ID);
        let selected_name = cfg.read(keys::SELECTED_MIC_DEVICE);
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.mic_options = options;
            guard.snapshot.selected_mic_id = selected_id;
            guard.snapshot.selected_mic_name = selected_name;
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Starts the microphone realtime pipeline (mic -> VAD/ASR -> translation -> TTS/Chatbox/Caption).
    ///
    /// If a manual microphone selection (including disabling `auto_mic_select`) is still in flight,
    /// defers sending `/set/enable/transcription_send` until the selection completes so both
    /// recorder and realtime `capture_endpoint` paths open the user-selected microphone.
    /// Non-immediate enqueue runs under `self.state` so `stop_mic_pipeline()` cannot race ahead
    /// of an already-dispatched start request.
    pub fn start_mic_pipeline(&self) {
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.last_error = None;
            if guard.mic_op_in_flight || guard.pending_mic_op.is_some() {
                guard.pending_start = true;
            } else {
                guard.pending_start = false;
                guard.in_flight_starts += 1;
                self.backend
                    .send_request("/set/enable/transcription_send", None);
            }
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Requests microphone recognition teardown, immediately cancels any pending SpeechCpp ASR
    /// server startup wait via `/run/stop_realtime_asr`, halts queued TTS playback, and hides the
    /// Caption overlay. Transitions to `Stopping` until core acknowledges the queued
    /// `/set/disable/transcription_send` request (matched by `request_id` so unsolicited
    /// notifications from `/run/stop_realtime_asr` cannot prematurely unlock Start).
    pub fn stop_mic_pipeline(&self) {
        let (stop_epoch, waker) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.pending_start = false;
            guard.accepting_speech = false;
            guard.session_epoch += 1;
            let stop_epoch = guard.session_epoch;
            guard.stop_request_seq += 1;
            let req_id = format!("cpui-stop-{}", guard.stop_request_seq);
            guard.pending_stop_request_id = Some(req_id.clone());
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.snapshot.caption_overlay_open = false;
            // Enqueue `/set/disable/transcription_send` under `self.state` so it is strictly
            // ordered after any start dispatched by `start_mic_pipeline` or a device-selection
            // reply. Non-immediate endpoints only stamp + enqueue without invoking `Sink::line`.
            self.backend.write_line(&request_line_with_id(
                "/set/disable/transcription_send",
                None,
                &req_id,
            ));
            (stop_epoch, guard.waker.clone())
        };
        // Mark the session inactive and hide the Caption window under `caption_overlay`'s lock so
        // no in-flight caption push from the stopped session can reopen it.
        self.hide_caption_overlay_for_epoch(stop_epoch);
        // Immediate endpoints invoke `Sink::line` synchronously on the caller thread, so dispatch
        // them strictly after releasing `self.state` and `caption_overlay`.
        let mic_source = json!({ "source": "mic" });
        self.backend
            .send_request("/run/stop_realtime_asr", Some(&mic_source));
        self.backend.send_request("/run/stop_voice", None);
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Selects a microphone device by its enumerated ID with strict single-flight serialization:
    /// at most one auto-enable, auto-disable, or device-selection request is in flight at a time,
    /// overlapping selections coalesce to the latest intent, and any queued Start waits until the
    /// final selection acknowledges `200` so realtime `capture_endpoint` always opens the last
    /// chosen mic.
    pub fn select_mic_device(&self, id_or_name: &str) {
        let trimmed = id_or_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let val = json!(trimmed);
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let has_id_match = guard
                .snapshot
                .mic_options
                .iter()
                .any(|opt| opt.id == trimmed && !opt.id.is_empty());
            let select_endpoint = if has_id_match {
                "/set/data/selected_mic_device_id"
            } else {
                "/set/data/selected_mic_device"
            };
            if guard.mic_op_in_flight {
                // Keep only the latest pending intent; it will run once the currently in-flight
                // auto-enable, auto-disable, or device-selection reply arrives.
                guard.pending_mic_op = Some(PendingMicOp::ManualSelect(select_endpoint, val));
            } else {
                guard.mic_op_in_flight = true;
                if guard.snapshot.auto_mic_select {
                    guard.pending_mic_op = Some(PendingMicOp::ManualSelect(select_endpoint, val));
                    self.backend
                        .send_request("/set/disable/auto_mic_select", None);
                } else {
                    guard.pending_mic_op = None;
                    self.backend.send_request(select_endpoint, Some(&val));
                }
            }
            guard.sync_mic_selection_pending();
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Enables or disables automatic OS-default microphone following using the same single-flight
    /// microphone operation queue as manual device selection.
    pub fn set_auto_mic_select(&self, enabled: bool) {
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let op = if enabled {
                PendingMicOp::AutoEnable
            } else {
                PendingMicOp::AutoDisable
            };
            if guard.mic_op_in_flight {
                guard.pending_mic_op = Some(op);
            } else {
                guard.mic_op_in_flight = true;
                guard.pending_mic_op = None;
                let endpoint = if enabled {
                    "/set/enable/auto_mic_select"
                } else {
                    "/set/disable/auto_mic_select"
                };
                self.backend.send_request(endpoint, None);
            }
            guard.sync_mic_selection_pending();
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Toggles translation for the microphone pipeline.
    pub fn set_translation_enabled(&self, enabled: bool) {
        let endpoint = if enabled {
            "/set/enable/translation"
        } else {
            "/set/disable/translation"
        };
        self.backend.send_request(endpoint, None);
    }

    /// Sends a text message through core's standard chat pipeline (`/run/send_message_box`:
    /// translation, VRChat Chatbox OSC, and TTS when enabled).
    pub fn send_chat_message(&self, id: &str, message: &str) {
        let payload = json!({ "id": id, "message": message });
        self.backend
            .send_request("/run/send_message_box", Some(&payload));
    }

    /// Toggles VRChat OSC chatbox delivery (`SEND_MESSAGE_TO_VRC`).
    pub fn set_send_to_chatbox(&self, enabled: bool) {
        let endpoint = if enabled {
            "/set/enable/send_message_to_vrc"
        } else {
            "/set/disable/send_message_to_vrc"
        };
        self.backend.send_request(endpoint, None);
    }

    /// Independently enables or disables TTS output via `astarot-core`'s voice controller.
    pub fn set_tts_enabled(&self, enabled: bool) {
        if enabled {
            let generation = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .snapshot
                .tts_generation;
            let payload = json!({ "generation": generation });
            self.backend.send_request("/run/enable_tts", Some(&payload));
        } else {
            self.backend.send_request("/run/disable_tts", None);
        }
    }

    /// Enables or disables forwarding recognized/translated captions to `astarot-overlay`,
    /// persisting the choice to core's `OVERLAY_DESKTOP` setting (`/set/{enable,disable}/overlay_desktop`).
    ///
    /// Serializes `enabled` state changes with `show`/`hide` under `caption_overlay`'s mutex so
    /// an in-flight caption update cannot reopen the window after disabling.
    pub fn set_caption_overlay_enabled(&self, enabled: bool) {
        if enabled {
            let (req_seq, accepting_speech, session_epoch, pending_caption) = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.snapshot.caption_overlay_enabled = true;
                guard.caption_overlay_request_seq += 1;
                let req_seq = guard.caption_overlay_request_seq;
                let req_id = format!("cpui-overlay-desktop-{req_seq}");
                guard.pending_caption_overlay_request_id = Some(req_id.clone());
                self.backend.write_line(&request_line_with_id(
                    "/set/enable/overlay_desktop",
                    None,
                    &req_id,
                ));
                let caption = if guard.accepting_speech
                    && guard.latest_caption_epoch == Some(guard.session_epoch)
                    && !guard.snapshot.latest_caption.is_empty()
                {
                    Some(guard.snapshot.latest_caption.clone())
                } else {
                    None
                };
                (req_seq, guard.accepting_speech, guard.session_epoch, caption)
            };
            let applied = {
                let mut overlay = self
                    .caption_overlay
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if req_seq >= overlay.enabled_seq {
                    overlay.enabled_seq = req_seq;
                    overlay.enabled = true;
                    if accepting_speech && session_epoch >= overlay.session_epoch {
                        overlay.session_epoch = session_epoch;
                        overlay.session_active = true;
                    }
                    true
                } else {
                    false
                }
            };
            if applied && let Some(text) = pending_caption {
                push_caption_to_overlay(
                    &text,
                    Some(session_epoch),
                    &self.state,
                    &self.caption_overlay,
                    &self.shutting_down,
                );
            }
        } else {
            let req_seq = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.snapshot.caption_overlay_enabled = false;
                guard.caption_overlay_request_seq += 1;
                let req_seq = guard.caption_overlay_request_seq;
                let req_id = format!("cpui-overlay-desktop-{req_seq}");
                guard.pending_caption_overlay_request_id = Some(req_id.clone());
                self.backend.write_line(&request_line_with_id(
                    "/set/disable/overlay_desktop",
                    None,
                    &req_id,
                ));
                req_seq
            };
            let hide_result = {
                let mut overlay = self
                    .caption_overlay
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if req_seq >= overlay.enabled_seq {
                    overlay.enabled_seq = req_seq;
                    overlay.enabled = false;
                    Some(
                        overlay
                            .manager
                            .as_mut()
                            .map(|mgr| mgr.hide(OverlayKind::Caption)),
                    )
                } else {
                    None
                }
            };
            if let Some(hide_outcome) = hide_result {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if guard.caption_overlay_request_seq == req_seq {
                    match hide_outcome {
                        Some(Ok(())) | None => {
                            guard.snapshot.caption_overlay_open = false;
                        }
                        Some(Err(err)) => {
                            guard.snapshot.caption_overlay_open = false;
                            guard.snapshot.caption_overlay_note = Some(err.to_string());
                        }
                    }
                }
            }
        }
        let waker = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .waker
            .clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Sends an arbitrary core endpoint request (used by tests and advanced controls).
    pub fn send_request(&self, endpoint: &str, data: Option<&Value>) {
        self.backend.send_request(endpoint, data);
    }

    /// Stops the core backend and closes any open Caption overlay cleanly.
    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let mut overlay = self
                .caption_overlay
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            overlay.enabled = false;
            overlay.session_active = false;
            if let Some(mgr) = overlay.manager.as_mut() {
                let _ = mgr.hide(OverlayKind::Caption);
            }
            let _ = overlay.manager.take();
        }
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.accepting_speech = false;
            guard.snapshot.caption_overlay_open = false;
        }
        let _ = self.backend.kill_and_wait(Duration::from_secs(3));
    }

    fn hide_caption_overlay_for_epoch(&self, epoch: u64) {
        let result = {
            let mut overlay = self
                .caption_overlay
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if epoch >= overlay.session_epoch {
                overlay.session_epoch = epoch;
                overlay.session_active = false;
            }
            overlay
                .manager
                .as_mut()
                .map(|mgr| mgr.hide(OverlayKind::Caption))
        };
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Some(Ok(())) | None => {
                guard.snapshot.caption_overlay_open = false;
            }
            Some(Err(err)) => {
                guard.snapshot.caption_overlay_open = false;
                guard.snapshot.caption_overlay_note = Some(err.to_string());
            }
        }
    }
}

impl Drop for RealtimeController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn parse_mic_options(value: &Value) -> Vec<MicDeviceOption> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let id = obj.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let label = obj
                .get("label")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)?;
            Some(MicDeviceOption { id, label })
        })
        .collect()
}

fn format_caption_line(original: &str, translation: &str) -> String {
    let orig = original.trim();
    let trans = translation.trim();
    match (orig.is_empty(), trans.is_empty()) {
        (true, true) => String::new(),
        (false, true) => orig.to_string(),
        (true, false) => trans.to_string(),
        (false, false) => format!("{trans} ({orig})"),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

fn extract_error_text(status: u16, result: &Value) -> String {
    if let Some(obj) = result.as_object() {
        let code = obj.get("error_code").and_then(Value::as_str);
        let msg = obj.get("message").and_then(Value::as_str);
        match (code, msg) {
            (Some(c), Some(m)) if !m.is_empty() => return format!("{c}: {m}"),
            (Some(c), _) => return c.to_string(),
            (None, Some(m)) if !m.is_empty() => return m.to_string(),
            _ => {}
        }
    }
    if let Some(s) = result.as_str()
        && !s.is_empty()
    {
        return s.to_string();
    }
    format!("HTTP {status}")
}

fn request_line_with_id(endpoint: &str, data: Option<&Value>, request_id: &str) -> String {
    let mut object = serde_json::Map::new();
    object.insert("endpoint".into(), Value::String(endpoint.to_string()));
    if let Some(data) = data {
        object.insert(
            "data".into(),
            Value::String(astarot_core::protocol::encode_data(data)),
        );
    }
    object.insert("request_id".into(), Value::String(request_id.to_string()));
    Value::Object(object).to_string()
}

fn is_realtime_stale_start(result: &Value) -> bool {
    result
        .get("details")
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        == Some("realtime_stale_start")
}

fn dispatch_non_immediate(
    sink_dispatcher: &OnceLock<Weak<Dispatcher>>,
    shutting_down: &AtomicBool,
    endpoint: &str,
    data: Option<&Value>,
) -> bool {
    if shutting_down.load(Ordering::SeqCst) {
        return false;
    }
    let Some(dispatcher) = sink_dispatcher.get().and_then(Weak::upgrade) else {
        return false;
    };
    dispatcher.receive_line(&astarot_core::protocol::request_line(endpoint, data));
    true
}

/// Dispatches the next queued microphone operation (auto-enable, auto-disable, or manual device
/// selection) or releases a deferred Start once no microphone operation remains pending.
///
/// Must be called under `SharedState`'s mutex so any concurrent `stop_mic_pipeline()` either
/// clears `pending_start` first or enqueues its disable strictly after a dispatched Start.
fn advance_mic_op_queue(
    guard: &mut SharedState,
    sink_dispatcher: &OnceLock<Weak<Dispatcher>>,
    shutting_down: &AtomicBool,
) {
    match guard.pending_mic_op.take() {
        Some(PendingMicOp::AutoEnable) => {
            guard.mic_op_in_flight = true;
            dispatch_non_immediate(
                sink_dispatcher,
                shutting_down,
                "/set/enable/auto_mic_select",
                None,
            );
        }
        Some(PendingMicOp::AutoDisable) => {
            guard.mic_op_in_flight = true;
            dispatch_non_immediate(
                sink_dispatcher,
                shutting_down,
                "/set/disable/auto_mic_select",
                None,
            );
        }
        Some(PendingMicOp::ManualSelect(next_ep, next_val)) => {
            guard.mic_op_in_flight = true;
            if guard.snapshot.auto_mic_select {
                // Auto-select is currently enabled (for example, an in-flight AutoEnable just
                // finished): disable auto-select first before saving the manual device so
                // realtime `capture_endpoint` never falls back to the OS default.
                guard.pending_mic_op = Some(PendingMicOp::ManualSelect(next_ep, next_val));
                dispatch_non_immediate(
                    sink_dispatcher,
                    shutting_down,
                    "/set/disable/auto_mic_select",
                    None,
                );
            } else {
                dispatch_non_immediate(sink_dispatcher, shutting_down, next_ep, Some(&next_val));
            }
        }
        None => {
            guard.mic_op_in_flight = false;
            if guard.pending_start {
                guard.pending_start = false;
                if dispatch_non_immediate(
                    sink_dispatcher,
                    shutting_down,
                    "/set/enable/transcription_send",
                    None,
                ) {
                    guard.in_flight_starts += 1;
                }
            }
        }
    }
    guard.sync_mic_selection_pending();
}

fn handle_mute_sync_lost(state: &Arc<Mutex<SharedState>>) {
    let waker = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending_start = false;
        if guard.snapshot.phase == RealtimePhase::Starting && guard.pending_stop_request_id.is_none()
        {
            guard.snapshot.phase = RealtimePhase::Stopped;
        }
        guard.waker.clone()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
}

fn extract_core_mic_generation(result: &Value) -> Option<u64> {
    result
        .get("mic")
        .and_then(|mic| mic.get("generation"))
        .and_then(Value::as_u64)
}

fn push_caption_to_overlay(
    caption: &str,
    expected_epoch: Option<u64>,
    state: &Arc<Mutex<SharedState>>,
    caption_overlay: &CaptionOverlaySlot,
    shutting_down: &AtomicBool,
) {
    if shutting_down.load(Ordering::SeqCst) || caption.trim().is_empty() {
        return;
    }

    let mut spec = OverlayWindowSpec::caption_default(DEFAULT_CAPTION_RECT);
    spec.title = format!(
        "ASTAROT Caption — {}",
        truncate_chars(caption, MAX_CAPTION_TITLE_CHARS)
    );
    spec.caption_text = Some(caption.trim().to_string());

    // Check `enabled`, `session_active`, `session_epoch`, and `shutting_down` under the same
    // mutex that serializes `hide()` on disable, Stop, and shutdown, so neither a concurrent
    // disable nor a Stop can be undone by an in-flight `show()`.
    let outcome = {
        let mut overlay = caption_overlay.lock().unwrap_or_else(|e| e.into_inner());
        let stale_epoch = expected_epoch.is_some_and(|epoch| epoch != overlay.session_epoch);
        if shutting_down.load(Ordering::SeqCst)
            || !overlay.enabled
            || !overlay.session_active
            || stale_epoch
        {
            return;
        }
        spec.font_path = overlay.font_path.clone();
        overlay.manager.as_mut().map(|mgr| mgr.show(&spec))
    };

    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let stale_state = expected_epoch.is_some_and(|epoch| epoch != guard.session_epoch);
    if !guard.snapshot.caption_overlay_enabled
        || !guard.accepting_speech
        || stale_state
        || shutting_down.load(Ordering::SeqCst)
    {
        guard.snapshot.caption_overlay_open = false;
        return;
    }
    match outcome {
        Some(Ok(())) => {
            guard.snapshot.caption_overlay_open = true;
            guard.snapshot.caption_overlay_note = None;
            guard.snapshot.caption_updates += 1;
        }
        Some(Err(err)) => {
            guard.snapshot.caption_overlay_open = false;
            guard.snapshot.caption_overlay_note = Some(err.to_string());
        }
        None => {
            guard.snapshot.caption_overlay_open = false;
        }
    }
}

fn handle_backend_line(
    raw: &str,
    state: &Arc<Mutex<SharedState>>,
    caption_overlay: &CaptionOverlaySlot,
    shutting_down: &AtomicBool,
    sink_dispatcher: &OnceLock<Weak<Dispatcher>>,
) {
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    let status = parsed.get("status").and_then(Value::as_u64).unwrap_or(200) as u16;
    let Some(endpoint) = parsed.get("endpoint").and_then(Value::as_str) else {
        return;
    };
    let result = parsed.get("result").unwrap_or(&Value::Null);
    let request_id = parsed.get("request_id").and_then(Value::as_str);

    // When a new mic session starts, query core's authoritative realtime mic generation before
    // locking `state` so late captions from an earlier core generation are rejected even after a
    // fast Stop -> Start cycle.
    let started_core_mic_gen =
        if endpoint == "/set/enable/transcription_send" && status == 200 && result.as_bool() == Some(true) {
            sink_dispatcher
                .get()
                .and_then(Weak::upgrade)
                .and_then(|dispatcher| {
                    let reply = dispatcher.call(Some("/get/data/realtime_asr_state"), &Value::Null);
                    (reply.status == 200)
                        .then(|| extract_core_mic_generation(&reply.result))
                        .flatten()
                })
        } else {
            None
        };

    let mut caption_to_push: Option<(String, u64)> = None;
    let mut activate_caption_epoch: Option<u64> = None;
    let mut deactivate_caption_epoch: Option<u64> = None;
    let mut sync_caption_overlay_enabled: Option<(bool, u64)> = None;

    let waker = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());

        match endpoint {
            "/run/initialization_complete" => {
                let snap = &mut guard.snapshot;
                snap.ready = true;
                if snap.phase == RealtimePhase::Initializing {
                    snap.phase = RealtimePhase::Idle;
                }
                if let Some(obj) = result.as_object() {
                    if let Some(opts) = obj.get("/get/data/selectable_mic_device_options") {
                        let parsed_opts = parse_mic_options(opts);
                        if !parsed_opts.is_empty() {
                            snap.mic_options = parsed_opts;
                        }
                    }
                    if let Some(id) = obj
                        .get("/get/data/selected_mic_device_id")
                        .and_then(Value::as_str)
                    {
                        snap.selected_mic_id = id.to_string();
                    }
                    if let Some(name) = obj
                        .get("/get/data/selected_mic_device")
                        .and_then(Value::as_str)
                    {
                        snap.selected_mic_name = name.to_string();
                    }
                    if let Some(auto) = obj
                        .get("/get/data/auto_mic_select")
                        .and_then(Value::as_bool)
                    {
                        snap.auto_mic_select = auto;
                    }
                    if let Some(vs) = obj.get("/get/data/voice_status") {
                        apply_voice_status(snap, vs);
                    }
                    if let Some(en) = obj
                        .get("/get/data/send_message_to_vrc")
                        .and_then(Value::as_bool)
                    {
                        snap.send_to_chatbox = en;
                    }
                    if let Some(en) = obj
                        .get("/get/data/translation")
                        .and_then(Value::as_bool)
                    {
                        snap.translation_enabled = en;
                    }
                    if guard.caption_overlay_request_seq == 0
                        && let Some(en) = obj
                            .get("/get/data/overlay_desktop")
                            .and_then(Value::as_bool)
                    {
                        guard.snapshot.caption_overlay_enabled = en;
                        sync_caption_overlay_enabled = Some((en, 0));
                    }
                }
            }
            "/run/selectable_mic_device_options" | "/get/data/selectable_mic_device_options" => {
                if status == 200 {
                    guard.snapshot.mic_options = parse_mic_options(result);
                }
            }
            "/run/selected_mic_device" => {
                if status == 200
                    && let Some(name) = result.as_str()
                {
                    guard.snapshot.selected_mic_name = name.to_string();
                }
            }
            "/run/selected_mic_device_id" => {
                if status == 200
                    && let Some(id) = result.as_str()
                {
                    guard.snapshot.selected_mic_id = id.to_string();
                }
            }
            "/set/data/selected_mic_device" | "/set/data/selected_mic_device_id" => {
                if status == 200 {
                    if let Some(val) = result.as_str() {
                        if endpoint == "/set/data/selected_mic_device_id" {
                            guard.snapshot.selected_mic_id = val.to_string();
                        } else {
                            guard.snapshot.selected_mic_name = val.to_string();
                        }
                    }
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else if guard.pending_mic_op.is_some() {
                    // Superseded by a newer user selection: proceed to the latest choice.
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                    guard.mic_op_in_flight = false;
                    guard.pending_start = false;
                    if !guard.snapshot.mic_active {
                        guard.snapshot.phase = RealtimePhase::Error;
                    }
                    guard.sync_mic_selection_pending();
                }
            }
            "/set/enable/auto_mic_select" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    guard.snapshot.auto_mic_select = val;
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else if guard.pending_mic_op.is_some() {
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                    guard.mic_op_in_flight = false;
                    guard.pending_start = false;
                    guard.sync_mic_selection_pending();
                }
            }
            "/set/disable/auto_mic_select" => {
                if status == 200 && result.as_bool() == Some(false) {
                    guard.snapshot.auto_mic_select = false;
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else if matches!(guard.pending_mic_op, Some(PendingMicOp::AutoEnable)) {
                    // User switched back to Auto while disabling failed: honor the latest intent.
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else {
                    guard.snapshot.last_error = Some(if status >= 400 {
                        extract_error_text(status, result)
                    } else {
                        "自動マイク選択の解除に失敗しました".to_string()
                    });
                    guard.pending_mic_op = None;
                    guard.mic_op_in_flight = false;
                    guard.pending_start = false;
                    if !guard.snapshot.mic_active {
                        guard.snapshot.phase = RealtimePhase::Error;
                    }
                    guard.sync_mic_selection_pending();
                }
            }
            "/run/stop_realtime_asr" | "/get/data/realtime_asr_state" => {
                if status == 200
                    && let Some(core_gen) = extract_core_mic_generation(result)
                {
                    guard.core_mic_generation = Some(
                        guard
                            .core_mic_generation
                            .map_or(core_gen, |cur| cur.max(core_gen)),
                    );
                }
            }
            "/set/enable/transcription_send" => {
                guard.in_flight_starts = guard.in_flight_starts.saturating_sub(1);
                if status == 200 && result.as_bool() == Some(true) {
                    if guard.snapshot.phase == RealtimePhase::Stopping
                        || guard.pending_stop_request_id.is_some()
                    {
                        // Stop was already queued behind this Start; keep `Stopping` and leave
                        // speech/caption delivery closed until the queued Stop response completes.
                        guard.snapshot.mic_active = true;
                    } else {
                        guard.snapshot.mic_active = true;
                        guard.snapshot.phase = RealtimePhase::Listening;
                        guard.snapshot.last_error = None;
                        guard.accepting_speech = true;
                        guard.session_epoch += 1;
                        if let Some(core_gen) = started_core_mic_gen {
                            guard.core_mic_generation = Some(
                                guard
                                    .core_mic_generation
                                    .map_or(core_gen, |cur| cur.max(core_gen)),
                            );
                        }
                        activate_caption_epoch = Some(guard.session_epoch);
                    }
                } else if is_realtime_stale_start(result) {
                    // Expected cancellation triggered by `/run/stop_realtime_asr` (or a newer
                    // start); never surface it as a start failure.
                    if guard.in_flight_starts == 0 {
                        guard.snapshot.mic_active = false;
                        if guard.snapshot.phase == RealtimePhase::Starting
                            && guard.pending_stop_request_id.is_none()
                        {
                            guard.snapshot.phase = RealtimePhase::Stopped;
                        }
                    }
                } else {
                    guard.snapshot.mic_active = false;
                    guard.accepting_speech = false;
                    if guard.pending_stop_request_id.is_none() {
                        guard.snapshot.phase = RealtimePhase::Error;
                    }
                    guard.snapshot.last_error = Some(if status >= 400 {
                        extract_error_text(status, result)
                    } else {
                        "マイク認識を開始できませんでした（利用可能なマイクまたは設定を確認してください）"
                            .to_string()
                    });
                }
            }
            "/set/disable/transcription_send" => {
                let stop_reply_matches = match guard.pending_stop_request_id.as_deref() {
                    Some(expected) => request_id == Some(expected),
                    None => true,
                };
                if !stop_reply_matches {
                    // Unsolicited notification (for example from immediate `/run/stop_realtime_asr`)
                    // or a superseded stop reply while our latest queued Stop request is still in
                    // flight: clear active capture/captions, but stay in `Stopping` until the
                    // queued Stop response arrives so a new Start cannot race ahead of it.
                    if status == 200 && result.as_bool() != Some(true) {
                        let was_accepting = guard.accepting_speech;
                        guard.snapshot.mic_active = false;
                        guard.accepting_speech = false;
                        if was_accepting {
                            guard.session_epoch += 1;
                            deactivate_caption_epoch = Some(guard.session_epoch);
                        }
                    }
                } else {
                    guard.pending_stop_request_id = None;
                    if status == 200 && result.as_bool() != Some(true) {
                        let was_accepting = guard.accepting_speech;
                        guard.snapshot.mic_active = false;
                        guard.accepting_speech = false;
                        if was_accepting {
                            guard.session_epoch += 1;
                            deactivate_caption_epoch = Some(guard.session_epoch);
                        }
                        if guard.snapshot.phase != RealtimePhase::Error
                            && guard.in_flight_starts == 0
                            && !guard.pending_start
                        {
                            guard.snapshot.phase = RealtimePhase::Stopped;
                        }
                    } else {
                        guard.snapshot.phase = RealtimePhase::Error;
                        guard.snapshot.last_error = Some(if status >= 400 {
                            extract_error_text(status, result)
                        } else {
                            "マイク認識の停止を確認できませんでした".to_string()
                        });
                    }
                }
            }
            "/run/transcription_send_mic_message" => {
                if guard.accepting_speech {
                    let orig = result
                        .get("original")
                        .and_then(|o| o.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let trans_joined = extract_translations(result).join(" / ");
                    guard.latest_caption_item_id = None;
                    guard.snapshot.latest_original = orig.to_string();
                    guard.snapshot.latest_translation = trans_joined.clone();
                    guard.snapshot.utterance_count += 1;
                    guard.snapshot.phase = if !trans_joined.is_empty() {
                        RealtimePhase::Translated
                    } else {
                        RealtimePhase::Listening
                    };
                    let caption = format_caption_line(orig, &trans_joined);
                    if !caption.is_empty() {
                        guard.snapshot.latest_caption = caption.clone();
                        guard.latest_caption_epoch = Some(guard.session_epoch);
                        caption_to_push = Some((caption, guard.session_epoch));
                    }
                }
            }
            "/run/realtime_caption" => {
                let is_non_mic_source = result
                    .get("source")
                    .and_then(Value::as_str)
                    .is_some_and(|src| src != "mic");
                let event_core_gen = result.get("generation").and_then(Value::as_u64);
                let stale_core_gen = match (guard.core_mic_generation, event_core_gen) {
                    (Some(current), Some(incoming)) => incoming < current,
                    _ => false,
                };
                if guard.accepting_speech && !is_non_mic_source && !stale_core_gen {
                    if let Some(incoming) = event_core_gen {
                        guard.core_mic_generation = Some(
                            guard
                                .core_mic_generation
                                .map_or(incoming, |cur| cur.max(incoming)),
                        );
                    }
                    let caption_state = result.get("state").and_then(Value::as_str).unwrap_or("");
                    let item_id = result
                        .get("item_id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let text = result
                        .get("original")
                        .and_then(|o| o.get("message"))
                        .and_then(Value::as_str)
                        .or_else(|| result.get("text").and_then(Value::as_str))
                        .unwrap_or("");
                    let trans_joined = extract_translations(result).join(" / ");
                    match caption_state {
                        "partial" | "final" => {
                            let utterance_changed = item_id.is_none()
                                || guard.latest_caption_item_id != item_id
                                || caption_state == "partial";
                            if utterance_changed {
                                guard.snapshot.latest_translation.clear();
                            }
                            if item_id.is_some() {
                                guard.latest_caption_item_id = item_id;
                            }
                            guard.snapshot.latest_original = text.to_string();
                            if caption_state == "final" {
                                guard.snapshot.utterance_count += 1;
                            }
                            if guard.snapshot.mic_active {
                                guard.snapshot.phase = RealtimePhase::Listening;
                            }
                            let caption = format_caption_line(text, "");
                            if !caption.is_empty() {
                                guard.snapshot.latest_caption = caption.clone();
                                guard.latest_caption_epoch = Some(guard.session_epoch);
                                caption_to_push = Some((caption, guard.session_epoch));
                            }
                        }
                        "translated" => {
                            // Drop late translations that belong to a superseded utterance so an old
                            // translation is never combined with the next utterance's original text.
                            let stale_item = match (
                                guard.latest_caption_item_id.as_ref(),
                                item_id.as_ref(),
                            ) {
                                (Some(current), Some(incoming)) => current != incoming,
                                _ => false,
                            };
                            if !stale_item {
                                if item_id.is_some() {
                                    guard.latest_caption_item_id = item_id;
                                }
                                if !text.is_empty() {
                                    guard.snapshot.latest_original = text.to_string();
                                }
                                guard.snapshot.latest_translation = trans_joined.clone();
                                guard.snapshot.phase = RealtimePhase::Translated;
                                let caption = format_caption_line(
                                    &guard.snapshot.latest_original,
                                    &guard.snapshot.latest_translation,
                                );
                                if !caption.is_empty() {
                                    guard.snapshot.latest_caption = caption.clone();
                                    guard.latest_caption_epoch = Some(guard.session_epoch);
                                    caption_to_push = Some((caption, guard.session_epoch));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "/get/data/voice_status"
            | "/run/voice_status"
            | "/run/enable_tts"
            | "/run/disable_tts"
            | "/run/stop_voice" => {
                if status == 200 {
                    apply_voice_status(&mut guard.snapshot, result);
                } else if status >= 400 {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/translation" | "/set/disable/translation" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    guard.snapshot.translation_enabled = val;
                } else if status >= 400 {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/send_message_to_vrc" | "/set/disable/send_message_to_vrc" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    guard.snapshot.send_to_chatbox = val;
                } else if status >= 400 {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/overlay_desktop" | "/set/disable/overlay_desktop" => {
                let matches_pending = match guard.pending_caption_overlay_request_id.as_deref() {
                    Some(expected) => request_id == Some(expected),
                    None => true,
                };
                if matches_pending {
                    guard.pending_caption_overlay_request_id = None;
                    if status == 200
                        && let Some(val) = result.as_bool()
                    {
                        guard.snapshot.caption_overlay_enabled = val;
                        sync_caption_overlay_enabled = Some((val, guard.caption_overlay_request_seq));
                    } else if status >= 400 {
                        guard.snapshot.last_error = Some(extract_error_text(status, result));
                    }
                }
            }
            "/run/enable_osc_query" => {
                let enabled = result.get("data").and_then(Value::as_bool).unwrap_or(true);
                let mute_sync_disabled = result
                    .get("disabled_functions")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("vrc_mic_mute_sync")));
                let mic_stopped =
                    result.get("microphone_stopped").and_then(Value::as_bool) == Some(true);
                if mute_sync_disabled {
                    guard.snapshot.mute_sync_notice = Some(
                        "OSCQuery との接続不可により VRChat ミュート同期が自動解除されました（開始前に設定を確認してください）"
                            .to_string(),
                    );
                } else if enabled {
                    guard.snapshot.mute_sync_notice = None;
                }
                if mute_sync_disabled || mic_stopped {
                    // Revoke any Start still waiting on an in-flight device selection so it cannot
                    // fire automatically after mute sync was lost or core stopped capture.
                    guard.pending_start = false;
                }
                if mic_stopped {
                    guard.snapshot.mic_active = false;
                    guard.accepting_speech = false;
                    guard.session_epoch += 1;
                    deactivate_caption_epoch = Some(guard.session_epoch);
                    if guard.snapshot.phase != RealtimePhase::Error
                        && guard.pending_stop_request_id.is_none()
                    {
                        guard.snapshot.phase = RealtimePhase::Stopped;
                    }
                } else if mute_sync_disabled
                    && guard.snapshot.phase == RealtimePhase::Starting
                    && guard.pending_stop_request_id.is_none()
                {
                    guard.snapshot.phase = RealtimePhase::Stopped;
                }
            }
            "/set/enable/vrc_mic_mute_sync" => {
                if status == 200 && result.as_bool() == Some(true) {
                    guard.snapshot.mute_sync_notice = None;
                }
            }
            "/run/error_device"
            | "/run/message_output_error"
            | "/run/error_translation_mic_vram_overflow"
            | "/run/realtime_asr_error" => {
                let err_text = extract_error_text(status, result);
                guard.snapshot.last_error = Some(err_text);
                if endpoint != "/run/message_output_error" {
                    guard.snapshot.phase = RealtimePhase::Error;
                }
            }
            _ => {}
        }

        guard.waker.clone()
    };

    if let Some((enabled, expected_seq)) = sync_caption_overlay_enabled {
        let applied_hide_err = {
            let mut overlay = caption_overlay.lock().unwrap_or_else(|e| e.into_inner());
            if expected_seq >= overlay.enabled_seq {
                overlay.enabled_seq = expected_seq;
                overlay.enabled = enabled;
                if !enabled {
                    Some(
                        overlay
                            .manager
                            .as_mut()
                            .and_then(|mgr| mgr.hide(OverlayKind::Caption).err()),
                    )
                } else {
                    None
                }
            } else {
                // Superseded by a newer `set_caption_overlay_enabled` after `state` unlocked.
                None
            }
        };
        if let Some(hide_err) = applied_hide_err {
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            if expected_seq >= guard.caption_overlay_request_seq {
                guard.snapshot.caption_overlay_open = false;
                if let Some(err) = hide_err {
                    guard.snapshot.caption_overlay_note = Some(err.to_string());
                }
            }
        }
    }

    if let Some(epoch) = activate_caption_epoch
        && !shutting_down.load(Ordering::SeqCst)
    {
        let mut overlay = caption_overlay.lock().unwrap_or_else(|e| e.into_inner());
        if epoch > overlay.session_epoch {
            overlay.session_epoch = epoch;
            overlay.session_active = true;
        }
    }

    if let Some(epoch) = deactivate_caption_epoch {
        let hide_err = {
            let mut overlay = caption_overlay.lock().unwrap_or_else(|e| e.into_inner());
            if epoch >= overlay.session_epoch {
                overlay.session_epoch = epoch;
                overlay.session_active = false;
            }
            overlay
                .manager
                .as_mut()
                .and_then(|mgr| mgr.hide(OverlayKind::Caption).err())
        };
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        if epoch >= guard.session_epoch {
            guard.snapshot.caption_overlay_open = false;
        }
        if let Some(err) = hide_err {
            guard.snapshot.caption_overlay_note = Some(err.to_string());
        }
    }

    if let Some((caption, epoch)) = caption_to_push {
        push_caption_to_overlay(&caption, Some(epoch), state, caption_overlay, shutting_down);
    }

    if let Some(waker) = waker {
        waker.wake();
    }
}

fn extract_translations(result: &Value) -> Vec<&str> {
    result
        .get("translations")
        .or_else(|| result.get("translation"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("message")
                        .and_then(Value::as_str)
                        .or_else(|| item.as_str())
                })
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn apply_voice_status(snap: &mut RealtimeSnapshot, value: &Value) {
    if let Some(generation) = value.get("tts_generation").and_then(Value::as_u64) {
        if generation < snap.tts_generation {
            // Drop stale voice_status snapshots so an asynchronous server_ended refresh cannot
            // roll back a newer `tts_generation` / `tts_enabled` state.
            return;
        }
        snap.tts_generation = generation;
    }
    if let Some(enabled) = value.get("tts_enabled").and_then(Value::as_bool) {
        snap.tts_enabled = enabled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_overlay::OverlayCapabilities;

    struct CountingOverlayBackend {
        shows: Arc<Mutex<Vec<String>>>,
        open: bool,
    }

    impl OverlayBackend for CountingOverlayBackend {
        fn capabilities(&self) -> OverlayCapabilities {
            OverlayCapabilities {
                frameless: true,
                transparent: true,
                always_on_top: true,
                click_through: true,
                skip_taskbar: true,
                programmatic_placement: true,
            }
        }

        fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            self.open = true;
            self.shows.lock().unwrap().push(spec.title.clone());
            Ok(())
        }

        fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            self.shows.lock().unwrap().push(spec.title.clone());
            Ok(())
        }

        fn set_click_through(
            &mut self,
            _kind: OverlayKind,
            _enabled: bool,
        ) -> Result<(), OverlayError> {
            Ok(())
        }

        fn close(&mut self, _kind: OverlayKind) -> Result<(), OverlayError> {
            self.open = false;
            Ok(())
        }

        fn is_open(&self, _kind: OverlayKind) -> bool {
            self.open
        }
    }

    fn test_state(overlay_enabled: bool, shows: Arc<Mutex<Vec<String>>>) -> (Arc<Mutex<SharedState>>, CaptionOverlaySlot, AtomicBool) {
        let snapshot = RealtimeSnapshot {
            ready: true,
            phase: RealtimePhase::Listening,
            mic_active: true,
            translation_enabled: true,
            send_to_chatbox: true,
            tts_enabled: false,
            tts_generation: 0,
            caption_overlay_enabled: overlay_enabled,
            caption_overlay_open: false,
            caption_overlay_available: true,
            caption_glyph_rendering: false,
            caption_overlay_note: None,
            caption_updates: 0,
            auto_mic_select: true,
            mic_selection_pending: false,
            selected_mic_id: String::new(),
            selected_mic_name: String::new(),
            mic_options: Vec::new(),
            latest_original: String::new(),
            latest_translation: String::new(),
            latest_caption: String::new(),
            utterance_count: 0,
            mute_sync_notice: None,
            last_error: None,
            backend_exit_code: None,
        };
        let state = Arc::new(Mutex::new(SharedState {
            snapshot,
            latest_caption_item_id: None,
            latest_caption_epoch: None,
            pending_mic_op: None,
            mic_op_in_flight: false,
            pending_start: false,
            in_flight_starts: 0,
            stop_request_seq: 0,
            pending_stop_request_id: None,
            caption_overlay_request_seq: 0,
            pending_caption_overlay_request_id: None,
            core_mic_generation: None,
            session_epoch: 1,
            accepting_speech: true,
            waker: None,
        }));
        let overlay = Arc::new(Mutex::new(CaptionOverlayState {
            manager: Some(OverlayManager::new(
                Box::new(CountingOverlayBackend { shows, open: false }) as Box<dyn OverlayBackend>,
            )),
            enabled: overlay_enabled,
            enabled_seq: 0,
            session_active: true,
            session_epoch: 1,
            font_path: None,
        }));
        (state, overlay, AtomicBool::new(false))
    }

    #[test]
    fn new_partial_clears_previous_translation_and_drops_stale_item_translation() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Utterance A translated.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "state": "translated",
                    "item_id": "item-a",
                    "original": { "message": "おはよう" },
                    "translations": [{ "message": "Good morning" }]
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "おはよう");
            assert_eq!(guard.snapshot.latest_translation, "Good morning");
        }

        // Utterance B partial arrives -> must clear A's translation immediately.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "state": "partial",
                    "item_id": "item-b",
                    "text": "こんばんは"
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "こんばんは");
            assert!(
                guard.snapshot.latest_translation.is_empty(),
                "new utterance partial must clear previous utterance translation"
            );
        }

        // Late translation for superseded item-a must not attach to item-b.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "state": "translated",
                    "item_id": "item-a",
                    "original": { "message": "おはよう" },
                    "translations": [{ "message": "Late A" }]
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "こんばんは");
            assert!(guard.snapshot.latest_translation.is_empty());
        }
    }

    #[test]
    fn disabled_caption_overlay_cannot_be_reopened_by_inflight_push() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, Arc::clone(&shows));
        // Simulate stale `snapshot.caption_overlay_enabled = true` while overlay lock already disabled it.
        state.lock().unwrap().snapshot.caption_overlay_enabled = true;

        push_caption_to_overlay("should not appear", Some(1), &state, &overlay, &shutting_down);
        assert!(shows.lock().unwrap().is_empty());
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn stop_blocks_inflight_caption_reopen_and_late_speech_events() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Simulate `stop_mic_pipeline()` closing the session epoch while `overlay.enabled` stays true.
        {
            let mut guard = state.lock().unwrap();
            guard.accepting_speech = false;
            guard.session_epoch += 1;
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.snapshot.caption_overlay_open = false;
        }
        {
            let mut ov = overlay.lock().unwrap();
            ov.session_epoch = 2;
            ov.session_active = false;
        }

        // 1. An already-prepared in-flight caption push from epoch 1 must not reopen the window.
        push_caption_to_overlay("stale caption", Some(1), &state, &overlay, &shutting_down);
        assert!(shows.lock().unwrap().is_empty());
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);

        // 2. Late speech/caption events arriving while Stopping/Stopped must not overwrite the phase.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/transcription_send_mic_message",
                "result": {
                    "original": { "message": "遅れた発話" },
                    "translations": [{ "message": "Late utterance" }]
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
            assert_eq!(guard.snapshot.utterance_count, 0);
            assert!(shows.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn stale_voice_status_generation_does_not_overwrite_newer_tts_state() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, _, _) = test_state(false, shows);
        let mut guard = state.lock().unwrap();

        apply_voice_status(
            &mut guard.snapshot,
            &json!({ "tts_enabled": true, "tts_generation": 5 }),
        );
        assert!(guard.snapshot.tts_enabled);
        assert_eq!(guard.snapshot.tts_generation, 5);

        // Stale refresh from an older generation must be ignored.
        apply_voice_status(
            &mut guard.snapshot,
            &json!({ "tts_enabled": false, "tts_generation": 4 }),
        );
        assert!(guard.snapshot.tts_enabled);
        assert_eq!(guard.snapshot.tts_generation, 5);

        // Newer generation updates cleanly.
        apply_voice_status(
            &mut guard.snapshot,
            &json!({ "tts_enabled": false, "tts_generation": 6 }),
        );
        assert!(!guard.snapshot.tts_enabled);
        assert_eq!(guard.snapshot.tts_generation, 6);
    }

    #[test]
    fn realtime_stale_start_cancellation_does_not_surface_error() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.snapshot.mic_active = false;
            guard.snapshot.last_error = None;
            guard.in_flight_starts = 1;
        }

        handle_backend_line(
            &json!({
                "status": 400,
                "endpoint": "/set/enable/transcription_send",
                "result": {
                    "error_code": "transcription_send_not_ready",
                    "data": false,
                    "details": { "reason": "realtime_stale_start" }
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        let guard = state.lock().unwrap();
        assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
        assert!(!guard.snapshot.mic_active);
        assert!(
            guard.snapshot.last_error.is_none(),
            "expected stale-start cancellation must not surface as an error"
        );
        assert_eq!(guard.in_flight_starts, 0);
    }

    #[test]
    fn rejected_stop_and_mute_sync_loss_are_surfaced_truthfully() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();

        handle_backend_line(
            &json!({
                "status": 423,
                "endpoint": "/set/disable/transcription_send",
                "result": { "error_code": "BACKEND_BUSY" }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Error);
            assert!(guard.snapshot.mic_active, "failed stop must not claim mic stopped");
            assert!(
                guard
                    .snapshot
                    .last_error
                    .as_deref()
                    .is_some_and(|e| e.contains("BACKEND_BUSY"))
            );
        }

        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/enable_osc_query",
                "result": {
                    "data": false,
                    "disabled_functions": ["vrc_mic_mute_sync"],
                    "microphone_stopped": true
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(!guard.snapshot.mic_active);
            assert!(guard.snapshot.mute_sync_notice.is_some());
        }
    }

    #[test]
    fn failed_auto_mic_disable_surfaces_error_and_aborts_pending_selection_and_start() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.mic_active = false;
            guard.snapshot.auto_mic_select = true;
            guard.mic_op_in_flight = true;
            guard.pending_mic_op = Some(PendingMicOp::ManualSelect(
                "/set/data/selected_mic_device_id",
                json!("mic:b"),
            ));
            guard.pending_start = true;
        }

        handle_backend_line(
            &json!({
                "status": 500,
                "endpoint": "/set/disable/auto_mic_select",
                "result": { "error_code": "AUTO_MIC_DISABLE_FAILED" }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        let guard = state.lock().unwrap();
        assert_eq!(guard.snapshot.phase, RealtimePhase::Error);
        assert!(guard.snapshot.auto_mic_select);
        assert!(guard.pending_mic_op.is_none());
        assert!(!guard.mic_op_in_flight);
        assert!(!guard.pending_start);
        assert!(
            guard
                .snapshot
                .last_error
                .as_deref()
                .is_some_and(|e| e.contains("AUTO_MIC_DISABLE_FAILED"))
        );
    }

    type RecordedRequests = Arc<Mutex<Vec<(String, Value)>>>;

    struct RecordingOutput {
        received: RecordedRequests,
    }

    impl astarot_core::dispatch::Output for RecordingOutput {
        fn answer(&self, _status: u16, _endpoint: Option<&str>, _result: &Value) {}
        fn received(&self, endpoint: &str, data: &Value) {
            self.received
                .lock()
                .unwrap()
                .push((endpoint.to_string(), data.clone()));
        }
        fn note(&self, _text: &str) {}
    }

    fn recording_dispatcher() -> (Arc<Dispatcher>, OnceLock<Weak<Dispatcher>>, RecordedRequests) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::new(RecordingOutput {
            received: Arc::clone(&received),
        });
        let dispatcher = Dispatcher::new(astarot_core::dispatch::Routes::new(), output, None);
        let slot = OnceLock::new();
        let _ = slot.set(Arc::downgrade(&dispatcher));
        (dispatcher, slot, received)
    }

    #[test]
    fn auto_enable_reply_followed_by_pending_manual_select_keeps_manual_select_queued_until_auto_disabled() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let (_dispatcher_keepalive, dispatcher, received) = recording_dispatcher();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.auto_mic_select = false;
            guard.mic_op_in_flight = true;
            guard.pending_mic_op = Some(PendingMicOp::ManualSelect(
                "/set/data/selected_mic_device_id",
                json!("mic:c"),
            ));
        }

        // In-flight AutoEnable completes -> `auto_mic_select` becomes true, so the controller
        // MUST actually dispatch `/set/disable/auto_mic_select` first while keeping Mic C queued.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/enable/auto_mic_select",
                "result": true
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(guard.snapshot.auto_mic_select);
            assert!(guard.mic_op_in_flight);
            assert_eq!(
                guard.pending_mic_op,
                Some(PendingMicOp::ManualSelect(
                    "/set/data/selected_mic_device_id",
                    json!("mic:c")
                ))
            );
            assert_eq!(
                *received.lock().unwrap(),
                vec![("/set/disable/auto_mic_select".to_string(), Value::Null)],
                "AutoEnable reply must dispatch /set/disable/auto_mic_select before Mic C"
            );
        }

        // Next `/set/disable/auto_mic_select` completes -> now `auto_mic_select == false` and the
        // manual Mic C selection MUST be dispatched to the dispatcher.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/auto_mic_select",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(!guard.snapshot.auto_mic_select);
            assert!(guard.mic_op_in_flight);
            assert!(guard.pending_mic_op.is_none());
            assert_eq!(
                *received.lock().unwrap(),
                vec![
                    ("/set/disable/auto_mic_select".to_string(), Value::Null),
                    ("/set/data/selected_mic_device_id".to_string(), json!("mic:c")),
                ],
                "disable auto-select reply must dispatch the queued Mic C selection"
            );
        }
    }

    #[test]
    fn unsolicited_disable_and_osc_query_notifications_do_not_complete_pending_stop_before_matching_reply() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.pending_stop_request_id = Some("cpui-stop-1".to_string());
        }

        // 1. Unsolicited `/set/disable/transcription_send` notification (no request_id) from
        // immediate `/run/stop_realtime_asr` must NOT mark Stop completed yet.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/transcription_send",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
            assert_eq!(
                guard.pending_stop_request_id.as_deref(),
                Some("cpui-stop-1")
            );
        }

        // 2. Unsolicited `/run/enable_osc_query` with `microphone_stopped: true` must ALSO keep
        // `phase == Stopping` while the queued Stop request is still awaiting its matching reply.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/enable_osc_query",
                "result": {
                    "data": false,
                    "disabled_functions": ["vrc_mic_mute_sync"],
                    "microphone_stopped": true
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
            assert_eq!(
                guard.pending_stop_request_id.as_deref(),
                Some("cpui-stop-1")
            );
        }

        // 3. Matching reply for the queued Stop request transitions cleanly to Stopped.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/transcription_send",
                "result": false,
                "request_id": "cpui-stop-1"
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopped);
            assert!(guard.pending_stop_request_id.is_none());
        }
    }

    #[test]
    fn stale_core_generation_caption_is_dropped_after_stop_and_restart() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Core reports mic generation advanced to 4 on `/run/stop_realtime_asr`.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/stop_realtime_asr",
                "result": { "mic": { "generation": 4 } }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        // Late caption from stopped core generation 3 arrives after restart -> must be dropped.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "source": "mic",
                    "generation": 3,
                    "state": "final",
                    "item_id": "old-item",
                    "text": "旧セッションの字幕"
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(guard.snapshot.latest_original.is_empty());
            assert!(shows.lock().unwrap().is_empty());
        }

        // Current core generation 4 caption is accepted normally.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "source": "mic",
                    "generation": 4,
                    "state": "final",
                    "item_id": "new-item",
                    "text": "新セッションの字幕"
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "新セッションの字幕");
            assert_eq!(guard.latest_caption_epoch, Some(1));
            assert_eq!(shows.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn mute_sync_loss_revokes_pending_start_via_sync_lost_hook_without_affecting_normal_disable() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let (_dispatcher_keepalive, dispatcher, received) = recording_dispatcher();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.mic_active = false;
            guard.mic_op_in_flight = true;
            guard.pending_start = true;
        }

        // Normal user-initiated `/set/disable/vrc_mic_mute_sync` (no request_id) must NOT revoke
        // a queued Start waiting on mic selection.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/vrc_mic_mute_sync",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(
            state.lock().unwrap().pending_start,
            "normal /set/disable/vrc_mic_mute_sync reply must preserve pending_start"
        );

        // Actual OSCQuery mute-sync loss invokes `mic_mute.sync_lost` synchronously BEFORE any
        // wire notification (`osc.rs:304`), revoking `pending_start` immediately.
        handle_mute_sync_lost(&state);

        // Even if the in-flight auto-mic reply arrives BEFORE `/run/enable_osc_query`, it must
        // NOT dispatch `/set/enable/transcription_send`.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/enable/auto_mic_select",
                "result": true
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(
            received.lock().unwrap().is_empty(),
            "in-flight mic op reply after sync_lost hook must not dispatch Start"
        );

        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/enable_osc_query",
                "result": {
                    "data": false,
                    "disabled_functions": ["vrc_mic_mute_sync"],
                    "microphone_stopped": false
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        let guard = state.lock().unwrap();
        assert!(!guard.pending_start, "mute sync loss must revoke queued Start");
        assert_eq!(guard.snapshot.phase, RealtimePhase::Stopped);
        assert!(guard.snapshot.mute_sync_notice.is_some());
    }

    #[test]
    fn push_caption_populates_both_title_and_glyph_caption_text_and_font_path() {
        struct CaptureSpecBackend {
            specs: Arc<Mutex<Vec<OverlayWindowSpec>>>,
            open: bool,
        }
        impl OverlayBackend for CaptureSpecBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.open = true;
                self.specs.lock().unwrap().push(spec.clone());
                Ok(())
            }
            fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.specs.lock().unwrap().push(spec.clone());
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open = false;
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
            fn supports_caption_glyph_rendering(&self) -> bool {
                true
            }
        }

        let specs = Arc::new(Mutex::new(Vec::new()));
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, shows);
        let font_path = PathBuf::from("fonts/NotoSansJP[wght].ttf");
        {
            let mut guard = overlay.lock().unwrap();
            guard.manager = Some(OverlayManager::new(
                Box::new(CaptureSpecBackend {
                    specs: Arc::clone(&specs),
                    open: false,
                }) as Box<dyn OverlayBackend>,
            ));
            guard.font_path = Some(font_path.clone());
        }

        push_caption_to_overlay("  こんにちは / Hello  ", Some(1), &state, &overlay, &shutting_down);

        let captured = specs.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert!(captured[0].title.contains("こんにちは / Hello"));
        assert_eq!(
            captured[0].caption_text.as_deref(),
            Some("こんにちは / Hello")
        );
        assert_eq!(captured[0].font_path.as_deref(), Some(font_path.as_path()));
    }

    #[test]
    fn init_complete_and_stale_disable_reply_cannot_clobber_newer_caption_overlay_toggle() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Simulate a completed user toggle ON (seq 1) before `/run/initialization_complete` arrives.
        {
            let mut guard = state.lock().unwrap();
            guard.caption_overlay_request_seq = 1;
            guard.pending_caption_overlay_request_id = None;
            guard.snapshot.caption_overlay_enabled = true;
        }
        {
            let mut ov = overlay.lock().unwrap();
            ov.enabled = true;
            ov.enabled_seq = 1;
        }

        // Stale `/run/initialization_complete` carrying `/get/data/overlay_desktop: false` must
        // NOT overwrite the completed user toggle (since caption_overlay_request_seq > 0).
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/initialization_complete",
                "result": { "/get/data/overlay_desktop": false }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(state.lock().unwrap().snapshot.caption_overlay_enabled);
        assert!(overlay.lock().unwrap().enabled);

        // Now simulate a newer enable toggle (seq 2) already applied to `overlay` while a stale
        // disable reply (`expected_seq = 1`) reaches the overlay sync step: `overlay.enabled` must
        // remain true and the open caption must not be hidden.
        push_caption_to_overlay("表示中字幕", Some(1), &state, &overlay, &shutting_down);
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);
        {
            let mut guard = state.lock().unwrap();
            guard.caption_overlay_request_seq = 1;
            guard.pending_caption_overlay_request_id = Some("cpui-overlay-desktop-1".to_string());
        }
        {
            let mut ov = overlay.lock().unwrap();
            ov.enabled = true;
            ov.enabled_seq = 2;
        }
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/overlay_desktop",
                "request_id": "cpui-overlay-desktop-1",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(
            overlay.lock().unwrap().enabled,
            "stale disable reply (seq 1) must not overwrite newer overlay enabled_seq (2)"
        );
    }
}
