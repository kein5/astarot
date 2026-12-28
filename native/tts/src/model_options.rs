//! Bounded synthesis capabilities from speech.cpp's model information.

use serde::Serialize;
use serde_json::Value;

/// Optional generation controls. Sent only when set, and only after the
/// server's model information says it accepts them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SynthesisOptions {
    pub seed: Option<u64>,
    /// The values are the saved settings': one the model does not take stays dormant. An
    /// explicit request still reports a missing capability to its caller.
    pub saved: bool,
    pub codec_decoder: Option<String>,
    /// Blank means none.
    pub instructions: String,
    /// The voice described in words (Irodori-TTS v5's `voice_caption`, #1998). Blank means none.
    /// It describes the voice of `none` alone: speech.cpp refuses it with any other voice, so the
    /// settings leave it out while another voice is chosen ([`crate::VoiceSettings::options_for_role`]).
    pub voice_caption: String,
    /// A free tag put before the text, as `[calm, measured narration]` (Irodori-TTS v5, #1998):
    /// its words without the brackets. Blank means none.
    pub style_tag: String,
}

/// The largest integer a JavaScript number holds exactly (2^53 - 1).
pub const SAFE_SEED_MAX: u64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SeedRange {
    pub minimum: u64,
    pub maximum: u64,
}

/// Supported `max_seconds` range advertised by a synthesis model in `/v1/models`,
/// stored in milliseconds so [`ModelOptions`] keeps `Eq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaxSecondsRange {
    pub min_ms: u64,
    pub exclusive_min: bool,
    pub max_ms: u64,
}

impl MaxSecondsRange {
    /// Clamp `budget_ms` into the model's supported range, returning seconds when a valid
    /// value does not exceed `budget_ms`.
    pub fn clamp_seconds(self, budget_ms: u64) -> Option<f64> {
        let clamped = budget_ms.min(self.max_ms);
        let above_min = if self.exclusive_min { clamped > self.min_ms } else { clamped >= self.min_ms };
        above_min.then(|| clamped as f64 / 1000.0)
    }
}

/// One voice the synthesis model speaks with, as speech.cpp lists it in `speech.voices`: its
/// name (what `voice` takes), and its language, gender and description, empty when not given.
/// A voice file the server was started with (`--add-voice`) is one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Voice {
    pub name: String,
    pub language: String,
    pub gender: String,
    pub description: String,
}

/// What the one synthesis model on a server accepts besides text, and the voices it takes
/// (#1266: the voice is chosen from them). No voices: the server did not say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelOptions {
    pub model: String,
    pub seed: Option<SeedRange>,
    pub instructions: bool,
    /// The model takes a voice described in words (`voice_caption`, a string option).
    pub voice_caption: bool,
    #[serde(skip)]
    pub codec_decoders: Vec<String>,
    #[serde(skip)]
    pub max_seconds: Option<MaxSecondsRange>,
    /// The model reads tags written in the text (#1998). speech.cpp has no option for the tags
    /// themselves: Irodori-TTS v5 of 40 steps takes the scale of their guidance, `cfg_scale_tag`,
    /// and v5 Small MF (speech.cpp 0.16.0), which learned that guidance, takes no option of it, so
    /// it is known by its family ([`reads_tags`]). A model that does not, such as Irodori-TTS v4,
    /// reads a tag aloud.
    pub tags: bool,
    pub voices: Vec<Voice>,
}

/// The most voices read from one model.
const MAX_VOICES: usize = 128;

/// Whether the model information names Irodori-TTS v5, every file of which reads the tags written
/// in the text (speech.cpp's `irodori-tts-v5` and `irodori-tts-v5-mf`). The files distilled with
/// MeanFlow list none of the guidance's options, `cfg_scale_tag` among them, as 0.16.0 lists
/// v5 Small MF; v4 is `irodori-tts` too, of another version.
fn reads_tags(speech: &serde_json::Map<String, Value>) -> bool {
    let text = |key: &str| speech.get(key).and_then(Value::as_str);
    text("architecture") == Some("irodori-tts") && text("version") == Some("v5")
}

