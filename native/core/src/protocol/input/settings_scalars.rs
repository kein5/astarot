//! Scalar settings, usage presets, and log-directory inputs decoded at the IPC boundary (#3001).

use super::{FromRequest, exactly};
use crate::config::schema::{
    CATALOG_LAYOUTS, SEND_MESSAGE_BUTTON_TYPES, UI_LANGUAGES, USAGE_ENVIRONMENT_IDS,
    is_valid_ocr_portal_restore_token, llm_instructions_valid, llm_temperature_valid,
    normalize_usage_presets,
};
use serde_json::{Number, Value, json};

/// `/set/data/path_logs`: `null` resets to the default log folder; a string names a custom folder
/// (filesystem checks still run in the handler).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LogDirectoryInput {
    Default,
    Custom(String),
}

impl FromRequest for Option<LogDirectoryInput> {
    fn from_request(data: &Value) -> Self {
        match data {
            Value::Null => Some(LogDirectoryInput::Default),
            Value::String(path) => Some(LogDirectoryInput::Custom(path.clone())),
            _ => None,
        }
    }
}

/// `/set/data/message_box_ratio`: any JSON number, preserving integer vs decimal representation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JsonNumberInput(pub Number);

impl FromRequest for Option<JsonNumberInput> {
    fn from_request(data: &Value) -> Self {
        data.as_number().cloned().map(JsonNumberInput)
    }
}

/// `/set/data/font_family`: any JSON string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StrictString(pub String);

impl FromRequest for Option<StrictString> {
    fn from_request(data: &Value) -> Self {
        data.as_str().map(|s| StrictString(s.to_owned()))
    }
}

/// `/set/data/send_message_button_type`: one of [`SEND_MESSAGE_BUTTON_TYPES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SendMessageButtonTypeInput(pub &'static str);

impl FromRequest for Option<SendMessageButtonTypeInput> {
    fn from_request(data: &Value) -> Self {
        let raw = data.as_str()?;
        SEND_MESSAGE_BUTTON_TYPES
            .iter()
            .copied()
            .find(|&kind| kind == raw)
            .map(SendMessageButtonTypeInput)
    }
}

/// `/set/data/ui_language`: one of [`UI_LANGUAGES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiLanguageInput(pub &'static str);

impl FromRequest for Option<UiLanguageInput> {
    fn from_request(data: &Value) -> Self {
        let raw = data.as_str()?;
        UI_LANGUAGES.iter().copied().find(|&lang| lang == raw).map(UiLanguageInput)
    }
}

/// `/set/data/usage_environment`: one of [`USAGE_ENVIRONMENT_IDS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UsageEnvironmentInput(pub &'static str);

impl FromRequest for Option<UsageEnvironmentInput> {
    fn from_request(data: &Value) -> Self {
        let raw = data.as_str()?;
        USAGE_ENVIRONMENT_IDS
            .iter()
            .copied()
            .find(|&env| env == raw)
            .map(UsageEnvironmentInput)
    }
}

/// `/set/data/catalog_layout`: one of [`CATALOG_LAYOUTS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CatalogLayoutInput(pub &'static str);

impl FromRequest for Option<CatalogLayoutInput> {
    fn from_request(data: &Value) -> Self {
        let raw = data.as_str()?;
        CATALOG_LAYOUTS
            .iter()
            .copied()
            .find(|&layout| layout == raw)
            .map(CatalogLayoutInput)
    }
}

/// `/set/data/llm_translation_temperature`: empty or decimal in `0..=2` with at most 2 places.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LlmTemperatureInput(pub String);

impl FromRequest for Option<LlmTemperatureInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|text| llm_temperature_valid(text))
            .map(|text| LlmTemperatureInput(text.to_owned()))
    }
}

/// `/set/data/llm_translation_instructions`: one line up to `LLM_INSTRUCTIONS_MAX_CHARS`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LlmInstructionsInput(pub String);

impl FromRequest for Option<LlmInstructionsInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|text| llm_instructions_valid(text))
            .map(|text| LlmInstructionsInput(text.to_owned()))
    }
}

/// `/set/data/ocr_portal_restore_token`: printable non-control string up to 512 characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OcrPortalRestoreTokenInput(pub String);

impl FromRequest for Option<OcrPortalRestoreTokenInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|token| is_valid_ocr_portal_restore_token(token))
            .map(|token| OcrPortalRestoreTokenInput(token.to_owned()))
    }
}

/// `/set/data/ocr_poll_interval_ms`: strict integer in `100..=5000`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OcrPollIntervalMsInput(pub i64);

