//! Talk AI and proxy conversation requests decoded at the IPC boundary (#1476).
//!
//! Each type extracts the request's fields at the boundary without reordering the handlers'
//! session-state checks (`TalkDisabled`, `TalkAlreadyRunning`, `TalkNotReady`) ahead of
//! field-level consent and indicator checks.

use super::FromRequest;
use serde_json::Value;

/// A request targeting an open Talk AI or proxy session (`{"session_id": u64}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkSessionId(pub Option<u64>);

impl FromRequest for TalkSessionId {
    fn from_request(data: &Value) -> Self {
        Self(data["session_id"].as_u64())
    }
}

/// `/set/enable/talk_ai`: provider, destination, explicit audio consent, optional answer-routing
/// consent, and indicator visibility.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TalkAiStartRequest {
    pub provider: Value,
    pub destination: Value,
    pub consent_audio: bool,
    pub has_answers: bool,
    pub answers_is_object: bool,
    pub reviewed_microphone: bool,
    pub indicator_visible: bool,
    pub raw: Value,
}

impl FromRequest for TalkAiStartRequest {
    fn from_request(data: &Value) -> Self {
        let answers = data["consent"].get("answers");
        Self {
            provider: data["provider"].clone(),
            destination: data["destination"].clone(),
            consent_audio: data["consent"]["audio"].as_bool() == Some(true),
            has_answers: answers.is_some(),
            answers_is_object: answers.is_some_and(Value::is_object),
            reviewed_microphone: answers.and_then(|v| v.get("microphone")).is_some(),
            indicator_visible: data["indicator_visible"] == true,
            raw: data.clone(),
        }
    }
}

/// The output device chosen on `/set/enable/talk_ai_audio`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TalkAudioOutput {
    Default,
    Device(String),
    Invalid,
}

/// `/set/enable/talk_ai_audio`: session id, indicator visibility, and optional output selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiAudioStartRequest {
    pub session_id: Option<u64>,
    pub indicator_visible: bool,
    pub has_output_fields: bool,
    pub output: TalkAudioOutput,
    pub share_output: bool,
}

impl FromRequest for TalkAiAudioStartRequest {
    fn from_request(data: &Value) -> Self {
        let output = match &data["output"] {
            Value::Null => TalkAudioOutput::Default,
            Value::String(device) if device.len() <= 1024 && !device.chars().any(char::is_control) => {
                TalkAudioOutput::Device(device.clone())
            }
            _ => TalkAudioOutput::Invalid,
        };
        Self {
            session_id: data["session_id"].as_u64(),
            indicator_visible: data["indicator_visible"] == true,
            has_output_fields: data.get("output").is_some() || data.get("share_output").is_some(),
            output,
            share_output: data["share_output"] == true,
        }
    }
}

/// Optional review grant on `/set/enable/talk_ai_screen`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TalkScreenReviewGrant {
    pub model: Value,
    pub node: Value,
    pub protocol: Value,
    pub version: Value,
    pub silent: Option<bool>,
}

/// `/set/enable/talk_ai_screen`: session id, screen consent, destination, indicator visibility,
/// screen source (`window`, `vr`, or `monitor`), and optional review grant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TalkAiScreenStartRequest {
    pub session_id: Option<u64>,
    pub consent_screen: bool,
    pub destination: Value,
    pub indicator_visible: bool,
    pub source: Option<&'static str>,
    pub review: Option<TalkScreenReviewGrant>,
}

impl FromRequest for TalkAiScreenStartRequest {
    fn from_request(data: &Value) -> Self {
        let source = match data["source"].as_str() {
            Some("window") => Some("window"),
            Some("vr") => Some("vr"),
            Some("monitor") => Some("monitor"),
            _ => None,
        };
        let review = data.get("review").map(|grant| TalkScreenReviewGrant {
            model: grant["model"].clone(),
            node: grant["node"].clone(),
            protocol: grant["protocol"].clone(),
            version: grant["version"].clone(),
            silent: grant["silent"].as_bool(),
        });
        Self {
            session_id: data["session_id"].as_u64(),
            consent_screen: data["consent"]["screen"] == true,
            destination: data["destination"].clone(),
            indicator_visible: data["indicator_visible"] == true,
            source,
            review,
        }
    }
}

