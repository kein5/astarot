//! The first engine of proxy conversation (★3 (a), #1563): a text LLM behind an OpenAI-style
//! `POST {base}/chat/completions`, after the listening recognition. OpenAI with the talk AI's
//! key, or a server the user runs on their PC or LAN (Ollama, LM Studio, any OpenAI-compatible
//! one, ADR-018): the app runs no model. The engine is told the three tiers of
//! [`astarot_talk_ai::proxy::prompt`] and answers one JSON decision.
//!
//! Only the request's body carries what was heard, and nothing of it, of the answer or of the
//! key is logged or kept in an error: an error is a fixed code.

use astarot_talk_ai::proxy::{Cancel, EngineError, ProxyDecision, ProxyEngine, TurnContext, prompt};
use astarot_translation::http::{HttpError, Request, Timeouts, Transport};
use serde_json::{Value, json};
use std::time::Duration;

/// How long one turn may take. A turn not decided by then is an error, and three in a row stop
/// the session (★10 (a)).
const TIMEOUTS: Timeouts = Timeouts { connect: Duration::from_secs(5), read: Duration::from_secs(20), write: Duration::from_secs(5) };

pub(super) struct ChatEngine {
    /// The service's base, up to `/v1`.
    pub(super) base: String,
    pub(super) model: String,
    /// Sent only in `Authorization`; never logged.
    pub(super) key: Option<String>,
    pub(super) names: Vec<String>,
    pub(super) note: String,
    pub(super) transport: Transport,
}

impl ChatEngine {
    fn body(&self, context: &TurnContext) -> Value {
        let messages: Vec<Value> = prompt::messages(&self.names, &self.note, context)
            .into_iter()
            .map(|(role, content)| json!({ "role": role, "content": content }))
            .collect();
        json!({ "model": self.model, "messages": messages, "stream": false })
    }
}

fn engine_error(error: HttpError) -> EngineError {
    match error {
        HttpError::Cancelled => EngineError::Cancelled,
        HttpError::Timeout => EngineError::Timeout,
        _ => EngineError::Unreachable,
    }
}

impl ProxyEngine for ChatEngine {
    fn decide(&self, context: &TurnContext, cancel: &Cancel) -> Result<ProxyDecision, EngineError> {
        let url = format!("{}/chat/completions", self.base.trim_end_matches('/'));
        let body = self.body(context);
        let mut request = Request::post_json(&url, &body).cancellable(cancel);
        if let Some(key) = &self.key {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let answer = (self.transport)(&request, TIMEOUTS).map_err(engine_error)?;
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        if !answer.ok() {
            return Err(EngineError::Refused);
        }
        let content = answer.json().and_then(|json| json["choices"][0]["message"]["content"].as_str().map(str::to_owned));
        prompt::parse(&content.ok_or(EngineError::Invalid)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_talk_ai::proxy::{Cue, Line, Role, Silence};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    fn context() -> TurnContext {
        TurnContext {
            cue: Cue::Named,
            closing: false,
            turn: Line { role: Role::Heard, speaker: Some("A".into()), text: "Mio, are you there?".into(), ago_ms: 0 },
            history: Vec::new(),
        }
    }

    /// A service on a loopback port that answers one request with `status` and `body`, and gives
    /// back the request it read.
    fn service(status: u16, body: &'static str) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let (sent, seen) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let read = stream.read(&mut chunk).unwrap_or(0);
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request);
                if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if rest.len() >= length {
                        break;
                    }
                }
                if read == 0 {
                    break;
                }
            }
            sent.send(String::from_utf8_lossy(&request).into_owned()).unwrap();
            let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(answer.as_bytes()).unwrap();
        });
        (base, seen)
    }

    fn engine(base: String, key: Option<&str>) -> ChatEngine {
        ChatEngine {
            base,
            model: "qwen3:8b".into(),
            key: key.map(str::to_owned),
            names: vec!["Mio".into()],
            note: "Away for ten minutes.".into(),
            transport: astarot_translation::http::loopback_only(),
        }
    }

    #[test]
    fn a_turn_goes_as_three_messages_and_the_decision_comes_back() {
        let (base, seen) = service(200, r#"{"choices":[{"message":{"role":"assistant","content":"{\"action\":\"reply\",\"text\":\"Mio is away.\"}"}}]}"#);
        let decision = engine(base, Some("test-key")).decide(&context(), &Cancel::new());
        assert_eq!(decision, Ok(ProxyDecision::Reply { text: "Mio is away.".into() }));
        let request = seen.recv().unwrap();
        assert!(request.starts_with("POST /v1/chat/completions "), "{request}");
        assert!(request.contains("Authorization: Bearer test-key"));
        let body: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["model"], "qwen3:8b");
        let roles: Vec<_> = body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["system", "system", "user"]);
        assert!(body["messages"][2]["content"].as_str().unwrap().contains("Mio, are you there?"));
        assert!(!body["messages"][0]["content"].as_str().unwrap().contains("Mio, are you there?"));
    }

    #[test]
    fn a_local_server_needs_no_key() {
        let (base, seen) = service(200, r#"{"choices":[{"message":{"content":"{\"action\":\"silent\",\"reason\":\"not_addressed\"}"}}]}"#);
        assert_eq!(engine(base, None).decide(&context(), &Cancel::new()), Ok(ProxyDecision::Silent { reason: Silence::NotAddressed }));
        assert!(!seen.recv().unwrap().contains("Authorization"));
    }

    #[test]
    fn failures_are_fixed_codes() {
        let (base, _seen) = service(401, r#"{"error":{"message":"bad key sk-123"}}"#);
        assert_eq!(engine(base, Some("bad")).decide(&context(), &Cancel::new()), Err(EngineError::Refused));
        let (base, _seen) = service(200, r#"{"choices":[{"message":{"content":"Sure, I will tell them!"}}]}"#);
        assert_eq!(engine(base, None).decide(&context(), &Cancel::new()), Err(EngineError::Invalid));
        let (base, _seen) = service(200, r#"{"unexpected":true}"#);
        assert_eq!(engine(base, None).decide(&context(), &Cancel::new()), Err(EngineError::Invalid));
        // Nothing listens on a closed port; anything beyond this PC is refused in tests.
        let closed = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap();
        assert_eq!(engine(format!("http://{closed}/v1"), None).decide(&context(), &Cancel::new()), Err(EngineError::Unreachable));
        assert_eq!(engine("https://api.openai.com/v1".into(), Some("k")).decide(&context(), &Cancel::new()), Err(EngineError::Unreachable));
        let cancelled = Cancel::new();
        cancelled.cancel();
        let (base, _seen) = service(200, "{}");
        assert_eq!(engine(base, None).decide(&context(), &cancelled), Err(EngineError::Cancelled));
    }
}
