//! Validated speech settings. Chat and microphone speech are separately opt-in.
//!
//! Legacy fields are strings. The optional language map selects configured model profiles.
//! Unknown keys are rejected and missing keys take the defaults below.

use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use astarot_voicevox::protocol::Device;

/// What in-app VOICEVOX is asked for to read a message: the device and the voice (a style id),
/// whose voice model the worker loads. A worker started for another device or voice model is
/// started again for it (`InAppVoicevox`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoicevoxAsk {
    pub device: Device,
    pub style: u32,
}

/// Numerical precision for `irodori-cpu` (`--precision`, ADR-031).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IrodoriPrecision {
    #[default]
    Int8,
    Bf16,
    F32,
}

impl IrodoriPrecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Int8 => "int8",
            Self::Bf16 => "bf16",
            Self::F32 => "f32",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "int8" => Some(Self::Int8),
            "bf16" => Some(Self::Bf16),
            "f32" => Some(Self::F32),
            _ => None,
        }
    }
}

/// What in-app `irodori-cpu` is asked for to start its worker (ADR-031). A worker started with
/// different parameters is restarted before the next message is synthesized.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrodoriCpuAsk {
    pub precision: IrodoriPrecision,
    /// `None` lets ASTAROT choose a default thread cap (`resolved_irodori_cpu_threads`).
    pub threads: Option<u32>,
    pub low_memory: bool,
}

/// The thread count passed to `irodori-cpu worker --threads`: an explicit setting (`1..=64`), or
/// half the host's available logical CPUs capped to `1..=8` so VRChat, ASR and RVC keep headroom.
pub fn resolved_irodori_cpu_threads(threads: Option<u32>) -> u32 {
    match threads {
        Some(n) => n.clamp(1, 64),
        None => (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 2).clamp(1, 8) as u32,
    }
}

use crate::error::TtsError;
use crate::events::{Source, SpeechMessageEvent};
use crate::model_options::{SynthesisOptions, SAFE_SEED_MAX};
use crate::code::Code;

/// A settings or request problem. The message is for developers only; it never
/// reaches status, logs or the UI, because a caller may have put input in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsError(pub &'static str);

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for SettingsError {}

impl From<SettingsError> for TtsError {
    fn from(error: SettingsError) -> Self {
        TtsError::Unavailable(error.0)
    }
}

/// Python's `str.isspace()`: Unicode White_Space plus the four ASCII separators.
pub(crate) fn py_is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python's `str.strip()` emptiness test.
pub(crate) fn is_blank(value: &str) -> bool {
    value.chars().all(py_is_space)
}

/// Control characters other than line breaks and tabs, or DEL.
pub(crate) fn has_unsafe_control(value: &str) -> bool {
    value.chars().any(|c| ((c as u32) < 32 && !matches!(c, '\r' | '\n' | '\t')) || c as u32 == 127)
}

fn has_control(value: &str) -> bool {
    value.chars().any(|c| (c as u32) < 32)
}

/// The longest voice caption a role keeps, in characters (#1998). speech.cpp takes at most 256
/// tokens of Irodori-TTS v5's caption and refuses a longer one itself
/// ([`crate::Code::TtsVoiceCaptionRefused`]). How many characters that is depends on the script:
/// about 470 of Japanese in kana and kanji, while 500 kanji alone are 389 tokens and 500 digits 504.
pub const VOICE_CAPTION_MAX_CHARS: usize = 500;

/// The longest tag a role puts before its text, in characters, without the brackets (#1998).
pub const STYLE_TAG_MAX_CHARS: usize = 100;

/// A voice caption: at most [`VOICE_CAPTION_MAX_CHARS`] characters without control characters
/// other than line breaks and tabs, as the instructions. Blank is none.
pub fn valid_voice_caption(caption: &str) -> bool {
    caption.chars().count() <= VOICE_CAPTION_MAX_CHARS && !has_unsafe_control(caption)
}

/// The words of a free tag, which the text is sent after in square brackets
/// (`[calm, measured narration]`): one line of at most [`STYLE_TAG_MAX_CHARS`] characters,
/// without brackets, which would end it or open another, or the angle brackets of a scoped tag
/// (`<whisper>`). Blank is none.
pub fn valid_style_tag(tag: &str) -> bool {
    tag.chars().count() <= STYLE_TAG_MAX_CHARS && !tag.chars().any(|c| (c as u32) < 32 || c as u32 == 127 || matches!(c, '[' | ']' | '<' | '>'))
}

/// Whether `host` names this PC (`localhost`, `127.0.0.0/8`, or `::1`), with or without IPv6
/// brackets or a trailing root dot.
pub fn is_loopback_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Accept a speech server or installed engine URL under ASTAROT's shared client network policy
/// (ADR-030): plain `http://` to this PC or the LAN (RFC 1918, link-local, IPv6 ULA, `.local`),
/// or `https://` to any valid host, with an optional base path prefix. Query strings, fragments,
/// userinfo, backslashes, control characters, and plain HTTP outside this PC and the LAN (including
/// `100.64.0.0/10`) are refused.
pub fn local_url(value: &str) -> Result<String, SettingsError> {
    const INVALID: SettingsError = SettingsError("Use http:// for a local or LAN server, or https://");
    let trimmed = value.trim();
    let trimmed = trimmed.strip_suffix('?').unwrap_or(trimmed);
    if trimmed.is_empty() || trimmed.contains('?') {
        return Err(INVALID);
    }
    let parsed = astarot_net_transport::Url::parse(trimmed).map_err(|_| INVALID)?;
    if parsed.host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_unspecified()) {
        return Err(INVALID);
    }
    let path = parsed.target.trim_end_matches('/');
    let host_lower = parsed.host.to_ascii_lowercase();
    if parsed.tls {
        let host = if host_lower.contains(':') { format!("[{host_lower}]") } else { host_lower };
        let authority = if parsed.port == 443 { host } else { format!("{host}:{}", parsed.port) };
        Ok(format!("https://{authority}{path}"))
    } else {
        let host = if host_lower.trim_end_matches('.') == "localhost" {
            "127.0.0.1".to_owned()
        } else if host_lower.contains(':') {
            format!("[{host_lower}]")
        } else {
            host_lower
        };
        Ok(format!("http://{host}:{}{path}", parsed.port))
    }
}

/// Accept only a plain loopback HTTP server without a base path, for bundled speech.cpp processes.
pub fn loopback_url(value: &str) -> Result<String, SettingsError> {
    const INVALID: SettingsError = SettingsError("Use http://127.0.0.1:PORT (local server only)");
    let canonical = local_url(value)?;
    let parsed = astarot_net_transport::Url::parse(&canonical).map_err(|_| INVALID)?;
    if parsed.tls || !is_loopback_host(&parsed.host) || parsed.target != "/" {
        return Err(INVALID);
    }
    Ok(canonical)
}

/// Explicit language selection; never guessed from a script, never `auto`.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("Japanese", "ja"),
    ("English", "en"),
    ("Chinese", "zh"),
    ("Korean", "ko"),
    ("Chinese Simplified", "zh"),
    ("Chinese Traditional", "zh"),
    ("German", "de"),
    ("French", "fr"),
    ("Russian", "ru"),
    ("Portuguese", "pt"),
    ("Spanish", "es"),
    ("Italian", "it"),
];

/// The speech.cpp language tag for a UI language name or a tag.
pub fn language_tag(language: &str) -> Result<&'static str, SettingsError> {
    LANGUAGES.iter().find(|(name, tag)| *tag == language || *name == language).map(|(_, tag)| *tag).ok_or(SettingsError("Unsupported or unknown speech language"))
}

/// Which platform's rules apply. Windows has no managed route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Other
        }
    }
}

/// Gives a running bundled server's base URL for a role.
pub type ServerResolver<'a> = &'a dyn Fn(&str) -> Result<String, TtsError>;

/// Engines that can read Japanese. The installed engines (ADR-008): the app only connects to
/// one on this PC; it never installs, starts or bundles one. In-app VOICEVOX
/// ([`VOICEVOX_CORE`], ADR-019) and Linux CPU-only `irodori-cpu` ([`IRODORI_CPU`], ADR-031)
/// run in the app's own workers.
pub const ENGINES: &[&str] = &["speechcpp", "voicevox", "coeiroink", "aivis", "sharevox", VOICEVOX_CORE, IRODORI_CPU];

/// In-app VOICEVOX (ADR-019): VOICEVOX CORE in `astarot-voicevox-worker`, with the runtime and the
/// voice models downloaded after consent. Not an installed engine: it has no URL.
pub const VOICEVOX_CORE: &str = "voicevox_core";

/// In-app `irodori-cpu` (ADR-031): Linux CPU-only Irodori-TTS v5 worker (`irodori-cpu worker`).
/// Not an installed engine: it has no URL.
pub const IRODORI_CPU: &str = "irodori_cpu";

/// The speech.cpp engine.
pub const SPEECHCPP: &str = "speechcpp";

/// Non-negative 32-bit signed integer (`0..=2_147_483_647`) as plain ASCII digits, for a
/// VOICEVOX-family or COEIROINK style id.
pub(crate) fn parse_style_id(part: &str) -> Option<u32> {
    if !(1..=10).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse::<u32>().ok().filter(|&id| id <= i32::MAX as u32)
}

