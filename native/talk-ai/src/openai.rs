//! OpenAI Realtime: the events this crate sends and reads, by their GA names, as plain values, and
//! [`OpenAi`], the adapter that reads them as the conversation's [`ProviderEvent`]s and writes its
//! [`ProviderCommand`]s as them, on the shared session loop ([`crate::session`]).
//!
//! OpenAI and vLLM-Omni (`/v1/realtime`, turn-based) take the same events. Where they differ,
//! the events here are the ones both accept: the model goes in the URL, not in the settings, and
//! the instructions go with each answer this crate asks for as well as with the session.
//!
//! Audio is 16-bit PCM, mono, little-endian, at 24 kHz, both ways: the only PCM either service
//! takes. Pictures go as JPEG data URLs. The conversation state machine assumes one audio item per
//! response; [`OpenAi`] reports [`Observation::MultipleAudioItems`] if a response carries another
//! audio item so the caller can record a diagnostic entry without changing behavior.

use crate::connection::{self, Network, Service};
use crate::conversation::{ProviderCommand, ProviderEvent, RATE, Status, TurnTaking};
use crate::session::{self, Failure, OnUpdate, POLL, Talk, TalkProvider};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::Duration;

/// How a conversation connects and keeps its pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub network: Network,
    /// How long connecting, each handshake and taking the settings may take.
    pub wait: Duration,
    /// How many of the latest pictures stay in the conversation (at least 1); older ones are
    /// taken out, so that a long conversation does not carry every picture it was shown.
    pub keep_images: usize,
    pub image_detail: Option<ImageDetail>,
}

impl Default for Options {
    fn default() -> Options {
        Options { network: Network::SystemProxy, wait: Duration::from_secs(10), keep_images: 1, image_detail: None }
    }
}

/// Diagnostic events from an OpenAI Realtime session. Never carries conversation text, credentials
/// or server IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    /// One response delivered audio under more than one item ID. Because the conversation assumes
    /// one audio item per answer, interrupting only truncates the latest item.
    MultipleAudioItems,
}

pub type Observer = Box<dyn FnMut(Observation) + Send>;

/// Connects and opens a conversation with an OpenAI Realtime service (OpenAI, or vLLM-Omni on
/// the user's own machine). `on_update` hears [`crate::Event::Ready`] once the settings were
/// taken, and [`crate::Update::Closed`] when it ends.
pub fn start(service: Service, settings: SessionSettings, options: Options, on_update: OnUpdate) -> Talk {
    let provider = OpenAi::new(settings, options.keep_images, options.image_detail);
    session::start(Box::new(provider), options.wait, move |cancel| connection::open(&service, options.network, options.wait, POLL, cancel), on_update)
}

/// [`start`], with an observer for diagnostic events on the OpenAI Realtime connection.
pub fn start_observed(
    service: Service,
    settings: SessionSettings,
    options: Options,
    observer: Observer,
    on_update: OnUpdate,
) -> Talk {
    let provider = OpenAi::new(settings, options.keep_images, options.image_detail).with_observer(observer);
    session::start(Box::new(provider), options.wait, move |cancel| connection::open(&service, options.network, options.wait, POLL, cancel), on_update)
}

/// Who says that the user has finished speaking.
#[derive(Clone, Debug, PartialEq)]
pub enum Turns {
    /// The service hears where the user stops (server VAD) and answers by itself. Speech that
    /// starts during an answer cancels it on the service's side.
    ServerVad { threshold: f32, prefix_padding_ms: u32, silence_duration_ms: u32 },
    /// The app says so ([`commit`] and [`create_response`]). vLLM-Omni's default.
    Manual,
}

impl Turns {
    /// OpenAI's defaults for server VAD.
    pub fn server_vad() -> Turns {
        Turns::ServerVad { threshold: 0.5, prefix_padding_ms: 300, silence_duration_ms: 500 }
    }
}

