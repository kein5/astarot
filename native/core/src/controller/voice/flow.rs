//! Where the user's own voice and typed chat go with the current settings ([`io_flow.py`]), and
//! how long each of those inputs took to reach each output ([`io_trace.py`]).
//!
//! The flow panel and its overlays draw both. Nothing here is logged (`/run/io_trace` is never
//! written to `process.log`) and nothing leaves the PC.
//!
//! [`io_flow.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/io_flow.py
//! [`io_trace.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/io_trace.py

use serde_json::{Map, Value, json};
use astarot_tts::scheduler::SpeechStart;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// The languages an input is translated in: of the preset the applied workflow gives it.
pub(crate) struct Languages {
    pub translation: bool,
    pub source: Value,
    pub targets: Vec<Value>,
    /// The target that speech reads.
    pub speech: Value,
}

/// What [`describe`] reads: the controller gathers it.
pub(crate) struct FlowState {
    pub mic_on: bool,
    pub realtime: bool,
    pub engine: Value,
    pub voice_languages: Languages,
    pub chat_languages: Languages,
    pub mic_language: Value,
    pub send_to_vrc: bool,
    /// The route switches (#1077): the chatbox of the voice and of typed chat.
    pub routes: crate::config::RouteSwitches,
    pub only_translated: bool,
    pub desktop: bool,
    pub large_log: bool,
    pub clipboard: bool,
    pub websocket: bool,
    pub voice: Value,
    pub tts_enabled: bool,
    pub muted: bool,
    /// `off`, `passthrough` or `converted`.
    pub direct_mode: String,
    pub direct_active: bool,
    pub direct_engine: Option<String>,
    pub round_trip_ms: Option<i64>,
}

fn output(name: &str, on: bool, reason: &str, detail: &[(&str, Value)]) -> Value {
    let mut row = Map::new();
    row.insert("id".into(), json!(name));
    row.insert("on".into(), json!(on));
    row.insert("reason".into(), if on { Value::Null } else { json!(reason) });
    for (key, value) in detail {
        row.insert((*key).into(), value.clone());
    }
    Value::Object(row)
}

/// The chatbox of the voice (`mic_chatbox`) or of typed chat (`chat_chatbox`): off with sending to
/// VRChat or with its route switch (#1077), and the original alone without the route's translation.
fn chatbox(state: &FlowState, languages: &Languages, route: &str) -> Value {
    let route = state.routes.get(route);
    if !state.send_to_vrc || !route.on {
        return output("chatbox", false, "vrchat_off", &[]);
    }
    let content = if !languages.translation || !route.translate {
        "original"
    } else if state.only_translated {
        "translation"
    } else {
        "both"
    };
    output("chatbox", true, "", &[("content", json!(content))])
}

/// Why speech cannot play at all right now, whatever the input.
fn speech_block(state: &FlowState) -> Option<&'static str> {
    if state.muted {
        Some("muted")
    } else if !state.tts_enabled {
        Some("tts_off")
    } else {
        None
    }
}

/// Through the conversion only while it runs (ADR-007); otherwise the TTS output device.
fn speech_path(state: &FlowState) -> &'static str {
    if state.voice["conversion"] == "on" && state.direct_mode == "converted" && state.direct_active { "converted" } else { "device" }
}

fn translation(languages: &Languages) -> Value {
    json!({ "on": languages.translation, "source": languages.source, "targets": if languages.translation { languages.targets.clone() } else { Vec::new() } })
}