/// A style id (`0..=2_147_483_647`, plain ASCII digits), or `[0-9A-Fa-f-]{1,64}:<style_id>`:
/// a style id, or a speaker UUID and style id.
pub fn valid_engine_voice_id(id: &str) -> bool {
    match id.split_once(':') {
        None => parse_style_id(id).is_some(),
        Some((speaker, style)) => (1..=64).contains(&speaker.len()) && speaker.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') && parse_style_id(style).is_some(),
    }
}

/// A voice saved for an installed engine: its id plus the names it had, to
/// find it again if an engine update changes the id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineVoice {
    pub id: String,
    pub speaker: String,
    pub style: String,
}

/// The sample rates COEIROINK's `outputSamplingRate` is offered with.
pub const COEIROINK_RATES: [u32; 4] = [16_000, 24_000, 44_100, 48_000];

/// How COEIROINK v2 reads (`/v1/synthesis`): every field is required by the engine.
/// The defaults are the values the app sent before they could be set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoeiroinkParams {
    pub speed: f64,
    pub volume: f64,
    pub pitch: f64,
    pub intonation: f64,
    /// Silence before and after the speech, in seconds.
    pub pre_phoneme: f64,
    pub post_phoneme: f64,
    pub sampling_rate: u32,
}

// Only built from validated, finite numbers.
impl Eq for CoeiroinkParams {}

impl Default for CoeiroinkParams {
    fn default() -> Self {
        Self { speed: 1.0, volume: 1.0, pitch: 0.0, intonation: 1.0, pre_phoneme: 0.1, post_phoneme: 0.1, sampling_rate: 24_000 }
    }
}

/// `(field, minimum, maximum)` of the saved COEIROINK numbers.
const COEIROINK_RANGES: [(&str, f64, f64); 6] = [
    ("coeiroink_speed", 0.5, 2.0),
    ("coeiroink_volume", 0.0, 2.0),
    ("coeiroink_pitch", -0.15, 0.15),
    ("coeiroink_intonation", 0.0, 2.0),
    ("coeiroink_pre_phoneme", 0.0, 1.5),
    ("coeiroink_post_phoneme", 0.0, 1.5),
];

/// The engines whose reading is set with the Scale fields of an AudioQuery: those with the VOICEVOX
/// API, and in-app VOICEVOX.
pub const AUDIO_QUERY_ENGINES: [&str; 4] = ["voicevox", "aivis", "sharevox", VOICEVOX_CORE];

/// How an engine with the VOICEVOX API reads: the Scale fields of its AudioQuery, the only part
/// of the query the app may change (ADR-008 5.2). The defaults are the engine's own, and a field
/// left at its default is not written, so a query whose fields are all at their defaults goes back
/// to the engine byte for byte, as before these could be set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioQueryScales {
    pub speed: f64,
    pub volume: f64,
    pub pitch: f64,
    pub intonation: f64,
}

// Only built from validated, finite numbers.
impl Eq for AudioQueryScales {}

impl Default for AudioQueryScales {
    fn default() -> Self {
        Self { speed: 1.0, volume: 1.0, pitch: 0.0, intonation: 1.0 }
    }
}

impl AudioQueryScales {
    /// `(AudioQuery field, value)` of the fields set away from their default.
    pub fn changed(&self) -> Vec<(&'static str, f64)> {
        let defaults = Self::default();
        [("speedScale", self.speed, defaults.speed), ("volumeScale", self.volume, defaults.volume),
            ("pitchScale", self.pitch, defaults.pitch), ("intonationScale", self.intonation, defaults.intonation)]
            .into_iter()
            .filter(|(_, value, default)| value != default)
            .map(|(field, value, _)| (field, value))
            .collect()
    }
}

/// `(suffix, minimum, maximum)` of the saved Scale numbers, `<engine>_<suffix>` for each of
/// [`AUDIO_QUERY_ENGINES`]: the ranges of VOICEVOX's own sliders, which AivisSpeech and
/// SHAREVOX share.
const AUDIO_QUERY_RANGES: [(&str, f64, f64); 4] = [
    ("speed", 0.5, 2.0),
    ("volume", 0.0, 2.0),
    ("pitch", -0.15, 0.15),
    ("intonation", 0.0, 2.0),
];

/// A plain decimal such as `1`, `0.25` or `-0.05` within `min..=max`. No exponent, `inf` or
/// `NaN`: the text goes to the engine as a number.
fn decimal_in(text: &str, min: f64, max: f64) -> Option<f64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let shape_ok = text.len() <= 16 && !whole.is_empty() && whole.bytes().all(|b| b.is_ascii_digit()) && fraction.bytes().all(|b| b.is_ascii_digit()) && (!digits.contains('.') || !fraction.is_empty());
    let value: f64 = text.parse().ok().filter(|_| shape_ok)?;
    (value.is_finite() && (min..=max).contains(&value)).then_some(value)
}

/// One speech request chosen from the settings for one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechRequest {
    pub url: String,
    /// The speech.cpp voice, or the installed engine's voice id.
    pub voice: String,
    pub language: &'static str,
    pub text: String,
    /// `speechcpp`, or the installed engine that reads this Japanese text.
    pub engine: &'static str,
    /// The saved voice, for an installed engine.
    pub engine_voice: Option<EngineVoice>,
    /// How COEIROINK reads, when it is the engine.
    pub coeiroink: Option<CoeiroinkParams>,
    /// How an engine with the VOICEVOX API reads, when one is the engine.
    pub audio_query: Option<AudioQueryScales>,
    /// Where in-app VOICEVOX synthesizes, when it is the engine.
    pub voicevox_device: Option<Device>,
    /// Worker parameters for in-app `irodori-cpu`, when it is the engine.
    pub irodori_cpu: Option<IrodoriCpuAsk>,
}

impl SpeechRequest {
    /// Whether the voice's terms keep its speech out of the voice conversion: an in-app VOICEVOX
    /// character with the catalog restriction `no_voice_conversion` (decision ★3 (a) of
    /// 2026-11-29, ADR-019). The speech then plays in the voice itself.
    pub fn conversion_forbidden(&self) -> bool {
        self.engine == VOICEVOX_CORE && self.voice.parse::<u32>().ok().is_some_and(voicevox_conversion_forbidden)
    }

    fn speechcpp(url: String, voice: &str, language: &'static str, text: String) -> Self {
        Self { url, voice: voice.to_owned(), language, text, engine: SPEECHCPP, engine_voice: None, coeiroink: None, audio_query: None, voicevox_device: None, irodori_cpu: None }
    }
}

/// A configured model profile and an optional reference voice for its language.
/// No model path, server address or credential comes from the incoming message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageVoice {
    pub model: String,
    pub voice: String,
}

macro_rules! voice_settings {
    ($($field:ident = $default:literal,)*) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
        pub struct VoiceSettings {
            #[serde(skip_serializing_if = "BTreeMap::is_empty")]
            pub language_voices: BTreeMap<String, LanguageVoice>,
            $(pub $field: String,)*
        }

        impl Default for VoiceSettings {
            fn default() -> Self {
                Self { language_voices: BTreeMap::new(), $($field: $default.to_owned(),)* }
            }
        }

        impl VoiceSettings {
            const FIELDS: &'static [&'static str] = &[$(stringify!($field),)*];

            fn set(&mut self, key: &str, value: String) {
                match key {
                    $(stringify!($field) => self.$field = value,)*
                    _ => unreachable!("checked against FIELDS"),
                }
            }
        }
    };
}

voice_settings! {
    mode = "off",                  // off | original | translated (chat only)
    mic_mode = "off",              // off | original | translated (Realtime microphone finals only)
    direct_policy = "suppress",    // suppress the managed direct voice | mix explicitly
    target_slot = "1",
    // external | bundled. New settings use the bundled server, so the default engine
    // ("AI voice (speech.cpp)") only needs its model (#566); saved choices are kept.
    japanese_server = "bundled",
    japanese_url = "http://127.0.0.1:8080",
    japanese_voice = "none",
    multilingual_url = "",
    multilingual_voice = "ryan",
    multilingual_server = "bundled",
    japanese_seed = "",
    multilingual_seed = "",
    japanese_instructions = "",
    multilingual_instructions = "",
    // Irodori-TTS v5 (#1998): the voice of `none` described in words, and a tag put before each
    // text, the words of `[...]` without the brackets. Empty is none.
    japanese_codec_decoder = "original",
    japanese_voice_caption = "",
    multilingual_voice_caption = "",
    japanese_style_tag = "",
    multilingual_style_tag = "",
    output_device = "",
    routing = "external",          // external | managed (Linux daemon-owned route)
    monitor = "off",               // off | on: an optional local copy of the speech
    monitor_device = "",           // "" is the OS default output
    monitor_volume = "100",        // 0-100 percent, attenuation only
    conversion = "off",            // off | on: speak through the running voice conversion (ADR-007)
    // Which engine reads Japanese, its URL, and the voice chosen in it (ADR-008), or in-app
    // VOICEVOX (ADR-019), whose voice id is a VOICEVOX style id.
    japanese_engine = "speechcpp", // speechcpp | voicevox | coeiroink | aivis | sharevox | voicevox_core
    voicevox_url = "http://127.0.0.1:50021",
    coeiroink_url = "http://127.0.0.1:50032",
    aivis_url = "http://127.0.0.1:10101",
    sharevox_url = "http://127.0.0.1:50025",
    engine_voice_id = "",
    engine_voice_speaker = "",
    engine_voice_style = "",
    // How COEIROINK reads (`/v1/synthesis`), as plain decimals; see COEIROINK_RANGES.
    coeiroink_speed = "1.0",
    coeiroink_volume = "1.0",
    coeiroink_pitch = "0.0",
    coeiroink_intonation = "1.0",
    coeiroink_pre_phoneme = "0.1",
    coeiroink_post_phoneme = "0.1",
    coeiroink_sampling_rate = "24000", // one of COEIROINK_RATES
    // How the engines with the VOICEVOX API read (their AudioQuery's Scale fields), as plain
    // decimals, one set per engine; see AUDIO_QUERY_RANGES.
    voicevox_speed = "1.0",
    voicevox_volume = "1.0",
    voicevox_pitch = "0.0",
    voicevox_intonation = "1.0",
    aivis_speed = "1.0",
    aivis_volume = "1.0",
    aivis_pitch = "0.0",
    aivis_intonation = "1.0",
    sharevox_speed = "1.0",
    sharevox_volume = "1.0",
    sharevox_pitch = "0.0",
    sharevox_intonation = "1.0",
    // In-app VOICEVOX (ADR-019): where it synthesizes, gpu (DirectML, on Windows; the default,
    // decided 2026-11-29) or cpu, and how it reads.
    voicevox_core_device = "gpu",
    voicevox_core_speed = "1.0",
    voicevox_core_volume = "1.0",
    voicevox_core_pitch = "0.0",
    voicevox_core_intonation = "1.0",
    // In-app irodori-cpu (ADR-031, Linux CPU-only Irodori-TTS v5 worker).
    irodori_cpu_precision = "int8", // int8 | bf16 | f32
    irodori_cpu_threads = "auto",   // auto | 1..=64
    irodori_cpu_low_memory = "off", // off | on
}

