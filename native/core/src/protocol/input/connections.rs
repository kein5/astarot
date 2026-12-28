//! Connection, credential-pair, TLS, and device-query requests decoded at the IPC boundary (#1476).
//!
//! Secrets are never printed in `Debug` output.

use super::{FromRequest, exactly};
use crate::controller::credentials::parse_speech_remote_key_value;
use crate::net_policy::validate_api_url;
use serde_json::Value;
use std::fmt;

/// `/set/data/websocket_tls`: `{"cert_file": str, "key_file": str}` with both paths trimmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WebSocketTlsFiles {
    pub cert_file: String,
    pub key_file: String,
}

impl FromRequest for Option<WebSocketTlsFiles> {
    fn from_request(data: &Value) -> Self {
        let pair = exactly(data, &["cert_file", "key_file"])?;
        let cert_file = pair["cert_file"].as_str()?.trim().to_owned();
        let key_file = pair["key_file"].as_str()?.trim().to_owned();
        Some(WebSocketTlsFiles { cert_file, key_file })
    }
}

/// Failure when decoding `{"url", "auth_key"}` for OpenAI-compatible or Custom Whisper endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyAndUrlError {
    InvalidShapeOrKey,
    InvalidUrl,
}

/// `/set/data/openai_compatible_auth_key_and_url` and `/set/data/custom_whisper_auth_key_and_url`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct KeyAndUrl {
    pub url: String,
    pub key: Option<String>,
}

impl fmt::Debug for KeyAndUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyAndUrl")
            .field("url", &self.url)
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl FromRequest for Result<KeyAndUrl, KeyAndUrlError> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["url", "auth_key"]).ok_or(KeyAndUrlError::InvalidShapeOrKey)?;
        let url = match &object["url"] {
            Value::String(text) => text.trim().to_owned(),
            _ => return Err(KeyAndUrlError::InvalidUrl),
        };
        if validate_api_url(&url, false).is_err() {
            return Err(KeyAndUrlError::InvalidUrl);
        }
        let key = match &object["auth_key"] {
            Value::Null => None,
            Value::String(text) => Some(text.trim().to_owned()).filter(|k| !k.is_empty()),
            _ => return Err(KeyAndUrlError::InvalidShapeOrKey),
        };
        Ok(KeyAndUrl { url, key })
    }
}

/// Failure when decoding a speech.cpp remote auth-key request (`tts_*_auth_key` or
/// `realtime_asr_auth_key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpeechRemoteAuthKeyError {
    InvalidShapeOrKey,
    NonStringUrl,
}

/// `/set/data/tts_japanese_auth_key`, `/set/data/tts_multilingual_auth_key`, and
/// `/set/data/realtime_asr_auth_key`: either a plain string/null key or paired `{"url", "auth_key"}`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SpeechRemoteAuthKey {
    KeyOnly(Option<String>),
    UrlAndKey { url: String, key: Option<String> },
}

impl fmt::Debug for SpeechRemoteAuthKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyOnly(key) => f.debug_tuple("KeyOnly").field(&key.as_ref().map(|_| "<redacted>")).finish(),
            Self::UrlAndKey { url, key } => f
                .debug_struct("UrlAndKey")
                .field("url", url)
                .field("key", &key.as_ref().map(|_| "<redacted>"))
                .finish(),
        }
    }
}

impl FromRequest for Result<SpeechRemoteAuthKey, SpeechRemoteAuthKeyError> {
    fn from_request(data: &Value) -> Self {
        if let Some(object) = data.as_object() {
            if object.len() != 2 || !object.contains_key("url") || !object.contains_key("auth_key") {
                return Err(SpeechRemoteAuthKeyError::InvalidShapeOrKey);
            }
            let Some(url) = object["url"].as_str() else {
                return Err(SpeechRemoteAuthKeyError::NonStringUrl);
            };
            let key = parse_speech_remote_key_value(&object["auth_key"])
                .map_err(|()| SpeechRemoteAuthKeyError::InvalidShapeOrKey)?;
            return Ok(SpeechRemoteAuthKey::UrlAndKey { url: url.to_owned(), key });
        }
        let key = parse_speech_remote_key_value(data).map_err(|()| SpeechRemoteAuthKeyError::InvalidShapeOrKey)?;
        Ok(SpeechRemoteAuthKey::KeyOnly(key))
    }
}

/// `/set/data/openai_compatible_url`, `/set/data/custom_whisper_url`, `/set/data/lmstudio_url`,
/// and `/set/data/ollama_url`: a trimmed string passing [`validate_api_url`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ApiUrlInput(pub String);

impl FromRequest for Option<ApiUrlInput> {
    fn from_request(data: &Value) -> Self {
        let url = data.as_str()?.trim();
        validate_api_url(url, false).ok()?;
        Some(ApiUrlInput(url.to_owned()))
    }
}

/// `/set/data/papago_client_id`: a trimmed non-empty string with no whitespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PapagoClientIdInput(pub String);

impl FromRequest for Option<PapagoClientIdInput> {
    fn from_request(data: &Value) -> Self {
        let id = data.as_str()?.trim();
        (!id.is_empty() && !id.chars().any(char::is_whitespace)).then(|| PapagoClientIdInput(id.to_owned()))
    }
}

/// `/get/data/voice_output_devices`: optional `{"talk_ai": true}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VoiceOutputDevicesQuery {
    pub talk_ai: bool,
}

impl FromRequest for VoiceOutputDevicesQuery {
    fn from_request(data: &Value) -> Self {
        Self { talk_ai: data["talk_ai"] == true }
    }
}