impl FromRequest for Option<OcrPollIntervalMsInput> {
    fn from_request(data: &Value) -> Self {
        data.as_i64()
            .filter(|ms| (100..=5000).contains(ms))
            .map(OcrPollIntervalMsInput)
    }
}

/// `/set/data/ocr_min_confidence`: finite JSON number in `0.1..=0.99`, preserving number form.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OcrMinConfidenceInput(pub Number);

impl FromRequest for Option<OcrMinConfidenceInput> {
    fn from_request(data: &Value) -> Self {
        let number = data.as_number()?;
        let value = number.as_f64()?;
        (value.is_finite() && (0.1..=0.99).contains(&value)).then(|| OcrMinConfidenceInput(number.clone()))
    }
}

/// `/set/data/ocr_bubble_min_text_length`: strict integer in `1..=50`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OcrBubbleMinTextLengthInput(pub i64);

impl FromRequest for Option<OcrBubbleMinTextLengthInput> {
    fn from_request(data: &Value) -> Self {
        data.as_i64()
            .filter(|len| (1..=50).contains(len))
            .map(OcrBubbleMinTextLengthInput)
    }
}

/// A validated list of usage preset ids, normalized to canonical order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UsagePresetsInput(pub Vec<&'static str>);

impl UsagePresetsInput {
    pub(crate) fn to_value(&self) -> Value {
        json!(self.0)
    }
}

impl FromRequest for Option<UsagePresetsInput> {
    fn from_request(data: &Value) -> Self {
        let items = data.as_array()?;
        let mut ids = Vec::with_capacity(items.len());
        for item in items {
            ids.push(item.as_str()?);
        }
        normalize_usage_presets(&ids).map(UsagePresetsInput)
    }
}

/// `/set/data/usage_presets` (AR-07 in `docs/spec/atomicity.md`): either a direct preset list or
/// `{"value": ..., "expected": ...}` stored only while the saved list equals `expected`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UsagePresetsWrite {
    Any(Option<UsagePresetsInput>),
    Expecting {
        value: Option<UsagePresetsInput>,
        expected: Option<Vec<String>>,
    },
}