/// A short text of a voice: a string of at most `limit` characters without control characters.
fn voice_text(value: Option<&Value>, limit: usize) -> Option<String> {
    let text = value?.as_str()?;
    (text.chars().count() <= limit && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

/// The voices of a synthesis model: `speech.voices` when it lists them, else the names the
/// `voice` option allows (`choices`). A row that is not a voice is left out, and the list does
/// not fail the options: without it the voice is typed as before.
fn voices(speech: &serde_json::Map<String, Value>, options: &[Value]) -> Vec<Voice> {
    let named = |name: Option<String>| name.filter(|name| (1..=64).contains(&name.chars().count()));
    let mut result: Vec<Voice> = Vec::new();
    if let Some(rows) = speech.get("voices").and_then(Value::as_array) {
        for row in rows.iter().filter_map(Value::as_object) {
            let Some(name) = named(voice_text(row.get("name"), 64)) else { continue };
            let text = |key: &str| voice_text(row.get(key), 256).unwrap_or_default();
            result.push(Voice { name, language: text("language"), gender: text("gender"), description: text("description") });
        }
    } else if let Some(choices) = options.iter().filter_map(Value::as_object).find(|option| option.get("name").and_then(Value::as_str) == Some("voice"))
        .and_then(|option| option.get("choices")).and_then(Value::as_array)
    {
        for name in choices.iter().filter_map(|choice| named(voice_text(Some(choice), 64))) {
            result.push(Voice { name, language: String::new(), gender: String::new(), description: String::new() });
        }
    }
    let mut seen = std::collections::HashSet::new();
    result.retain(|voice| seen.insert(voice.name.clone()));
    result.truncate(MAX_VOICES);
    result
}

/// Keep the decimal digits until the bounds have been compared. Both may exceed i128.
fn bound(option: &serde_json::Map<String, Value>, key: &str, default: u64) -> Result<String, &'static str> {
    match option.get(key) {
        None => Ok(default.to_string()),
        Some(Value::Number(number)) => {
            let literal = number.as_str();
            let digits = literal.strip_prefix('-').unwrap_or(literal);
            if !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid_seed_range");
            }
            Ok(if literal == "-0" { "0" } else { literal }.to_owned())
        }
        Some(_) => Err("invalid_seed_range"),
    }
}

/// JSON integers have no leading zeros. Compare magnitudes by length, then by digits.
fn reversed(low: &str, high: &str) -> bool {
    match (low.starts_with('-'), high.starts_with('-')) {
        (false, false) => (low.len(), low) > (high.len(), high),
        (true, true) => (low.len(), low) < (high.len(), high),
        (_, negative_high) => negative_high,
    }
}

/// Parse an optional float `max_seconds` range from `/v1/models`.
/// Malformed bounds are ignored so an unexpected schema never blocks synthesis.
fn parse_max_seconds(option: &serde_json::Map<String, Value>) -> Option<MaxSecondsRange> {
    let (min_val, exclusive_min) = if let Some(v) = option.get("exclusive_minimum") {
        (v.as_f64()?, true)
    } else if let Some(v) = option.get("minimum") {
        (v.as_f64()?, false)
    } else {
        (0.0, true)
    };
    if !min_val.is_finite() || min_val < 0.0 {
        return None;
    }
    let max_val = match option.get("maximum") {
        Some(v) => v.as_f64()?,
        None => 600.0,
    };
    if !max_val.is_finite() || max_val <= 0.0 {
        return None;
    }
    let min_ms = (min_val * 1000.0).ceil() as u64;
    let max_ms = (max_val * 1000.0).floor() as u64;
    let valid = if exclusive_min { max_ms > min_ms } else { max_ms >= min_ms };
    valid.then_some(MaxSecondsRange { min_ms, exclusive_min, max_ms })
}