/// What the session is set up with.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionSettings {
    /// What the model is told to be and do. Empty: the service's own.
    pub instructions: String,
    /// The voice of the answers, by the service's name for it; `None` keeps the service's.
    pub voice: Option<String>,
    pub turns: Turns,
}

/// `session.update` with the settings: audio in and out, the voice and the turns.
pub fn session_update(settings: &SessionSettings) -> Value {
    let format = json!({ "type": "audio/pcm", "rate": RATE });
    let turn_detection = match &settings.turns {
        Turns::ServerVad { threshold, prefix_padding_ms, silence_duration_ms } => json!({
            "type": "server_vad",
            "threshold": threshold,
            "prefix_padding_ms": prefix_padding_ms,
            "silence_duration_ms": silence_duration_ms,
            "create_response": true,
            "interrupt_response": true,
        }),
        Turns::Manual => Value::Null,
    };
    let mut output = json!({ "format": format });
    if let Some(voice) = &settings.voice {
        output["voice"] = json!(voice);
    }
    json!({
        "type": "session.update",
        "session": {
            "type": "realtime",
            "instructions": settings.instructions,
            "output_modalities": ["audio"],
            "audio": { "input": { "format": format, "turn_detection": turn_detection }, "output": output },
        },
    })
}

/// `input_audio_buffer.append` with PCM (an even number of bytes).
pub fn append_audio(pcm: &[u8]) -> Value {
    json!({ "type": "input_audio_buffer.append", "audio": STANDARD.encode(pcm) })
}

/// `input_audio_buffer.commit`: the user's turn ends with the audio sent so far.
pub fn commit() -> Value {
    json!({ "type": "input_audio_buffer.commit" })
}

/// `response.create`, with the instructions again: vLLM-Omni reads them only from here.
pub fn create_response(instructions: &str) -> Value {
    if instructions.is_empty() {
        return json!({ "type": "response.create" });
    }
    json!({ "type": "response.create", "response": { "instructions": instructions } })
}

/// `response.cancel`: the answer being made stops.
pub fn cancel_response() -> Value {
    json!({ "type": "response.cancel" })
}

/// `conversation.item.truncate`: the answer's item keeps only what was heard of it, so that the
/// model does not go on as if the rest had been said.
pub fn truncate(item_id: &str, audio_end_ms: u64) -> Value {
    json!({ "type": "conversation.item.truncate", "item_id": item_id, "content_index": 0, "audio_end_ms": audio_end_ms })
}

/// `conversation.item.create` with one picture from the user, as a JPEG data URL. It joins the
/// conversation without asking for an answer.
pub fn image(item_id: &str, jpeg: &[u8]) -> Value {
    image_with_detail(item_id, jpeg, None)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageDetail {
    Low,
    High,
    Auto,
}

pub fn image_with_detail(item_id: &str, jpeg: &[u8], detail: Option<ImageDetail>) -> Value {
    let mut event = json!({
        "type": "conversation.item.create",
        "item": {
            "id": item_id,
            "type": "message",
            "role": "user",
            "content": [{ "type": "input_image", "image_url": format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)) }],
        },
    });
    if let Some(detail) = detail {
        event["item"]["content"][0]["detail"] = json!(match detail {
            ImageDetail::Low => "low",
            ImageDetail::High => "high",
            ImageDetail::Auto => "auto",
        });
    }
    event
}

/// `conversation.item.delete`: an item leaves the conversation.
pub fn delete_item(item_id: &str) -> Value {
    json!({ "type": "conversation.item.delete", "item_id": item_id })
}

/// How an answer ended, from `response.done`'s `response.status`.
fn status(text: &str) -> Status {
    match text {
        "completed" => Status::Completed,
        "cancelled" => Status::Cancelled,
        "incomplete" => Status::Incomplete,
        "failed" => Status::Failed,
        _ => Status::Other,
    }
}