/// `/get/data/speech_server_devices`: optional `{"refresh": true}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpeechServerDevicesQuery {
    pub refresh: bool,
}

impl FromRequest for SpeechServerDevicesQuery {
    fn from_request(data: &Value) -> Self {
        Self { refresh: data.get("refresh").and_then(Value::as_bool).unwrap_or(false) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn websocket_tls_accepts_only_two_string_paths() {
        assert_eq!(
            Option::<WebSocketTlsFiles>::from_request(&json!({"cert_file": " /a.pem ", "key_file": " /b.key "})),
            Some(WebSocketTlsFiles { cert_file: "/a.pem".into(), key_file: "/b.key".into() })
        );
        for bad in [
            json!(null),
            json!({"cert_file": "/a.pem"}),
            json!({"cert_file": "/a.pem", "key_file": "/b.key", "extra": 1}),
            json!({"cert_file": 1, "key_file": "/b.key"}),
        ] {
            assert_eq!(Option::<WebSocketTlsFiles>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn key_and_url_preserves_error_precedence_and_redacts_debug() {
        let ok = Result::<KeyAndUrl, _>::from_request(&json!({"url": " https://example.com/v1 ", "auth_key": " secret "})).unwrap();
        assert_eq!(ok.url, "https://example.com/v1");
        assert_eq!(ok.key.as_deref(), Some("secret"));
        assert!(!format!("{ok:?}").contains("secret"));

        let no_key = Result::<KeyAndUrl, _>::from_request(&json!({"url": "https://example.com/v1", "auth_key": null})).unwrap();
        assert_eq!(no_key.key, None);

        assert_eq!(Result::<KeyAndUrl, _>::from_request(&json!({"url": "https://example.com/v1"})), Err(KeyAndUrlError::InvalidShapeOrKey));
        assert_eq!(Result::<KeyAndUrl, _>::from_request(&json!({"url": 123, "auth_key": "k"})), Err(KeyAndUrlError::InvalidUrl));
        assert_eq!(Result::<KeyAndUrl, _>::from_request(&json!({"url": "ftp://example.com", "auth_key": "k"})), Err(KeyAndUrlError::InvalidUrl));
        assert_eq!(Result::<KeyAndUrl, _>::from_request(&json!({"url": "https://example.com/v1", "auth_key": 1})), Err(KeyAndUrlError::InvalidShapeOrKey));
    }

    #[test]
    fn speech_remote_auth_key_handles_scalar_and_paired_forms() {
        let scalar = Result::<SpeechRemoteAuthKey, _>::from_request(&json!(" secret ")).unwrap();
        assert_eq!(scalar, SpeechRemoteAuthKey::KeyOnly(Some("secret".into())));
        assert!(!format!("{scalar:?}").contains("secret"));

        assert_eq!(Result::<SpeechRemoteAuthKey, _>::from_request(&Value::Null), Ok(SpeechRemoteAuthKey::KeyOnly(None)));
        assert_eq!(
            Result::<SpeechRemoteAuthKey, _>::from_request(&json!({"url": "http://127.0.0.1:8000", "auth_key": "tok"})),
            Ok(SpeechRemoteAuthKey::UrlAndKey { url: "http://127.0.0.1:8000".into(), key: Some("tok".into()) })
        );
        assert_eq!(
            Result::<SpeechRemoteAuthKey, _>::from_request(&json!({"url": 1, "auth_key": "tok"})),
            Err(SpeechRemoteAuthKeyError::NonStringUrl)
        );
        assert_eq!(
            Result::<SpeechRemoteAuthKey, _>::from_request(&json!({"url": "http://127.0.0.1:8000"})),
            Err(SpeechRemoteAuthKeyError::InvalidShapeOrKey)
        );
        assert_eq!(Result::<SpeechRemoteAuthKey, _>::from_request(&json!(42)), Err(SpeechRemoteAuthKeyError::InvalidShapeOrKey));
    }

    #[test]
    fn device_queries_default_to_false_for_missing_or_non_bool() {
        assert!(VoiceOutputDevicesQuery::from_request(&json!({"talk_ai": true})).talk_ai);
        assert!(!VoiceOutputDevicesQuery::from_request(&json!({})).talk_ai);
        assert!(!VoiceOutputDevicesQuery::from_request(&json!({"talk_ai": "true"})).talk_ai);

        assert!(SpeechServerDevicesQuery::from_request(&json!({"refresh": true})).refresh);
        assert!(!SpeechServerDevicesQuery::from_request(&Value::Null).refresh);
        assert!(!SpeechServerDevicesQuery::from_request(&json!({"refresh": 1})).refresh);
    }

    #[test]
    fn api_url_and_papago_client_id_validate_at_boundary() {
        assert_eq!(
            Option::<ApiUrlInput>::from_request(&json!("  https://api.example.com/v1  ")),
            Some(ApiUrlInput("https://api.example.com/v1".into()))
        );
        assert_eq!(
            Option::<ApiUrlInput>::from_request(&json!("http://127.0.0.1:1234/v1")),
            Some(ApiUrlInput("http://127.0.0.1:1234/v1".into()))
        );
        for bad in [json!(""), json!("   "), json!("ftp://example.com"), json!("http://example.com/v1"), json!(123), json!(null)] {
            assert_eq!(Option::<ApiUrlInput>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(
            Option::<PapagoClientIdInput>::from_request(&json!("  client-123  ")),
            Some(PapagoClientIdInput("client-123".into()))
        );
        for bad in [json!(""), json!("   "), json!("has space"), json!("tab\there"), json!(123), json!(null)] {
            assert_eq!(Option::<PapagoClientIdInput>::from_request(&bad), None, "{bad}");
        }
    }
}