/// Read `/v1/models`. Exactly one synthesis model must be listed.
pub fn parse_options(document: &Value) -> Result<ModelOptions, &'static str> {
    let rows = document.as_object().and_then(|d| d.get("data")).and_then(Value::as_array).ok_or("invalid_catalog")?;
    if rows.len() > 32 {
        return Err("invalid_catalog");
    }
    let mut models = Vec::new();
    for row in rows {
        let row = row.as_object().ok_or("invalid_model")?;
        let speech = row.get("speech").and_then(Value::as_object).ok_or("invalid_model")?;
        if speech.get("task").and_then(Value::as_str) != Some("synthesis") {
            continue;
        }
        let id = row.get("id").and_then(Value::as_str).filter(|id| (1..=512).contains(&id.chars().count()));
        let options = speech.get("options").and_then(Value::as_array).filter(|options| options.len() <= 128);
        let (Some(id), Some(options)) = (id, options) else {
            return Err("invalid_options");
        };
        let mut result = ModelOptions { model: id.to_owned(), seed: None, instructions: false, voice_caption: false, codec_decoders: Vec::new(), max_seconds: None, tags: reads_tags(speech), voices: voices(speech, options) };
        let mut seen = std::collections::HashSet::new();
        for option in options {
            let option = option.as_object().ok_or("invalid_option")?;
            let name = option.get("name").and_then(Value::as_str).ok_or("invalid_option")?;
            if !seen.insert(name) {
                return Err("duplicate_option");
            }
            let kind = option.get("type").and_then(Value::as_str);
            if name == "seed" && kind == Some("int") {
                let low = bound(option, "minimum", 0)?;
                let high = bound(option, "maximum", SAFE_SEED_MAX)?;
                if reversed(&low, &high) {
                    return Err("invalid_seed_range");
                }
                if high.starts_with('-') {
                    continue;
                }
                let low = if low.starts_with('-') { 0 } else { low.parse::<u64>().unwrap_or(u64::MAX) };
                let high = high.parse::<u64>().unwrap_or(SAFE_SEED_MAX).min(SAFE_SEED_MAX);
                if low <= high {
                    result.seed = Some(SeedRange { minimum: low, maximum: high });
                }
            }
            if name == "instructions" && kind == Some("string") {
                result.instructions = true;
            }
            if name == "voice_caption" && kind == Some("string") {
                result.voice_caption = true;
            }
            if name == "codec_decoder" && kind == Some("string") {
                if let Some(choices) = option.get("choices").and_then(Value::as_array) {
                    result.codec_decoders = choices.iter().filter_map(Value::as_str)
                        .filter(|s| matches!(*s, "w384-48k" | "w768-48k")).map(str::to_owned).collect();
                }
            }
            if name == "cfg_scale_tag" {
                result.tags = true;
            }
            if name == "max_seconds" && matches!(kind, Some("float" | "number")) {
                result.max_seconds = parse_max_seconds(option);
            }
        }
        models.push(result);
    }
    if models.len() != 1 {
        return Err("synthesis_model_ambiguous");
    }
    Ok(models.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card(options: Value) -> Value {
        json!({"data": [{"id": "tts-test", "speech": {"task": "synthesis", "options": options}}]})
    }

    #[test]
    fn reads_seed_and_instruction_support() {
        let options = parse_options(&card(json!([
            {"name": "seed", "type": "int", "minimum": 0, "maximum": 9007199254740991u64},
            {"name": "instructions", "type": "string"}
        ])))
        .unwrap();
        assert_eq!(options.model, "tts-test");
        assert_eq!(options.seed, Some(SeedRange { minimum: 0, maximum: SAFE_SEED_MAX }));
        assert!(options.instructions);
        let none = parse_options(&card(json!([]))).unwrap();
        assert_eq!((none.seed, none.instructions), (None, false));
    }

    #[test]
    fn reads_the_voice_caption_and_the_tags_of_irodori_tts_v5() {
        // As speech.cpp 0.15.0 lists Irodori-TTS v5's options (shortened).
        let v5 = parse_options(&card(json!([
            {"name": "voice", "type": "string", "required": true, "steers": true, "choices": ["none"]},
            {"name": "instructions", "type": "string", "required": false, "steers": true, "default": ""},
            {"name": "voice_caption", "type": "string", "required": false, "steers": true, "default": ""},
            {"name": "cfg_scale_voice_caption", "type": "float", "default": 3, "minimum": 0},
            {"name": "cfg_scale_tag", "type": "float", "required": false, "steers": true, "default": 5, "minimum": 0},
            {"name": "original_text", "type": "string", "required": false, "steers": true, "default": ""}
        ])))
        .unwrap();
        assert_eq!((v5.instructions, v5.voice_caption, v5.tags), (true, true, true));
        // Irodori-TTS v4 takes instructions alone, and reads a tag aloud.
        let v4 = parse_options(&card(json!([{"name": "instructions", "type": "string"}, {"name": "cfg_scale_text", "type": "float"}]))).unwrap();
        assert_eq!((v4.instructions, v4.voice_caption, v4.tags), (true, false, false));
        // A voice caption of another type is not one.
        assert!(!parse_options(&card(json!([{"name": "voice_caption", "type": "int"}]))).unwrap().voice_caption);
    }

    #[test]
    fn irodori_tts_v5_mf_reads_tags_and_takes_no_voice_caption() {
        let listed = |speech: Value| parse_options(&json!({"data": [{"id": "m", "speech": speech}]})).unwrap();
        // As speech.cpp 0.16.0 lists Irodori-TTS v5 Small MF (shortened): no option of the guidance's,
        // and no voice caption, which it refuses with any voice.
        let mf = listed(json!({"task": "synthesis", "architecture": "irodori-tts", "version": "v5", "finetune": "MF", "layout": 5,
            "options": [
                {"name": "voice", "type": "string", "required": true, "steers": true, "choices": ["none"]},
                {"name": "steps", "type": "int", "required": false, "steers": true, "default": 4, "minimum": 1},
                {"name": "instructions", "type": "string", "required": false, "steers": true, "default": ""},
                {"name": "original_text", "type": "string", "required": false, "steers": true, "default": ""}
            ]}));
        assert_eq!((mf.instructions, mf.voice_caption, mf.tags), (true, false, true));
        // Irodori-TTS v4.1 MF is of the same family and another version, and reads a tag aloud.
        let v41 = listed(json!({"task": "synthesis", "architecture": "irodori-tts", "version": "v4.1", "finetune": "MF",
            "options": [{"name": "instructions", "type": "string"}]}));
        assert!(!v41.tags);
        // The version alone, or a family named otherwise, is not Irodori-TTS v5.
        for (architecture, version) in [(json!("qwen3-tts"), json!("v5")), (json!(null), json!("v5")), (json!("irodori-tts"), json!(5)), (json!("irodori-tts"), json!("v5.1"))] {
            let other = listed(json!({"task": "synthesis", "architecture": architecture, "version": version, "options": []}));
            assert!(!other.tags, "{architecture} {version}");
        }
    }

    #[test]
    fn seed_bounds_beyond_i128_are_ordered_before_clipping() {
        let small = "1".repeat(45);
        let large = "2".repeat(45);
        let parse = |low: &str, high: &str| {
            let minimum: Value = serde_json::from_str(low).unwrap();
            let maximum: Value = serde_json::from_str(high).unwrap();
            parse_options(&card(json!([{"name":"seed", "type":"int", "minimum":minimum, "maximum":maximum}])))
        };
        assert_eq!(parse(&large, &small), Err("invalid_seed_range"));
        assert_eq!(parse(&format!("-{small}"), &format!("-{large}")), Err("invalid_seed_range"));
        assert_eq!(parse(&small, &large).unwrap().seed, None);
        assert_eq!(parse(&format!("-{large}"), &large).unwrap().seed, Some(SeedRange { minimum: 0, maximum: SAFE_SEED_MAX }));
    }

    #[test]
    fn seed_bounds_default_clamp_and_must_be_integers() {
        let default = parse_options(&card(json!([{"name": "seed", "type": "int"}]))).unwrap();
        assert_eq!(default.seed, Some(SeedRange { minimum: 0, maximum: SAFE_SEED_MAX }));
        let doc: Value =
            serde_json::from_str(r#"{"data":[{"id":"m","speech":{"task":"synthesis","options":[{"name":"seed","type":"int","minimum":-5,"maximum":100000000000000000000000}]}}]}"#).unwrap();
        assert_eq!(parse_options(&doc).unwrap().seed, Some(SeedRange { minimum: 0, maximum: SAFE_SEED_MAX }));
        let negative = parse_options(&card(json!([{"name": "seed", "type": "int", "minimum": -9, "maximum": -1}]))).unwrap();
        assert_eq!(negative.seed, None);
        for bad in [json!(1.0), json!(true), json!(null), json!("1")] {
            assert_eq!(parse_options(&card(json!([{"name": "seed", "type": "int", "minimum": bad}]))), Err("invalid_seed_range"));
        }
        assert_eq!(parse_options(&card(json!([{"name": "seed", "type": "int", "minimum": 5, "maximum": 4}]))), Err("invalid_seed_range"));
        // A seed of another type is not a seed option.
        assert_eq!(parse_options(&card(json!([{"name": "seed", "type": "string"}]))).unwrap().seed, None);
    }

    #[test]
    fn reads_the_voices_the_model_lists_or_its_voice_choices() {
        // As speech.cpp 0.9.0 lists Qwen3-TTS CustomVoice's (one shortened).
        let listed = json!({"data": [{"id": "qwen", "speech": {"task": "synthesis",
            "voices": [{"name": "ono_anna", "language": "ja", "gender": "female", "description": "Playful Japanese female voice."},
                {"name": "ryan", "language": "en", "gender": "male", "description": "Dynamic male voice with rhythm."}],
            "options": [{"name": "voice", "type": "string", "required": true, "choices": ["ono_anna", "ryan"]}]}}]});
        let options = parse_options(&listed).unwrap();
        assert_eq!(options.voices.iter().map(|voice| (voice.name.as_str(), voice.language.as_str())).collect::<Vec<_>>(), [("ono_anna", "ja"), ("ryan", "en")]);
        assert_eq!(options.voices[0].description, "Playful Japanese female voice.");
        // Irodori lists its one voice; a voice file added at start is listed as well.
        let irodori = json!({"data": [{"id": "irodori", "speech": {"task": "synthesis",
            "voices": [{"name": "none", "language": "", "gender": "", "description": "speaks without a reference recording"}, {"name": "custom"}],
            "options": []}}]});
        assert_eq!(parse_options(&irodori).unwrap().voices.iter().map(|voice| voice.name.as_str()).collect::<Vec<_>>(), ["none", "custom"]);
        // No list: the names the voice option allows.
        let choices = card(json!([{"name": "voice", "type": "string", "choices": ["a", "b", "a"]}]));
        assert_eq!(parse_options(&choices).unwrap().voices.iter().map(|voice| voice.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        // Neither: no voices, and the other options are read as before.
        let none = parse_options(&card(json!([{"name": "instructions", "type": "string"}]))).unwrap();
        assert_eq!((none.voices.len(), none.instructions), (0, true));
    }

    #[test]
    fn a_row_that_is_not_a_voice_is_left_out_and_the_list_is_bounded() {
        let rows = json!([{"name": ""}, {"name": "x".repeat(65)}, {"name": "bad\nname"}, {"name": 1}, 2, {"name": "ok", "language": 3, "description": "d".repeat(257)},
            {"name": "ok"}]);
        let document = json!({"data": [{"id": "m", "speech": {"task": "synthesis", "voices": rows, "options": []}}]});
        let options = parse_options(&document).unwrap();
        assert_eq!(options.voices, [Voice { name: "ok".into(), language: String::new(), gender: String::new(), description: String::new() }]);
        let many: Vec<Value> = (0..200).map(|i| json!({"name": format!("v{i}")})).collect();
        let document = json!({"data": [{"id": "m", "speech": {"task": "synthesis", "voices": many, "options": []}}]});
        assert_eq!(parse_options(&document).unwrap().voices.len(), MAX_VOICES);
    }

    #[test]
    fn reads_max_seconds_bounds_and_clamps_budget() {
        let qwen = parse_options(&card(json!([
            {"name": "max_seconds", "type": "float", "required": false, "steers": true, "exclusive_minimum": 0, "maximum": 655.36}
        ])))
        .unwrap();
        let range = qwen.max_seconds.expect("max_seconds parsed");
        assert_eq!(range, MaxSecondsRange { min_ms: 0, exclusive_min: true, max_ms: 655_360 });
        assert_eq!(range.clamp_seconds(10_000), Some(10.0));
        assert_eq!(range.clamp_seconds(0), None);

        let tight = parse_options(&card(json!([
            {"name": "max_seconds", "type": "number", "minimum": 2.0, "maximum": 8.5}
        ])))
        .unwrap()
        .max_seconds
        .unwrap();
        assert_eq!(tight.clamp_seconds(10_000), Some(8.5));
        assert_eq!(tight.clamp_seconds(2_000), Some(2.0));
        assert_eq!(tight.clamp_seconds(1_500), None);

        // Malformed or inverted bounds are ignored without failing model option parsing.
        for bad in [
            json!([{"name": "max_seconds", "type": "string"}]),
            json!([{"name": "max_seconds", "type": "float", "minimum": -1.0, "maximum": 10.0}]),
            json!([{"name": "max_seconds", "type": "float", "minimum": 10.0, "maximum": 5.0}]),
            json!([{"name": "max_seconds", "type": "float", "exclusive_minimum": 5.0, "maximum": 5.0}]),
            json!([{"name": "max_seconds", "type": "float", "maximum": 0.0}]),
        ] {
            assert_eq!(parse_options(&card(bad.clone())).unwrap().max_seconds, None, "{bad}");
        }
    }

    #[test]
    fn rejects_malformed_or_ambiguous_catalogs() {
        let synthesis = json!({"id": "a", "speech": {"task": "synthesis", "options": []}});
        let recognition = json!({"id": "b", "speech": {"task": "recognition"}});
        assert_eq!(parse_options(&json!({"data": [synthesis, recognition]})).unwrap().model, "a");
        for (document, code) in [
            (json!([]), "invalid_catalog"),
            (json!({"data": {}}), "invalid_catalog"),
            (json!({"data": vec![recognition.clone(); 33]}), "invalid_catalog"),
            (json!({"data": []}), "synthesis_model_ambiguous"),
            (json!({"data": [synthesis.clone(), synthesis.clone()]}), "synthesis_model_ambiguous"),
            (json!({"data": [1]}), "invalid_model"),
            (json!({"data": [{"id": "x"}]}), "invalid_model"),
            (card(Value::Null), "invalid_options"),
            (json!({"data": [{"id": "", "speech": {"task": "synthesis", "options": []}}]}), "invalid_options"),
            (json!({"data": [{"id": "x".repeat(513), "speech": {"task": "synthesis", "options": []}}]}), "invalid_options"),
            (card(json!(vec![json!({"name": "x"}); 129])), "invalid_options"),
            (card(json!([1])), "invalid_option"),
            (card(json!([{"name": 1}])), "invalid_option"),
            (card(json!([{"name": "x"}, {"name": "x"}])), "duplicate_option"),
        ] {
            assert_eq!(parse_options(&document), Err(code), "{document}");
        }
    }

    #[test]
    fn codec_decoder_instructions_type_and_single_point_seed_bounds() {
        let dec = parse_options(&card(json!([
            {"name": "codec_decoder", "type": "string", "choices": ["w384-48k", "other", 123, "w768-48k"]}
        ])))
        .unwrap();
        assert_eq!(dec.codec_decoders, vec!["w384-48k", "w768-48k"]);
        let wrong_dec = parse_options(&card(json!([
            {"name": "codec_decoder", "type": "int", "choices": ["w384-48k"]}
        ])))
        .unwrap();
        assert!(wrong_dec.codec_decoders.is_empty());

        assert!(!parse_options(&card(json!([{"name": "instructions", "type": "int"}]))).unwrap().instructions);

        let single = parse_options(&card(json!([{"name": "seed", "type": "int", "minimum": 5, "maximum": 5}]))).unwrap();
        assert_eq!(single.seed, Some(SeedRange { minimum: 5, maximum: 5 }));
    }

    #[test]
    fn exact_inclusive_limits_are_accepted() {
        let synthesis = json!({"id": "a", "speech": {"task": "synthesis", "options": []}});
        let recognition = json!({"id": "b", "speech": {"task": "recognition"}});
        let mut rows = vec![synthesis];
        rows.extend(std::iter::repeat_n(recognition, 31));
        assert_eq!(parse_options(&json!({"data": rows})).unwrap().model, "a");

        let opts: Vec<Value> = (0..128).map(|i| json!({"name": format!("o{i}")})).collect();
        assert_eq!(parse_options(&card(Value::Array(opts))).unwrap().model, "tts-test");

        let n64 = "v".repeat(64);
        let d256 = "d".repeat(256);
        let doc = json!({"data": [{"id": "m", "speech": {"task": "synthesis",
            "voices": [{"name": n64, "language": "ja", "gender": "f", "description": d256}],
            "options": []}}]});
        assert_eq!(
            parse_options(&doc).unwrap().voices,
            vec![Voice { name: n64, language: "ja".into(), gender: "f".into(), description: d256 }]
        );
    }
}