/// An event from the service, with only what this crate uses of it.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerEvent {
    SessionCreated,
    /// The settings were taken.
    SessionUpdated,
    /// The service heard the user start speaking (server VAD only).
    SpeechStarted,
    SpeechStopped,
    ResponseCreated { response_id: String },
    /// Part of an answer's audio (`response.output_audio.delta`).
    Audio { response_id: String, item_id: String, pcm: Vec<u8> },
    /// What the answer says, as it is spoken (`response.output_audio_transcript.delta`).
    Transcript { item_id: String, text: String },
    ResponseDone { response_id: String, status: Status },
    /// The service refused something. Only the code is kept: the message can quote what was
    /// sent.
    Error { code: Option<String> },
    /// Any other event; it is read and left.
    Other,
}

/// Why an event could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    NotJson,
    NoType,
    /// Audio that is not base64 of whole 16-bit samples.
    BadAudio,
}

impl ParseError {
    pub fn code(self) -> &'static str {
        match self {
            ParseError::NotJson => "talk_event_not_json",
            ParseError::NoType => "talk_event_without_type",
            ParseError::BadAudio => "talk_event_bad_audio",
        }
    }
}

/// A service's error code when it looks like one (letters, digits, `_`, `.` and `-`, at most 64);
/// anything else is dropped rather than passed on.
fn error_code(value: &Value) -> Option<String> {
    let code = value.as_str()?;
    let fits = !code.is_empty() && code.len() <= 64 && code.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
    fits.then(|| code.to_string())
}

/// Reads one event.
pub fn parse(text: &str) -> Result<ServerEvent, ParseError> {
    let event: Value = serde_json::from_str(text).map_err(|_| ParseError::NotJson)?;
    let kind = event["type"].as_str().ok_or(ParseError::NoType)?;
    let text = |key: &str| event[key].as_str().unwrap_or_default().to_string();
    Ok(match kind {
        "session.created" => ServerEvent::SessionCreated,
        "session.updated" => ServerEvent::SessionUpdated,
        "input_audio_buffer.speech_started" => ServerEvent::SpeechStarted,
        "input_audio_buffer.speech_stopped" => ServerEvent::SpeechStopped,
        "response.created" => ServerEvent::ResponseCreated { response_id: event["response"]["id"].as_str().unwrap_or_default().to_string() },
        "response.output_audio.delta" => {
            let pcm = STANDARD.decode(event["delta"].as_str().ok_or(ParseError::BadAudio)?).map_err(|_| ParseError::BadAudio)?;
            if pcm.len() % 2 != 0 {
                return Err(ParseError::BadAudio);
            }
            ServerEvent::Audio { response_id: text("response_id"), item_id: text("item_id"), pcm }
        }
        "response.output_audio_transcript.delta" => ServerEvent::Transcript { item_id: text("item_id"), text: text("delta") },
        "response.done" => ServerEvent::ResponseDone {
            response_id: event["response"]["id"].as_str().unwrap_or_default().to_string(),
            status: status(event["response"]["status"].as_str().unwrap_or_default()),
        },
        "error" => ServerEvent::Error { code: error_code(&event["error"]["code"]) },
        _ => ServerEvent::Other,
    })
}

impl SessionSettings {
    /// Who ends the turns under these settings.
    pub fn turn_taking(&self) -> TurnTaking {
        match self.turns {
            Turns::ServerVad { .. } => TurnTaking::Service,
            Turns::Manual => TurnTaking::App,
        }
    }
}

struct ResponseAudio {
    response_id: String,
    first_item: Option<String>,
    multiple_reported: bool,
}

/// OpenAI Realtime's side of a conversation: its events read as [`ProviderEvent`]s, and the
/// conversation's [`ProviderCommand`]s written as its events. It holds the session's settings and
/// the pictures in the conversation.
pub struct OpenAi {
    settings: SessionSettings,
    /// How many of the latest pictures stay in the conversation (at least 1).
    keep_images: usize,
    image_detail: Option<ImageDetail>,
    /// The pictures in the conversation, oldest first.
    images: VecDeque<String>,
    image_count: u64,
    response_audio: Option<ResponseAudio>,
    observer: Option<Observer>,
}

