//! The saved forms of the realtime recognition settings and the direct voice (conversion)
//! settings ([`models/transcription/realtime_settings.py`], [`asr_vocabulary.py`] and
//! [`models/voice_conversion/settings.py`]). Each `normalize_*` returns the canonical saved value,
//! or an error code for a value that is refused as a whole.
//!
//! [`models/transcription/realtime_settings.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_settings.py
//! [`asr_vocabulary.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/asr_vocabulary.py
//! [`models/voice_conversion/settings.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/settings.py

use super::typed::SettingValue;
use astarot_audio_routing::graph::Endpoint;
pub use astarot_tts::settings::{LANGUAGES as SPEECH_LANGUAGES, valid_voice_caption};
use serde_json::{Map, Number, Value, json};

/// The user's own terms (#2049, decided in decision set 249; 100 before). An older version that
/// still caps at 100 reads a saved dictionary of more as invalid and starts from the default
/// one: the dictionary is lost on a downgrade (decided to be so, and said in the release notes).
pub const MAX_USER_TERMS: usize = 2000;
/// The user's terms and the built-in ones together (`speechcpp::MAX_TERMS`).
pub const MAX_TERMS: usize = astarot_transcription::speechcpp::MAX_TERMS;
/// The most built-in terms the user can take out (#792): more than the built-in list holds.
pub const MAX_REMOVED: usize = 150;
const MAX_WRITTEN: usize = 48;
const MAX_READING: usize = 32;
const MAX_READINGS: usize = 8;

/// Why a realtime value is refused. None of these reaches the UI, so they are no codes: the settings
/// are refused with `realtime_settings_invalid`, the dictionary's export with
/// `realtime_vocabulary_invalid`, and a saved value that is refused is read as the default
/// (#1796). The tests tell them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// Not an object, or a key the settings do not have.
    Settings,
    /// A version other than 1.
    Version,
    /// A server other than `external` or `bundled`.
    Server,
    /// An address that is not a server on this computer.
    BaseUrl,
    Model,
    /// The dictionary, or a built-in term taken out of it.
    Vocabulary,
    /// A term of the user's.
    Term,
    /// An endpoint's shape or numbers.
    Endpoint,
    /// An endpoint without a name, named as one of the app's own, or of another media class.
    CaptureEndpoint,
    Language,
    Silence,
    VadThreshold,
    /// A source's row: not an object, a key it does not have, or a switch that is not a boolean.
    SourceSettings,
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// A canonical `written=reading,reading` term (`parse_term`).
pub fn parse_term(value: &Value) -> Result<String, Invalid> {
    const INVALID: Invalid = Invalid::Term;
    let text = value.as_str().ok_or(INVALID)?;
    if text.chars().any(char::is_control) {
        return Err(INVALID);
    }
    let trimmed = text.trim();
    let (written, readings) = trimmed.split_once('=').unwrap_or((trimmed, ""));
    let written = written.split_whitespace().collect::<Vec<_>>().join(" ");
    let readings: Vec<String> =
        if readings.trim().is_empty() { Vec::new() } else { readings.split(',').map(|r| r.trim().to_string()).collect() };
    let written_len = char_len(&written);
    if written_len == 0 || written_len > MAX_WRITTEN || written.contains(',') || readings.len() > MAX_READINGS
        || readings.iter().any(|r| r.is_empty() || char_len(r) > MAX_READING || r.contains('='))
    {
        return Err(INVALID);
    }
    Ok(if readings.is_empty() { written } else { format!("{written}={}", readings.join(",")) })
}

fn written_form(term: &str) -> &str {
    term.split_once('=').map_or(term, |(w, _)| w)
}

/// A built-in term's written form the user took out (#792), as `parse_term` keeps a written form:
/// trimmed, its spaces made single, at most 48 characters, without `,` or `=`.
fn parse_written(value: &Value) -> Result<String, Invalid> {
    const INVALID: Invalid = Invalid::Vocabulary;
    let text = value.as_str().ok_or(INVALID)?;
    if text.chars().any(|c| (c as u32) < 32 || c as u32 == 127) {
        return Err(INVALID);
    }
    let written = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = char_len(&written);
    if length == 0 || length > MAX_WRITTEN || written.contains(',') || written.contains('=') {
        return Err(INVALID);
    }
    Ok(written)
}

/// `str.casefold` for the comparisons of written forms.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect::<String>().replace('ß', "ss")
}

/// `normalize_vocabulary`. `removed` lists the built-in terms the user took out, by their written
/// forms (#792). It is left out of the saved value while it is empty, so a version without it
/// still reads the settings as long as no built-in term is taken out.
pub fn normalize_vocabulary(value: Option<&Value>) -> Result<Value, Invalid> {
    const INVALID: Invalid = Invalid::Vocabulary;
    let default = json!({ "builtin": true, "terms": [] });
    let value = match value {
        None | Some(Value::Null) => &default,
        Some(value) => value,
    };
    let object = value.as_object().ok_or(INVALID)?;
    if object.keys().any(|k| k != "builtin" && k != "terms" && k != "removed") {
        return Err(INVALID);
    }
    let builtin = match object.get("builtin") {
        None => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(INVALID),
    };
    let empty = Vec::new();
    let terms = match object.get("terms") {
        None => &empty,
        Some(Value::Array(terms)) => terms,
        Some(_) => return Err(INVALID),
    };
    if terms.len() > MAX_USER_TERMS {
        return Err(INVALID);
    }
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for term in terms {
        let term = parse_term(term)?;
        if seen.insert(fold(written_form(&term))) {
            result.push(Value::String(term));
        }
    }
    let removed = match object.get("removed") {
        None | Some(Value::Null) => &empty,
        Some(Value::Array(removed)) => removed,
        Some(_) => return Err(INVALID),
    };
    if removed.len() > MAX_REMOVED {
        return Err(INVALID);
    }
    let mut taken_out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for written in removed {
        let written = parse_written(written)?;
        if seen.insert(fold(&written)) {
            taken_out.push(Value::String(written));
        }
    }
    let mut saved = json!({ "builtin": builtin, "terms": result });
    if !taken_out.is_empty() {
        saved["removed"] = Value::Array(taken_out);
    }
    Ok(saved)
}

/// The head of a dictionary file the user writes out (#792). The lines after it are the form the
/// settings page reads back: one term a line, as the built-in terms' data file has them. Lines
/// starting with `#` are notes, so a term that starts with `#` is written with a `\` before it
/// (#2134, `speechcpp::term_line`).
const VOCABULARY_FILE_HEAD: &str = "\
# ASTAROT term dictionary / 用語辞書
# The terms in use, one a line: written=reading,reading. Reading this file in makes the dictionary these terms.
# Lines that start with \"#\" are notes. A term that starts with \"#\" is written with \"\\\" before it.
# 使っている用語を1行に1語、「表記=読み,読み」で書いています。読み込むと、辞書がこのファイルの用語に置き換わります。
# 「#」で始まる行は注記です。「#」で始まる用語は、前に「\\」を付けて書いています。
";

/// `vocabulary_file`: the dictionary in use as a file (#792): every term recognition uses, in the
/// order it uses them (`merged_terms`): the user's terms, a built-in term's changed readings among
/// them, then the built-in terms left as they ship. A built-in term taken out is not in use and
/// not written. From a value already normalized (`normalize_vocabulary`). A term that starts with
/// `#` takes a `\` before it, so that it is not read back as a note (#2134).
pub fn vocabulary_file(vocabulary: &Value) -> String {
    use astarot_transcription::speechcpp::{merged_terms, term_line};
    let mut text = VOCABULARY_FILE_HEAD.to_string();
    for term in merged_terms(vocabulary) {
        text.push_str(&term_line(&term));
        text.push('\n');
    }
    text
}

fn decimal(text: &Value, bits: u32) -> Result<String, Invalid> {
    const INVALID: Invalid = Invalid::Endpoint;
    let text = text.as_str().ok_or(INVALID)?;
    if text.is_empty() || text.len() > 20 || !text.bytes().all(|b| b.is_ascii_digit()) || (text.len() > 1 && text.starts_with('0')) {
        return Err(INVALID);
    }
    let number: u128 = text.parse().map_err(|_| INVALID)?;
    if number >= 1u128 << bits {
        return Err(INVALID);
    }
    Ok(number.to_string())
}

/// `parse_endpoint` and `endpoint_dict`: a PipeWire endpoint the recognizer may listen to.
pub fn normalize_endpoint(value: &Value, source: &str) -> Result<Value, Invalid> {
    let object = value.as_object().ok_or(Invalid::Endpoint)?;
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    if keys != ["cookie", "media_class", "name", "serial"] {
        return Err(Invalid::Endpoint);
    }
    let cookie = decimal(&object["cookie"], 32)?;
    let serial = decimal(&object["serial"], 64)?;
    const ENDPOINT: Invalid = Invalid::CaptureEndpoint;
    let name = object["name"].as_str().ok_or(ENDPOINT)?;
    let media_class = object["media_class"].as_str().ok_or(ENDPOINT)?;
    let expected = if source == "mic" { "Audio/Source" } else { "Audio/Sink" };
    if name.is_empty() || name.contains('\0') || name.len() > 512 || astarot_app_identity::audio_route::is_own_name(name) || media_class != expected {
        return Err(ENDPOINT);
    }
    Ok(json!({ "cookie": cookie, "serial": serial, "name": name, "media_class": media_class }))
}

