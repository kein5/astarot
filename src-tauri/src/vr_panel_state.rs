//! The main window's state for the VR panel (security audit SEC-03).
//!
//! The state includes the conversation log. A global event would reach every window that may
//! listen to events (the caption overlay and Quick Chat may), and even an event sent to one
//! window reaches listeners registered for any target. So the VR panel opens a channel here,
//! and the main window's state goes only through that channel: Tauri delivers a channel's
//! messages to the one webview that created it.
use std::sync::Mutex;

use serde_json::Value;
use tauri::ipc::Channel;

use crate::code::{Code, failed};

pub const MAIN: &str = "main";
pub const VR_PANEL: &str = "vr_panel";

#[derive(Default)]
pub struct VrPanelState {
    channel: Mutex<Option<Channel<Value>>>,
}

impl VrPanelState {
    /// The VR panel's channel replaces any earlier one (a reopened panel subscribes again).
    pub fn subscribe(&self, sender: &str, channel: Channel<Value>) -> Result<(), Code> {
        if sender != VR_PANEL {
            return Err(Code::VrPanelStateForbidden);
        }
        *self.channel.lock().map_err(|_| Code::VrPanelStateUnavailable)? = Some(channel);
        Ok(())
    }

    /// Ok(false) when no VR panel listens; the panel asks for the full state when it subscribes.
    pub fn push(&self, sender: &str, payload: Value) -> Result<bool, Code> {
        if sender != MAIN {
            return Err(Code::VrPanelStateForbidden);
        }
        let mut slot = self.channel.lock().map_err(|_| Code::VrPanelStateUnavailable)?;
        let Some(channel) = slot.as_ref() else {
            return Ok(false);
        };
        if channel.send(payload).is_err() {
            // The panel's webview is gone; forget its channel until a new panel subscribes.
            *slot = None;
            return Ok(false);
        }
        Ok(true)
    }

    pub fn clear(&self) {
        if let Ok(mut slot) = self.channel.lock() {
            *slot = None;
        }
    }
}

/// What the VR panel tells the main window (#397). The panel has no permission to send events
/// itself, so it cannot pass for Rust (`portal-shortcut`, `caption-overlay-moved` ...) or for
/// another window: it calls `vr_panel_send`, which checks the sender, the name and the shape, and
/// sends the event to the main window only.
pub const PANEL_EVENTS: [&str; 5] = ["vr-panel-ready", "vr-panel-config-page", "vr-panel-stdout", "vr-panel-voice", "vr-panel-route"];
/// What the launcher's text to speech buttons ask the main window to do (#1314, V-4). The main
/// window does it as its own switch and stop do (useVoiceControls.ts); nothing goes to the backend.
pub const PANEL_VOICE_ACTIONS: [&str; 2] = ["toggle_tts", "stop"];
/// The routes of the route window (#1077, src-ui/logics/routes/routeSwitches.ts). The main window
/// turns them with its own switches and checks, as it does the launcher's.
pub const PANEL_ROUTES: [&str; 9] = [
    "voice_rvc", "voice_chatbox", "voice_tts", "chat_tts", "chat_chatbox",
    "others_voice_caption", "others_voice_tts", "others_chat_caption", "others_chat_tts",
];
/// The route window's presets (#1077): the usage presets' ids (#554).
pub const PANEL_ROUTE_PRESETS: [&str; 4] = ["translation", "nonverbal", "voice_changer", "accessibility"];
/// The output volumes the route window sets (#1837): text to speech's and the converted voice's,
/// each at one of its steps in percent (TTS_OUTPUT_VOLUME and RVC_OUTPUT_VOLUME of the core).
pub const PANEL_OUTPUT_VOLUMES: [&str; 2] = ["tts", "rvc"];
pub const PANEL_OUTPUT_VOLUME_STEPS: [u64; 3] = [50, 100, 200];

