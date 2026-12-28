//! Talk AI and proxy conversation requests decoded at the IPC boundary (#1476).
//!
//! Each type extracts the request's fields at the boundary without reordering the handlers'
//! session-state checks (`TalkDisabled`, `TalkAlreadyRunning`, `TalkNotReady`) ahead of
//! field-level consent and indicator checks.

use super::FromRequest;
use crate::config::talk_ai as talk_ai_rules;
use crate::controller::talk_ai::chatgpt_plan::MAX_TURN_CHARS;
use crate::controller::talk_ai::proxy::NOTICE_VERSION as PROXY_NOTICE_VERSION;
use serde_json::Value;
use std::fmt;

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

/// `/set/data/talk_ai_provider`: one of the supported Talk AI providers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiProviderInput(pub &'static str);

impl FromRequest for Option<TalkAiProviderInput> {
    fn from_request(data: &Value) -> Self {
        match data.as_str()? {
            "openai" => Some(TalkAiProviderInput("openai")),
            "vllm_omni" => Some(TalkAiProviderInput("vllm_omni")),
            "gemini" => Some(TalkAiProviderInput("gemini")),
            "chatgpt_plan" => Some(TalkAiProviderInput("chatgpt_plan")),
            _ => None,
        }
    }
}

/// `/set/data/talk_ai_gemini_model` and `/set/data/talk_ai_chatgpt_plan_model`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiModelInput(pub String);

impl FromRequest for Option<TalkAiModelInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|model| talk_ai_rules::valid_model(model))
            .map(|model| TalkAiModelInput(model.to_owned()))
    }
}

/// `/set/data/talk_ai_voice`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiVoiceInput(pub String);

impl FromRequest for Option<TalkAiVoiceInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|voice| talk_ai_rules::valid_voice(voice))
            .map(|voice| TalkAiVoiceInput(voice.to_owned()))
    }
}

/// `/set/data/talk_ai_instructions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiInstructionsInput(pub String);

impl FromRequest for Option<TalkAiInstructionsInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|text| talk_ai_rules::valid_instructions(text))
            .map(|text| TalkAiInstructionsInput(text.to_owned()))
    }
}

/// `/set/data/talk_ai_local_url`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiLocalUrlInput(pub String);

impl FromRequest for Option<TalkAiLocalUrlInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|url| talk_ai_rules::valid_local_url(url))
            .map(|url| TalkAiLocalUrlInput(url.to_owned()))
    }
}

/// `/set/data/talk_ai_auth_key` and `/set/data/talk_ai_gemini_auth_key`: `null` clears the saved
/// key; a trimmed non-empty printable ASCII string up to 4096 bytes sets it. Never prints the
/// secret in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum TalkAiKeyInput {
    Clear,
    Set(String),
}

impl fmt::Debug for TalkAiKeyInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clear => f.write_str("Clear"),
            Self::Set(_) => f.debug_tuple("Set").field(&"<redacted>").finish(),
        }
    }
}

impl FromRequest for Option<TalkAiKeyInput> {
    fn from_request(data: &Value) -> Self {
        if data.is_null() {
            return Some(TalkAiKeyInput::Clear);
        }
        let key = data.as_str()?.trim();
        (!key.is_empty() && key.len() <= 4096 && key.bytes().all(|byte| byte.is_ascii_graphic()))
            .then(|| TalkAiKeyInput::Set(key.to_owned()))
    }
}

/// `/set/data/talk_ai_avatar_model`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiAvatarModelInput(pub String);

impl FromRequest for Option<TalkAiAvatarModelInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|path| talk_ai_rules::valid_avatar_model(path))
            .map(|path| TalkAiAvatarModelInput(path.to_owned()))
    }
}

/// `/set/data/talk_ai_avatar_corner`: `"bottom_right"` or `"bottom_left"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiAvatarCornerInput(pub &'static str);

impl FromRequest for Option<TalkAiAvatarCornerInput> {
    fn from_request(data: &Value) -> Self {
        match data.as_str()? {
            "bottom_right" => Some(TalkAiAvatarCornerInput("bottom_right")),
            "bottom_left" => Some(TalkAiAvatarCornerInput("bottom_left")),
            _ => None,
        }
    }
}

/// `/set/data/talk_ai_avatar_size`: strict integer in `20..=80`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiAvatarSizeInput(pub i64);

impl FromRequest for Option<TalkAiAvatarSizeInput> {
    fn from_request(data: &Value) -> Self {
        data.as_i64().filter(|size| (20..=80).contains(size)).map(TalkAiAvatarSizeInput)
    }
}

/// `/set/data/talk_ai_turn`: trimmed non-empty turn text (up to [`MAX_TURN_CHARS`], newlines
/// allowed, other control characters refused) and optional `session_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiTurnRequest {
    pub session_id: Option<u64>,
    pub text: String,
}