fn model(value: Option<&Value>) -> Result<String, Invalid> {
    const INVALID: Invalid = Invalid::Model;
    let text = match value {
        None => "",
        Some(Value::String(text)) => text,
        Some(_) => return Err(INVALID),
    };
    if char_len(text) > 200 || text.chars().any(|c| (c as u32) < 32) {
        return Err(INVALID);
    }
    Ok(text.to_string())
}

fn language(value: &Value) -> Result<String, Invalid> {
    const INVALID: Invalid = Invalid::Language;
    let text = value.as_str().ok_or(INVALID)?;
    if text == "auto" {
        return Ok(text.into());
    }
    let (primary, rest) = text.split_once('-').map_or((text, None), |(p, r)| (p, Some(r)));
    let primary_ok = (2..=3).contains(&primary.len()) && primary.bytes().all(|b| b.is_ascii_lowercase());
    let rest_ok = rest.is_none_or(|r| (2..=8).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric()));
    if primary_ok && rest_ok { Ok(text.into()) } else { Err(INVALID) }
}

/// The silences that may end an utterance in realtime recognition, in milliseconds.
pub const SILENCE_DURATION_MS: std::ops::RangeInclusive<u64> = 100..=2000;

/// The thresholds realtime recognition's speech detection may take, in hundredths (#392).
pub const VAD_THRESHOLD_PERCENT: std::ops::RangeInclusive<u8> = 5..=95;

/// A saved `vad_threshold` (0.05 to 0.95, in hundredths) in hundredths; `None` for anything else.
pub fn vad_threshold_percent(value: &Value) -> Option<u8> {
    let hundredths = value.as_f64()? * 100.0;
    let rounded = hundredths.round();
    ((hundredths - rounded).abs() < 1e-6)
        .then_some(rounded)
        .filter(|percent| (0.0..=100.0).contains(percent))
        .map(|percent| percent as u8)
        .filter(|percent| VAD_THRESHOLD_PERCENT.contains(percent))
}

/// The external server's address when none is saved.
const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8080";

/// The sources of the realtime settings, in their order, and the language each one is saved with
/// while it follows its language preset ([`follows_preset`]).
const SOURCE_LANGUAGES: [(&str, &str); 2] = [("mic", "ja"), ("speaker", "auto")];

/// `realtime_settings.normalize_settings`, with `silence_duration_ms` of the core's own (#556).
pub fn normalize_realtime(value: &Value) -> Result<Value, Invalid> {
    const INVALID: Invalid = Invalid::Settings;
    let object = value.as_object().ok_or(INVALID)?;
    const KEYS: [&str; 10] =
        ["version", "server", "start_server", "base_url", "model", "mic", "speaker", "vocabulary", "silence_duration_ms", "vad_threshold"];
    if object.keys().any(|k| !KEYS.contains(&k.as_str())) {
        return Err(INVALID);
    }
    if let Some(version) = object.get("version") {
        if !(version.is_u64() && version.as_u64() == Some(1)) {
            return Err(Invalid::Version);
        }
    }
    let server = match object.get("server") {
        None => "external",
        Some(Value::String(s)) if s == "external" || s == "bundled" => s,
        Some(_) => return Err(Invalid::Server),
    };
    // Saved by the versions before #1396, when a setting chose whether a switch started the
    // bundled server. The switches always start the servers they need now (decided on 2026-11-28):
    // the value is read for its shape, then left out.
    if object.get("start_server").is_some_and(|value| !value.is_boolean()) {
        return Err(INVALID);
    }
    let base_url = match object.get("base_url") {
        None => DEFAULT_BASE_URL,
        Some(Value::String(s)) => s,
        Some(_) => return Err(Invalid::BaseUrl),
    };
    let base_url = astarot_tts::settings::local_url(base_url).map_err(|_| Invalid::BaseUrl)?;
    let mut result = Map::new();
    result.insert("version".into(), 1.into());
    result.insert("server".into(), server.into());
    result.insert("base_url".into(), base_url.into());
    result.insert("model".into(), model(object.get("model"))?.into());
    result.insert("vocabulary".into(), normalize_vocabulary(object.get("vocabulary"))?);
    // The silence that ends an utterance (#556): absent or null follows the default
    // (`astarot_transcription`'s `DEFAULT_SILENCE_MS`, 350 ms), so changing the default moves
    // only the settings that never chose one.
    match object.get("silence_duration_ms") {
        None | Some(Value::Null) => {}
        Some(value) => {
            let ms = value.as_u64().filter(|ms| SILENCE_DURATION_MS.contains(ms)).ok_or(Invalid::Silence)?;
            result.insert("silence_duration_ms".into(), ms.into());
        }
    }
    // How sure the speech detection must be that it hears speech (#392): absent or null sends
    // none, so the server's own threshold applies.
    match object.get("vad_threshold") {
        None | Some(Value::Null) => {}
        Some(value) => {
            let percent = vad_threshold_percent(value).ok_or(Invalid::VadThreshold)?;
            result.insert("vad_threshold".into(), json!(f64::from(percent) / 100.0));
        }
    }
    for (source, default_language) in SOURCE_LANGUAGES {
        let empty = Map::new();
        let row = match object.get(source) {
            None => &empty,
            Some(Value::Object(row)) => row,
            Some(_) => return Err(Invalid::SourceSettings),
        };
        if row.keys().any(|k| !matches!(k.as_str(), "language" | "endpoint" | "follow_default" | "follow_devices" | "follow_preset" | "fallback_model")) {
            return Err(Invalid::SourceSettings);
        }
        let follow = match row.get("follow_default") {
            None => true,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(Invalid::SourceSettings),
        };
        let language = language(row.get("language").unwrap_or(&Value::String(default_language.into())))?;
        let endpoint = match row.get("endpoint") {
            None | Some(Value::Null) => Value::Null,
            Some(endpoint) => normalize_endpoint(endpoint, source)?,
        };
        // Whether the source listens to the Device page's microphone or speaker, as the recorder
        // does (#1510), rather than to the input chosen here (`endpoint` and `follow_default`, then
        // an override). Without it, a device pinned here is the override and no device follows the
        // Device page: so a file saved before keeps the device it pinned, and the rest follow. It is
        // written only where it says otherwise (the override of the system default), so that the
        // file stays as the versions before read it (`follows_devices`). Null is read as without
        // it, as a change that resets the field sends it (AR-07 in `docs/spec/atomicity.md`).
        let devices = match row.get("follow_devices") {
            None | Some(Value::Null) => endpoint.is_null(),
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(Invalid::SourceSettings),
        };
        // Whether the source listens for the languages of its preset (`follows_preset`). Written,
        // as `follow_devices` is, only where it says otherwise than the language does.
        if !matches!(row.get("follow_preset"), None | Some(Value::Null | Value::Bool(_))) {
            return Err(Invalid::SourceSettings);
        }
        let preset = follows_preset(row, default_language);
        let language = if preset { default_language } else { language.as_str() };
        let mut normalized = json!({ "language": language, "endpoint": endpoint, "follow_default": follow });
        match row.get("fallback_model") {
            None | Some(Value::Null) => {}
            Some(Value::String(id)) if id.is_empty() => {}
            Some(Value::String(id)) if id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) => {
                normalized["fallback_model"] = json!(id);
            }
            _ => return Err(Invalid::SourceSettings),
        }
        if devices != endpoint.is_null() {
            normalized["follow_devices"] = json!(devices);
        }
        if !preset && language == default_language {
            normalized["follow_preset"] = json!(false);
        }
        result.insert(source.into(), normalized);
    }
    Ok(Value::Object(result))
}

/// Whether a source of normalized realtime settings listens to the Device page's choice (#1510):
/// `follow_devices`, or without it, whether no device is pinned here.
pub fn follows_devices(row: &Value) -> bool {
    row.get("follow_devices").and_then(Value::as_bool).unwrap_or_else(|| row["endpoint"].is_null())
}

/// Whether a source of the realtime settings listens for the languages of its preset, rather than
/// for a language chosen for it: `follow_preset`, or without it, whether its language is
/// `default_language`, the one every version before wrote for a source whose language nobody had
/// chosen. Those versions wrote the same for one that was chosen again after another, which cannot
/// be told apart. A choice of that language made since is written with `follow_preset: false`,
/// which a version before refuses with the rest of the realtime settings; every other choice stays
/// as those versions read it.
fn follows_preset(row: &Map<String, Value>, default_language: &str) -> bool {
    row.get("follow_preset").and_then(Value::as_bool).unwrap_or_else(|| row.get("language").and_then(Value::as_str).is_none_or(|language| language == default_language))
}