/// What the route window asks of the main window (vr-panel-route): a route's switch or its
/// translation (`{route, part, value}`), a preset (`{preset}`), stopping everything
/// (`{stop_all: true}`), or an output volume (`{volume, value}`, #1837: the main window sends it as
/// its own request). Nothing else, and no other field.
fn is_route_action(payload: &Value) -> bool {
    let Some(fields) = payload.as_object() else { return false };
    let mut keys: Vec<&str> = fields.keys().map(String::as_str).collect();
    keys.sort_unstable();
    match keys.as_slice() {
        ["part", "route", "value"] => {
            fields["route"].as_str().is_some_and(|route| PANEL_ROUTES.contains(&route))
                && matches!(fields["part"].as_str(), Some("on" | "translate"))
                && fields["value"].is_boolean()
        }
        ["preset"] => fields["preset"].as_str().is_some_and(|preset| PANEL_ROUTE_PRESETS.contains(&preset)),
        ["stop_all"] => fields["stop_all"] == Value::Bool(true),
        ["value", "volume"] => {
            fields["volume"].as_str().is_some_and(|volume| PANEL_OUTPUT_VOLUMES.contains(&volume))
                && fields["value"].as_u64().is_some_and(|value| PANEL_OUTPUT_VOLUME_STEPS.contains(&value))
        }
        _ => false,
    }
}

pub fn check_panel_event(sender: &str, event: &str, payload: &Value) -> Result<(), Code> {
    if sender != VR_PANEL {
        return Err(Code::VrPanelStateForbidden);
    }
    let valid = match event {
        "vr-panel-ready" => payload.is_null(),
        "vr-panel-config-page" => payload.is_boolean(),
        // The main window checks the path against its relay list (vrPanelWire.ts).
        "vr-panel-stdout" => payload.get("path").is_some_and(Value::is_string),
        "vr-panel-voice" => payload.as_str().is_some_and(|action| PANEL_VOICE_ACTIONS.contains(&action)),
        "vr-panel-route" => is_route_action(payload),
        _ => false,
    };
    if valid { Ok(()) } else { Err(Code::VrPanelEventInvalid) }
}

#[tauri::command]
pub fn vr_panel_send(window: tauri::WebviewWindow, event: String, payload: Value) -> Result<(), Code> {
    use tauri::{Emitter, Manager};
    check_panel_event(window.label(), &event, &payload)?;
    window.app_handle().emit_to(MAIN, &event, payload).map_err(failed(Code::VrPanelStateUnavailable, "app.vr_panel", "send_event"))
}

#[tauri::command]
pub fn vr_panel_state_subscribe(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, VrPanelState>,
    channel: Channel<Value>,
) -> Result<(), Code> {
    state.subscribe(window.label(), channel)
}