fn voice(state: &FlowState) -> Value {
    let mode = state.voice["mic_mode"].as_str().unwrap_or("off");
    let reason = if mode == "off" {
        Some("mic_speech_off")
    } else if mode == "translated" && !state.voice_languages.translation {
        Some("translation_off")
    } else if !state.realtime {
        Some("not_realtime")
    } else {
        speech_block(state)
    };
    let speaking = reason.is_none();
    let language = if mode == "original" { &state.mic_language } else { &state.voice_languages.speech };
    let live = if state.muted {
        "muted"
    } else if state.direct_mode == "off" || !state.direct_active {
        // ASTAROT does not carry the voice; VRChat reads the microphone itself.
        "vrchat_mic"
    } else {
        state.direct_mode.as_str()
    };
    let during_speech = if speaking && matches!(live, "converted" | "passthrough") { state.voice.get("direct_policy").cloned().unwrap_or(json!("suppress")) } else { Value::Null };
    let outputs = vec![
        chatbox(state, &state.voice_languages, "mic_chatbox"),
        output(
            "speech",
            speaking,
            reason.unwrap_or(""),
            &[("path", if speaking { json!(speech_path(state)) } else { Value::Null }), ("language", if speaking { language.clone() } else { Value::Null })],
        ),
        output("live_voice", live != "muted", "muted", &[("carried", json!(live)), ("engine", json!(state.direct_engine)), ("during_speech", during_speech)]),
        output("desktop_caption", state.desktop, "setting_off", &[]),
        output("vr_log", state.large_log, "setting_off", &[]),
        output("clipboard", state.clipboard, "setting_off", &[]),
        output("websocket", state.websocket, "setting_off", &[]),
    ];
    json!({
        "on": state.mic_on,
        "recognition": { "realtime": state.realtime, "engine": if state.realtime { Value::Null } else { state.engine.clone() } },
        "translation": translation(&state.voice_languages),
        "outputs": outputs,
    })
}

fn chat(state: &FlowState) -> Value {
    let mode = state.voice.get("mode").and_then(Value::as_str).unwrap_or("off");
    let reason = if mode == "off" {
        Some("chat_speech_off")
    } else if mode == "translated" && !state.chat_languages.translation {
        Some("translation_off")
    } else {
        speech_block(state)
    };
    let speaking = reason.is_none();
    let language = if mode == "translated" { state.chat_languages.speech.clone() } else { state.chat_languages.source.clone() };
    let outputs = vec![
        chatbox(state, &state.chat_languages, "chat_chatbox"),
        output(
            "speech",
            speaking,
            reason.unwrap_or(""),
            &[
                ("path", if speaking { json!(speech_path(state)) } else { Value::Null }),
                ("content", if speaking { json!(mode) } else { Value::Null }),
                ("language", if speaking { language } else { Value::Null }),
            ],
        ),
        output("desktop_caption", state.desktop, "setting_off", &[]),
        output("vr_log", state.large_log, "setting_off", &[]),
        output("websocket", state.websocket, "setting_off", &[]),
    ];
    json!({ "on": true, "translation": translation(&state.chat_languages), "outputs": outputs })
}

pub(crate) fn describe(state: &FlowState) -> Value {
    json!({ "voice": voice(state), "chat": chat(state), "conversion_round_trip_ms": state.round_trip_ms })
}

const KEEP: usize = 32;

fn ms(ns: i64) -> i64 {
    ((ns as f64) / 1e6).round().max(0.0) as i64
}

/// One message's trace (`IoTrace`). `source` is `voice`, `chat`, `speaker` or `ocr`.
pub(crate) struct IoTrace {
    id: String,
    source: &'static str,
    text: String,
    origin: &'static str,
    origin_ns: i64,
    inner: Mutex<TraceInner>,
}

#[derive(Default)]
struct TraceInner {
    /// In the order of their targets. A target that got none has no place here.
    translations: Vec<String>,
    stages: Map<String, Value>,
    outputs: Map<String, Value>,
    published: bool,
}

impl IoTrace {
    /// Whether the user said or typed it. What others did is not read aloud.
    pub fn own(&self) -> bool {
        matches!(self.source, "voice" | "chat")
    }

    pub fn stage(&self, name: &str, value_ms: Option<f64>) {
        if let Some(value) = value_ms {
            self.inner.lock().unwrap().stages.insert(name.into(), json!(value.round().max(0.0) as i64));
        }
    }

    pub fn output(&self, name: &str, state: &str, at_ns: Option<i64>, detail: &[(&str, Value)]) {
        let mut row = Map::new();
        row.insert("state".into(), json!(state));
        row.insert("at_ms".into(), at_ns.map_or(Value::Null, |at| json!(ms(at - self.origin_ns))));
        for (key, value) in detail {
            row.insert((*key).into(), value.clone());
        }
        self.inner.lock().unwrap().outputs.insert(name.into(), Value::Object(row));
    }

    pub fn speech_queued(&self, accepted: bool) {
        let mut inner = self.inner.lock().unwrap();
        if inner.outputs.get("speech").and_then(|s| s.get("state")).and_then(Value::as_str) != Some("playing") {
            inner.outputs.insert("speech".into(), json!({ "state": if accepted { "queued" } else { "not_spoken" }, "at_ms": null }));
        }
    }