/// Which server realtime recognition listens through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RealtimeServer {
    /// The user's own speech.cpp server on this computer, at `base_url`.
    #[default]
    External,
    /// The bundled speech.cpp server the app starts (#1266).
    Bundled,
}

impl RealtimeServer {
    /// The server's name, as the settings save it.
    pub fn as_str(self) -> &'static str {
        match self {
            RealtimeServer::External => "external",
            RealtimeServer::Bundled => "bundled",
        }
    }
}

/// The term dictionary of the realtime settings, as [`normalize_vocabulary`] keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vocabulary {
    /// Recognition uses the built-in VRChat terms too.
    pub builtin: bool,
    /// The user's terms (`written=reading,reading`), in their order.
    pub terms: Vec<String>,
    /// The built-in terms the user took out, by their written forms (#792).
    pub removed: Vec<String>,
}

impl Default for Vocabulary {
    fn default() -> Self {
        Self::read(&Value::Null)
    }
}

impl Vocabulary {
    fn read(value: &Value) -> Self {
        let texts = |key: &str| value.get(key).and_then(Value::as_array).map_or_else(Vec::new, |items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect());
        Self { builtin: value.get("builtin").and_then(Value::as_bool).unwrap_or(true), terms: texts("terms"), removed: texts("removed") }
    }

    /// The dictionary as the settings save it: `removed` only while it names a term.
    pub fn to_value(&self) -> Value {
        let mut saved = json!({ "builtin": self.builtin, "terms": self.terms });
        if !self.removed.is_empty() {
            saved["removed"] = json!(self.removed);
        }
        saved
    }

    /// Every term recognition uses, in the order it uses them
    /// (`astarot_transcription::speechcpp::merged_terms`).
    pub fn merged_terms(&self) -> Vec<String> {
        astarot_transcription::speechcpp::merged_terms(&self.to_value())
    }
}

/// A PipeWire endpoint as the settings save it ([`normalize_endpoint`]): its numbers as decimal text.
fn endpoint_value(endpoint: &Endpoint) -> Value {
    json!({ "cookie": endpoint.cookie.to_string(), "serial": endpoint.serial.to_string(), "name": endpoint.name, "media_class": endpoint.media_class })
}

/// An endpoint the settings saved, read back; `None` for anything else.
fn read_endpoint(value: &Value) -> Option<Endpoint> {
    Some(Endpoint {
        cookie: value["cookie"].as_str()?.parse().ok()?,
        serial: value["serial"].as_str()?.parse().ok()?,
        name: value["name"].as_str()?.to_owned(),
        media_class: value["media_class"].as_str()?.to_owned(),
    })
}

/// The language one source of realtime recognition listens for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputLanguage {
    /// The languages of the preset the source is translated by, as they are when it starts.
    Preset,
    /// The one chosen for the source: a speech.cpp language code, or `auto`.
    Chosen(String),
}

/// What one source of realtime recognition (`mic`, `speaker`) listens to, and in which language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealtimeInput {
    pub language: InputLanguage,
    /// Explicit local catalog choice. An absent choice never authorizes a substitution.
    pub fallback_model: Option<String>,
    /// The device chosen here, or none.
    pub endpoint: Option<Endpoint>,
    /// Without a device chosen here, the system's default device; with neither, a start is refused.
    pub follow_default: bool,
    /// The source listens to the Device page's choice instead (#1510): [`follows_devices`]. The
    /// settings save it only where it says otherwise than whether no device is chosen here.
    pub follow_devices: bool,
}

impl RealtimeInput {
    fn read(row: &Value, default_language: &str) -> Self {
        let chosen = row.as_object().filter(|row| !follows_preset(row, default_language));
        Self {
            fallback_model: row.get("fallback_model").and_then(Value::as_str).map(str::to_owned),
            language: chosen.map_or(InputLanguage::Preset, |row| InputLanguage::Chosen(row.get("language").and_then(Value::as_str).unwrap_or(default_language).to_owned())),
            endpoint: row.get("endpoint").and_then(read_endpoint),
            follow_default: row.get("follow_default").and_then(Value::as_bool).unwrap_or(true),
            follow_devices: follows_devices(row),
        }
    }

    fn to_value(&self, default_language: &str) -> Value {
        let (language, chosen) = match &self.language {
            InputLanguage::Preset => (default_language, false),
            InputLanguage::Chosen(language) => (language.as_str(), true),
        };
        let mut row = json!({ "language": language, "endpoint": self.endpoint.as_ref().map_or(Value::Null, endpoint_value), "follow_default": self.follow_default });
        if let Some(id) = &self.fallback_model {
            row["fallback_model"] = json!(id);
        }
        if self.follow_devices != self.endpoint.is_none() {
            row["follow_devices"] = json!(self.follow_devices);
        }
        if chosen && language == default_language {
            row["follow_preset"] = json!(false);
        }
        row
    }
}

/// `REALTIME_ASR_SETTINGS` as its check ([`normalize_realtime`]) keeps it (#1477): the server, the
/// model, the dictionary, the timing and each source's input. The check keeps the rules. This type
/// reads the value the check left, field by field: a field that is missing or of another type,
/// which no checked value has, reads as the field's default, the one a value without it is given
/// (the external server, no model, the built-in terms). It writes the form the check keeps, in the
/// check's order, so the check passes it as it is and `config.json` holds the same bytes.
///
/// A new install's settings use the bundled server (`schema`); these defaults are those of a value
/// that chose nothing, as a file saved before #1266 is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealtimeAsrSettings {
    pub server: RealtimeServer,
    /// The external server's address on this computer, as `astarot_tts::settings::local_url`
    /// writes it.
    pub base_url: String,
    /// The model the settings page starts with; empty for none chosen.
    pub model: String,
    pub vocabulary: Vocabulary,
    /// The silence that ends an utterance, in milliseconds, if the user chose one (#556): one of
    /// [`SILENCE_DURATION_MS`].
    pub silence_duration_ms: Option<u32>,
    /// How sure the speech detection must be that it hears speech, in hundredths, if the user
    /// chose it (#392): one of [`VAD_THRESHOLD_PERCENT`]. The settings save it as a fraction.
    pub vad_threshold_percent: Option<u8>,
    pub mic: RealtimeInput,
    pub speaker: RealtimeInput,
}

impl Default for RealtimeAsrSettings {
    fn default() -> Self {
        Self::from_stored(&Value::Null)
    }
}

impl RealtimeAsrSettings {
    /// Whether recognition listens through the bundled server.
    pub fn bundled(&self) -> bool {
        self.server == RealtimeServer::Bundled
    }
}