/// `/set/enable/talk_ai_proxy`: backend, destination, proxy consent, virtual mic acknowledgement,
/// and indicator visibility.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TalkAiProxyStartRequest {
    pub backend: Value,
    pub destination: Value,
    pub consent_proxy: bool,
    pub virtual_mic_ack: bool,
    pub indicator_visible: bool,
}

impl FromRequest for TalkAiProxyStartRequest {
    fn from_request(data: &Value) -> Self {
        Self {
            backend: data["backend"].clone(),
            destination: data["destination"].clone(),
            consent_proxy: data["consent"]["proxy"] == true,
            virtual_mic_ack: data["virtual_mic_ack"] == true,
            indicator_visible: data["indicator_visible"] == true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn session_id_reads_only_unsigned_integers() {
        assert_eq!(TalkSessionId::from_request(&json!({"session_id": 42})), TalkSessionId(Some(42)));
        for bad in [json!(null), json!({}), json!({"session_id": -1}), json!({"session_id": "42"})] {
            assert_eq!(TalkSessionId::from_request(&bad), TalkSessionId(None), "{bad}");
        }
    }

    #[test]
    fn talk_ai_start_extracts_consent_answers_and_indicator() {
        let req = TalkAiStartRequest::from_request(&json!({
            "provider": "gemini",
            "destination": "wss://example.com",
            "consent": { "audio": true, "answers": { "microphone": ["a", "b"] } },
            "indicator_visible": true
        }));
        assert_eq!(req.provider, json!("gemini"));
        assert_eq!(req.destination, json!("wss://example.com"));
        assert!(req.consent_audio);
        assert!(req.has_answers);
        assert!(req.answers_is_object);
        assert!(req.reviewed_microphone);
        assert!(req.indicator_visible);

        let missing = TalkAiStartRequest::from_request(&json!({}));
        assert!(!missing.consent_audio);
        assert!(!missing.has_answers);
        assert!(!missing.indicator_visible);
    }

    #[test]
    fn talk_ai_audio_start_classifies_output_devices_and_control_chars() {
        let default = TalkAiAudioStartRequest::from_request(&json!({
            "session_id": 7,
            "indicator_visible": true
        }));
        assert_eq!(default.session_id, Some(7));
        assert!(default.indicator_visible);
        assert!(!default.has_output_fields);
        assert_eq!(default.output, TalkAudioOutput::Default);

        let named = TalkAiAudioStartRequest::from_request(&json!({
            "session_id": 7,
            "indicator_visible": true,
            "output": "Headphones",
            "share_output": true
        }));
        assert!(named.has_output_fields);
        assert_eq!(named.output, TalkAudioOutput::Device("Headphones".into()));
        assert!(named.share_output);

        for bad in [json!({"output": 123}), json!({"output": "bad\nname"}), json!({"output": "a".repeat(1025)})] {
            assert_eq!(TalkAiAudioStartRequest::from_request(&bad).output, TalkAudioOutput::Invalid, "{bad}");
        }
    }

    #[test]
    fn talk_ai_screen_and_proxy_start_extract_expected_fields() {
        let screen = TalkAiScreenStartRequest::from_request(&json!({
            "session_id": 3,
            "consent": { "screen": true },
            "destination": "wss://example.com",
            "indicator_visible": true,
            "source": "window",
            "review": { "model": "m", "node": "talk.screen", "protocol": "p", "version": "1", "silent": false }
        }));
        assert_eq!(screen.session_id, Some(3));
        assert!(screen.consent_screen);
        assert_eq!(screen.source, Some("window"));
        assert_eq!(screen.review.as_ref().and_then(|r| r.silent), Some(false));
        assert_eq!(TalkAiScreenStartRequest::from_request(&json!({"source": "other"})).source, None);

        let proxy = TalkAiProxyStartRequest::from_request(&json!({
            "backend": "openai",
            "destination": "https://api.openai.com/v1",
            "consent": { "proxy": true },
            "virtual_mic_ack": true,
            "indicator_visible": true
        }));
        assert_eq!(proxy.backend, json!("openai"));
        assert!(proxy.consent_proxy);
        assert!(proxy.virtual_mic_ack);
        assert!(proxy.indicator_visible);
    }
}