/// The managed route's TTS input (`astarot_audio_routing::graph::TTS_SINK`, which this crate does
/// not depend on; the tests hold the two to the route's prefix).
pub const MANAGED_TTS: &str = "astarot.managed.tts";

impl VoiceSettings {
    /// The output that carries speech: the managed route or the chosen device.
    pub fn playback_device(&self) -> &str {
        if self.routing == "managed" {
            MANAGED_TTS
        } else {
            &self.output_device
        }
    }

    /// `(device, volume)` when the monitor is enabled.
    pub fn monitor_choice(&self) -> Option<(&str, u8)> {
        (self.monitor == "on").then(|| (self.monitor_device.as_str(), self.monitor_volume.parse().unwrap_or(100)))
    }

    /// Validate a saved settings object with the current platform's rules.
    pub fn from_value(value: &Value) -> Result<Self, SettingsError> {
        Self::from_value_on(value, Platform::current())
    }

    pub fn from_value_on(value: &Value, platform: Platform) -> Result<Self, SettingsError> {
        let settings = Self::read_fields(value)?;
        settings.validate(platform)?;
        Ok(settings)
    }

    /// The fields of a settings object, including optional language overrides, the missing ones at their
    /// defaults, without the platform's rules: settings that passed [`VoiceSettings::from_value_on`]
    /// before, read back as they are (the core's saved settings, checked by its own platform).
    pub fn read_fields(value: &Value) -> Result<Self, SettingsError> {
        let object = value.as_object().ok_or(SettingsError("Invalid voice settings"))?;
        if object.keys().any(|key| key != "language_voices" && !Self::FIELDS.contains(&key.as_str())) {
            return Err(SettingsError("Invalid voice settings"));
        }
        let mut settings = Self::default();
        for (key, value) in object {
            if key == "language_voices" {
                settings.language_voices = serde_json::from_value(value.clone()).map_err(|_| SettingsError("Invalid language voices"))?;
                for (tag, choice) in &settings.language_voices {
                    if language_tag(tag)? != tag || !matches!(choice.model.as_str(), "japanese" | "multilingual")
                        || choice.voice.chars().count() > 128 || has_control(&choice.voice)
                        || (!choice.voice.is_empty() && is_blank(&choice.voice))
                    {
                        return Err(SettingsError("Invalid language voice"));
                    }
                }
                continue;
            }
            let value = value.as_str().ok_or(SettingsError("Voice settings must be strings"))?;
            settings.set(key, value.to_owned());
        }
        Ok(settings)
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("strings always serialize")
    }

    fn validate(&self, platform: Platform) -> Result<(), SettingsError> {
        if !matches!(self.japanese_codec_decoder.as_str(), "original" | "w384-48k" | "w768-48k" | "fast-24k") {
            return Err(SettingsError("Invalid codec decoder"));
        }
        for (seed, instruction, caption, tag) in [
            (&self.japanese_seed, &self.japanese_instructions, &self.japanese_voice_caption, &self.japanese_style_tag),
            (&self.multilingual_seed, &self.multilingual_instructions, &self.multilingual_voice_caption, &self.multilingual_style_tag),
        ] {
            if !seed.is_empty() && (!(1..=16).contains(&seed.len()) || !seed.bytes().all(|b| b.is_ascii_digit()) || seed.parse::<u64>().map_or(true, |seed| seed > SAFE_SEED_MAX)) {
                return Err(SettingsError("Invalid seed"));
            }
            if instruction.chars().count() > 4000 || has_unsafe_control(instruction) {
                return Err(SettingsError("Invalid instructions"));
            }
            if !valid_voice_caption(caption) {
                return Err(SettingsError("Invalid voice caption"));
            }
            if !valid_style_tag(tag) {
                return Err(SettingsError("Invalid tag"));
            }
        }
        if !matches!(self.mode.as_str(), "off" | "original" | "translated") || !matches!(self.target_slot.as_str(), "1" | "2" | "3") {
            return Err(SettingsError("Invalid speech mode or translation slot"));
        }
        if !matches!(self.mic_mode.as_str(), "off" | "original" | "translated") || !matches!(self.direct_policy.as_str(), "suppress" | "mix") {
            return Err(SettingsError("Invalid microphone speech mode or direct voice policy"));
        }
        if !matches!(self.routing.as_str(), "external" | "managed") {
            return Err(SettingsError("Invalid routing mode"));
        }
        // The conversion has one input: speech replaces the microphone, it cannot mix with it.
        if !matches!(self.conversion.as_str(), "off" | "on") || (self.conversion == "on" && self.direct_policy == "mix") {
            return Err(SettingsError("Invalid speech-through-conversion choice"));
        }
        if [&self.japanese_server, &self.multilingual_server].iter().any(|server| !matches!(server.as_str(), "external" | "bundled")) {
            return Err(SettingsError("Invalid speech server selection"));
        }
        local_url(&self.japanese_url)?;
        if !self.multilingual_url.is_empty() {
            local_url(&self.multilingual_url)?;
        }
        if !ENGINES.contains(&self.japanese_engine.as_str()) {
            return Err(SettingsError("Unknown speech engine"));
        }
        if !matches!(self.voicevox_core_device.as_str(), "gpu" | "cpu") {
            return Err(SettingsError("Invalid in-app VOICEVOX device"));
        }
        if IrodoriPrecision::parse(&self.irodori_cpu_precision).is_none() {
            return Err(SettingsError("Invalid irodori-cpu precision"));
        }
        if self.irodori_cpu_threads != "auto" {
            let valid_threads = (1..=2).contains(&self.irodori_cpu_threads.len())
                && !self.irodori_cpu_threads.starts_with('0')
                && self.irodori_cpu_threads.bytes().all(|b| b.is_ascii_digit())
                && self.irodori_cpu_threads.parse::<u32>().is_ok_and(|n| (1..=64).contains(&n));
            if !valid_threads {
                return Err(SettingsError("Invalid irodori-cpu thread count"));
            }
        }
        if !matches!(self.irodori_cpu_low_memory.as_str(), "off" | "on") {
            return Err(SettingsError("Invalid irodori-cpu low-memory setting"));
        }
        for url in [&self.voicevox_url, &self.coeiroink_url, &self.aivis_url, &self.sharevox_url] {
            local_url(url)?;
        }
        if !self.engine_voice_id.is_empty() && !valid_engine_voice_id(&self.engine_voice_id) {
            return Err(SettingsError("Invalid engine voice"));
        }
        for name in [&self.engine_voice_speaker, &self.engine_voice_style] {
            if name.chars().count() > 128 || name.chars().any(|c| (c as u32) < 32 || c as u32 == 127) {
                return Err(SettingsError("Invalid engine voice name"));
            }
        }
        if COEIROINK_RANGES.iter().any(|(field, min, max)| decimal_in(self.coeiroink_text(field), *min, *max).is_none())
            || !COEIROINK_RATES.iter().any(|rate| rate.to_string() == self.coeiroink_sampling_rate)
        {
            return Err(SettingsError("Invalid COEIROINK reading settings"));
        }
        if AUDIO_QUERY_ENGINES.iter().any(|engine| AUDIO_QUERY_RANGES.iter().any(|(name, min, max)| decimal_in(self.scale_text(engine, name), *min, *max).is_none())) {
            return Err(SettingsError("Invalid reading settings"));
        }
        for voice in [&self.japanese_voice, &self.multilingual_voice] {
            if is_blank(voice) || voice.chars().count() > 128 || has_control(voice) {
                return Err(SettingsError("Invalid voice name"));
            }
        }
        if self.output_device.chars().count() > 512 || has_control(&self.output_device) {
            return Err(SettingsError("Invalid output device"));
        }
        let volume_ok = (1..=3).contains(&self.monitor_volume.len()) && self.monitor_volume.bytes().all(|b| b.is_ascii_digit()) && self.monitor_volume.parse::<u32>().is_ok_and(|volume| volume <= 100);
        if !matches!(self.monitor.as_str(), "off" | "on") || self.monitor_device.chars().count() > 512 || has_control(&self.monitor_device) || !volume_ok {
            return Err(SettingsError("Invalid monitor output"));
        }
        // The monitor must never be (or feed) the virtual microphone itself.
        let monitor_device = self.monitor_device.as_str();
        if self.monitor == "on"
            && !monitor_device.is_empty()
            && (astarot_app_identity::audio_route::is_route_name(monitor_device) || monitor_device == self.playback_device())
        {
            return Err(SettingsError("Monitor output must differ from the virtual microphone output"));
        }
        if (self.mode != "off" || self.mic_mode != "off") && is_blank(self.playback_device()) {
            return Err(SettingsError("Select a virtual microphone output before enabling TTS"));
        }
        // Windows has no managed route: its output device silences the voice itself.
        if self.mic_mode != "off" && self.direct_policy == "suppress" && self.routing != "managed" && platform != Platform::Windows {
            return Err(SettingsError("Direct voice suppression requires managed routing"));
        }
        Ok(())
    }