#[tauri::command]
pub fn vr_panel_state_push(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, VrPanelState>,
    payload: Value,
) -> Result<bool, Code> {
    state.push(window.label(), payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};
    use tauri::ipc::InvokeResponseBody;

    fn recording() -> (Channel<Value>, Arc<StdMutex<Vec<String>>>) {
        let received = Arc::new(StdMutex::new(Vec::new()));
        let sink = received.clone();
        let channel = Channel::new(move |body| {
            let text = match body {
                InvokeResponseBody::Json(json) => json,
                InvokeResponseBody::Raw(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            };
            sink.lock().unwrap().push(text);
            Ok(())
        });
        (channel, received)
    }

    #[test]
    fn only_the_vr_panel_can_subscribe() {
        let state = VrPanelState::default();
        for label in [MAIN, "quick_chat", "caption_overlay", "unknown", ""] {
            let (channel, _) = recording();
            assert_eq!(state.subscribe(label, channel), Err(Code::VrPanelStateForbidden), "{label}");
        }
        // Nothing subscribed, so nothing is delivered.
        assert_eq!(state.push(MAIN, serde_json::json!({"MessageLogs": []})), Ok(false));
    }

    #[test]
    fn only_the_main_window_can_push_and_only_the_panel_receives() {
        let state = VrPanelState::default();
        let (channel, received) = recording();
        state.subscribe(VR_PANEL, channel).unwrap();
        for label in [VR_PANEL, "quick_chat", "caption_overlay", "unknown"] {
            assert_eq!(state.push(label, serde_json::json!({"forged": true})), Err(Code::VrPanelStateForbidden), "{label}");
        }
        assert_eq!(state.push(MAIN, serde_json::json!({"TranslationStatus": true})), Ok(true));
        assert_eq!(received.lock().unwrap().as_slice(), [r#"{"TranslationStatus":true}"#]);
    }

    #[test]
    fn a_new_subscription_replaces_the_old_one_and_clear_forgets_it() {
        let state = VrPanelState::default();
        let (first, first_received) = recording();
        let (second, second_received) = recording();
        state.subscribe(VR_PANEL, first).unwrap();
        state.subscribe(VR_PANEL, second).unwrap();
        assert_eq!(state.push(MAIN, serde_json::json!(1)), Ok(true));
        assert!(first_received.lock().unwrap().is_empty());
        assert_eq!(second_received.lock().unwrap().len(), 1);
        state.clear();
        assert_eq!(state.push(MAIN, serde_json::json!(2)), Ok(false));
    }

    /// #1077: the route window's presses, only in their four shapes, with the known routes, presets
    /// and volume steps.
    #[test]
    fn the_route_window_sends_a_route_a_preset_stop_all_or_a_volume_and_nothing_else() {
        use serde_json::json;
        for route in PANEL_ROUTES {
            for part in ["on", "translate"] {
                let press = json!({ "route": route, "part": part, "value": true });
                assert_eq!(check_panel_event(VR_PANEL, "vr-panel-route", &press), Ok(()), "{press}");
            }
        }
        for preset in PANEL_ROUTE_PRESETS {
            assert_eq!(check_panel_event(VR_PANEL, "vr-panel-route", &json!({ "preset": preset })), Ok(()), "{preset}");
        }
        assert_eq!(check_panel_event(VR_PANEL, "vr-panel-route", &json!({ "stop_all": true })), Ok(()));
        for volume in PANEL_OUTPUT_VOLUMES {
            for value in PANEL_OUTPUT_VOLUME_STEPS {
                let press = json!({ "volume": volume, "value": value });
                assert_eq!(check_panel_event(VR_PANEL, "vr-panel-route", &press), Ok(()), "{press}");
            }
        }
        assert_eq!(check_panel_event(MAIN, "vr-panel-route", &json!({ "stop_all": true })), Err(Code::VrPanelStateForbidden));
        for payload in [
            json!({ "route": "voice_rvc", "part": "on" }),
            json!({ "route": "voice_rvc", "part": "on", "value": "yes" }),
            json!({ "route": "voice_rvc", "part": "volume", "value": true }),
            json!({ "route": "microphone", "part": "on", "value": true }),
            json!({ "route": "voice_rvc", "part": "on", "value": true, "path": "/run/start_direct_voice" }),
            json!({ "preset": "all" }),
            json!({ "preset": 1 }),
            json!({ "stop_all": false }),
            json!({ "stop_all": true, "preset": "translation" }),
            json!({ "volume": "tts", "value": 150 }),
            json!({ "volume": "tts", "value": 100.0 }),
            json!({ "volume": "tts", "value": "100" }),
            json!({ "volume": "microphone", "value": 100 }),
            json!({ "volume": "rvc" }),
            json!({ "volume": "rvc", "value": 100, "path": "/set/data/rvc_output_volume" }),
            json!("stop_all"),
            Value::Null,
        ] {
            assert_eq!(check_panel_event(VR_PANEL, "vr-panel-route", &payload), Err(Code::VrPanelEventInvalid), "{payload}");
        }
    }

    #[test]
    fn only_the_vr_panel_sends_its_four_events_in_their_shapes() {
        use serde_json::json;
        assert_eq!(check_panel_event(VR_PANEL, "vr-panel-ready", &Value::Null), Ok(()));
        assert_eq!(check_panel_event(VR_PANEL, "vr-panel-config-page", &json!(true)), Ok(()));
        assert_eq!(check_panel_event(VR_PANEL, "vr-panel-stdout", &json!({ "path": "/run/vr_panel_windows", "value": {} })), Ok(()));
        for action in PANEL_VOICE_ACTIONS {
            assert_eq!(check_panel_event(VR_PANEL, "vr-panel-voice", &json!(action)), Ok(()), "{action}");
        }
        assert_eq!(check_panel_event(MAIN, "vr-panel-voice", &json!("stop")), Err(Code::VrPanelStateForbidden));
        for label in [MAIN, "quick_chat", "caption_overlay", "unknown", ""] {
            assert_eq!(check_panel_event(label, "vr-panel-ready", &Value::Null), Err(Code::VrPanelStateForbidden), "{label}");
        }
        // The names Rust sends to the main window cannot be passed off as the panel's.
        for event in ["portal-shortcut", "portal-shortcuts-lost", "app-update-restarting", "caption-overlay-moved", "caption-overlay-font-step",
            "quick-chat-requested", "screencast-ended", "vr-panel-pointer", "vr-panel-state", ""] {
            assert_eq!(check_panel_event(VR_PANEL, event, &Value::Null), Err(Code::VrPanelEventInvalid), "{event}");
        }
        for (event, payload) in [("vr-panel-ready", json!(1)), ("vr-panel-config-page", json!("yes")),
            ("vr-panel-stdout", json!({ "path": 3 })), ("vr-panel-stdout", json!(null)),
            // Only the two actions: not the RVC switch, mute, or any request of the backend's.
            ("vr-panel-voice", json!("toggle_rvc")), ("vr-panel-voice", json!("toggle_mute")), ("vr-panel-voice", json!(null)),
            ("vr-panel-voice", json!({ "action": "stop" }))] {
            assert_eq!(check_panel_event(VR_PANEL, event, &payload), Err(Code::VrPanelEventInvalid), "{event} {payload}");
        }
        assert!(PANEL_EVENTS.iter().all(|event| event.starts_with("vr-panel-")));
    }

    /// A thread that panicked while it held the state leaves it unusable: the panel and the main
    /// window are told so, and forgetting the channel when the panel goes does not panic in turn.
    #[test]
    fn a_state_left_by_a_panic_answers_unavailable_and_clears_quietly() {
        let state = Arc::new(VrPanelState::default());
        let holder = Arc::clone(&state);
        let panicked = std::thread::spawn(move || {
            let _held = holder.channel.lock().unwrap();
            panic!("a panic while the state is held");
        })
        .join();
        assert!(panicked.is_err());
        state.clear();
        let (channel, _) = recording();
        assert_eq!(state.subscribe(VR_PANEL, channel), Err(Code::VrPanelStateUnavailable));
        assert_eq!(state.push(MAIN, serde_json::json!(1)), Err(Code::VrPanelStateUnavailable));
    }

    #[test]
    fn a_channel_that_fails_is_dropped() {
        let state = VrPanelState::default();
        let failing = Channel::new(|_| Err(tauri::Error::WebviewNotFound));
        state.subscribe(VR_PANEL, failing).unwrap();
        assert_eq!(state.push(MAIN, serde_json::json!(1)), Ok(false));
        let (channel, received) = recording();
        state.subscribe(VR_PANEL, channel).unwrap();
        assert_eq!(state.push(MAIN, serde_json::json!(2)), Ok(true));
        assert_eq!(received.lock().unwrap().len(), 1);
    }
}