impl SettingValue for RealtimeAsrSettings {
    fn from_stored(value: &Value) -> Self {
        let text = |key: &str, default: &str| value.get(key).and_then(Value::as_str).unwrap_or(default).to_owned();
        let [(mic, mic_language), (speaker, speaker_language)] = SOURCE_LANGUAGES;
        Self {
            server: if value.get("server").and_then(Value::as_str) == Some(RealtimeServer::Bundled.as_str()) { RealtimeServer::Bundled } else { RealtimeServer::External },
            base_url: text("base_url", DEFAULT_BASE_URL),
            model: text("model", ""),
            vocabulary: Vocabulary::read(value.get("vocabulary").unwrap_or(&Value::Null)),
            silence_duration_ms: value.get("silence_duration_ms").and_then(Value::as_u64).and_then(|ms| u32::try_from(ms).ok()),
            vad_threshold_percent: value.get("vad_threshold").and_then(vad_threshold_percent),
            mic: RealtimeInput::read(value.get(mic).unwrap_or(&Value::Null), mic_language),
            speaker: RealtimeInput::read(value.get(speaker).unwrap_or(&Value::Null), speaker_language),
        }
    }
    fn to_stored(&self) -> Value {
        let mut result = Map::new();
        result.insert("version".into(), 1.into());
        result.insert("server".into(), self.server.as_str().into());
        result.insert("base_url".into(), self.base_url.clone().into());
        result.insert("model".into(), self.model.clone().into());
        result.insert("vocabulary".into(), self.vocabulary.to_value());
        if let Some(ms) = self.silence_duration_ms {
            result.insert("silence_duration_ms".into(), u64::from(ms).into());
        }
        if let Some(percent) = self.vad_threshold_percent {
            result.insert("vad_threshold".into(), json!(f64::from(percent) / 100.0));
        }
        let [(mic, mic_language), (speaker, speaker_language)] = SOURCE_LANGUAGES;
        result.insert(mic.into(), self.mic.to_value(mic_language));
        result.insert(speaker.into(), self.speaker.to_value(speaker_language));
        Value::Object(result)
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// The engine Python ran and the core cannot: Seed-VC ended with the Python backend (decision 10).
pub const RETIRED_ENGINE: &str = "seed-vc";

/// The defaults of the direct voice settings, in the saved order. Python's default engine was
/// Seed-VC; RVC is the only one left (#391). `rvc_device`, `rvc_threads` (0: the worker chooses)
/// and `rvc_highpass` are the RVC worker's `--device`, `--threads` and `--highpass`; a file saved
/// before them takes these defaults, which are the worker's own.
pub fn default_direct() -> Value {
    json!({
        "mode": "passthrough", "runtime": "", "reference": "", "engine": "rvc", "rvc_runtime": "",
        "rvc_model": "", "rvc_index": "", "rvc_pitch": 0, "rvc_index_rate": 0.0,
        "rvc_device": "auto", "rvc_threads": 0, "rvc_highpass": true,
        "rvc_protect": 0.5, "rvc_filter_radius": 0, "rvc_rms_mix_rate": 1.0,
    })
}

/// The fields 0.5 added to the direct voice settings (the RVC worker's options).
const ADDED_IN_0_5: [&str; 3] = ["rvc_device", "rvc_threads", "rvc_highpass"];

/// The direct voice settings as `config.json` holds them: the fields 0.5 added are left out
/// while they hold their defaults, which a load fills in again. 0.4 refuses the whole value when
/// it finds a field it does not know, and would reset the model and index too; so a file saved
/// without those choices changed stays readable by 0.4. A changed choice is saved, and 0.4 then
/// still resets the value.
pub fn file_direct(value: &Value) -> Value {
    let defaults = default_direct();
    let mut value = value.clone();
    if let Value::Object(object) = &mut value {
        object.retain(|field, item| {
            !matches!(field.as_str(), "rvc_protect" | "rvc_filter_radius" | "rvc_rms_mix_rate")
                || item.as_f64() != defaults[field].as_f64()
        });
        for field in ADDED_IN_0_5 {
            if object.get(field) == defaults.get(field) {
                object.remove(field);
            }
        }
    }
    value
}

/// The fields 0.6 added to the speech settings: how VOICEVOX, AivisSpeech and SHAREVOX read
/// (the Scale fields of their AudioQuery, #392).
const VOICE_ADDED_IN_0_6: [&str; 12] = [
    "voicevox_speed", "voicevox_volume", "voicevox_pitch", "voicevox_intonation",
    "aivis_speed", "aivis_volume", "aivis_pitch", "aivis_intonation",
    "sharevox_speed", "sharevox_volume", "sharevox_pitch", "sharevox_intonation",
];

/// The fields in-app VOICEVOX added to the speech settings (ADR-019): where it synthesizes and how
/// it reads.
const VOICE_ADDED_FOR_IN_APP_VOICEVOX: [&str; 5] = ["voicevox_core_device", "voicevox_core_speed", "voicevox_core_volume", "voicevox_core_pitch", "voicevox_core_intonation"];

/// The fields Irodori-TTS v5's controls added to the speech settings (#1998): each role's voice
/// caption and tag, and the Japanese codec decoder.
const VOICE_ADDED_FOR_IRODORI_V5: [&str; 5] = ["japanese_codec_decoder", "japanese_voice_caption", "multilingual_voice_caption", "japanese_style_tag", "multilingual_style_tag"];

/// The fields in-app `irodori-cpu` added to the speech settings (ADR-031): precision, thread cap
/// and low-memory mode.
const VOICE_ADDED_FOR_IRODORI_CPU: [&str; 3] = ["irodori_cpu_precision", "irodori_cpu_threads", "irodori_cpu_low_memory"];

/// The speech settings as `config.json` holds them: the fields added since 0.6 (the AudioQuery
/// readings, in-app VOICEVOX, Irodori-TTS v5's controls, in-app `irodori-cpu`) are left out while
/// they hold their defaults, which a load fills in again. An earlier version refuses the whole
/// value when it finds a field it does not know and would reset every speech setting; so a file
/// saved without those values changed stays readable by it. A changed value is saved, and an
/// earlier version then still resets.
pub fn file_voice(value: &Value) -> Value {
    let defaults = astarot_tts::settings::VoiceSettings::default().to_value();
    let mut value = value.clone();
    if let Value::Object(object) = &mut value {
        // `retain` keeps the order of the other fields; `remove` would move the last field into
        // the place of each field it takes out.
        let added = || {
            VOICE_ADDED_IN_0_6
                .into_iter()
                .chain(VOICE_ADDED_FOR_IN_APP_VOICEVOX)
                .chain(VOICE_ADDED_FOR_IRODORI_V5)
                .chain(VOICE_ADDED_FOR_IRODORI_CPU)
        };
        object.retain(|field, item| !(added().any(|added| added == field) && Some(&*item) == defaults.get(field)));
    }
    value
}

/// The saved direct voice settings as they load: a Seed-VC engine saved by an earlier version
/// moves to RVC. The other fields stay, as 0.4 knew both engines ([`file_direct`]).
pub fn load_direct(value: &Value) -> Option<Value> {
    let mut value = value.clone();
    if value.get("engine").and_then(Value::as_str) == Some(RETIRED_ENGINE) {
        value["engine"] = json!("rvc");
    }
    normalize_direct(&value)
}

/// `DirectSettings.from_dict(...).to_dict()`, with RVC as the only engine.
pub fn normalize_direct(value: &Value) -> Option<Value> {
    let object = value.as_object()?;
    let Value::Object(mut result) = default_direct() else { unreachable!() };
    if object.keys().any(|k| !result.contains_key(k)) {
        return None;
    }
    for (key, item) in object {
        result.insert(key.clone(), item.clone());
    }
    let text_ok = |key: &str| {
        result[key].as_str().is_some_and(|s| s.chars().count() <= 4096 && !s.chars().any(|c| (c as u32) < 32))
    };
    let mode_ok = matches!(result["mode"].as_str(), Some("passthrough" | "converted"));
    let engine_ok = result["engine"].as_str() == Some("rvc");
    let texts_ok = ["runtime", "reference", "rvc_runtime", "rvc_model", "rvc_index"].iter().all(|k| text_ok(k));
    let pitch_ok = result["rvc_pitch"].as_i64().is_some_and(|p| result["rvc_pitch"].is_i64() && (-24..=24).contains(&p));
    let rate = &result["rvc_index_rate"];
    let rate_ok = rate.is_number() && rate.as_f64().is_some_and(|r| r.is_finite() && (0.0..=1.0).contains(&r));
    use astarot_voice_conversion::worker::{DEVICES, MAX_THREADS};
    let device_ok = result["rvc_device"].as_str().is_some_and(|d| DEVICES.contains(&d));
    let threads = &result["rvc_threads"];
    let threads_ok = threads.is_u64() && threads.as_u64().is_some_and(|n| n <= u64::from(MAX_THREADS));
    let adjustments_ok = result["rvc_protect"].as_f64().is_some_and(|x| (0.0..=0.5).contains(&x))
        && result["rvc_filter_radius"].as_u64().is_some_and(|x| x <= 7)
        && result["rvc_rms_mix_rate"].as_f64().is_some_and(|x| (0.0..=1.0).contains(&x));
    let highpass_ok = result["rvc_highpass"].is_boolean();
    (mode_ok && engine_ok && texts_ok && pitch_ok && rate_ok && device_ok && threads_ok && highpass_ok && adjustments_ok).then_some(Value::Object(result))
}

/// How the direct voice goes out: as the microphone hears it, or converted by RVC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DirectMode {
    #[default]
    Passthrough,
    Converted,
}

impl DirectMode {
    /// The mode's name, as the settings save it and the direct voice is started in.
    pub fn as_str(self) -> &'static str {
        match self {
            DirectMode::Passthrough => "passthrough",
            DirectMode::Converted => "converted",
        }
    }
}

/// `DIRECT_VOICE_SETTINGS` as its check ([`load_direct`]) keeps it (#1477): every field of
/// [`default_direct`], in its order. The check keeps the rules. This type reads the value the check
/// left, field by field: a field that is missing or of another type, which no checked value has,
/// reads as its default. It writes the form the check keeps, so the check passes it as it is.
///
/// The check keeps the pitch and the index rate as they were written (`1` stays `1`, and `0.50`
/// stays `0.50`), and the RVC worker is handed them so. This type keeps them as those numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectSettings {
    pub mode: DirectMode,
    /// Seed-VC's runtime and reference voice, as an earlier version saved them: kept for 0.4,
    /// which reads them.
    pub runtime: String,
    pub reference: String,
    /// `rvc`, the only engine left (#391).
    pub engine: String,
    /// The RVC runtime the user chose; empty for the one the app set up.
    pub rvc_runtime: String,
    pub rvc_model: String,
    /// Empty for none.
    pub rvc_index: String,
    /// In semitones, from -24 to 24.
    pub rvc_pitch: Number,
    /// From 0 to 1.
    pub rvc_index_rate: Number,
    /// The RVC worker's `--device`: one of `astarot_voice_conversion::worker::DEVICES`.
    pub rvc_device: String,
    /// The RVC worker's `--threads`; 0 lets the worker choose.
    pub rvc_threads: u32,
    /// The RVC worker's `--highpass`.
    pub rvc_highpass: bool,
    pub rvc_protect: Number,
    pub rvc_filter_radius: u8,
    pub rvc_rms_mix_rate: Number,
}