    fn coeiroink_text(&self, field: &str) -> &str {
        match field {
            "coeiroink_speed" => &self.coeiroink_speed,
            "coeiroink_volume" => &self.coeiroink_volume,
            "coeiroink_pitch" => &self.coeiroink_pitch,
            "coeiroink_intonation" => &self.coeiroink_intonation,
            "coeiroink_pre_phoneme" => &self.coeiroink_pre_phoneme,
            _ => &self.coeiroink_post_phoneme,
        }
    }

    /// How COEIROINK reads. Validated settings always parse; anything else is the default.
    pub fn coeiroink_params(&self) -> CoeiroinkParams {
        let defaults = CoeiroinkParams::default();
        let number = |field: &str, fallback: f64| {
            let (_, min, max) = COEIROINK_RANGES.iter().find(|(name, _, _)| *name == field).expect("a listed field");
            decimal_in(self.coeiroink_text(field), *min, *max).unwrap_or(fallback)
        };
        CoeiroinkParams {
            speed: number("coeiroink_speed", defaults.speed),
            volume: number("coeiroink_volume", defaults.volume),
            pitch: number("coeiroink_pitch", defaults.pitch),
            intonation: number("coeiroink_intonation", defaults.intonation),
            pre_phoneme: number("coeiroink_pre_phoneme", defaults.pre_phoneme),
            post_phoneme: number("coeiroink_post_phoneme", defaults.post_phoneme),
            sampling_rate: self.coeiroink_sampling_rate.parse().ok().filter(|rate| COEIROINK_RATES.contains(rate)).unwrap_or(defaults.sampling_rate),
        }
    }

    /// The saved text of `<engine>_<name>`, one of the Scale numbers of [`AUDIO_QUERY_ENGINES`].
    fn scale_text(&self, engine: &str, name: &str) -> &str {
        match (engine, name) {
            ("voicevox", "speed") => &self.voicevox_speed,
            ("voicevox", "volume") => &self.voicevox_volume,
            ("voicevox", "pitch") => &self.voicevox_pitch,
            ("voicevox", _) => &self.voicevox_intonation,
            ("aivis", "speed") => &self.aivis_speed,
            ("aivis", "volume") => &self.aivis_volume,
            ("aivis", "pitch") => &self.aivis_pitch,
            ("aivis", _) => &self.aivis_intonation,
            (VOICEVOX_CORE, "speed") => &self.voicevox_core_speed,
            (VOICEVOX_CORE, "volume") => &self.voicevox_core_volume,
            (VOICEVOX_CORE, "pitch") => &self.voicevox_core_pitch,
            (VOICEVOX_CORE, _) => &self.voicevox_core_intonation,
            (_, "speed") => &self.sharevox_speed,
            (_, "volume") => &self.sharevox_volume,
            (_, "pitch") => &self.sharevox_pitch,
            _ => &self.sharevox_intonation,
        }
    }

    /// How an engine with the VOICEVOX API (`voicevox`, `aivis`, `sharevox`) or in-app VOICEVOX
    /// reads. Validated settings always parse; anything else is the default.
    pub fn audio_query_scales(&self, engine: &str) -> AudioQueryScales {
        let defaults = AudioQueryScales::default();
        let number = |name: &str, fallback: f64| {
            let (_, min, max) = AUDIO_QUERY_RANGES.iter().find(|(field, _, _)| *field == name).expect("a listed field");
            decimal_in(self.scale_text(engine, name), *min, *max).unwrap_or(fallback)
        };
        AudioQueryScales {
            speed: number("speed", defaults.speed),
            volume: number("volume", defaults.volume),
            pitch: number("pitch", defaults.pitch),
            intonation: number("intonation", defaults.intonation),
        }
    }

