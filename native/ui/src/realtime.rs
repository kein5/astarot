//! In-process realtime audio pipeline controller bridging `astarot-core::Backend`,
//! `astarot-overlay` (`OverlayKind::Caption`), and the CPUI desktop UI (`SettingsApp`).
//!
//! Runs the exact same `astarot_core::Backend` state machine as `src-tauri` (microphone capture
//! -> VAD/ASR -> translation -> TTS / VRChat OSC chatbox / caption events) without spawning a
//! sidecar or modifying shipping Tauri behavior. Never auto-starts the microphone on launch.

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
    pub caption_overlay_note: Option<String>,
    pub caption_updates: u64,
    pub auto_mic_select: bool,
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

struct SharedState {
    snapshot: RealtimeSnapshot,
    latest_caption_item_id: Option<String>,
    pending_mic_selection: Option<(&'static str, Value)>,
    selecting_mic: bool,
    pending_start: bool,
    waker: Option<Waker>,
}

struct CaptionOverlayState {
    manager: Option<OverlayManager<Box<dyn OverlayBackend>>>,
    enabled: bool,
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
        options: Options,
        overlay_backend: Result<Box<dyn OverlayBackend>, OverlayError>,
    ) -> Arc<Self> {
        let (overlay_manager, overlay_available, overlay_note) = match overlay_backend {
            Ok(backend) => (Some(OverlayManager::new(backend)), true, None),
            Err(err) => (None, false, Some(err.to_string())),
        };

        let initial = RealtimeSnapshot {
            ready: false,
            phase: RealtimePhase::Initializing,
            mic_active: false,
            translation_enabled: false,
            send_to_chatbox: false,
            tts_enabled: false,
            tts_generation: 0,
            caption_overlay_enabled: overlay_available,
            caption_overlay_open: false,
            caption_overlay_available: overlay_available,
            caption_overlay_note: overlay_note,
            caption_updates: 0,
            auto_mic_select: true,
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
            pending_mic_selection: None,
            selecting_mic: false,
            pending_start: false,
            waker: None,
        }));
        let caption_overlay = Arc::new(Mutex::new(CaptionOverlayState {
            manager: overlay_manager,
            enabled: overlay_available,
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
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.translation_enabled = cfg.read(keys::ENABLE_TRANSLATION);
            guard.snapshot.send_to_chatbox = cfg.read(keys::SEND_MESSAGE_TO_VRC);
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

    /// Registers a CPUI `Waker` so background pipeline events trigger an immediate repaint.
    pub fn set_waker(&self, waker: Waker) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.waker = Some(waker);
    }

    /// Returns a cloned snapshot of the current realtime pipeline state.
    pub fn snapshot(&self) -> RealtimeSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .clone()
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
    pub fn start_mic_pipeline(&self) {
        let (send_now, waker) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.last_error = None;
            if guard.selecting_mic || guard.pending_mic_selection.is_some() {
                guard.pending_start = true;
                (false, guard.waker.clone())
            } else {
                guard.pending_start = false;
                (true, guard.waker.clone())
            }
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        if send_now {
            self.backend
                .send_request("/set/enable/transcription_send", None);
        }
    }

    /// Requests microphone recognition teardown, immediately halts queued TTS playback, and hides
    /// Caption overlay. Transitions to `Stopping` until core acknowledges `/set/disable/transcription_send`.
    pub fn stop_mic_pipeline(&self) {
        self.hide_caption_overlay();
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.pending_start = false;
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        self.backend
            .send_request("/set/disable/transcription_send", None);
        self.backend.send_request("/run/stop_voice", None);
    }

    /// Selects a microphone device by its enumerated ID with strict single-flight serialization:
    /// at most one auto-disable or device-selection request is in flight at a time, overlapping
    /// selections coalesce to the latest device, and any queued Start waits until the final
    /// selection acknowledges `200` so realtime `capture_endpoint` always opens the last chosen mic.
    pub fn select_mic_device(&self, id_or_name: &str) {
        let trimmed = id_or_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let val = json!(trimmed);
        let request_to_send = {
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
            let was_in_flight = guard.selecting_mic;
            guard.selecting_mic = true;
            if was_in_flight {
                // Keep only the latest pending selection; it will be dispatched once the
                // currently in-flight auto-disable or device-selection reply arrives.
                guard.pending_mic_selection = Some((select_endpoint, val));
                None
            } else if guard.snapshot.auto_mic_select {
                guard.pending_mic_selection = Some((select_endpoint, val));
                Some(("/set/disable/auto_mic_select", None))
            } else {
                guard.pending_mic_selection = None;
                Some((select_endpoint, Some(val)))
            }
        };
        if let Some((endpoint, data)) = request_to_send {
            self.backend.send_request(endpoint, data.as_ref());
        }
    }

    /// Enables or disables automatic OS-default microphone following.
    pub fn set_auto_mic_select(&self, enabled: bool) {
        if enabled {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.pending_mic_selection = None;
            guard.selecting_mic = false;
        }
        let endpoint = if enabled {
            "/set/enable/auto_mic_select"
        } else {
            "/set/disable/auto_mic_select"
        };
        self.backend.send_request(endpoint, None);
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

    /// Enables or disables forwarding recognized/translated captions to `astarot-overlay`.
    ///
    /// Serializes `enabled` state changes with `show`/`hide` under `caption_overlay`'s mutex so
    /// an in-flight caption update cannot reopen the window after disabling.
    pub fn set_caption_overlay_enabled(&self, enabled: bool) {
        if enabled {
            {
                let mut overlay = self
                    .caption_overlay
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                overlay.enabled = true;
            }
            let pending_caption = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.snapshot.caption_overlay_enabled = true;
                if !guard.snapshot.latest_caption.is_empty() {
                    Some(guard.snapshot.latest_caption.clone())
                } else {
                    None
                }
            };
            if let Some(text) = pending_caption {
                push_caption_to_overlay(
                    &text,
                    &self.state,
                    &self.caption_overlay,
                    &self.shutting_down,
                );
            }
        } else {
            let hide_result = {
                let mut overlay = self
                    .caption_overlay
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                overlay.enabled = false;
                overlay
                    .manager
                    .as_mut()
                    .map(|mgr| mgr.hide(OverlayKind::Caption))
            };
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.caption_overlay_enabled = false;
            match hide_result {
                Some(Ok(())) | None => {
                    guard.snapshot.caption_overlay_open = false;
                }
                Some(Err(err)) => {
                    guard.snapshot.caption_overlay_open = false;
                    guard.snapshot.caption_overlay_note = Some(err.to_string());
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
            if let Some(mgr) = overlay.manager.as_mut() {
                let _ = mgr.hide(OverlayKind::Caption);
            }
            let _ = overlay.manager.take();
        }
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.caption_overlay_open = false;
        }
        let _ = self.backend.kill_and_wait(Duration::from_secs(3));
    }

    fn hide_caption_overlay(&self) {
        let result = {
            let mut overlay = self
                .caption_overlay
                .lock()
                .unwrap_or_else(|e| e.into_inner());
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

fn push_caption_to_overlay(
    caption: &str,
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

    // Check `enabled` and `shutting_down` under the same mutex that serializes `hide()` on disable
    // and shutdown, so a concurrent disable can never be undone by an in-flight `show()`.
    let outcome = {
        let mut overlay = caption_overlay.lock().unwrap_or_else(|e| e.into_inner());
        if shutting_down.load(Ordering::SeqCst) || !overlay.enabled {
            return;
        }
        overlay.manager.as_mut().map(|mgr| mgr.show(&spec))
    };

    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    if !guard.snapshot.caption_overlay_enabled || shutting_down.load(Ordering::SeqCst) {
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

    let mut caption_to_push: Option<String> = None;
    let mut follow_up_request: Option<(&'static str, Option<Value>)> = None;

    let waker = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        let SharedState {
            snapshot: snap,
            latest_caption_item_id,
            pending_mic_selection,
            selecting_mic,
            pending_start,
            waker: waker_slot,
        } = &mut *guard;

        match endpoint {
            "/run/initialization_complete" => {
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
                }
            }
            "/run/selectable_mic_device_options" | "/get/data/selectable_mic_device_options" => {
                if status == 200 {
                    snap.mic_options = parse_mic_options(result);
                }
            }
            "/run/selected_mic_device" => {
                if status == 200
                    && let Some(name) = result.as_str()
                {
                    snap.selected_mic_name = name.to_string();
                }
            }
            "/run/selected_mic_device_id" => {
                if status == 200
                    && let Some(id) = result.as_str()
                {
                    snap.selected_mic_id = id.to_string();
                }
            }
            "/set/data/selected_mic_device" | "/set/data/selected_mic_device_id" => {
                if status == 200 {
                    if let Some(val) = result.as_str() {
                        if endpoint == "/set/data/selected_mic_device_id" {
                            snap.selected_mic_id = val.to_string();
                        } else {
                            snap.selected_mic_name = val.to_string();
                        }
                    }
                    if let Some((next_ep, next_val)) = pending_mic_selection.take() {
                        // A newer manual selection arrived while this one was in flight: apply
                        // it before clearing `selecting_mic` or releasing any queued Start.
                        follow_up_request = Some((next_ep, Some(next_val)));
                    } else {
                        *selecting_mic = false;
                        if *pending_start {
                            *pending_start = false;
                            follow_up_request = Some(("/set/enable/transcription_send", None));
                        }
                    }
                } else if let Some((next_ep, next_val)) = pending_mic_selection.take() {
                    // Superseded by a newer selection: proceed to the latest choice.
                    follow_up_request = Some((next_ep, Some(next_val)));
                } else {
                    snap.last_error = Some(extract_error_text(status, result));
                    *selecting_mic = false;
                    *pending_start = false;
                    if !snap.mic_active {
                        snap.phase = RealtimePhase::Error;
                    }
                }
            }
            "/set/enable/auto_mic_select" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    snap.auto_mic_select = val;
                } else {
                    snap.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/disable/auto_mic_select" => {
                if status == 200 && result.as_bool() == Some(false) {
                    snap.auto_mic_select = false;
                    if let Some((next_ep, next_val)) = pending_mic_selection.take() {
                        follow_up_request = Some((next_ep, Some(next_val)));
                    } else {
                        *selecting_mic = false;
                        if *pending_start {
                            *pending_start = false;
                            follow_up_request = Some(("/set/enable/transcription_send", None));
                        }
                    }
                } else {
                    snap.last_error = Some(if status >= 400 {
                        extract_error_text(status, result)
                    } else {
                        "自動マイク選択の解除に失敗しました".to_string()
                    });
                    *pending_mic_selection = None;
                    *selecting_mic = false;
                    *pending_start = false;
                    if !snap.mic_active {
                        snap.phase = RealtimePhase::Error;
                    }
                }
            }
            "/set/enable/transcription_send" => {
                if status == 200 && result.as_bool() == Some(true) {
                    snap.mic_active = true;
                    snap.phase = RealtimePhase::Listening;
                    snap.last_error = None;
                } else {
                    snap.mic_active = false;
                    snap.phase = RealtimePhase::Error;
                    snap.last_error = Some(if status >= 400 {
                        extract_error_text(status, result)
                    } else {
                        "マイク認識を開始できませんでした（利用可能なマイクまたは設定を確認してください）"
                            .to_string()
                    });
                }
            }
            "/set/disable/transcription_send" => {
                if status == 200 && result.as_bool() != Some(true) {
                    snap.mic_active = false;
                    if snap.phase != RealtimePhase::Error {
                        snap.phase = RealtimePhase::Stopped;
                    }
                } else {
                    snap.phase = RealtimePhase::Error;
                    snap.last_error = Some(if status >= 400 {
                        extract_error_text(status, result)
                    } else {
                        "マイク認識の停止を確認できませんでした".to_string()
                    });
                }
            }
            "/run/transcription_send_mic_message" => {
                let orig = result
                    .get("original")
                    .and_then(|o| o.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let trans_joined = extract_translations(result).join(" / ");
                *latest_caption_item_id = None;
                snap.latest_original = orig.to_string();
                snap.latest_translation = trans_joined.clone();
                snap.utterance_count += 1;
                snap.phase = if !trans_joined.is_empty() {
                    RealtimePhase::Translated
                } else {
                    RealtimePhase::Listening
                };
                let caption = format_caption_line(orig, &trans_joined);
                if !caption.is_empty() {
                    snap.latest_caption = caption.clone();
                    caption_to_push = Some(caption);
                }
            }
            "/run/realtime_caption" => {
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
                            || *latest_caption_item_id != item_id
                            || caption_state == "partial";
                        if utterance_changed {
                            snap.latest_translation.clear();
                        }
                        if item_id.is_some() {
                            *latest_caption_item_id = item_id;
                        }
                        snap.latest_original = text.to_string();
                        if caption_state == "final" {
                            snap.utterance_count += 1;
                        }
                        if snap.mic_active {
                            snap.phase = RealtimePhase::Listening;
                        }
                        let caption = format_caption_line(text, "");
                        if !caption.is_empty() {
                            snap.latest_caption = caption.clone();
                            caption_to_push = Some(caption);
                        }
                    }
                    "translated" => {
                        // Drop late translations that belong to a superseded utterance so an old
                        // translation is never combined with the next utterance's original text.
                        let stale_item = match (latest_caption_item_id.as_ref(), item_id.as_ref()) {
                            (Some(current), Some(incoming)) => current != incoming,
                            _ => false,
                        };
                        if !stale_item {
                            if item_id.is_some() {
                                *latest_caption_item_id = item_id;
                            }
                            if !text.is_empty() {
                                snap.latest_original = text.to_string();
                            }
                            snap.latest_translation = trans_joined.clone();
                            snap.phase = RealtimePhase::Translated;
                            let caption = format_caption_line(
                                &snap.latest_original,
                                &snap.latest_translation,
                            );
                            if !caption.is_empty() {
                                snap.latest_caption = caption.clone();
                                caption_to_push = Some(caption);
                            }
                        }
                    }
                    _ => {}
                }
            }
            "/get/data/voice_status"
            | "/run/voice_status"
            | "/run/enable_tts"
            | "/run/disable_tts"
            | "/run/stop_voice" => {
                if status == 200 {
                    apply_voice_status(snap, result);
                } else if status >= 400 {
                    snap.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/translation" | "/set/disable/translation" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    snap.translation_enabled = val;
                } else if status >= 400 {
                    snap.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/send_message_to_vrc" | "/set/disable/send_message_to_vrc" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    snap.send_to_chatbox = val;
                } else if status >= 400 {
                    snap.last_error = Some(extract_error_text(status, result));
                }
            }
            "/run/enable_osc_query" => {
                let enabled = result.get("data").and_then(Value::as_bool).unwrap_or(true);
                let mute_sync_disabled = result
                    .get("disabled_functions")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("vrc_mic_mute_sync")));
                if mute_sync_disabled {
                    snap.mute_sync_notice = Some(
                        "OSCQuery との接続不可により VRChat ミュート同期が自動解除されました（開始前に設定を確認してください）"
                            .to_string(),
                    );
                } else if enabled {
                    snap.mute_sync_notice = None;
                }
                if result.get("microphone_stopped").and_then(Value::as_bool) == Some(true) {
                    snap.mic_active = false;
                    if snap.phase != RealtimePhase::Error {
                        snap.phase = RealtimePhase::Stopped;
                    }
                }
            }
            "/set/enable/vrc_mic_mute_sync" => {
                if status == 200 && result.as_bool() == Some(true) {
                    snap.mute_sync_notice = None;
                }
            }
            "/run/error_device"
            | "/run/message_output_error"
            | "/run/error_translation_mic_vram_overflow"
            | "/run/realtime_asr_error" => {
                let err_text = extract_error_text(status, result);
                snap.last_error = Some(err_text);
                if endpoint != "/run/message_output_error" {
                    snap.phase = RealtimePhase::Error;
                }
            }
            _ => {}
        }

        waker_slot.clone()
    };

    if let Some((ep, data)) = follow_up_request
        && !shutting_down.load(Ordering::SeqCst)
        && let Some(dispatcher) = sink_dispatcher.get().and_then(Weak::upgrade)
    {
        dispatcher.receive_line(&astarot_core::protocol::request_line(ep, data.as_ref()));
    }

    if let Some(caption) = caption_to_push {
        push_caption_to_overlay(&caption, state, caption_overlay, shutting_down);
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
    if let Some(enabled) = value.get("tts_enabled").and_then(Value::as_bool) {
        snap.tts_enabled = enabled;
    }
    if let Some(generation) = value.get("tts_generation").and_then(Value::as_u64) {
        snap.tts_generation = generation;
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
            caption_overlay_note: None,
            caption_updates: 0,
            auto_mic_select: true,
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
            pending_mic_selection: None,
            selecting_mic: false,
            pending_start: false,
            waker: None,
        }));
        let overlay = Arc::new(Mutex::new(CaptionOverlayState {
            manager: Some(OverlayManager::new(
                Box::new(CountingOverlayBackend { shows, open: false }) as Box<dyn OverlayBackend>,
            )),
            enabled: overlay_enabled,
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

        push_caption_to_overlay("should not appear", &state, &overlay, &shutting_down);
        assert!(shows.lock().unwrap().is_empty());
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);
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
            guard.selecting_mic = true;
            guard.pending_mic_selection =
                Some(("/set/data/selected_mic_device_id", json!("mic:b")));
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
        assert!(guard.pending_mic_selection.is_none());
        assert!(!guard.selecting_mic);
        assert!(!guard.pending_start);
        assert!(
            guard
                .snapshot
                .last_error
                .as_deref()
                .is_some_and(|e| e.contains("AUTO_MIC_DISABLE_FAILED"))
        );
    }
}