impl FromRequest for UsagePresetsWrite {
    fn from_request(data: &Value) -> Self {
        match exactly(data, &["value", "expected"]) {
            Some(object) => {
                let expected = object["expected"].as_array().and_then(|items| {
                    items
                        .iter()
                        .map(|item| item.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()
                });
                UsagePresetsWrite::Expecting {
                    value: Option::<UsagePresetsInput>::from_request(&object["value"]),
                    expected,
                }
            }
            None => UsagePresetsWrite::Any(Option::<UsagePresetsInput>::from_request(data)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::input::StrictBool;
    use serde_json::json;

    #[test]
    fn strict_bool_and_log_directory_decode_strictly() {
        assert_eq!(Option::<StrictBool>::from_request(&json!(true)), Some(StrictBool(true)));
        assert_eq!(Option::<StrictBool>::from_request(&json!(false)), Some(StrictBool(false)));
        for bad in [json!(1), json!("true"), json!(null), json!([])] {
            assert_eq!(Option::<StrictBool>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<LogDirectoryInput>::from_request(&Value::Null), Some(LogDirectoryInput::Default));
        assert_eq!(
            Option::<LogDirectoryInput>::from_request(&json!("/tmp/logs")),
            Some(LogDirectoryInput::Custom("/tmp/logs".into()))
        );
        for bad in [json!(123), json!(true), json!({})] {
            assert_eq!(Option::<LogDirectoryInput>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn appearance_and_llm_scalar_inputs_validate_at_boundary() {
        assert_eq!(Option::<JsonNumberInput>::from_request(&json!(10)).unwrap().0.to_string(), "10");
        assert_eq!(Option::<JsonNumberInput>::from_request(&json!(10.5)).unwrap().0.to_string(), "10.5");
        for bad in [json!("10"), json!(true), json!(null)] {
            assert_eq!(Option::<JsonNumberInput>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<StrictString>::from_request(&json!("Noto Sans")), Some(StrictString("Noto Sans".into())));
        assert_eq!(Option::<StrictString>::from_request(&json!(123)), None);

        assert_eq!(
            Option::<SendMessageButtonTypeInput>::from_request(&json!("show_and_disable_enter_key")),
            Some(SendMessageButtonTypeInput("show_and_disable_enter_key"))
        );
        assert_eq!(Option::<SendMessageButtonTypeInput>::from_request(&json!("other")), None);

        assert_eq!(Option::<UiLanguageInput>::from_request(&json!("ja")), Some(UiLanguageInput("ja")));
        assert_eq!(Option::<UiLanguageInput>::from_request(&json!("fr")), None);

        assert_eq!(Option::<UsageEnvironmentInput>::from_request(&json!("vr")), Some(UsageEnvironmentInput("vr")));
        assert_eq!(Option::<UsageEnvironmentInput>::from_request(&json!("headset")), None);

        assert_eq!(Option::<CatalogLayoutInput>::from_request(&json!("list")), Some(CatalogLayoutInput("list")));
        assert_eq!(Option::<CatalogLayoutInput>::from_request(&json!("table")), None);

        assert_eq!(Option::<LlmTemperatureInput>::from_request(&json!("")), Some(LlmTemperatureInput(String::new())));
        assert_eq!(Option::<LlmTemperatureInput>::from_request(&json!("0.75")), Some(LlmTemperatureInput("0.75".into())));
        for bad in [json!("2.1"), json!("0.123"), json!(0.5), json!(null)] {
            assert_eq!(Option::<LlmTemperatureInput>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<LlmInstructionsInput>::from_request(&json!("Be polite.")), Some(LlmInstructionsInput("Be polite.".into())));
        assert_eq!(Option::<LlmInstructionsInput>::from_request(&json!("bad\nline")), None);
    }

    #[test]
    fn ocr_scalar_inputs_validate_ranges_and_types() {
        assert_eq!(
            Option::<OcrPortalRestoreTokenInput>::from_request(&json!("tok-123")),
            Some(OcrPortalRestoreTokenInput("tok-123".into()))
        );
        for bad in [json!("a".repeat(513)), json!("bad\ntok"), json!("bad\x7ftok"), json!(1)] {
            assert_eq!(Option::<OcrPortalRestoreTokenInput>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<OcrPollIntervalMsInput>::from_request(&json!(100)), Some(OcrPollIntervalMsInput(100)));
        assert_eq!(Option::<OcrPollIntervalMsInput>::from_request(&json!(5000)), Some(OcrPollIntervalMsInput(5000)));
        for bad in [json!(99), json!(5001), json!(500.0), json!("500")] {
            assert_eq!(Option::<OcrPollIntervalMsInput>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<OcrMinConfidenceInput>::from_request(&json!(0.85)).unwrap().0.to_string(), "0.85");
        for bad in [json!(0.09), json!(1.0), json!(1), json!("0.5"), json!(true)] {
            assert_eq!(Option::<OcrMinConfidenceInput>::from_request(&bad), None, "{bad}");
        }

        assert_eq!(Option::<OcrBubbleMinTextLengthInput>::from_request(&json!(1)), Some(OcrBubbleMinTextLengthInput(1)));
        assert_eq!(Option::<OcrBubbleMinTextLengthInput>::from_request(&json!(50)), Some(OcrBubbleMinTextLengthInput(50)));
        for bad in [json!(0), json!(51), json!(2.0), json!("2")] {
            assert_eq!(Option::<OcrBubbleMinTextLengthInput>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn usage_presets_write_normalizes_lists_and_preserves_expected_envelope() {
        assert_eq!(
            UsagePresetsWrite::from_request(&json!(["accessibility", "voice_changer", "nonverbal", "nonverbal", "future"])),
            UsagePresetsWrite::Any(Some(UsagePresetsInput(vec!["nonverbal", "voice_changer", "accessibility"])))
        );
        assert_eq!(
            UsagePresetsWrite::from_request(&json!(["translation", "all"])),
            UsagePresetsWrite::Any(Some(UsagePresetsInput(vec!["all"])))
        );
        for bad in [json!([]), json!(["basic"]), json!("translation"), json!([1]), json!({"value": ["all"]}), json!({"value": ["all"], "expected": ["translation"], "extra": 1})] {
            assert_eq!(UsagePresetsWrite::from_request(&bad), UsagePresetsWrite::Any(None), "{bad}");
        }

        assert_eq!(
            UsagePresetsWrite::from_request(&json!({"value": ["all"], "expected": ["translation"]})),
            UsagePresetsWrite::Expecting {
                value: Some(UsagePresetsInput(vec!["all"])),
                expected: Some(vec!["translation".into()]),
            }
        );
        assert_eq!(
            UsagePresetsWrite::from_request(&json!({"value": [], "expected": ["translation"]})),
            UsagePresetsWrite::Expecting {
                value: None,
                expected: Some(vec!["translation".into()]),
            }
        );
        assert_eq!(
            UsagePresetsWrite::from_request(&json!({"value": ["all"], "expected": 123})),
            UsagePresetsWrite::Expecting {
                value: Some(UsagePresetsInput(vec!["all"])),
                expected: None,
            }
        );
    }
}