    /// The model profile for a normalized input tag. Unassigned tags retain the saved defaults.
    pub fn role_for_tag(&self, tag: &str) -> &'static str {
        let japanese = self.language_voices.get(tag).map_or(tag == "ja", |v| v.model == "japanese");
        // A Japanese-only engine must never receive text in another language.
        if japanese && (tag == "ja" || self.japanese_engine == SPEECHCPP) { "japanese" } else { "multilingual" }
    }

    fn reference_for(&self, tag: &str) -> &str {
        if let Some(choice) = self.language_voices.get(tag)
            && choice.model == self.role_for_tag(tag) && !choice.voice.is_empty()
        {
            return &choice.voice;
        }
        if self.role_for_tag(tag) == "japanese" { &self.japanese_voice } else { &self.multilingual_voice }
    }

    /// A local assignment is specific to one language. Never send its ID to a server.
    pub fn local_voice(&self, tag: &str) -> Result<Option<&str>, SettingsError> {
        let Some(choice) = self.language_voices.get(tag).filter(|v| v.voice.starts_with("onnx:")) else { return Ok(None) };
        if crate::onnx::index(&choice.voice, tag).is_none() || (tag == "ja" && self.japanese_engine != SPEECHCPP) {
            return Err(SettingsError("Invalid local voice assignment"));
        }
        Ok(Some(&choice.voice))
    }

    pub fn engine_for(&self, language: &str) -> Result<&'static str, SettingsError> {
        let tag = language_tag(language)?;
        if self.local_voice(tag)?.is_some() { return Ok(crate::onnx::ENGINE); }
        if self.role_for_tag(tag) != "japanese" {
            return Ok(SPEECHCPP);
        }
        ENGINES.iter().copied().find(|engine| *engine == self.japanese_engine).ok_or(SettingsError("Unknown speech engine"))
    }

    /// Whether a role (`japanese` or `multilingual`) speaks through a speech.cpp server.
    pub fn uses_speechcpp(&self, role: &str) -> bool {
        role != "japanese" || self.japanese_engine == SPEECHCPP
    }

    /// Where in-app VOICEVOX synthesizes: the GPU route is DirectML, so it is the saved choice on
    /// Windows and the CPU elsewhere (Linux has no GPU route, ADR-019).
    pub fn voicevox_device_on(&self, platform: Platform) -> Device {
        if platform == Platform::Windows && self.voicevox_core_device == "gpu" { Device::Gpu } else { Device::Cpu }
    }

    /// What in-app VOICEVOX is asked for to read `event` by these settings, when they read it
    /// with in-app VOICEVOX ([`VoiceSettings::request_for`]).
    pub fn voicevox_ask_for(&self, event: &SpeechMessageEvent) -> Option<VoicevoxAsk> {
        // In-app VOICEVOX needs no server: the request is known without the bundled ones.
        let request = self.request_for(event, None).ok()?;
        Some(VoicevoxAsk { device: request.voicevox_device?, style: request.voice.parse().ok()? })
    }

    /// The saved URL of an installed engine (`voicevox`, `coeiroink`, `aivis`, `sharevox`).
    pub fn engine_url(&self, engine: &str) -> &str {
        match engine {
            "voicevox" => &self.voicevox_url,
            "coeiroink" => &self.coeiroink_url,
            "aivis" => &self.aivis_url,
            _ => &self.sharevox_url,
        }
    }

    /// Worker parameters for in-app `irodori-cpu` (ADR-031). Validated settings always parse;
    /// anything else falls back to the defaults.
    pub fn irodori_cpu_ask(&self) -> IrodoriCpuAsk {
        IrodoriCpuAsk {
            precision: IrodoriPrecision::parse(&self.irodori_cpu_precision).unwrap_or_default(),
            threads: (self.irodori_cpu_threads != "auto")
                .then(|| self.irodori_cpu_threads.parse::<u32>().ok().filter(|n| (1..=64).contains(n)))
                .flatten(),
            low_memory: self.irodori_cpu_low_memory == "on",
        }
    }

    /// The generation options for the server or worker that speaks `language`.
    /// None for an installed engine or in-app VOICEVOX: they are speech.cpp and irodori-cpu's.
    pub fn options_for(&self, language: &str) -> Result<SynthesisOptions, SettingsError> {
        let tag = language_tag(language)?;
        let engine = self.engine_for(language)?;
        if engine != SPEECHCPP && engine != IRODORI_CPU {
            return Ok(SynthesisOptions::default());
        }
        self.profile_options(self.role_for_tag(tag), self.reference_for(tag))
    }

    /// The generation options of a speech.cpp or `irodori-cpu` role (`japanese` or `multilingual`):
    /// its seed, instructions, voice caption and tag, blank ones left out. The voice caption
    /// describes the voice of `none` alone (#1998), and both runtimes refuse it with another voice:
    /// it stays saved while the role speaks in another voice, and is not sent.
    pub fn options_for_role(&self, role: &str) -> Result<SynthesisOptions, SettingsError> {
        self.profile_options(role, if role == "japanese" { &self.japanese_voice } else { &self.multilingual_voice })
    }

    fn profile_options(&self, role: &str, voice: &str) -> Result<SynthesisOptions, SettingsError> {
        let (seed, instructions, caption, tag) = if role == "japanese" {
            (&self.japanese_seed, &self.japanese_instructions, &self.japanese_voice_caption, &self.japanese_style_tag)
        } else {
            (&self.multilingual_seed, &self.multilingual_instructions, &self.multilingual_voice_caption, &self.multilingual_style_tag)
        };
        let wants_codec = role == "japanese"
            && self.japanese_codec_decoder != "original"
            && (self.japanese_engine == IRODORI_CPU
                || (self.japanese_server == "bundled" && self.japanese_codec_decoder != "fast-24k"));
        Ok(SynthesisOptions {
            saved: true,
            codec_decoder: wants_codec.then(|| self.japanese_codec_decoder.clone()),
            // Validated: at most 16 ASCII digits and not above SAFE_SEED_MAX.
            seed: if seed.is_empty() { None } else { Some(seed.parse().map_err(|_| SettingsError("Invalid seed"))?) },
            instructions: if is_blank(instructions) { String::new() } else { instructions.clone() },
            voice_caption: if voice == "none" && !is_blank(caption) { caption.clone() } else { String::new() },
            style_tag: tag.trim_matches(py_is_space).to_owned(),
        })
    }

    /// Where speech.cpp would speak a message of `source` in `language` (a UI language name or a
    /// tag): the server's base URL, the voice and the language tag, as [`Self::request_for`]
    /// chooses them, without a text. `None` where the mode speaks nothing for `source`, an
    /// installed engine speaks the language, or the server cannot be named.
    pub fn speechcpp_target(&self, source: &Source, language: &str, resolve_server: Option<ServerResolver<'_>>) -> Option<(String, String, &'static str)> {
        let speaks = if *source == Source::Mic { matches!(self.mic_mode.as_str(), "original" | "translated") } else { self.mode != "off" };
        if !speaks {
            return None;
        }
        let language = language_tag(language).ok()?;
        if self.engine_for(language).ok()? != SPEECHCPP {
            return None;
        }
        let japanese = self.role_for_tag(language) == "japanese";
        let server = if japanese { &self.japanese_server } else { &self.multilingual_server };
        let voice = self.reference_for(language);
        let url = if server == "bundled" {
            loopback_url(&resolve_server?(if japanese { "japanese" } else { "multilingual" }).ok()?).ok()?
        } else if japanese {
            self.japanese_url.clone()
        } else if self.multilingual_url.is_empty() {
            return None;
        } else {
            self.multilingual_url.clone()
        };
        Some((url, voice.to_owned(), language))
    }

    /// Select the same language for the request and its budget without starting a server.
    pub(crate) fn speech_input<'a>(&self, event: &'a SpeechMessageEvent) -> Result<(&'a str, &'static str), TtsError> {
        let mode = if event.source == Source::Mic {
            if !matches!(self.mic_mode.as_str(), "original" | "translated") {
                return Err(SettingsError("Microphone speech is disabled").into());
            }
            &self.mic_mode
        } else {
            &self.mode
        };
        let (text, language) = if mode == "translated" {
            (event.translated_text.as_deref(), event.target_language.as_deref())
        } else {
            (Some(event.original_text.as_str()), event.source_language.as_deref())
        };
        let text = match text {
            Some(text) if !is_blank(text) => text,
            _ => return Err(SettingsError("No text in the selected speech mode").into()),
        };
        Ok((text, language_tag(language.unwrap_or(""))?))
    }

    /// The server, voice, language and text for the selected mode. Translated mode requires
    /// a translation. `resolve_server` gives the running bundled server's URL for each role.
    pub fn request_for(&self, event: &SpeechMessageEvent, resolve_server: Option<ServerResolver<'_>>) -> Result<SpeechRequest, TtsError> {
        let (text, language) = self.speech_input(event)?;
        let text = text.to_owned();
        let japanese = self.role_for_tag(language) == "japanese";
        let engine = self.engine_for(language)?;
        if let Some(voice) = self.local_voice(language)? {
            return Ok(SpeechRequest {
                engine: crate::onnx::ENGINE,
                ..SpeechRequest::speechcpp(String::new(), voice, language, text)
            });
        }
        if engine == IRODORI_CPU {
            return Ok(SpeechRequest {
                url: String::new(),
                voice: self.reference_for(language).to_owned(),
                language,
                text,
                engine: IRODORI_CPU,
                engine_voice: None,
                coeiroink: None,
                audio_query: None,
                voicevox_device: None,
                irodori_cpu: Some(self.irodori_cpu_ask()),
            });
        }
        if engine == VOICEVOX_CORE {
            if self.engine_voice_id.is_empty() {
                return Err(crate::error::SpeechError::new(crate::code::Code::TtsEngineVoiceUnset).into());
            }
            // A VOICEVOX style id; a COEIROINK voice chosen before is not one.
            if self.engine_voice_id.parse::<u32>().is_err() {
                return Err(crate::error::SpeechError::new(crate::code::Code::TtsEngineVoiceMissing).into());
            }
            let voice = EngineVoice { id: self.engine_voice_id.clone(), speaker: self.engine_voice_speaker.clone(), style: self.engine_voice_style.clone() };
            return Ok(SpeechRequest {
                url: String::new(),
                voice: voice.id.clone(),
                language,
                text,
                engine,
                engine_voice: Some(voice),
                coeiroink: None,
                audio_query: Some(self.audio_query_scales(engine)),
                voicevox_device: Some(self.voicevox_device_on(Platform::current())),
                irodori_cpu: None,
            });
        }
        if engine != SPEECHCPP {
            if self.engine_voice_id.is_empty() {
                // A safe code the user can act on.
                return Err(crate::error::SpeechError::new(Code::TtsEngineVoiceUnset).into());
            }
            let voice = EngineVoice { id: self.engine_voice_id.clone(), speaker: self.engine_voice_speaker.clone(), style: self.engine_voice_style.clone() };
            let coeiroink = (engine == "coeiroink").then(|| self.coeiroink_params());
            let audio_query = AUDIO_QUERY_ENGINES.contains(&engine).then(|| self.audio_query_scales(engine));
            return Ok(SpeechRequest { url: local_url(self.engine_url(engine))?, voice: voice.id.clone(), language, text, engine, engine_voice: Some(voice), coeiroink, audio_query, voicevox_device: None, irodori_cpu: None });
        }
        let server = if japanese { &self.japanese_server } else { &self.multilingual_server };
        let voice = self.reference_for(language);
        if server == "bundled" {
            let resolve = resolve_server.ok_or(SettingsError("speech_server_not_ready"))?;
            let url = loopback_url(&resolve(if japanese { "japanese" } else { "multilingual" })?)?;
            return Ok(SpeechRequest::speechcpp(url, voice, language, text));
        }
        if japanese {
            return Ok(SpeechRequest::speechcpp(self.japanese_url.clone(), voice, language, text));
        }
        if self.multilingual_url.is_empty() {
            return Err(SettingsError("Configure a separate Qwen3-TTS server for this language").into());
        }
        Ok(SpeechRequest::speechcpp(self.multilingual_url.clone(), voice, language, text))
    }
}

/// Whether in-app VOICEVOX style `style` belongs to a character whose terms forbid passing its
/// voice through the voice conversion (`no_voice_conversion` in the catalog).
pub fn voicevox_conversion_forbidden(style: u32) -> bool {
    use astarot_model_catalog::voicevox::{character_of_style, NO_VOICE_CONVERSION};
    character_of_style(style).is_some_and(|(_, character)| character.restrictions.contains(&NO_VOICE_CONVERSION))
}