impl FromRequest for Option<TalkAiTurnRequest> {
    fn from_request(data: &Value) -> Self {
        let text = data["text"].as_str()?.trim();
        if text.is_empty()
            || text.chars().count() > MAX_TURN_CHARS
            || text.chars().any(|c| c.is_control() && c != '\n')
        {
            return None;
        }
        Some(TalkAiTurnRequest {
            session_id: data["session_id"].as_u64(),
            text: text.to_owned(),
        })
    }
}

/// `/set/data/talk_ai_proxy_instructions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiProxyInstructionsInput(pub String);

impl FromRequest for Option<TalkAiProxyInstructionsInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|note| talk_ai_rules::valid_proxy_note(note))
            .map(|note| TalkAiProxyInstructionsInput(note.to_owned()))
    }
}

/// `/set/data/talk_ai_proxy_backend`: `"openai"` or `"local"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiProxyBackendInput(pub &'static str);

impl FromRequest for Option<TalkAiProxyBackendInput> {
    fn from_request(data: &Value) -> Self {
        match data.as_str()? {
            "openai" => Some(TalkAiProxyBackendInput("openai")),
            "local" => Some(TalkAiProxyBackendInput("local")),
            _ => None,
        }
    }
}

/// `/set/data/talk_ai_proxy_model`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiProxyModelInput(pub String);

impl FromRequest for Option<TalkAiProxyModelInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|model| talk_ai_rules::valid_proxy_model(model))
            .map(|model| TalkAiProxyModelInput(model.to_owned()))
    }
}

/// `/set/data/talk_ai_proxy_local_url`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiProxyLocalUrlInput(pub String);

impl FromRequest for Option<TalkAiProxyLocalUrlInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|url| talk_ai_rules::valid_proxy_local_url(url))
            .map(|url| TalkAiProxyLocalUrlInput(url.to_owned()))
    }
}

/// `/set/data/talk_ai_proxy_notice_ack`: strict integer matching [`PROXY_NOTICE_VERSION`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiProxyNoticeAckInput(pub i64);

impl FromRequest for Option<TalkAiProxyNoticeAckInput> {
    fn from_request(data: &Value) -> Self {
        data.as_i64()
            .filter(|&version| version == PROXY_NOTICE_VERSION)
            .map(TalkAiProxyNoticeAckInput)
    }
}

/// `/set/data/talk_ai_screen_interval_ms`: strict integer in `250..=10_000`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiScreenIntervalMsInput(pub i64);

impl FromRequest for Option<TalkAiScreenIntervalMsInput> {
    fn from_request(data: &Value) -> Self {
        data.as_i64()
            .filter(|ms| (250..=10_000).contains(ms))
            .map(TalkAiScreenIntervalMsInput)
    }
}

/// `/set/data/talk_ai_screen_long_edge`: strict integer in `256..=2048`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiScreenLongEdgeInput(pub i64);

impl FromRequest for Option<TalkAiScreenLongEdgeInput> {
    fn from_request(data: &Value) -> Self {
        data.as_i64()
            .filter(|px| (256..=2048).contains(px))
            .map(TalkAiScreenLongEdgeInput)
    }
}

/// `/set/data/talk_ai_screen_detail`: `"auto"`, `"low"`, or `"high"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TalkAiScreenDetailInput(pub &'static str);