impl OpenAi {
    pub fn new(settings: SessionSettings, keep_images: usize, image_detail: Option<ImageDetail>) -> OpenAi {
        OpenAi {
            settings,
            keep_images: keep_images.max(1),
            image_detail,
            images: VecDeque::new(),
            image_count: 0,
            response_audio: None,
            observer: None,
        }
    }

    pub fn with_observer(mut self, observer: Observer) -> OpenAi {
        self.observer = Some(observer);
        self
    }

    fn observe(&mut self, observation: Observation) {
        if let Some(observer) = &mut self.observer {
            observer(observation);
        }
    }

    fn note_audio_item(&mut self, response_id: &str, item_id: &str) {
        let same_response = self
            .response_audio
            .as_ref()
            .is_some_and(|current| current.response_id.is_empty() || current.response_id == response_id);
        if !same_response {
            self.response_audio = Some(ResponseAudio {
                response_id: response_id.to_owned(),
                first_item: Some(item_id.to_owned()),
                multiple_reported: false,
            });
            return;
        }
        let mut multiple = false;
        if let Some(current) = &mut self.response_audio {
            if current.response_id.is_empty() {
                current.response_id = response_id.to_owned();
            }
            match &current.first_item {
                None => current.first_item = Some(item_id.to_owned()),
                Some(first) if first != item_id && !current.multiple_reported => {
                    current.multiple_reported = true;
                    multiple = true;
                }
                _ => {}
            }
        }
        if multiple {
            self.observe(Observation::MultipleAudioItems);
        }
    }

    /// The picture joins the conversation, and the oldest ones beyond what is kept leave it, so
    /// that a long conversation does not carry every picture it was shown.
    fn image(&mut self, jpeg: &[u8]) -> Vec<Value> {
        self.image_count += 1;
        let id = format!("img_{}", self.image_count);
        let mut events = vec![image_with_detail(&id, jpeg, self.image_detail)];
        self.images.push_back(id);
        while self.images.len() > self.keep_images {
            let Some(old) = self.images.pop_front() else { break };
            events.push(delete_item(&old));
        }
        events
    }
}

impl TalkProvider for OpenAi {
    fn turn_taking(&self) -> TurnTaking {
        self.settings.turn_taking()
    }

    /// The service says `session.created` itself.
    fn opened(&mut self) -> Vec<ProviderEvent> {
        Vec::new()
    }

    /// What one event from the service says. An event that cannot be read says nothing.
    fn read(&mut self, text: &str) -> Result<Vec<ProviderEvent>, Failure> {
        let Ok(event) = parse(text) else { return Ok(Vec::new()) };
        Ok(match event {
            ServerEvent::SessionCreated => vec![ProviderEvent::SessionOpened],
            ServerEvent::SessionUpdated => vec![ProviderEvent::SessionReady],
            // Server VAD with `interrupt_response`: speech that starts during an answer cancels
            // it on the service's side.
            ServerEvent::SpeechStarted => vec![ProviderEvent::SpeechStarted, ProviderEvent::Interrupted],
            ServerEvent::SpeechStopped | ServerEvent::Other => Vec::new(),
            ServerEvent::ResponseCreated { response_id } => {
                self.response_audio = Some(ResponseAudio {
                    response_id: response_id.clone(),
                    first_item: None,
                    multiple_reported: false,
                });
                vec![ProviderEvent::ResponseStarted { response_id }]
            }
            ServerEvent::Audio { response_id, item_id, pcm } => {
                if !pcm.is_empty() {
                    self.note_audio_item(&response_id, &item_id);
                }
                vec![ProviderEvent::AudioDelta { response_id, item_id, pcm }]
            }
            ServerEvent::Transcript { item_id, text } => vec![ProviderEvent::Transcript { item_id, text }],
            ServerEvent::ResponseDone { response_id, status } => {
                if self.response_audio.as_ref().is_some_and(|current| current.response_id == response_id) {
                    self.response_audio = None;
                }
                vec![ProviderEvent::ResponseDone { response_id, status }]
            }
            ServerEvent::Error { code } => vec![ProviderEvent::Error { code }],
        })
    }