/// The saved form of valid settings, or `None` (Python's `normalize_settings`).
pub fn normalize_settings(value: &Value) -> Option<Map<String, Value>> {
    match VoiceSettings::from_value(value).ok()?.to_value() {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat(text: &str, language: &str) -> SpeechMessageEvent {
        SpeechMessageEvent { source_language: Some(language.into()), ..SpeechMessageEvent::new("1", Source::Chat, text) }
    }

    fn mic(translated: Option<&str>, target: &str) -> SpeechMessageEvent {
        SpeechMessageEvent {
            translated_text: translated.map(Into::into),
            source_language: Some("ja".into()),
            target_language: Some(target.into()),
            utterance_id: Some("session:utterance".into()),
            ..SpeechMessageEvent::new("session:utterance", Source::Mic, "こんにちは")
        }
    }

    fn settings(value: Value) -> VoiceSettings {
        VoiceSettings::from_value_on(&value, Platform::Other).unwrap()
    }

    #[test]
    fn local_and_lan_urls_follow_the_network_policy() {
        for url in [
            "http://example.com",
            "http://100.64.0.1:8080",
            "http://172.32.0.1:8080",
            "http://user:pass@127.0.0.1",
            "http://127.0.0.1?x=y",
            "http://0.0.0.0:8080",
            "http://[::]:8080",
            "https://0.0.0.0:8443",
            "http://127.0.0.1:70000",
            "http://127.0.0.1:0",
            "http://127.0.0.1#fragment",
            "http://127.0.0.1/a\\b",
            "file:///tmp/audio",
            "127.0.0.1:8080",
            "http://127.0.0.1:８０",
            "http://[::1",
            "http://127.0.0.1:80\n80",
        ] {
            assert!(local_url(url).is_err(), "{url}");
        }
        assert_eq!(local_url("http://127.0.0.1:8080").unwrap(), "http://127.0.0.1:8080");
        assert_eq!(local_url("http://localhost").unwrap(), "http://127.0.0.1:80");
        assert_eq!(local_url("HTTP://LocalHost:9/").unwrap(), "http://127.0.0.1:9");
        assert_eq!(local_url("http://[::1]:8081").unwrap(), "http://[::1]:8081");
        assert_eq!(local_url("http://127.0.0.1:").unwrap(), "http://127.0.0.1:80");
        assert_eq!(local_url("http://192.168.1.10:8080/").unwrap(), "http://192.168.1.10:8080");
        assert_eq!(local_url("http://192.168.1.10:8080/tts/ja/").unwrap(), "http://192.168.1.10:8080/tts/ja");
        assert_eq!(local_url("http://10.0.0.5:8080").unwrap(), "http://10.0.0.5:8080");
        assert_eq!(local_url("http://172.16.0.2:8080").unwrap(), "http://172.16.0.2:8080");
        assert_eq!(local_url("http://[fd00::5]:8080/tts").unwrap(), "http://[fd00::5]:8080/tts");
        assert_eq!(local_url("http://studio.local:8080").unwrap(), "http://studio.local:8080");
        assert_eq!(local_url("https://tts.example.com/tts/ja/").unwrap(), "https://tts.example.com/tts/ja");
        assert_eq!(local_url("https://tts.example.com:8443/v1").unwrap(), "https://tts.example.com:8443/v1");
        assert!(loopback_url("http://127.0.0.1:8080").is_ok());
        assert!(loopback_url("http://192.168.1.10:8080").is_err());
        assert!(loopback_url("https://127.0.0.1:8080").is_err());
        assert!(loopback_url("http://127.0.0.1:8080/prefix").is_err());
    }

    #[test]
    fn assignments_follow_input_metadata_and_fall_back_as_a_pair() {
        let mut value = json!({"mode":"original", "output_device":"cable", "japanese_voice":"default-ja",
            "multilingual_voice":"default-multi", "multilingual_voice_caption":"soft",
            "language_voices":{"ja":{"model":"multilingual","voice":"none"}, "en":{"model":"multilingual","voice":"amy"}}});
        let saved = settings(value.clone());
        assert_eq!(saved, settings(saved.to_value()));
        let resolve = |role: &str| {
            assert_eq!(role, "multilingual");
            Ok("http://127.0.0.1:8123".to_owned())
        };
        let mut event = chat("unchanged", "Japanese");
        let request = saved.request_for(&event, Some(&resolve)).unwrap();
        assert_eq!((request.language, request.text.as_str(), request.voice.as_str()), ("ja", "unchanged", "none"));
        assert_eq!(saved.options_for("ja").unwrap().voice_caption, "soft");
        assert_eq!(saved.speechcpp_target(&Source::Chat, "English", Some(&resolve)).unwrap().1, "amy");
        assert_eq!(saved.request_for(&chat("bonjour", "fr"), Some(&resolve)).unwrap().voice, "default-multi");
        event.target_language = Some("English".into());
        event.translated_text = Some("translation".into());
        value["mode"] = json!("translated");
        let translated = settings(value.clone()).request_for(&event, Some(&resolve)).unwrap();
        assert_eq!((translated.language, translated.text.as_str(), translated.voice.as_str()), ("en", "translation", "amy"));
        for invalid in [json!({"xx":{"model":"japanese","voice":"x"}}), json!({"en":{"model":"path","voice":"x"}}),
                        json!({"ja":{"model":"japanese","voice":"a\nb"}})] {
            value["language_voices"] = invalid;
            assert!(VoiceSettings::read_fields(&value).is_err());
        }
    }

    #[test]
    fn defaults_and_language_routing() {
        assert_eq!(settings(json!({})).mode, "off");
        // New settings start on the bundled server; a saved external server keeps its URL (#566).
        assert_eq!((VoiceSettings::default().japanese_server.as_str(), VoiceSettings::default().multilingual_server.as_str()), ("bundled", "bundled"));
        let original = settings(json!({"mode": "original", "output_device": "cable", "japanese_server": "external", "multilingual_server": "external"}));
        let ja = chat("こんにちは", "Japanese");
        let request = original.request_for(&ja, None).unwrap();
        assert_eq!((request.voice.as_str(), request.language), ("none", "ja"));
        let en = chat("hello", "English");
        assert!(matches!(original.request_for(&en, None), Err(TtsError::Unavailable(_))));
        let mut value = original.to_value();
        value["multilingual_url"] = json!("http://127.0.0.1:8081");
        let multilingual = settings(value.clone());
        assert_eq!(multilingual.request_for(&en, None).unwrap(), SpeechRequest::speechcpp("http://127.0.0.1:8081".into(), "ryan", "en", "hello".into()));
        value["mode"] = json!("translated");
        // No fallback to the original text.
        assert!(settings(value).request_for(&ja, None).is_err());
    }

    #[test]
    fn same_external_server_for_both_roles_is_allowed_for_unified_gateways() {
        let both = settings(json!({"mode": "original", "output_device": "c", "japanese_server": "external",
            "multilingual_server": "external", "japanese_url": "http://192.168.1.10:8080", "multilingual_url": "http://192.168.1.10:8080"}));
        assert_eq!(
            both.request_for(&chat("hi", "en"), None).unwrap(),
            SpeechRequest::speechcpp("http://192.168.1.10:8080".into(), "ryan", "en", "hi".into())
        );
    }

    #[test]
    fn bundled_server_is_resolved_and_must_be_local() {
        let bundled = settings(json!({"mode": "original", "output_device": "c", "japanese_server": "bundled"}));
        assert!(bundled.request_for(&chat("x", "ja"), None).is_err());
        let resolve = |role: &str| -> Result<String, TtsError> {
            assert_eq!(role, "japanese");
            Ok("http://localhost:9000".into())
        };
        assert_eq!(bundled.request_for(&chat("x", "ja"), Some(&resolve)).unwrap().url, "http://127.0.0.1:9000");
        let remote = |_: &str| -> Result<String, TtsError> { Ok("http://example.com".into()) };
        assert!(matches!(bundled.request_for(&chat("x", "ja"), Some(&remote)), Err(TtsError::Unavailable(_))));
        let stopped = |_: &str| -> Result<String, TtsError> { Err(crate::SpeechError::new(Code::SpeechServerNotReady).into()) };
        assert_eq!(bundled.request_for(&chat("x", "ja"), Some(&stopped)).unwrap_err().failure_code(), "speech_server_not_ready");
    }

    #[test]
    fn settings_validation() {
        for value in [
            json!({"mode": true}),
            json!({"mode": "original"}),
            json!({"target_slot": "4"}),
            json!({"japanese_url": "http://remote"}),
            json!({"japanese_voice": ""}),
            json!({"japanese_voice": "\u{3000}"}),
            json!({"output_device": "bad\n"}),
            json!({"unknown": 1}),
            json!(null),
            json!([]),
            json!({"routing": "other"}),
            json!({"monitor": "on", "monitor_device": "astarot.managed.x"}),
            json!({"monitor": "on", "monitor_device": "astarot.source-bridge.x.playback"}),
            json!({"monitor": "on", "monitor_device": "cable", "output_device": "cable"}),
            json!({"monitor_volume": "101"}),
            json!({"monitor_volume": "0100"}),
            json!({"monitor_volume": ""}),
            json!({"japanese_server": "remote"}),
        ] {
            assert!(VoiceSettings::from_value_on(&value, Platform::Other).is_err(), "{value}");
        }
        // The route of 0.6.0 and earlier, while its names are read (ADR-014, 2.11).
        for device in ["vrct.managed.x", "vrct.source-bridge.x.playback"] {
            let value = json!({"monitor": "on", "monitor_device": device});
            assert_eq!(VoiceSettings::from_value_on(&value, Platform::Other).is_err(), astarot_app_identity::audio_route::READS_LEGACY_NAMES, "{value}");
        }
    }

    #[test]
    fn speech_on_the_managed_route_goes_to_its_tts_input() {
        assert!(MANAGED_TTS.starts_with(astarot_app_identity::audio_route::NODE_PREFIX.current()));
        assert_eq!(MANAGED_TTS, "astarot.managed.tts");
        let settings = VoiceSettings::from_value_on(&json!({"routing": "managed"}), Platform::Other).unwrap();
        assert_eq!(settings.playback_device(), MANAGED_TTS);
    }

    #[test]
    fn mic_mode_is_independent_and_never_falls_back_to_original() {
        let mic_settings = settings(json!({"mic_mode": "translated", "routing": "managed", "multilingual_server": "external",
            "multilingual_url": "http://127.0.0.1:8081"}));
        assert_eq!(mic_settings.mode, "off");
        assert_eq!(mic_settings.direct_policy, "suppress");
        assert_eq!(settings(mic_settings.to_value()), mic_settings);
        assert_eq!(mic_settings.request_for(&mic(Some("Hello"), "en"), None).unwrap(), SpeechRequest::speechcpp("http://127.0.0.1:8081".into(), "ryan", "en", "Hello".into()));
        assert!(mic_settings.request_for(&mic(None, "en"), None).is_err());
        assert!(VoiceSettings::default().request_for(&mic(Some("Hello"), "en"), None).is_err());
    }

    #[test]
    fn original_mic_mode_uses_the_source_text_and_language() {
        let mic_settings = settings(json!({"mic_mode": "original", "routing": "managed",
            "japanese_server": "external", "japanese_url": "http://127.0.0.1:8080"}));
        assert_eq!(mic_settings.mode, "off");
        assert_eq!(settings(mic_settings.to_value()), mic_settings);
        let expected = SpeechRequest::speechcpp("http://127.0.0.1:8080".into(), "none", "ja", "こんにちは".into());
        assert_eq!(mic_settings.request_for(&mic(None, "en"), None).unwrap(), expected);
        assert_eq!(mic_settings.request_for(&mic(Some("Hello"), "en"), None).unwrap(), expected);
    }

    #[test]
    fn mic_settings_require_valid_mode_and_explicit_routing() {
        for value in [
            json!({"mic_mode": "original"}),
            json!({"mic_mode": "unknown"}),
            json!({"mic_mode": true}),
            json!({"direct_policy": "duck"}),
            json!({"mic_mode": "translated", "output_device": "cable"}),
            json!({"mic_mode": "original", "output_device": "cable"}),
            json!({"mic_mode": "translated", "direct_policy": "mix"}),
        ] {
            assert!(VoiceSettings::from_value_on(&value, Platform::Other).is_err(), "{value}");
        }
        // Windows has no managed route; its output device silences the direct voice.
        assert!(VoiceSettings::from_value_on(&json!({"mic_mode": "translated", "output_device": "cable"}), Platform::Windows).is_ok());
        let external = settings(json!({"mic_mode": "translated", "direct_policy": "mix", "output_device": "cable"}));
        assert_eq!(external.playback_device(), "cable");
    }

    #[test]
    fn saved_settings_read_back_without_the_platforms_rules() {
        // Checked on Windows, these settings read back as they are on any platform.
        let windows = VoiceSettings::from_value_on(&json!({"mic_mode": "translated", "output_device": "cable"}), Platform::Windows).unwrap();
        assert_eq!(VoiceSettings::read_fields(&windows.to_value()), Ok(windows.clone()));
        assert!(VoiceSettings::from_value_on(&windows.to_value(), Platform::Other).is_err());
        // A missing field is its default; a field that is not a string, or not one of these, is refused.
        assert_eq!(VoiceSettings::read_fields(&json!({"mode": "original"})).map(|s| (s.mode, s.routing)), Ok(("original".into(), "external".into())));
        for bad in [json!(null), json!({"mode": 1}), json!({"unknown": "x"})] {
            assert!(VoiceSettings::read_fields(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn conversion_is_off_by_default_and_cannot_mix_with_the_voice() {
        assert_eq!(VoiceSettings::default().conversion, "off");
        assert_eq!(settings(json!({"conversion": "on"})).conversion, "on");
        for bad in [json!({"conversion": "yes"}), json!({"conversion": "on", "direct_policy": "mix"})] {
            assert!(VoiceSettings::from_value_on(&bad, Platform::Other).is_err());
        }
    }

    #[test]
    fn invalid_seed_settings_rejected() {
        for bad in [json!("-1"), json!("1.5"), json!("1e2"), json!("9007199254740992"), json!(true), json!(42), json!("１２"), json!("1\u{0}")] {
            assert!(VoiceSettings::from_value_on(&json!({"japanese_seed": bad}), Platform::Other).is_err(), "{bad}");
        }
    }

    /// The options of a role with nothing set.
    fn saved() -> SynthesisOptions {
        SynthesisOptions { saved: true, ..SynthesisOptions::default() }
    }

    #[test]
    fn options_roundtrip_zero_maximum_and_language_selection() {
        let value = settings(json!({
            "japanese_seed": "0",
            "multilingual_seed": "9007199254740991",
            "japanese_instructions": "やさしく\n落ち着いて。",
            "multilingual_instructions": "Speak clearly.",
        }));
        assert_eq!(settings(value.to_value()), value);
        assert_eq!(value.options_for("Japanese").unwrap(), SynthesisOptions { seed: Some(0), instructions: "やさしく\n落ち着いて。".into(), ..saved() });
        assert_eq!(value.options_for("en").unwrap(), SynthesisOptions { seed: Some(9007199254740991), instructions: "Speak clearly.".into(), ..saved() });
        assert_eq!(VoiceSettings::default().options_for("ja").unwrap(), saved());
        assert!(VoiceSettings::default().options_for("auto").is_err());
    }

    #[test]
    fn invalid_instruction_rejected() {
        for bad in [json!("x".repeat(4001)), json!("\u{0}"), json!("private\u{1b}text"), json!("\u{7f}"), json!(true)] {
            assert!(VoiceSettings::from_value_on(&json!({"multilingual_instructions": bad}), Platform::Other).is_err());
        }
    }

    #[test]
    fn instruction_limit_and_newlines_are_preserved() {
        let value = "声\n".repeat(2000);
        assert_eq!(settings(json!({"japanese_instructions": value})).options_for("ja").unwrap().instructions, value);
        assert_eq!(settings(json!({"japanese_instructions": " \n"})).options_for("ja").unwrap().instructions, "");
    }

    #[test]
    fn a_voice_caption_and_a_tag_go_with_their_role_and_the_caption_only_with_no_reference() {
        let value = settings(json!({
            "japanese_voice_caption": "落ち着いた低い声の中年男性",
            "japanese_style_tag": "  calm, measured narration ",
            "multilingual_voice_caption": "A bright young voice",
        }));
        assert_eq!(settings(value.to_value()), value);
        let japanese = value.options_for("Japanese").unwrap();
        assert_eq!((japanese.voice_caption.as_str(), japanese.style_tag.as_str()), ("落ち着いた低い声の中年男性", "calm, measured narration"));
        // The multilingual voice is ryan, a voice of its own: the caption is kept, and not sent.
        assert_eq!(value.multilingual_voice_caption, "A bright young voice");
        assert_eq!(value.options_for("English").unwrap(), saved());
        let none = settings(json!({"multilingual_voice": "none", "multilingual_voice_caption": "A bright young voice"}));
        assert_eq!(none.options_for("en").unwrap().voice_caption, "A bright young voice");
        // A reference voice for Japanese leaves its caption out too; blanks are none.
        let reference = settings(json!({"japanese_voice": "me", "japanese_voice_caption": "低い声", "japanese_style_tag": "whispering"}));
        assert_eq!(reference.options_for_role("japanese").unwrap(), SynthesisOptions { style_tag: "whispering".into(), ..saved() });
        let blank = settings(json!({"japanese_voice_caption": " \n", "japanese_style_tag": " "}));
        assert_eq!(blank.options_for("ja").unwrap(), saved());
        // An installed engine reads Japanese: speech.cpp's options are not its.
        let engine = settings(json!({"japanese_engine": "voicevox", "japanese_voice_caption": "低い声", "japanese_style_tag": "calm"}));
        assert_eq!(engine.options_for("ja").unwrap(), SynthesisOptions::default());
    }

    #[test]
    fn a_voice_caption_or_a_tag_out_of_its_bounds_is_refused() {
        let caption = "声".repeat(VOICE_CAPTION_MAX_CHARS);
        assert_eq!(settings(json!({"japanese_voice_caption": caption})).japanese_voice_caption, caption);
        assert_eq!(settings(json!({"japanese_voice_caption": "低い声\n\tゆっくり"})).japanese_voice_caption, "低い声\n\tゆっくり");
        let tag = "a".repeat(STYLE_TAG_MAX_CHARS);
        assert_eq!(settings(json!({"multilingual_style_tag": tag})).multilingual_style_tag, tag);
        for (field, bad) in [
            ("japanese_voice_caption", json!("声".repeat(VOICE_CAPTION_MAX_CHARS + 1))),
            ("multilingual_voice_caption", json!("a\u{1b}b")),
            ("japanese_voice_caption", json!(1)),
            ("japanese_style_tag", json!("a".repeat(STYLE_TAG_MAX_CHARS + 1))),
            ("japanese_style_tag", json!("calm]今日は[whisper")),
            ("japanese_style_tag", json!("[calm]")),
            ("multilingual_style_tag", json!("<whisper>")),
            ("japanese_style_tag", json!("calm\nslow")),
            ("japanese_style_tag", json!("calm\tslow")),
            ("japanese_style_tag", json!("\u{7f}")),
        ] {
            assert!(VoiceSettings::from_value_on(&json!({ field: bad }), Platform::Other).is_err(), "{field}: {bad}");
        }
    }

    #[test]
    fn engine_settings_default_to_speechcpp_and_keep_older_files_readable() {
        let value = settings(json!({"mode": "original", "output_device": "cable"}));
        assert_eq!((value.japanese_engine.as_str(), value.engine_voice_id.as_str()), ("speechcpp", ""));
        assert_eq!((value.voicevox_url.as_str(), value.coeiroink_url.as_str()), ("http://127.0.0.1:50021", "http://127.0.0.1:50032"));
    }

    #[test]
    fn japanese_goes_to_the_chosen_engine_and_other_languages_stay_on_speechcpp() {
        let value = settings(json!({"mode": "original", "output_device": "cable", "japanese_engine": "voicevox",
            "engine_voice_id": "3", "engine_voice_speaker": "ずんだもん", "engine_voice_style": "ノーマル",
            "japanese_seed": "7", "multilingual_server": "external", "multilingual_url": "http://localhost:8080"}));
        let request = value.request_for(&chat("こんにちは", "Japanese"), None).unwrap();
        assert_eq!((request.url.as_str(), request.language, request.engine), ("http://127.0.0.1:50021", "ja", "voicevox"));
        assert_eq!(request.engine_voice, Some(EngineVoice { id: "3".into(), speaker: "ずんだもん".into(), style: "ノーマル".into() }));
        assert_eq!((value.engine_for("Japanese").unwrap(), value.engine_for("English").unwrap()), ("voicevox", "speechcpp"));
        assert_eq!(value.options_for("Japanese").unwrap(), SynthesisOptions::default(), "the seed is speech.cpp's");
        // The Japanese speech.cpp URL is unused, so sharing it with the multilingual one is allowed.
        let english = value.request_for(&chat("hello", "English"), None).unwrap();
        assert_eq!(english, SpeechRequest::speechcpp("http://localhost:8080".into(), "ryan", "en", "hello".into()));
    }

    #[test]
    fn an_engine_without_a_chosen_voice_fails_with_a_code_the_ui_can_explain() {
        let value = settings(json!({"mode": "original", "output_device": "cable", "japanese_engine": "coeiroink"}));
        assert_eq!(value.request_for(&chat("x", "ja"), None).unwrap_err().failure_code(), "tts_engine_voice_unset");
    }

    #[test]
    fn engine_settings_are_validated() {
        for value in [
            json!({"japanese_engine": "unknown"}),
            json!({"japanese_engine": "multilingual"}),
            json!({"voicevox_url": "http://example.com:50021"}),
            json!({"coeiroink_url": "http://100.64.0.1:50032"}),
            json!({"aivis_url": "http://127.0.0.1:10101?key=1"}),
            json!({"engine_voice_id": "1 or 1"}),
            json!({"engine_voice_id": "x".repeat(80)}),
            json!({"engine_voice_id": "-1"}),
            json!({"engine_voice_id": "+1"}),
            json!({"engine_voice_id": "2147483648"}),
            json!({"engine_voice_id": "4294967295"}),
            json!({"engine_voice_id": "10000000000"}),
            json!({"engine_voice_id": "00000000001"}),
            json!({"engine_voice_id": "ab-12:-1"}),
            json!({"engine_voice_id": "ab-12:2147483648"}),
            json!({"engine_voice_id": "ab-12:10000000000"}),
            json!({"engine_voice_id": "ab-12:abc"}),
            json!({"engine_voice_speaker": "bad\nname"}),
            json!({"engine_voice_style": "y".repeat(200)}),
        ] {
            assert!(VoiceSettings::from_value_on(&value, Platform::Other).is_err(), "{value}");
        }
        for id in ["0", "123456789", "1878365376", "2147483647", "7ffcb7ce-00ec-4bdc-82cd-45a8889e43ff:0", "ABC-def:12", "ABC-def:2147483647"] {
            assert!(VoiceSettings::from_value_on(&json!({"engine_voice_id": id}), Platform::Other).is_ok(), "{id}");
        }
    }

    #[test]
    fn coeiroink_reading_settings_default_to_the_earlier_fixed_values_and_are_checked() {
        assert_eq!(VoiceSettings::default().coeiroink_params(), CoeiroinkParams::default());
        let value = settings(json!({"mode": "original", "output_device": "cable", "japanese_engine": "coeiroink", "engine_voice_id": "ab-12:0",
            "coeiroink_speed": "1.25", "coeiroink_volume": "0", "coeiroink_pitch": "-0.05", "coeiroink_intonation": "2",
            "coeiroink_pre_phoneme": "0.0", "coeiroink_post_phoneme": "1.5", "coeiroink_sampling_rate": "48000"}));
        let params = CoeiroinkParams { speed: 1.25, volume: 0.0, pitch: -0.05, intonation: 2.0, pre_phoneme: 0.0, post_phoneme: 1.5, sampling_rate: 48_000 };
        assert_eq!(value.coeiroink_params(), params);
        assert_eq!(value.request_for(&chat("x", "ja"), None).unwrap().coeiroink, Some(params));
        assert_eq!(settings(value.to_value()), value);
        // Other engines carry none.
        let voicevox = settings(json!({"mode": "original", "output_device": "cable", "japanese_engine": "voicevox", "engine_voice_id": "3"}));
        assert_eq!(voicevox.request_for(&chat("x", "ja"), None).unwrap().coeiroink, None);
        for (field, bad) in [
            ("coeiroink_speed", "0.4"), ("coeiroink_speed", "2.01"), ("coeiroink_speed", "1e0"), ("coeiroink_speed", "NaN"),
            ("coeiroink_speed", "inf"), ("coeiroink_speed", ""), ("coeiroink_speed", "1."), ("coeiroink_speed", ".5"), ("coeiroink_speed", "+1"),
            ("coeiroink_volume", "-0.1"), ("coeiroink_pitch", "0.2"), ("coeiroink_intonation", "2.5"),
            ("coeiroink_pre_phoneme", "1.6"), ("coeiroink_post_phoneme", "-1"),
            ("coeiroink_sampling_rate", "22050"), ("coeiroink_sampling_rate", "24000.0"), ("coeiroink_sampling_rate", ""),
        ] {
            assert!(VoiceSettings::from_value_on(&json!({ field: bad }), Platform::Other).is_err(), "{field}={bad}");
        }
    }

    #[test]
    fn each_voicevox_api_engine_has_its_own_scales_that_default_to_the_engines_own() {
        assert!(AudioQueryScales::default().changed().is_empty(), "a query at its defaults is not touched");
        for engine in AUDIO_QUERY_ENGINES {
            assert_eq!(VoiceSettings::default().audio_query_scales(engine), AudioQueryScales::default());
        }
        let value = settings(json!({"mode": "original", "output_device": "cable", "japanese_engine": "aivis", "engine_voice_id": "888753760",
            "aivis_speed": "1.25", "aivis_volume": "0", "aivis_pitch": "-0.05", "aivis_intonation": "2", "voicevox_speed": "0.5"}));
        let scales = AudioQueryScales { speed: 1.25, volume: 0.0, pitch: -0.05, intonation: 2.0 };
        assert_eq!(value.audio_query_scales("aivis"), scales);
        assert_eq!(value.audio_query_scales("voicevox"), AudioQueryScales { speed: 0.5, ..AudioQueryScales::default() }, "VOICEVOX keeps its own");
        assert_eq!(value.audio_query_scales("sharevox"), AudioQueryScales::default());
        let request = value.request_for(&chat("x", "ja"), None).unwrap();
        assert_eq!((request.audio_query, request.coeiroink), (Some(scales), None));
        assert_eq!(scales.changed(), [("speedScale", 1.25), ("volumeScale", 0.0), ("pitchScale", -0.05), ("intonationScale", 2.0)]);
        assert_eq!(AudioQueryScales { pitch: 0.1, ..AudioQueryScales::default() }.changed(), [("pitchScale", 0.1)], "only what was set");
        assert_eq!(settings(value.to_value()), value);
        // COEIROINK and speech.cpp carry none.
        let coeiroink = settings(json!({"mode": "original", "output_device": "cable", "japanese_engine": "coeiroink", "engine_voice_id": "ab-12:0"}));
        assert_eq!(coeiroink.request_for(&chat("x", "ja"), None).unwrap().audio_query, None);
        let speechcpp = settings(json!({"mode": "original", "output_device": "cable", "japanese_server": "external"}));
        assert_eq!(speechcpp.request_for(&chat("x", "ja"), None).unwrap().audio_query, None);
        for (field, bad) in [
            ("voicevox_speed", "0.4"), ("voicevox_speed", "2.01"), ("voicevox_speed", "1e0"), ("voicevox_speed", "NaN"), ("voicevox_speed", ""),
            ("aivis_volume", "-0.1"), ("aivis_volume", "2.5"), ("aivis_pitch", "0.2"), ("sharevox_pitch", "-0.16"),
            ("sharevox_intonation", "2.5"), ("sharevox_intonation", "+1"),
        ] {
            assert!(VoiceSettings::from_value_on(&json!({ field: bad }), Platform::Other).is_err(), "{field}={bad}");
        }
    }

    #[test]
    fn normalize_returns_the_saved_form_or_none() {
        let saved = normalize_settings(&json!({"mode": "original", "output_device": "cable"})).unwrap();
        assert_eq!(saved.len(), VoiceSettings::FIELDS.len());
        assert_eq!(saved["mode"], "original");
        assert!(normalize_settings(&json!({"mode": "loud"})).is_none());
    }

    #[test]
    fn local_url_accepts_legacy_trailing_empty_query_and_rejects_non_empty_queries() {
        assert_eq!(local_url("http://127.0.0.1:8080?").unwrap(), "http://127.0.0.1:8080");
        assert_eq!(local_url("http://127.0.0.1:8080/?").unwrap(), "http://127.0.0.1:8080");
        assert!(local_url("http://127.0.0.1:8080?x=1").is_err());
        assert!(local_url("http://127.0.0.1:8080??").is_err());
        let loaded = VoiceSettings::from_value_on(
            &json!({"japanese_url": "http://127.0.0.1:8080?", "japanese_server": "external"}),
            Platform::Other,
        )
        .unwrap();
        assert_eq!(local_url(&loaded.japanese_url).unwrap(), "http://127.0.0.1:8080");
    }
}