    pub fn set_translations(&self, texts: &[String]) {
        self.inner.lock().unwrap().translations = texts.iter().filter(|text| !text.trim().is_empty()).cloned().collect();
    }

    fn to_json(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        json!({
            "id": self.id, "input": self.source, "text": self.text, "translations": inner.translations.clone(),
            "origin": self.origin, "stages": inner.stages.clone(), "outputs": inner.outputs.clone(),
        })
    }
}

/// The recent traces of the user's own messages, so that speech starting later can add its time to
/// its message.
pub(crate) struct IoTraces {
    /// Held from reading a trace until it is sent, so that what was read later is sent later: the
    /// message's thread and the speech's both send the same trace.
    emit: Mutex<Arc<dyn Fn(Value) + Send + Sync>>,
    traces: Mutex<VecDeque<Arc<IoTrace>>>,
}

impl IoTraces {
    pub fn new(emit: Arc<dyn Fn(Value) + Send + Sync>) -> Self {
        Self { emit: Mutex::new(emit), traces: Mutex::new(VecDeque::new()) }
    }

    pub fn begin(&self, id: &str, source: &'static str, text: &str, origin: &'static str, origin_ns: i64) -> Arc<IoTrace> {
        let trace = Arc::new(IoTrace { id: id.to_owned(), source, text: text.to_owned(), origin, origin_ns, inner: Mutex::default() });
        if !trace.own() {
            return trace;
        }
        let mut traces = self.traces.lock().unwrap();
        traces.retain(|t| t.id != trace.id);
        traces.push_back(trace.clone());
        while traces.len() > KEEP {
            traces.pop_front();
        }
        trace
    }

    pub fn get(&self, id: &str) -> Option<Arc<IoTrace>> {
        self.traces.lock().unwrap().iter().find(|t| t.id == id).cloned()
    }

    pub fn publish(&self, trace: &IoTrace) {
        let emit = self.emit.lock().unwrap();
        trace.inner.lock().unwrap().published = true;
        emit(trace.to_json());
    }

    /// The first audio of a message's speech was written (or sent to the conversion). Told are when
    /// the speech was asked for (`asked_ms`), and how long its synthesis took without the wait in
    /// the queue (`synthesis_ms`).
    pub fn speech_started(&self, id: &str, start: SpeechStart, conversion_ms: Option<i64>) -> bool {
        let traces = self.traces.lock().unwrap();
        let Some(trace) = traces.iter().find(|t| t.id == id).cloned() else { return false };
        let mut detail = vec![
            ("converted", json!(start.converted)),
            ("asked_ms", json!(ms(start.queued_ns - trace.origin_ns))),
            ("synthesis_ms", json!(ms(start.written_ns - start.synthesis_ns))),
        ];
        if start.converted && let Some(conversion) = conversion_ms {
            detail.push(("conversion_ms", json!(conversion)));
        }
        trace.output("speech", "playing", Some(start.written_ns), &detail);
        drop(traces);
        let emit = self.emit.lock().unwrap();
        if trace.inner.lock().unwrap().published {
            emit(trace.to_json());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn the_start_of_speech_is_sent_after_the_end_of_its_message() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (sending, being_sent) = mpsc::channel();
        let (spoke, spoken) = mpsc::channel();
        let spoken = Mutex::new(spoken);
        let kept = Arc::clone(&sent);
        let traces = IoTraces::new(Arc::new(move |trace| {
            let playing = trace["outputs"]["speech"]["state"] == "playing";
            if playing {
                spoke.send(()).unwrap();
            } else {
                sending.send(()).unwrap();
                // Speech starts now. Where it could be sent first, this waits for that.
                let _ = spoken.lock().unwrap().recv_timeout(Duration::from_millis(100));
            }
            kept.lock().unwrap().push(playing);
        }));
        let trace = traces.begin("a", "voice", "hello", "final", 0);
        let start = SpeechStart { queued_ns: 1_000_000, synthesis_ns: 2_000_000, written_ns: 5_000_000, synthesized: true, converted: false };
        std::thread::scope(|scope| {
            let traces = &traces;
            scope.spawn(move || {
                being_sent.recv().unwrap();
                assert!(traces.speech_started("a", start, None));
            });
            traces.publish(&trace);
        });
        assert_eq!(*sent.lock().unwrap(), [false, true]);
    }
}