    /// The events that carry a command, in the order they go.
    fn write(&mut self, command: ProviderCommand) -> Vec<Value> {
        match command {
            ProviderCommand::UpdateSession => vec![session_update(&self.settings)],
            ProviderCommand::SendAudio(pcm) => vec![append_audio(&pcm)],
            ProviderCommand::SendImage(jpeg) => self.image(&jpeg),
            ProviderCommand::CancelResponse { .. } => vec![cancel_response()],
            ProviderCommand::Truncate { item_id, played_ms } => vec![truncate(&item_id, played_ms)],
            ProviderCommand::EndTurn => vec![commit(), create_response(&self.settings.instructions)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn settings(turns: Turns) -> SessionSettings {
        SessionSettings { instructions: "Be brief.".into(), voice: Some("marin".into()), turns }
    }

    #[test]
    fn the_settings_ask_for_24_khz_pcm_both_ways_and_the_turns_asked_for() {
        let update = session_update(&settings(Turns::server_vad()));
        assert_eq!(update["type"], "session.update");
        let session = &update["session"];
        assert_eq!(session["type"], "realtime");
        assert_eq!(session["output_modalities"], json!(["audio"]));
        assert_eq!(session["audio"]["input"]["format"], json!({ "type": "audio/pcm", "rate": 24000 }));
        assert_eq!(session["audio"]["output"]["format"], json!({ "type": "audio/pcm", "rate": 24000 }));
        assert_eq!(session["audio"]["output"]["voice"], "marin");
        let turns = &session["audio"]["input"]["turn_detection"];
        assert_eq!((turns["type"].as_str(), turns["silence_duration_ms"].as_u64()), (Some("server_vad"), Some(500)));
        assert_eq!((turns["create_response"].as_bool(), turns["interrupt_response"].as_bool()), (Some(true), Some(true)));
        assert!(session.get("model").is_none(), "the model goes in the URL");

        let manual = session_update(&SessionSettings { voice: None, ..settings(Turns::Manual) });
        assert!(manual["session"]["audio"]["input"]["turn_detection"].is_null(), "the app ends the turns");
        assert!(manual["session"]["audio"]["output"].get("voice").is_none(), "the service's own voice");
    }

    #[test]
    fn audio_and_pictures_go_as_base64() {
        assert_eq!(append_audio(&[1, 0, 255, 127]), json!({ "type": "input_audio_buffer.append", "audio": "AQD/fw==" }));
        let picture = image("img_1", &[0xff, 0xd8, 0xff]);
        assert_eq!(picture["item"]["id"], "img_1");
        assert_eq!(picture["item"]["role"], "user");
        assert_eq!(picture["item"]["content"][0], json!({ "type": "input_image", "image_url": "data:image/jpeg;base64,/9j/" }));
        assert_eq!(delete_item("img_1"), json!({ "type": "conversation.item.delete", "item_id": "img_1" }));
    }

    #[test]
    fn an_answer_is_asked_for_with_the_instructions_and_cut_where_it_was_heard() {
        assert_eq!(create_response("Be brief."), json!({ "type": "response.create", "response": { "instructions": "Be brief." } }));
        assert_eq!(create_response(""), json!({ "type": "response.create" }));
        assert_eq!(truncate("item_9", 1234), json!({ "type": "conversation.item.truncate", "item_id": "item_9", "content_index": 0, "audio_end_ms": 1234 }));
        assert_eq!(cancel_response(), json!({ "type": "response.cancel" }));
        assert_eq!(commit(), json!({ "type": "input_audio_buffer.commit" }));
    }

    #[test]
    fn the_events_used_are_read_and_the_rest_left() {
        let audio = parse(r#"{"type":"response.output_audio.delta","response_id":"resp_1","item_id":"item_1","output_index":0,"content_index":0,"delta":"AQD/fw=="}"#);
        assert_eq!(audio, Ok(ServerEvent::Audio { response_id: "resp_1".into(), item_id: "item_1".into(), pcm: vec![1, 0, 255, 127] }));
        assert_eq!(parse(r#"{"type":"response.created","response":{"id":"resp_1","status":"in_progress"}}"#), Ok(ServerEvent::ResponseCreated { response_id: "resp_1".into() }));
        assert_eq!(
            parse(r#"{"type":"response.done","response":{"id":"resp_1","status":"cancelled","status_details":{"reason":"turn_detected"}}}"#),
            Ok(ServerEvent::ResponseDone { response_id: "resp_1".into(), status: Status::Cancelled })
        );
        assert_eq!(parse(r#"{"type":"input_audio_buffer.speech_started","audio_start_ms":100,"item_id":"item_2"}"#), Ok(ServerEvent::SpeechStarted));
        assert_eq!(parse(r#"{"type":"rate_limits.updated","rate_limits":[]}"#), Ok(ServerEvent::Other));
        assert_eq!(parse(r#"{"type":"response.output_audio_transcript.delta","item_id":"item_1","delta":"Hi"}"#), Ok(ServerEvent::Transcript { item_id: "item_1".into(), text: "Hi".into() }));
    }

    #[test]
    fn an_answer_s_end_keeps_its_status() {
        for (text, status) in [
            ("completed", Status::Completed),
            ("cancelled", Status::Cancelled),
            ("incomplete", Status::Incomplete),
            ("failed", Status::Failed),
            ("in_progress", Status::Other),
        ] {
            let done = json!({ "type": "response.done", "response": { "id": "resp_1", "status": text } });
            assert_eq!(parse(&done.to_string()), Ok(ServerEvent::ResponseDone { response_id: "resp_1".into(), status }), "{text}");
        }
    }

    #[test]
    fn an_error_keeps_its_code_and_never_its_message() {
        let error = r#"{"type":"error","error":{"type":"invalid_request_error","code":"invalid_api_key","message":"Incorrect API key provided: sk-abc","param":null}}"#;
        assert_eq!(parse(error), Ok(ServerEvent::Error { code: Some("invalid_api_key".into()) }));
        let odd = r#"{"type":"error","error":{"code":"has spaces: and text"}}"#;
        assert_eq!(parse(odd), Ok(ServerEvent::Error { code: None }));
        // vLLM-Omni's refusal of an unusable endpoint puts the error as a string.
        assert_eq!(parse(r#"{"type":"error","error":"Realtime API is not available","code":"unsupported"}"#), Ok(ServerEvent::Error { code: None }));
    }

    #[test]
    fn error_code_enforces_empty_and_64_byte_boundaries() {
        let len64 = "a0_.-12345678901234567890123456789012345678901234567890123456789";
        let len65 = "a0_.-123456789012345678901234567890123456789012345678901234567890";
        assert_eq!(len64.len(), 64);
        assert_eq!(len65.len(), 65);
        assert_eq!(
            parse(&format!(r#"{{"type":"error","error":{{"code":"{len64}"}}}}"#)),
            Ok(ServerEvent::Error { code: Some(len64.into()) })
        );
        assert_eq!(
            parse(&format!(r#"{{"type":"error","error":{{"code":"{len65}"}}}}"#)),
            Ok(ServerEvent::Error { code: None })
        );
        assert_eq!(parse(r#"{"type":"error","error":{"code":""}}"#), Ok(ServerEvent::Error { code: None }));
    }

    #[test]
    fn session_update_and_image_include_protocol_fields() {
        let update = session_update(&SessionSettings { instructions: "Be brief.".into(), voice: None, turns: Turns::server_vad() });
        assert_eq!(update["session"]["instructions"], "Be brief.");
        let td = &update["session"]["audio"]["input"]["turn_detection"];
        assert_eq!(td["threshold"], 0.5);
        assert_eq!(td["prefix_padding_ms"], 300);
        let picture = image("img_1", &[0xff, 0xd8]);
        assert_eq!(picture["item"]["type"], "message");
    }

    #[test]
    fn broken_events_are_refused_by_kind() {
        assert_eq!(parse("not json"), Err(ParseError::NotJson));
        assert_eq!(parse(r#"{"no":"type"}"#), Err(ParseError::NoType));
        assert_eq!(parse(r#"{"type":"response.output_audio.delta"}"#), Err(ParseError::BadAudio));
        assert_eq!(parse(r#"{"type":"response.output_audio.delta","delta":42}"#), Err(ParseError::BadAudio));
        assert_eq!(parse(r#"{"type":"response.output_audio.delta","delta":"%%%"}"#), Err(ParseError::BadAudio));
        assert_eq!(parse(r#"{"type":"response.output_audio.delta","delta":"AQD/"}"#), Err(ParseError::BadAudio), "three bytes are not whole samples");
    }

    #[test]
    fn the_service_s_events_are_read_as_the_conversation_s() {
        let mut openai = OpenAi::new(settings(Turns::server_vad()), 1, None);
        assert_eq!(openai.turn_taking(), TurnTaking::Service);
        assert_eq!(OpenAi::new(settings(Turns::Manual), 1, None).turn_taking(), TurnTaking::App);
        assert!(openai.opened().is_empty(), "the service says session.created itself");
        let mut read = |text: &str| openai.read(text).unwrap();
        assert_eq!(read(r#"{"type":"session.created","session":{}}"#), vec![ProviderEvent::SessionOpened]);
        assert_eq!(read(r#"{"type":"session.updated","session":{}}"#), vec![ProviderEvent::SessionReady]);
        assert_eq!(read(r#"{"type":"input_audio_buffer.speech_started"}"#), vec![ProviderEvent::SpeechStarted, ProviderEvent::Interrupted]);
        assert_eq!(read(r#"{"type":"response.created","response":{"id":"resp_1"}}"#), vec![ProviderEvent::ResponseStarted { response_id: "resp_1".into() }]);
        assert_eq!(
            read(r#"{"type":"response.output_audio.delta","response_id":"resp_1","item_id":"item_1","delta":"AQD/fw=="}"#),
            vec![ProviderEvent::AudioDelta { response_id: "resp_1".into(), item_id: "item_1".into(), pcm: vec![1, 0, 255, 127] }]
        );
        assert_eq!(
            read(r#"{"type":"response.done","response":{"id":"resp_1","status":"cancelled"}}"#),
            vec![ProviderEvent::ResponseDone { response_id: "resp_1".into(), status: Status::Cancelled }]
        );
        assert_eq!(read(r#"{"type":"error","error":{"code":"invalid_value"}}"#), vec![ProviderEvent::Error { code: Some("invalid_value".into()) }]);
        assert!(read(r#"{"type":"input_audio_buffer.speech_stopped"}"#).is_empty());
        assert!(read("not json").is_empty(), "an event that cannot be read says nothing");
    }

    #[test]
    fn the_conversation_s_commands_are_written_as_the_service_s_events() {
        let mut openai = OpenAi::new(settings(Turns::Manual), 1, None);
        assert_eq!(openai.write(ProviderCommand::UpdateSession), vec![session_update(&settings(Turns::Manual))]);
        assert_eq!(openai.write(ProviderCommand::SendAudio(vec![1, 0])), vec![append_audio(&[1, 0])]);
        assert_eq!(openai.write(ProviderCommand::CancelResponse { response_id: "resp_1".into() }), vec![cancel_response()]);
        assert_eq!(openai.write(ProviderCommand::Truncate { item_id: "item_1".into(), played_ms: 240 }), vec![truncate("item_1", 240)]);
        assert_eq!(openai.write(ProviderCommand::EndTurn), vec![commit(), create_response("Be brief.")]);
    }

    #[test]
    fn only_the_newest_pictures_stay_in_the_conversation() {
        let mut openai = OpenAi::new(settings(Turns::server_vad()), 2, Some(ImageDetail::Low));
        let first = openai.write(ProviderCommand::SendImage(vec![0xff, 0xd8]));
        assert_eq!(first, vec![image_with_detail("img_1", &[0xff, 0xd8], Some(ImageDetail::Low))]);
        assert_eq!(first[0]["item"]["content"][0]["detail"], "low");
        assert_eq!(openai.write(ProviderCommand::SendImage(vec![0xff])).len(), 1);
        let third = openai.write(ProviderCommand::SendImage(vec![0xd8]));
        assert_eq!(third[0]["item"]["id"], "img_3");
        assert_eq!(third[1..], [delete_item("img_1")]);
        // At least one stays.
        let mut one = OpenAi::new(settings(Turns::server_vad()), 0, None);
        one.write(ProviderCommand::SendImage(vec![1]));
        assert_eq!(one.write(ProviderCommand::SendImage(vec![2]))[1..], [delete_item("img_1")]);
    }

    #[test]
    fn a_second_audio_item_in_one_response_is_observed_once_per_response() {
        use std::sync::{Arc, Mutex};

        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let mut openai = OpenAi::new(settings(Turns::server_vad()), 1, None)
            .with_observer(Box::new(move |observation| sink.lock().unwrap().push(observation)));
        let audio = |response: &str, item: &str, delta: &str| {
            json!({ "type": "response.output_audio.delta", "response_id": response, "item_id": item, "delta": delta }).to_string()
        };

        openai.read(&json!({ "type": "response.created", "response": { "id": "r1" } }).to_string()).unwrap();
        openai.read(&audio("r1", "item_1", "AQACAA==")).unwrap();
        openai.read(&audio("r1", "item_1", "AQACAA==")).unwrap();
        openai.read(&audio("r1", "item_2", "")).unwrap();
        openai.read(&json!({ "type": "response.done", "response": { "id": "r0", "status": "completed" } }).to_string()).unwrap();
        assert!(seen.lock().unwrap().is_empty(), "same item, empty delta or another response's done does not report or reset");

        openai.read(&audio("r1", "item_2", "AQACAA==")).unwrap();
        openai.read(&audio("r1", "item_2", "AQACAA==")).unwrap();
        openai.read(&audio("r1", "item_3", "AQACAA==")).unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![Observation::MultipleAudioItems], "reported once per response");

        openai.read(&json!({ "type": "response.done", "response": { "id": "r1", "status": "completed" } }).to_string()).unwrap();
        openai.read(&audio("r1", "item_4", "AQACAA==")).unwrap();
        openai.read(&audio("r1", "item_5", "AQACAA==")).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2, "response.done clears the previous response state");

        openai.read(&audio("r2", "item_6", "AQACAA==")).unwrap();
        openai.read(&audio("r3", "item_7", "AQACAA==")).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2, "separate responses with one item each are not reported");

        openai.read(&audio("r3", "item_8", "AQACAA==")).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 3, "a response started directly with audio reports its second item");
    }

    proptest! {
        #[test]
        fn no_text_makes_the_reading_panic(text in ".{0,200}") {
            let _ = parse(&text);
        }

        #[test]
        fn any_audio_comes_back_as_it_was_sent(samples in proptest::collection::vec(any::<i16>(), 0..512)) {
            let pcm: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            let sent = append_audio(&pcm);
            let delta = json!({ "type": "response.output_audio.delta", "response_id": "r", "item_id": "i", "delta": sent["audio"] });
            prop_assert_eq!(parse(&delta.to_string()), Ok(ServerEvent::Audio { response_id: "r".into(), item_id: "i".into(), pcm }));
        }
    }
}