impl FromRequest for Option<TalkAiScreenDetailInput> {
    fn from_request(data: &Value) -> Self {
        match data.as_str()? {
            "auto" => Some(TalkAiScreenDetailInput("auto")),
            "low" => Some(TalkAiScreenDetailInput("low")),
            "high" => Some(TalkAiScreenDetailInput("high")),
            _ => None,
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

    #[test]
    fn talk_ai_settings_and_key_inputs_validate_at_boundary() {
        for p in ["openai", "vllm_omni", "gemini", "chatgpt_plan"] {
            assert_eq!(Option::<TalkAiProviderInput>::from_request(&json!(p)), Some(TalkAiProviderInput(p)));
        }
        assert_eq!(Option::<TalkAiProviderInput>::from_request(&json!("unknown")), None);
        assert_eq!(Option::<TalkAiProviderInput>::from_request(&json!(1)), None);

        assert_eq!(Option::<TalkAiModelInput>::from_request(&json!("models/gemini-2.5")), Some(TalkAiModelInput("models/gemini-2.5".into())));
        assert_eq!(Option::<TalkAiModelInput>::from_request(&json!("")), Some(TalkAiModelInput(String::new())));
        assert_eq!(Option::<TalkAiModelInput>::from_request(&json!("bad space")), None);

        assert_eq!(Option::<TalkAiVoiceInput>::from_request(&json!("Kore")), Some(TalkAiVoiceInput("Kore".into())));
        assert_eq!(Option::<TalkAiVoiceInput>::from_request(&json!("bad voice")), None);

        assert_eq!(Option::<TalkAiInstructionsInput>::from_request(&json!("line1\nline2")), Some(TalkAiInstructionsInput("line1\nline2".into())));
        assert_eq!(Option::<TalkAiInstructionsInput>::from_request(&json!("bad\rline")), None);

        assert_eq!(
            Option::<TalkAiLocalUrlInput>::from_request(&json!("ws://127.0.0.1:8000/v1/realtime")),
            Some(TalkAiLocalUrlInput("ws://127.0.0.1:8000/v1/realtime".into()))
        );
        assert_eq!(Option::<TalkAiLocalUrlInput>::from_request(&json!("wss://example.com/v1")), None);

        assert_eq!(Option::<TalkAiKeyInput>::from_request(&Value::Null), Some(TalkAiKeyInput::Clear));
        let set = Option::<TalkAiKeyInput>::from_request(&json!("  secret-key  ")).unwrap();
        assert_eq!(set, TalkAiKeyInput::Set("secret-key".into()));
        assert!(!format!("{set:?}").contains("secret-key"));
        for bad in [json!(""), json!("   "), json!("has space"), json!("a".repeat(4097)), json!(42)] {
            assert_eq!(Option::<TalkAiKeyInput>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn talk_ai_avatar_turn_proxy_and_screen_inputs_validate_at_boundary() {
        assert_eq!(Option::<TalkAiAvatarModelInput>::from_request(&json!("a.vrm")), Some(TalkAiAvatarModelInput("a.vrm".into())));
        assert_eq!(Option::<TalkAiAvatarModelInput>::from_request(&json!("a.glb")), None);
        assert_eq!(Option::<TalkAiAvatarCornerInput>::from_request(&json!("bottom_left")), Some(TalkAiAvatarCornerInput("bottom_left")));
        assert_eq!(Option::<TalkAiAvatarCornerInput>::from_request(&json!("top_left")), None);
        assert_eq!(Option::<TalkAiAvatarSizeInput>::from_request(&json!(20)), Some(TalkAiAvatarSizeInput(20)));
        assert_eq!(Option::<TalkAiAvatarSizeInput>::from_request(&json!(80)), Some(TalkAiAvatarSizeInput(80)));
        for bad in [json!(19), json!(81), json!(40.0), json!("40")] {
            assert_eq!(Option::<TalkAiAvatarSizeInput>::from_request(&bad), None, "{bad}");
        }

        let turn = Option::<TalkAiTurnRequest>::from_request(&json!({"session_id": 5, "text": "  hello\nworld  "})).unwrap();
        assert_eq!(turn, TalkAiTurnRequest { session_id: Some(5), text: "hello\nworld".into() });
        let no_sid = Option::<TalkAiTurnRequest>::from_request(&json!({"text": "hi"})).unwrap();
        assert_eq!(no_sid.session_id, None);
        for bad in [json!({}), json!({"text": "   "}), json!({"text": "a\x00b"}), json!({"text": "a".repeat(MAX_TURN_CHARS + 1)}), json!({"text": 1})] {
            assert_eq!(Option::<TalkAiTurnRequest>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<TalkAiProxyInstructionsInput>::from_request(&json!("be brief")), Some(TalkAiProxyInstructionsInput("be brief".into())));
        assert_eq!(Option::<TalkAiProxyBackendInput>::from_request(&json!("local")), Some(TalkAiProxyBackendInput("local")));
        assert_eq!(Option::<TalkAiProxyBackendInput>::from_request(&json!("other")), None);
        assert_eq!(Option::<TalkAiProxyModelInput>::from_request(&json!("qwen3:8b")), Some(TalkAiProxyModelInput("qwen3:8b".into())));
        assert_eq!(Option::<TalkAiProxyModelInput>::from_request(&json!("bad model")), None);
        assert_eq!(
            Option::<TalkAiProxyLocalUrlInput>::from_request(&json!("http://127.0.0.1:11434/v1")),
            Some(TalkAiProxyLocalUrlInput("http://127.0.0.1:11434/v1".into()))
        );
        assert_eq!(Option::<TalkAiProxyLocalUrlInput>::from_request(&json!("https://api.openai.com/v1")), None);
        assert_eq!(Option::<TalkAiProxyNoticeAckInput>::from_request(&json!(PROXY_NOTICE_VERSION)), Some(TalkAiProxyNoticeAckInput(PROXY_NOTICE_VERSION)));
        for bad in [json!(0), json!(PROXY_NOTICE_VERSION + 1), json!("1"), json!(true)] {
            assert_eq!(Option::<TalkAiProxyNoticeAckInput>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<TalkAiScreenIntervalMsInput>::from_request(&json!(250)), Some(TalkAiScreenIntervalMsInput(250)));
        assert_eq!(Option::<TalkAiScreenIntervalMsInput>::from_request(&json!(249)), None);
        assert_eq!(Option::<TalkAiScreenLongEdgeInput>::from_request(&json!(2048)), Some(TalkAiScreenLongEdgeInput(2048)));
        assert_eq!(Option::<TalkAiScreenLongEdgeInput>::from_request(&json!(255)), None);
        assert_eq!(Option::<TalkAiScreenDetailInput>::from_request(&json!("high")), Some(TalkAiScreenDetailInput("high")));
        assert_eq!(Option::<TalkAiScreenDetailInput>::from_request(&json!("ultra")), None);
    }
}