impl Default for DirectSettings {
    fn default() -> Self {
        Self::from_stored(&default_direct())
    }
}

impl SettingValue for DirectSettings {
    fn from_stored(value: &Value) -> Self {
        let defaults = default_direct();
        let field = |key: &str, of_type: fn(&Value) -> bool| value.get(key).filter(|item| of_type(item)).unwrap_or(&defaults[key]);
        let text = |key: &str| field(key, Value::is_string).as_str().unwrap_or_default().to_owned();
        let number = |key: &str| field(key, Value::is_number).as_number().cloned().unwrap_or_else(|| Number::from(0));
        Self {
            mode: if value["mode"] == "converted" { DirectMode::Converted } else { DirectMode::Passthrough },
            runtime: text("runtime"),
            reference: text("reference"),
            engine: text("engine"),
            rvc_runtime: text("rvc_runtime"),
            rvc_model: text("rvc_model"),
            rvc_index: text("rvc_index"),
            rvc_pitch: number("rvc_pitch"),
            rvc_index_rate: number("rvc_index_rate"),
            rvc_device: text("rvc_device"),
            rvc_threads: field("rvc_threads", Value::is_u64).as_u64().and_then(|threads| u32::try_from(threads).ok()).unwrap_or_default(),
            rvc_highpass: field("rvc_highpass", Value::is_boolean).as_bool().unwrap_or_default(),
            rvc_protect: number("rvc_protect"),
            rvc_filter_radius: value["rvc_filter_radius"].as_u64().and_then(|v| u8::try_from(v).ok()).unwrap_or_default(),
            rvc_rms_mix_rate: number("rvc_rms_mix_rate"),
        }
    }
    fn to_stored(&self) -> Value {
        json!({
            "mode": self.mode.as_str(),
            "runtime": self.runtime,
            "reference": self.reference,
            "engine": self.engine,
            "rvc_runtime": self.rvc_runtime,
            "rvc_model": self.rvc_model,
            "rvc_index": self.rvc_index,
            "rvc_pitch": Value::Number(self.rvc_pitch.clone()),
            "rvc_index_rate": Value::Number(self.rvc_index_rate.clone()),
            "rvc_device": self.rvc_device,
            "rvc_threads": self.rvc_threads,
            "rvc_highpass": self.rvc_highpass,
            "rvc_protect": self.rvc_protect,
            "rvc_filter_radius": self.rvc_filter_radius,
            "rvc_rms_mix_rate": self.rvc_rms_mix_rate,
        })
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary_rejects_controls_before_normalizing_whitespace() {
        for c in ('\0'..='\u{1f}').chain('\u{7f}'..='\u{9f}') {
            for term in [format!("{c}ab"), format!("a{c}b"), format!("ab={c}x"), format!("ab=x{c}y")] {
                assert_eq!(parse_term(&json!(term)), Err(Invalid::Term));
            }
        }
    }

    // #792: the built-in terms live in a data file (astarot-transcription's data/vrchat_terms.txt).
    // Each line keeps the rules of a user's term and is already in its canonical form, and no
    // written form is there twice: an edit of the file that breaks them fails here. How many
    // there are is not held to a number: a longer list only loses its last terms to the cap of
    // the merge when the user has many of their own.
    #[test]
    fn the_built_in_terms_keep_the_rules_of_a_term() {
        let terms = astarot_transcription::speechcpp::vrchat_terms();
        assert!(!terms.is_empty());
        let mut seen = std::collections::HashSet::new();
        for term in terms {
            assert_eq!(parse_term(&json!(term)).as_deref(), Ok(term.as_str()), "{term} is a canonical term");
            assert!(seen.insert(fold(written_form(term))), "{term} is there once");
        }
    }

    // #792: the built-in terms the user took out are kept by their written forms, made canonical
    // and told apart without regard to letter case. Nothing taken out leaves the member out, so a
    // version without it reads the settings as before.
    #[test]
    fn the_built_in_terms_taken_out_are_kept_and_left_out_when_there_are_none() {
        let saved = normalize_vocabulary(Some(&json!({ "terms": [], "removed": ["  Friends+ ", "friends+", "Known   User"] }))).unwrap();
        assert_eq!(saved, json!({ "builtin": true, "terms": [], "removed": ["Friends+", "Known User"] }));
        assert_eq!(normalize_vocabulary(Some(&json!({ "terms": [], "removed": [] }))).unwrap(), json!({ "builtin": true, "terms": [] }));
        assert_eq!(normalize_vocabulary(Some(&json!({ "terms": [], "removed": null }))).unwrap(), json!({ "builtin": true, "terms": [] }));
        for refused in [json!("Quest"), json!([3]), json!(["a=b"]), json!(["a,b"]), json!([""]), json!(["x".repeat(49)]),
            json!(vec!["x"; MAX_REMOVED + 1])] {
            assert_eq!(normalize_vocabulary(Some(&json!({ "terms": [], "removed": refused }))), Err(Invalid::Vocabulary), "{refused}");
        }
        let many: Vec<String> = (0..MAX_REMOVED).map(|i| format!("t{i}")).collect();
        assert_eq!(normalize_vocabulary(Some(&json!({ "removed": many }))).unwrap()["removed"].as_array().unwrap().len(), MAX_REMOVED);
    }

    // #792: the file the user writes out: the head, then the dictionary in use, as recognition
    // uses it. A built-in term taken out is not written.
    #[test]
    fn a_dictionary_file_holds_every_term_in_use() {
        use astarot_transcription::speechcpp::{merged_terms, vrchat_terms};
        let vocabulary = normalize_vocabulary(Some(&json!({ "terms": ["猫丸 = ねこまる", "Quest=くえすと"], "removed": ["Vket"] }))).unwrap();
        let text = vocabulary_file(&vocabulary);
        assert!(text.starts_with("# ASTAROT term dictionary"));
        let lines: Vec<&str> = text.lines().filter(|line| !line.starts_with('#')).collect();
        assert_eq!(lines, merged_terms(&vocabulary));
        assert_eq!(lines[..2], ["猫丸=ねこまる", "Quest=くえすと"], "the user's terms first");
        let shipped = |written: &str| vrchat_terms().iter().find(|term| term.split('=').next() == Some(written)).unwrap().as_str();
        assert!(lines.contains(&shipped("VRChat")), "a built-in term as it ships");
        assert!(!lines.contains(&shipped("Quest")), "a built-in term with changed readings is written once, changed");
        assert!(!lines.iter().any(|line| line.starts_with("Vket")), "a built-in term taken out is not in use");
        assert!(!lines.iter().any(|line| line.starts_with('-')));
        // Without the built-in terms, only the user's.
        let own = normalize_vocabulary(Some(&json!({ "builtin": false, "terms": ["猫丸=ねこまる"] }))).unwrap();
        assert_eq!(vocabulary_file(&own).lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>(), ["猫丸=ねこまる"]);
        let none = normalize_vocabulary(Some(&json!({ "builtin": false, "terms": [] }))).unwrap();
        assert!(vocabulary_file(&none).lines().all(|line| line.starts_with('#')), "nothing but the head");
    }

    // #2134: a line that starts with `#` is a note, so a term whose written form starts with `#`
    // (after any `\`) is written with one `\` more before it. The file reads back as the terms in
    // use, every one of them in its place.
    #[test]
    fn a_dictionary_file_reads_back_with_terms_that_start_with_a_hash() {
        use astarot_transcription::speechcpp::{merged_terms, terms_in};
        let own = normalize_vocabulary(Some(&json!({ "builtin": false,
            "terms": ["#tag=はっしゅたぐ", "#", "\\#odd=おっど", "\\back", "a#b", "猫丸=ねこまる"] }))).unwrap();
        let text = vocabulary_file(&own);
        let head = VOCABULARY_FILE_HEAD.lines().count();
        assert_eq!(text.lines().skip(head).collect::<Vec<_>>(), ["\\#tag=はっしゅたぐ", "\\#", "\\\\#odd=おっど", "\\back", "a#b", "猫丸=ねこまる"]);
        assert_eq!(terms_in(&text), merged_terms(&own));
        // With the built-in terms, one of them changed and one taken out.
        let all = normalize_vocabulary(Some(&json!({ "terms": ["#tag=はっしゅたぐ", "Quest=くえすと"], "removed": ["Vket"] }))).unwrap();
        assert_eq!(terms_in(&vocabulary_file(&all)), merged_terms(&all));
    }

    #[test]
    fn terms_are_canonical() {
        assert_eq!(parse_term(&json!("  Avatar   Name = あ , い ")).unwrap(), "Avatar Name=あ,い");
        assert!(parse_term(&json!("a,b")).is_err());
        assert!(parse_term(&json!("x=")).is_ok());
        let vocabulary = normalize_vocabulary(Some(&json!({ "terms": ["VRChat", "vrchat=ぶい"] }))).unwrap();
        assert_eq!(vocabulary, json!({ "builtin": true, "terms": ["VRChat"] }));
    }

    #[test]
    fn a_term_is_refused_one_past_each_limit() {
        // The limits count characters, not bytes.
        let term = |text: String| parse_term(&json!(text));
        assert!(term("あ".repeat(MAX_WRITTEN)).is_ok());
        assert!(term("あ".repeat(MAX_WRITTEN + 1)).is_err());
        let readings = |count: usize| vec!["か"; count].join(",");
        assert!(term(format!("x={}", readings(MAX_READINGS))).is_ok());
        assert!(term(format!("x={}", readings(MAX_READINGS + 1))).is_err());
        assert!(term(format!("x={}", "か".repeat(MAX_READING))).is_ok());
        assert!(term(format!("x={}", "か".repeat(MAX_READING + 1))).is_err());
        assert!(term("x=a,,b".into()).is_err(), "an empty reading");
        assert!(term("x=a=b".into()).is_err(), "a second =");
    }

    #[test]
    fn a_vocabulary_takes_up_to_its_limit_of_terms() {
        let terms = |count: usize| json!({ "terms": (0..count).map(|i| format!("w{i}")).collect::<Vec<_>>() });
        let full = normalize_vocabulary(Some(&terms(MAX_USER_TERMS))).unwrap();
        assert_eq!(full["terms"].as_array().map(Vec::len), Some(MAX_USER_TERMS));
        assert!(normalize_vocabulary(Some(&terms(MAX_USER_TERMS + 1))).is_err());
    }

    #[test]
    fn rvc_worker_choices_default_to_the_workers_own_and_are_checked() {
        let older = normalize_direct(&json!({ "mode": "converted", "engine": "rvc", "rvc_pitch": 3 })).unwrap();
        assert_eq!((&older["rvc_device"], &older["rvc_threads"], &older["rvc_highpass"]), (&json!("auto"), &json!(0), &json!(true)));
        let chosen = normalize_direct(&json!({ "rvc_device": "cpu", "rvc_threads": 4, "rvc_highpass": false })).unwrap();
        assert_eq!((&chosen["rvc_device"], &chosen["rvc_threads"], &chosen["rvc_highpass"]), (&json!("cpu"), &json!(4), &json!(false)));
        for bad in [
            json!({ "rvc_device": "gpu" }), json!({ "rvc_device": 1 }), json!({ "rvc_threads": -1 }), json!({ "rvc_threads": 65 }),
            json!({ "rvc_threads": 2.0 }), json!({ "rvc_threads": "2" }), json!({ "rvc_highpass": "on" }),
        ] {
            assert!(normalize_direct(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn rvc_adjustments_round_trip_without_changing_older_profiles() {
        let old = load_direct(&json!({"rvc_model":"voice.pth"})).unwrap();
        assert_eq!((&old["rvc_protect"],&old["rvc_filter_radius"],&old["rvc_rms_mix_rate"]),(&json!(0.5),&json!(0),&json!(1.0)));
        let changed = normalize_direct(&json!({"rvc_protect":0,"rvc_filter_radius":7,"rvc_rms_mix_rate":0.1})).unwrap();
        assert_eq!(load_direct(&file_direct(&changed)),Some(changed));
        for invalid in [json!({"rvc_protect":0.51}),json!({"rvc_filter_radius":2.5}),json!({"rvc_filter_radius":8}),json!({"rvc_rms_mix_rate":-0.1})] {
            assert!(normalize_direct(&invalid).is_none());
        }
    }

    #[test]
    fn the_file_leaves_out_unchanged_rvc_worker_choices_so_0_4_still_reads_it() {
        // #428: 0.4 refuses DIRECT_VOICE_SETTINGS with a field it does not know, and the model
        // and index went back to the defaults after a downgrade.
        let settings = normalize_direct(&json!({ "mode": "converted", "rvc_model": "a.pth", "rvc_index": "a.index" })).unwrap();
        let file = file_direct(&settings);
        for field in ADDED_IN_0_5 {
            assert!(file.get(field).is_none(), "{field}");
        }
        let fields_0_4 = ["mode", "runtime", "reference", "engine", "rvc_runtime", "rvc_model", "rvc_index", "rvc_pitch", "rvc_index_rate"];
        assert!(file.as_object().unwrap().keys().all(|k| fields_0_4.contains(&k.as_str())), "{file}");
        assert_eq!(load_direct(&file).unwrap(), settings, "loads back the same");
        // A changed choice is kept.
        let chosen = normalize_direct(&json!({ "rvc_device": "cpu", "rvc_threads": 0, "rvc_highpass": true })).unwrap();
        assert_eq!(file_direct(&chosen)["rvc_device"], "cpu");
        assert_eq!(load_direct(&file_direct(&chosen)).unwrap(), chosen);
    }

    #[test]
    fn the_file_leaves_out_unchanged_engine_readings_so_0_5_still_reads_it() {
        // 0.5 refuses VOICE_SETTINGS with a field it does not know, like 0.4 did with the direct
        // voice settings (#428), and would reset every speech setting after a downgrade.
        use astarot_tts::settings::VoiceSettings;
        let settings = VoiceSettings::from_value(&json!({ "japanese_engine": "aivis", "engine_voice_id": "1", "coeiroink_speed": "1.5" })).unwrap().to_value();
        let file = file_voice(&settings);
        for field in VOICE_ADDED_IN_0_6 {
            assert!(settings.get(field).is_some(), "{field} is a speech setting");
            assert!(file.get(field).is_none(), "{field}");
        }
        assert_eq!(file["coeiroink_speed"], "1.5", "fields 0.5 knows stay");
        assert_eq!(VoiceSettings::from_value(&file).unwrap().to_value(), settings, "loads back the same");
        // A changed value is kept.
        let chosen = VoiceSettings::from_value(&json!({ "aivis_speed": "1.25", "voicevox_pitch": "0.0" })).unwrap().to_value();
        assert_eq!(file_voice(&chosen)["aivis_speed"], "1.25");
        assert!(file_voice(&chosen).get("voicevox_pitch").is_none());
        assert_eq!(VoiceSettings::from_value(&file_voice(&chosen)).unwrap().to_value(), chosen);
        // In-app VOICEVOX's fields too (ADR-019): left out at their defaults, kept when chosen.
        for field in VOICE_ADDED_FOR_IN_APP_VOICEVOX {
            assert!(settings.get(field).is_some() && file.get(field).is_none(), "{field}");
        }
        let cpu = VoiceSettings::from_value(&json!({ "voicevox_core_device": "cpu", "voicevox_core_speed": "1.0" })).unwrap().to_value();
        assert_eq!(file_voice(&cpu)["voicevox_core_device"], "cpu");
        assert!(file_voice(&cpu).get("voicevox_core_speed").is_none());
        // Irodori-TTS v5's voice caption and tag too (#1998).
        for field in VOICE_ADDED_FOR_IRODORI_V5 {
            assert!(settings.get(field).is_some() && file.get(field).is_none(), "{field}");
        }
        let described = VoiceSettings::from_value(&json!({ "japanese_voice_caption": "低い声", "multilingual_style_tag": "" })).unwrap().to_value();
        assert_eq!(file_voice(&described)["japanese_voice_caption"], "低い声");
        assert!(file_voice(&described).get("multilingual_style_tag").is_none());
        assert_eq!(VoiceSettings::from_value(&file_voice(&described)).unwrap().to_value(), described);
    }

    #[test]
    fn a_saved_seed_vc_engine_loads_as_rvc_and_a_new_one_is_refused() {
        let saved = json!({ "mode": "converted", "engine": "seed-vc", "runtime": "/seed", "rvc_model": "a.pth" });
        let loaded = load_direct(&saved).unwrap();
        assert_eq!((loaded["mode"].clone(), loaded["engine"].clone(), loaded["runtime"].clone()), (json!("converted"), json!("rvc"), json!("/seed")));
        assert_eq!(normalize_direct(&saved), None);
        assert_eq!(default_direct()["engine"], "rvc");
    }

    #[test]
    fn the_speech_detection_threshold_is_left_out_unless_chosen() {
        // Left out, nothing is sent and the server's own threshold applies (#392).
        assert!(normalize_realtime(&json!({})).unwrap().get("vad_threshold").is_none());
        assert!(normalize_realtime(&json!({ "vad_threshold": null })).unwrap().get("vad_threshold").is_none());
        for chosen in [0.05, 0.3, 0.5, 0.95] {
            assert_eq!(normalize_realtime(&json!({ "vad_threshold": chosen })).unwrap()["vad_threshold"], chosen);
        }
        for bad in [json!(0.0), json!(0.04), json!(0.96), json!(1), json!(0.333), json!("0.5"), json!(-0.5), json!(true)] {
            assert_eq!(normalize_realtime(&json!({ "vad_threshold": bad })), Err(Invalid::VadThreshold), "{bad}");
        }
    }

    #[test]
    fn the_silence_that_ends_an_utterance_is_left_out_unless_chosen() {
        // Left out, the file stays as 0.4 reads it and the default applies (#556). A chosen
        // value stays as chosen, the former defaults of 400 ms and 500 ms too.
        let defaults = normalize_realtime(&json!({})).unwrap();
        assert!(defaults.get("silence_duration_ms").is_none(), "{defaults}");
        assert!(normalize_realtime(&json!({ "silence_duration_ms": null })).unwrap().get("silence_duration_ms").is_none());
        for chosen in [300, 350, 400, 500] {
            assert_eq!(normalize_realtime(&json!({ "silence_duration_ms": chosen })).unwrap()["silence_duration_ms"], chosen);
        }
        for bad in [json!(99), json!(2001), json!(300.5), json!("300"), json!(-1), json!(true)] {
            assert_eq!(normalize_realtime(&json!({ "silence_duration_ms": bad })), Err(Invalid::Silence), "{bad}");
        }
    }

    #[test]
    fn endpoints_keep_exact_integers() {
        let endpoint = json!({ "cookie": "42", "serial": "18446744073709551615", "name": "alsa", "media_class": "Audio/Source" });
        assert!(normalize_endpoint(&endpoint, "mic").is_ok());
        assert!(normalize_endpoint(&endpoint, "speaker").is_err());
        let too_big = json!({ "cookie": "4294967296", "serial": "1", "name": "a", "media_class": "Audio/Source" });
        assert!(normalize_endpoint(&too_big, "mic").is_err());
    }

    #[test]
    fn an_endpoint_number_is_written_in_plain_digits() {
        // `u128::from_str` takes a leading +, so the digits are checked before it.
        let endpoint = |cookie: &str| json!({ "cookie": cookie, "serial": "1", "name": "alsa", "media_class": "Audio/Source" });
        for kept in ["0", "5"] {
            assert!(normalize_endpoint(&endpoint(kept), "mic").is_ok(), "{kept:?}");
        }
        for refused in ["+5", "", "05", "5 ", "-0"] {
            assert!(normalize_endpoint(&endpoint(refused), "mic").is_err(), "{refused:?}");
        }
    }

    #[test]
    fn speech_on_the_managed_route_goes_to_the_routes_tts_input() {
        assert_eq!(astarot_tts::settings::MANAGED_TTS, astarot_audio_routing::graph::TTS_SINK);
    }

    #[test]
    fn an_endpoint_is_refused_without_a_name_or_when_it_is_one_of_the_app_s_own() {
        let endpoint = |name: &str| json!({ "cookie": "1", "serial": "1", "name": name, "media_class": "Audio/Source" });
        assert!(normalize_endpoint(&endpoint(&"a".repeat(512)), "mic").is_ok());
        let long = "a".repeat(513);
        let mut refused = vec!["", "a\0b", &long, "astarot.managed.tts", "astarot.source-bridge.mic", "astarot.asr.capture.mic"];
        // The names of 0.6.0 and earlier were refused only while READS_LEGACY_NAMES was on (ADR-014, 2.11).
        if astarot_app_identity::audio_route::READS_LEGACY_NAMES {
            refused.extend(["vrct.managed.tts", "vrct.source-bridge.mic", "vrct.asr.capture.mic"]);
        } else {
            for legacy in ["vrct.managed.tts", "vrct.source-bridge.mic", "vrct.asr.capture.mic"] {
                assert!(normalize_endpoint(&endpoint(legacy), "mic").is_ok(), "{legacy}");
            }
        }
        for name in refused {
            assert_eq!(normalize_endpoint(&endpoint(name), "mic"), Err(Invalid::CaptureEndpoint), "{}", name.len());
        }
    }

    #[test]
    fn realtime_settings_keep_the_model_and_refuse_an_unknown_version_or_server() {
        let with = |field: &str, value: Value| {
            let mut settings = json!({});
            settings[field] = value;
            normalize_realtime(&settings)
        };
        let model = |name: &str| with("model", json!(name)).map(|settings| settings["model"].clone());
        for kept in ["large v3".to_string(), "あ".repeat(200)] {
            assert_eq!(model(&kept), Ok(json!(kept)));
        }
        for refused in ["あ".repeat(201), "a\u{1f}".into(), "a\nb".into()] {
            assert_eq!(model(&refused), Err(Invalid::Model), "{}", refused.chars().count());
        }
        assert!(with("version", json!(1)).is_ok());
        assert_eq!(with("version", json!(2)), Err(Invalid::Version));
        assert_eq!(with("server", json!("remote")), Err(Invalid::Server));
    }

    #[test]
    fn a_source_follows_the_device_page_unless_a_device_is_pinned_or_it_says_otherwise() {
        // #1510: the realtime captions listen to the Device page's choice by default. A file saved
        // before keeps a device it pinned as the override; one that followed the system default, or
        // had no input chosen, follows the Device page. Only an override of the system default
        // writes the key, so the versions before read the rest as they wrote it.
        let pinned = json!({ "cookie": "1", "serial": "2", "name": "usb_mic", "media_class": "Audio/Source" });
        let row = |mic: Value| normalize_realtime(&json!({ "mic": mic })).unwrap()["mic"].clone();
        for saved in [json!({}), json!({ "follow_default": true }), json!({ "endpoint": null, "follow_default": false })] {
            let normalized = row(saved.clone());
            assert!(follows_devices(&normalized) && normalized.get("follow_devices").is_none(), "{saved}");
        }
        let kept = row(json!({ "endpoint": pinned, "follow_default": false }));
        assert!(!follows_devices(&kept) && kept.get("follow_devices").is_none());
        assert_eq!(kept["endpoint"], pinned, "the pinned device stays as the override");
        let system_default = row(json!({ "follow_default": true, "follow_devices": false }));
        assert!(!follows_devices(&system_default));
        assert_eq!(system_default["follow_devices"], false);
        let following_with_a_pin = row(json!({ "endpoint": pinned, "follow_devices": true }));
        assert!(follows_devices(&following_with_a_pin));
        assert_eq!(following_with_a_pin["follow_devices"], true);
        // Null is read as without it: the device decides.
        assert_eq!(row(json!({ "endpoint": pinned, "follow_default": false, "follow_devices": null })), kept);
        assert_eq!(row(json!({ "follow_devices": null })), row(json!({})));
        assert_eq!(normalize_realtime(&json!({ "mic": { "follow_devices": "yes" } })), Err(Invalid::SourceSettings));
    }

    #[test]
    fn a_direct_voice_path_may_hold_spaces_but_no_control_character() {
        let model = |path: &str| normalize_direct(&json!({ "rvc_model": path })).map(|settings| settings["rvc_model"].clone());
        for kept in ["C:/Program Files/voice.pth".to_string(), "a".repeat(4096)] {
            assert_eq!(model(&kept), Some(json!(kept)));
        }
        for refused in ["a".repeat(4097), "a\nb".into(), "a\u{1f}".into()] {
            assert_eq!(model(&refused), None, "{}", refused.len());
        }
    }

    // Properties of the normalizers (#550): what is saved is the canonical form, so normalizing it
    // again changes nothing, and a value that passes keeps the limits Python kept.
    mod properties {
        use super::super::*;
        use proptest::prelude::*;

        /// Text of terms: letters, kana, spaces, the separators and a control character now and then.
        fn term_text() -> impl Strategy<Value = String> {
            "[ a-zA-Zあいうえおカキ=,\\t]{0,60}"
        }

        fn written() -> impl Strategy<Value = String> {
            "[a-zA-Zあい][a-zA-Zあい ]{0,10}"
        }

        proptest! {
            #[test]
            fn a_term_is_its_own_canonical_form(text in term_text()) {
                if let Ok(term) = parse_term(&json!(text)) {
                    prop_assert_eq!(parse_term(&json!(term.clone())), Ok(term.clone()));
                    prop_assert_eq!(term.trim(), term.as_str());
                    let (written, readings) = term.split_once('=').map_or((term.as_str(), None), |(w, r)| (w, Some(r)));
                    prop_assert!((1..=MAX_WRITTEN).contains(&written.chars().count()));
                    prop_assert!(!written.contains("  ") && !written.contains(','));
                    if let Some(readings) = readings {
                        let readings: Vec<&str> = readings.split(',').collect();
                        prop_assert!(readings.len() <= MAX_READINGS);
                        prop_assert!(readings.iter().all(|r| !r.is_empty() && r.chars().count() <= MAX_READING && r.trim() == *r));
                    }
                    prop_assert!(!term.chars().any(char::is_control));
                }
            }

            #[test]
            fn a_vocabulary_is_its_own_canonical_form(builtin in any::<bool>(), terms in prop::collection::vec(term_text(), 0..120)) {
                let value = json!({ "builtin": builtin, "terms": terms });
                if let Ok(vocabulary) = normalize_vocabulary(Some(&value)) {
                    prop_assert_eq!(normalize_vocabulary(Some(&vocabulary)), Ok(vocabulary.clone()));
                    prop_assert_eq!(&vocabulary["builtin"], &json!(builtin));
                    let kept = vocabulary["terms"].as_array().unwrap();
                    prop_assert!(kept.len() <= MAX_USER_TERMS);
                    let folded: std::collections::HashSet<String> = kept.iter().map(|t| fold(written_form(t.as_str().unwrap()))).collect();
                    prop_assert_eq!(folded.len(), kept.len(), "one term per written form");
                } else {
                    // Refused only for too many terms or a term that is refused on its own.
                    prop_assert!(terms.len() > MAX_USER_TERMS || terms.iter().any(|t| parse_term(&json!(t)).is_err()));
                }
            }

            #[test]
            fn the_same_written_form_in_another_case_is_kept_once(word in written(), reading in "[あいう]{1,4}") {
                let upper = word.to_uppercase();
                let value = json!({ "terms": [word.clone(), format!("{upper}={reading}")] });
                let vocabulary = normalize_vocabulary(Some(&value)).unwrap();
                let first = parse_term(&json!(word)).unwrap();
                prop_assert_eq!(&vocabulary["terms"], &json!([first]), "the first one wins");
            }

            #[test]
            fn terms_with_different_written_forms_are_all_kept_in_order(
                words in prop::collection::btree_set("[a-z]{1,8}", 0..20),
                readings in prop::collection::vec(prop::option::of("[あいう]{1,4}"), 20),
            ) {
                let terms: Vec<String> =
                    words.iter().zip(&readings).map(|(w, r)| r.as_ref().map_or(w.clone(), |r| format!("{w}={r}"))).collect();
                let vocabulary = normalize_vocabulary(Some(&json!({ "terms": terms }))).unwrap();
                prop_assert_eq!(&vocabulary["terms"], &json!(terms));
            }

            #[test]
            fn an_endpoint_keeps_its_integers_exactly(cookie in any::<u32>(), serial in any::<u64>(), mic in any::<bool>(), name in "[a-z][a-z0-9_.]{0,30}") {
                let (source, class) = if mic { ("mic", "Audio/Source") } else { ("speaker", "Audio/Sink") };
                let endpoint = json!({ "cookie": cookie.to_string(), "serial": serial.to_string(), "name": name, "media_class": class });
                let normalized = normalize_endpoint(&endpoint, source).unwrap();
                prop_assert_eq!(&normalized, &endpoint);
                prop_assert_eq!(normalize_endpoint(&normalized, source), Ok(normalized.clone()));
                // The other source's media class, a leading zero and a number past the type are refused.
                let other = if mic { "speaker" } else { "mic" };
                prop_assert!(normalize_endpoint(&endpoint, other).is_err());
                let mut padded = endpoint.clone();
                padded["serial"] = json!(format!("0{serial}"));
                prop_assert!(normalize_endpoint(&padded, source).is_err());
                let mut past = endpoint;
                past["cookie"] = json!((u64::from(cookie) + (1u64 << 32)).to_string());
                prop_assert!(normalize_endpoint(&past, source).is_err());
            }

            #[test]
            fn realtime_settings_are_their_own_canonical_form(
                bundled in any::<bool>(),
                start in any::<bool>(),
                port in 1u16..,
                silence in prop::option::of(0u64..2500),
                mic_language in prop::sample::select(vec![
                    "ja", "en", "auto", "zh-Hans", "pt-BR", "yue", "JA", "e", "abcd", "en-U", "en-", "en-a_b", "EN-US", "en-abcdefghi",
                ]),
                follow in any::<bool>(),
                devices in prop::option::of(any::<bool>()),
                preset in prop::option::of(any::<bool>()),
                threshold in prop::option::of(VAD_THRESHOLD_PERCENT),
            ) {
                let mut value = json!({
                    "server": if bundled { "bundled" } else { "external" }, "start_server": start,
                    "base_url": format!("http://127.0.0.1:{port}"),
                    "mic": { "language": mic_language, "follow_default": follow },
                });
                if let Some(percent) = threshold {
                    value["vad_threshold"] = json!(f64::from(percent) / 100.0);
                }
                if let Some(devices) = devices {
                    value["mic"]["follow_devices"] = json!(devices);
                }
                if let Some(preset) = preset {
                    value["mic"]["follow_preset"] = json!(preset);
                }
                if let Some(ms) = silence {
                    value["silence_duration_ms"] = json!(ms);
                }
                let bad_silence = silence.is_some_and(|ms| !SILENCE_DURATION_MS.contains(&ms));
                let bad_language = ["JA", "e", "abcd", "en-U", "en-", "en-a_b", "EN-US", "en-abcdefghi"].contains(&mic_language);
                match normalize_realtime(&value) {
                    Ok(settings) => {
                        prop_assert!(!bad_silence && !bad_language);
                        prop_assert_eq!(normalize_realtime(&settings), Ok(settings.clone()));
                        // The switches always start the bundled servers (#1396): a saved choice is left out.
                        prop_assert!(settings.get("start_server").is_none());
                        // A row whose language nobody chose follows its preset, and is saved as the
                        // versions before saved it. A choice of that same language is marked.
                        let follows_preset = preset.unwrap_or(mic_language == "ja");
                        prop_assert_eq!(&settings["mic"]["language"], &json!(if follows_preset { "ja" } else { mic_language }));
                        prop_assert_eq!(settings["mic"].get("follow_preset"), (!follows_preset && mic_language == "ja").then_some(&json!(false)));
                        prop_assert_eq!(&settings["speaker"]["language"], &json!("auto"));
                        prop_assert_eq!(settings.get("silence_duration_ms").and_then(Value::as_u64), silence);
                        // Without a device pinned here, a row follows the Device page unless it says not
                        // to, and only that is written (#1510).
                        prop_assert_eq!(follows_devices(&settings["mic"]), devices.unwrap_or(true));
                        prop_assert_eq!(settings["mic"].get("follow_devices"), (devices == Some(false)).then_some(&json!(false)));
                        prop_assert!(follows_devices(&settings["speaker"]) && settings["speaker"].get("follow_devices").is_none());
                        // The type reads the form the check keeps and writes the same bytes (#1477).
                        let typed = RealtimeAsrSettings::from_stored(&settings);
                        prop_assert_eq!(typed.to_stored().to_string(), settings.to_string());
                        prop_assert_eq!(typed.mic.follow_devices, devices.unwrap_or(true));
                        prop_assert_eq!(&typed.mic.language, &if follows_preset { InputLanguage::Preset } else { InputLanguage::Chosen(mic_language.into()) });
                        prop_assert_eq!(&typed.speaker.language, &InputLanguage::Preset);
                        prop_assert_eq!(typed.vad_threshold_percent, threshold);
                    }
                    Err(code) => prop_assert!(bad_silence || bad_language, "{code:?}"),
                }
            }

            #[test]
            fn direct_voice_settings_survive_the_file_0_4_reads(
                converted in any::<bool>(),
                pitch in -24i64..=24,
                rate in 0.0f64..=1.0,
                device in prop::sample::select(astarot_voice_conversion::worker::DEVICES.to_vec()),
                threads in 0u64..=u64::from(astarot_voice_conversion::worker::MAX_THREADS),
                highpass in any::<bool>(),
                model in "[a-zA-Z0-9_./]{0,40}",
                seed_vc in any::<bool>(),
            ) {
                let value = json!({
                    "mode": if converted { "converted" } else { "passthrough" }, "rvc_pitch": pitch, "rvc_index_rate": rate,
                    "rvc_device": device, "rvc_threads": threads, "rvc_highpass": highpass, "rvc_model": model,
                });
                let settings = normalize_direct(&value).unwrap();
                prop_assert_eq!(normalize_direct(&settings), Some(settings.clone()));
                // The file leaves out what 0.4 does not know while it holds its default, and loads
                // back the same.
                let file = file_direct(&settings);
                prop_assert_eq!(load_direct(&file), Some(settings.clone()));
                for field in ADDED_IN_0_5 {
                    prop_assert_eq!(file.get(field).is_some(), settings[field] != default_direct()[field], "{}", field);
                }
                // A Seed-VC engine an earlier version saved loads as RVC with the rest kept.
                if seed_vc {
                    let mut older = file.clone();
                    older["engine"] = json!(RETIRED_ENGINE);
                    prop_assert_eq!(load_direct(&older), Some(settings));
                    prop_assert_eq!(normalize_direct(&older), None);
                }
            }

            #[test]
            fn direct_voice_values_out_of_range_are_refused(pitch in prop_oneof![-1000i64..-24, 25i64..1000], rate in prop_oneof![-10.0f64..-0.0001, 1.0001f64..10.0]) {
                prop_assert_eq!(normalize_direct(&json!({ "rvc_pitch": pitch })), None);
                prop_assert_eq!(normalize_direct(&json!({ "rvc_index_rate": rate })), None);
                prop_assert_eq!(normalize_direct(&json!({ "unknown": true })), None);
            }
        }
    }
}
