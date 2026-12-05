//! In-process realtime audio pipeline controller bridging `astarot-core::Backend`,
//! `astarot-overlay` (`OverlayKind::Caption`), and the CPUI desktop UI (`SettingsApp`).
//!
//! Runs the exact same `astarot_core::Backend` state machine as `src-tauri` (microphone capture
//! -> VAD/ASR -> translation -> TTS / VRChat OSC chatbox / caption events) without spawning a
//! sidecar or modifying shipping Tauri behavior. Never auto-starts the microphone on launch.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astarot_core::config::{Config, keys};
use astarot_core::controller::audio_devices::Source;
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
    /// Pipeline was explicitly stopped by the user.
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
    pub last_error: Option<String>,
    pub backend_exit_code: Option<i32>,
}

struct SharedState {
    snapshot: RealtimeSnapshot,
    waker: Option<Waker>,
}

type CaptionOverlaySlot = Arc<Mutex<Option<OverlayManager<Box<dyn OverlayBackend>>>>>;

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
            last_error: None,
            backend_exit_code: None,
        };

        let state = Arc::new(Mutex::new(SharedState {
            snapshot: initial,
            waker: None,
        }));
        let caption_overlay = Arc::new(Mutex::new(overlay_manager));
        let shutting_down = Arc::new(AtomicBool::new(false));

        let line_state = Arc::clone(&state);
        let line_overlay = Arc::clone(&caption_overlay);
        let line_shutting_down = Arc::clone(&shutting_down);
        let exit_state = Arc::clone(&state);
        let exit_shutting_down = Arc::clone(&shutting_down);

        let sink = Sink {
            line: Arc::new(move |raw| {
                handle_backend_line(&raw, &line_state, &line_overlay, &line_shutting_down);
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
    pub fn start_mic_pipeline(&self) {
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.last_error = None;
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        self.backend
            .send_request("/set/enable/transcription_send", None);
    }

    /// Stops microphone recognition, immediately halts queued TTS playback, and hides Caption overlay.
    pub fn stop_mic_pipeline(&self) {
        self.backend
            .send_request("/set/disable/transcription_send", None);
        self.backend.send_request("/run/stop_voice", None);
        self.hide_caption_overlay();
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.mic_active = false;
            guard.snapshot.phase = RealtimePhase::Stopped;
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Selects a microphone device by its enumerated ID (disabling auto-select inside `AudioDevices`).
    pub fn select_mic_device(&self, id_or_name: &str) {
        let trimmed = id_or_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let has_id_match = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .mic_options
            .iter()
            .any(|opt| opt.id == trimmed && !opt.id.is_empty());
        let val = json!(trimmed);
        if has_id_match {
            self.backend
                .send_request("/set/data/selected_mic_device_id", Some(&val));
        } else {
            self.backend
                .send_request("/set/data/selected_mic_device", Some(&val));
        }
    }

    /// Enables or disables automatic OS-default microphone following.
    pub fn set_auto_mic_select(&self, enabled: bool) {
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
    pub fn set_caption_overlay_enabled(&self, enabled: bool) {
        let pending_caption = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.caption_overlay_enabled = enabled;
            if enabled && !guard.snapshot.latest_caption.is_empty() {
                Some(guard.snapshot.latest_caption.clone())
            } else {
                None
            }
        };
        if enabled {
            if let Some(text) = pending_caption {
                push_caption_to_overlay(
                    &text,
                    &self.state,
                    &self.caption_overlay,
                    &self.shutting_down,
                );
            }
        } else {
            self.hide_caption_overlay();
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
        self.hide_caption_overlay();
        {
            let mut guard = self
                .caption_overlay
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let _ = guard.take();
        }
        let _ = self.backend.kill_and_wait(Duration::from_secs(3));
    }

    fn hide_caption_overlay(&self) {
        let result = {
            let mut guard = self
                .caption_overlay
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard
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
    if shutting_down.load(Ordering::SeqCst) {
        return;
    }
    let enabled = state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .snapshot
        .caption_overlay_enabled;
    if !enabled || caption.trim().is_empty() {
        return;
    }

    let mut spec = OverlayWindowSpec::caption_default(DEFAULT_CAPTION_RECT);
    spec.title = format!(
        "ASTAROT Caption — {}",
        truncate_chars(caption, MAX_CAPTION_TITLE_CHARS)
    );

    let outcome = {
        let mut guard = caption_overlay.lock().unwrap_or_else(|e| e.into_inner());
        if shutting_down.load(Ordering::SeqCst) {
            None
        } else {
            guard.as_mut().map(|mgr| mgr.show(&spec))
        }
    };

    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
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

    let waker = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        let snap = &mut guard.snapshot;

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
            "/run/selected_mic_device" | "/set/data/selected_mic_device" => {
                if status == 200
                    && let Some(name) = result.as_str()
                {
                    snap.selected_mic_name = name.to_string();
                } else if status >= 400 {
                    snap.last_error = Some(extract_error_text(status, result));
                }
            }
            "/run/selected_mic_device_id" | "/set/data/selected_mic_device_id" => {
                if status == 200
                    && let Some(id) = result.as_str()
                {
                    snap.selected_mic_id = id.to_string();
                } else if status >= 400 {
                    snap.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/auto_mic_select" | "/set/disable/auto_mic_select" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    snap.auto_mic_select = val;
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
                snap.mic_active = false;
                if snap.phase != RealtimePhase::Error {
                    snap.phase = RealtimePhase::Stopped;
                }
            }
            "/run/transcription_send_mic_message" => {
                let orig = result
                    .get("original")
                    .and_then(|o| o.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let trans_joined = extract_translations(result).join(" / ");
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
                let text = result
                    .get("original")
                    .and_then(|o| o.get("message"))
                    .and_then(Value::as_str)
                    .or_else(|| result.get("text").and_then(Value::as_str))
                    .unwrap_or("");
                let trans_joined = extract_translations(result).join(" / ");
                match caption_state {
                    "partial" | "final" => {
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
                        if !text.is_empty() {
                            snap.latest_original = text.to_string();
                        }
                        snap.latest_translation = trans_joined.clone();
                        snap.phase = RealtimePhase::Translated;
                        let caption =
                            format_caption_line(&snap.latest_original, &snap.latest_translation);
                        if !caption.is_empty() {
                            snap.latest_caption = caption.clone();
                            caption_to_push = Some(caption);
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

        guard.waker.clone()
    };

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
