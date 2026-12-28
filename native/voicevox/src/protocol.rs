//! The pipe contract between the app and `astarot-voicevox-worker`, "VVX1".
//!
//! A packet is `b"VVX1"`, the length of a JSON header as a little-endian u32, the header, then
//! `pcm_bytes` of 24 kHz mono s16le audio (none for a packet without audio). The app writes
//! [`Request`]s to the worker's standard input and reads [`Event`]s from its standard output.
//! Nothing else goes over the pipes, and nothing the worker writes reaches the screen or a log
//! beyond the fixed codes in [`codes`].
//!
//! Each `speak` request has an id larger than the one before. The worker answers it with `audio`
//! packets and then one `end`, or with one `error`. `cancel` ends every request up to its id: the
//! one being synthesized stops at the next part (in parts, about 0.3 s of audio), and the queued
//! ones end without any audio.

use std::io::{self, Read, Write};

use serde_json::{json, Map, Value};

/// The sample rate of every packet's audio: the rate of the VOICEVOX voices (`outputSamplingRate`
/// of an AudioQuery, which the worker keeps at this value).
pub const RATE: u32 = 24_000;
const MAGIC: &[u8; 4] = b"VVX1";
/// A header holds at most one text of [`MAX_TEXT_CHARS`] characters, escaped.
pub const HEADER_LIMIT: usize = 64 * 1024;
/// The most audio one packet carries: 2 s.
pub const MAX_PCM_BYTES: usize = RATE as usize * 2 * 2;
/// The longest text one request may carry, as the installed engines' limit (`MAX_TEXT`).
pub const MAX_TEXT_CHARS: usize = 4000;
/// The version of this contract, in `ready`.
pub const PROTOCOL: u64 = 1;

/// The fixed codes the worker reports. A start that fails says one of the start codes in
/// `failed`; a request that fails says one of the request codes in `error`.
pub mod codes {
    /// The runtime folder lacks a file the worker loads.
    pub const RUNTIME_INCOMPLETE: &str = "voicevox_runtime_incomplete";
    /// The C API could not be loaded, or lacks a function the worker calls.
    pub const LIBRARY_FAILED: &str = "voicevox_library_failed";
    /// VOICEVOX's ONNX Runtime could not be loaded.
    pub const ONNXRUNTIME_FAILED: &str = "voicevox_onnxruntime_failed";
    /// The Open JTalk dictionary could not be read.
    pub const DICTIONARY_FAILED: &str = "voicevox_dictionary_failed";
    /// The GPU route was asked for and the synthesizer could not start on the GPU.
    pub const GPU_UNAVAILABLE: &str = "voicevox_gpu_unavailable";
    /// The synthesizer could not start.
    pub const SYNTHESIZER_FAILED: &str = "voicevox_synthesizer_failed";
    /// The voice model (VVM) could not be opened or loaded.
    pub const MODEL_FAILED: &str = "voicevox_model_failed";
    /// The arguments of the worker were not valid.
    pub const ARGUMENTS_INVALID: &str = "voicevox_arguments_invalid";
    pub const START: [&str; 8] = [RUNTIME_INCOMPLETE, LIBRARY_FAILED, ONNXRUNTIME_FAILED, DICTIONARY_FAILED, GPU_UNAVAILABLE, SYNTHESIZER_FAILED, MODEL_FAILED, ARGUMENTS_INVALID];

    /// The loaded voice model has no style of the request's id.
    pub const STYLE_MISSING: &str = "voicevox_style_missing";
    /// The text could not be read (Open JTalk found nothing to say, or it is not valid).
    pub const TEXT_INVALID: &str = "voicevox_text_invalid";
    /// The synthesis failed.
    pub const SYNTHESIS_FAILED: &str = "voicevox_synthesis_failed";
    pub const REQUEST: [&str; 3] = [STYLE_MISSING, TEXT_INVALID, SYNTHESIS_FAILED];
}

/// A broken pipe or a packet outside the contract. The code is fixed; it never carries what the
/// other side wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolError(pub &'static str);

impl ProtocolError {
    pub fn code(&self) -> &'static str {
        self.0
    }
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ProtocolError {}

const EOF: ProtocolError = ProtocolError("voicevox_worker_eof");
const INVALID: ProtocolError = ProtocolError("voicevox_packet_invalid");

/// How the worker synthesizes, for the whole life of the process (`--synthesis`). The app
/// chooses it from a measurement in another process (ADR-019, the decision note), so a process
/// that reads in parts never synthesizes a whole sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synthesis {
    /// About 0.3 s at a time: the first sound comes early and a stop takes effect between parts.
    Parts,
    /// One sentence at a time, when parts cannot keep up with playback.
    Whole,
}

impl Synthesis {
    pub fn name(self) -> &'static str {
        match self {
            Synthesis::Parts => "parts",
            Synthesis::Whole => "whole",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "parts" => Some(Synthesis::Parts),
            "whole" => Some(Synthesis::Whole),
            _ => None,
        }
    }
}

/// Where the synthesizer runs (`--device`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Cpu,
    /// DirectML, with the DirectML build of VOICEVOX's ONNX Runtime (Windows).
    Gpu,
}

impl Device {
    pub fn name(self) -> &'static str {
        match self {
            Device::Cpu => "cpu",
            Device::Gpu => "gpu",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "cpu" => Some(Device::Cpu),
            "gpu" => Some(Device::Gpu),
            _ => None,
        }
    }

    /// The CPU threads of each of the voice model's inference sessions (decided 2026-11-29): 4
    /// on the GPU route, 8 on the CPU route. Never 0: VOICEVOX's automatic choice started 125
    /// threads on a 16-core PC and broke up playback.
    pub fn threads(self) -> u16 {
        match self {
            Device::Cpu => 8,
            Device::Gpu => 4,
        }
    }
}

/// The most CPU threads a worker may be started with.
pub const MAX_THREADS: u16 = 64;

/// How a voice reads: the Scale fields of the AudioQuery, in the ranges of VOICEVOX's own
/// sliders. A field at its default is left as VOICEVOX wrote it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scales {
    pub speed: f64,
    pub volume: f64,
    pub pitch: f64,
    pub intonation: f64,
}

impl Default for Scales {
    fn default() -> Self {
        Self { speed: 1.0, volume: 1.0, pitch: 0.0, intonation: 1.0 }
    }
}

/// `(AudioQuery field, minimum, maximum)` of each Scale.
const SCALE_RANGES: [(&str, f64, f64); 4] = [("speedScale", 0.5, 2.0), ("volumeScale", 0.0, 2.0), ("pitchScale", -0.15, 0.15), ("intonationScale", 0.0, 2.0)];

impl Scales {
    fn values(&self) -> [f64; 4] {
        [self.speed, self.volume, self.pitch, self.intonation]
    }

    /// Every value finite and within its range.
    pub fn valid(&self) -> bool {
        self.values().iter().zip(SCALE_RANGES).all(|(value, (_, min, max))| value.is_finite() && (min..=max).contains(value))
    }

    /// `(AudioQuery field, value)` of the fields away from their default.
    pub fn changed(&self) -> Vec<(&'static str, f64)> {
        let defaults = Self::default().values();
        self.values().into_iter().zip(defaults).zip(SCALE_RANGES).filter(|((value, default), _)| value != default).map(|((value, _), (field, _, _))| (field, value)).collect()
    }
}

/// One text to read aloud in a voice.
#[derive(Debug, Clone, PartialEq)]
pub struct Speak {
    pub id: u64,
    /// The style id of the voice (VOICEVOX's `StyleId`).
    pub style: u32,
    pub text: String,
    pub scales: Scales,
}

/// What the app asks the worker.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Speak(Speak),
    /// End every request whose id is at most `through`.
    Cancel {
        through: u64,
    },
    /// End the process: the request being synthesized stops at its next part.
    Quit,
}

/// One style a voice model offers for reading text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub id: u32,
    pub name: String,
}

/// One character of a voice model, with the styles that read text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    pub speaker_uuid: String,
    pub name: String,
    pub styles: Vec<Style>,
}

/// The worker is ready: what it loaded and how it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    /// The C API's version (`voicevox_get_version`).
    pub version: String,
    /// Whether the synthesizer runs on the GPU.
    pub gpu: bool,
    pub threads: u16,
    pub synthesis: Synthesis,
    pub voices: Vec<Voice>,
}

/// How fast rendering in parts ran in a `--measure` process: `audio_ms` of audio in
/// `elapsed_ms`, the time from the request to its last part, the warm-up left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measured {
    pub audio_ms: u64,
    pub elapsed_ms: u64,
    /// From the request to its first part.
    pub first_part_ms: u64,
    pub gpu: bool,
}

impl Measured {
    /// How many times faster than real time it rendered.
    pub fn speed(&self) -> f64 {
        self.audio_ms as f64 / self.elapsed_ms.max(1) as f64
    }
}

/// What the worker tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Ready(Ready),
    /// The worker could not start (a code of [`codes::START`]), or its measurement failed (one of
    /// [`codes::REQUEST`]); it ends after this packet.
    Failed {
        code: &'static str,
    },
    Audio {
        id: u64,
        pcm: Vec<u8>,
    },
    /// The request's last packet. `cancelled`: it was cancelled before its end.
    End {
        id: u64,
        cancelled: bool,
    },
    /// The request failed; nothing more comes for it.
    Error {
        id: u64,
        code: &'static str,
    },
    Measured(Measured),
    /// `--check`: the libraries load and a synthesizer starts on the device.
    Checked {
        version: String,
        gpu: bool,
    },
}

/// Writes one packet: the header and its audio.
pub fn write_packet(writer: &mut dyn Write, header: &Value, pcm: &[u8]) -> io::Result<()> {
    let mut header = header.clone();
    header["pcm_bytes"] = json!(pcm.len());
    let text = serde_json::to_vec(&header).expect("a JSON value serializes");
    if text.len() > HEADER_LIMIT || pcm.len() > MAX_PCM_BYTES || !pcm.len().is_multiple_of(2) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, INVALID.0));
    }
    let mut packet = Vec::with_capacity(8 + text.len() + pcm.len());
    packet.extend_from_slice(MAGIC);
    packet.extend_from_slice(&(text.len() as u32).to_le_bytes());
    packet.extend_from_slice(&text);
    packet.extend_from_slice(pcm);
    writer.write_all(&packet)?;
    writer.flush()
}

/// Reads one packet: its header and its audio. A closed pipe is `voicevox_worker_eof`; anything
/// outside the contract is `voicevox_packet_invalid`.
pub fn read_packet(reader: &mut dyn Read) -> Result<(Map<String, Value>, Vec<u8>), ProtocolError> {
    let mut read_exact = |size: usize| -> Result<Vec<u8>, ProtocolError> {
        let mut buffer = vec![0; size];
        let mut filled = 0;
        while filled < size {
            match reader.read(&mut buffer[filled..]) {
                Ok(0) => return Err(EOF),
                Ok(count) => filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(EOF),
            }
        }
        Ok(buffer)
    };
    let prefix = read_exact(8)?;
    let length = u32::from_le_bytes(prefix[4..8].try_into().expect("four bytes")) as usize;
    if &prefix[..4] != MAGIC || !(2..=HEADER_LIMIT).contains(&length) {
        return Err(INVALID);
    }
    let header = read_exact(length)?;
    let Ok(Value::Object(header)) = serde_json::from_slice::<Value>(&header) else { return Err(INVALID) };
    let size = header.get("pcm_bytes").and_then(Value::as_u64).ok_or(INVALID)? as usize;
    if size > MAX_PCM_BYTES || !size.is_multiple_of(2) {
        return Err(INVALID);
    }
    Ok((header, read_exact(size)?))
}

fn blank(value: &str) -> bool {
    value.chars().all(|c| c.is_whitespace() || c == '\u{200b}')
}

/// Display names must fit in the pipe and contain more than spaces.
pub fn valid_name(name: &str) -> bool {
    !blank(name) && name.chars().count() <= 128 && !name.chars().any(char::is_control)
}

/// VOICEVOX writes speaker UUIDs as 8-4-4-4-12 hexadecimal digits.
pub fn valid_speaker_uuid(uuid: &str) -> bool {
    uuid.len() == 36
        && uuid.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn text<'a>(header: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    header.get(key).and_then(Value::as_str)
}

fn id(header: &Map<String, Value>, key: &str) -> Option<u64> {
    header.get(key).and_then(Value::as_u64).filter(|id| *id < 1 << 53)
}

/// `code` when it is one of `known`.
fn known_code(header: &Map<String, Value>, known: &[&'static str]) -> Option<&'static str> {
    let code = text(header, "code")?;
    known.iter().copied().find(|known| *known == code)
}

impl Request {
    pub fn header(&self) -> Value {
        match self {
            Request::Speak(speak) => json!({
                "type": "speak", "id": speak.id, "style": speak.style, "text": speak.text,
                "speed": speak.scales.speed, "volume": speak.scales.volume, "pitch": speak.scales.pitch, "intonation": speak.scales.intonation,
            }),
            Request::Cancel { through } => json!({ "type": "cancel", "through": through }),
            Request::Quit => json!({ "type": "quit" }),
        }
    }

    pub fn write(&self, writer: &mut dyn Write) -> io::Result<()> {
        let header = self.header();
        Self::parse(header.as_object().expect("request header"), &[]).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.0))?;
        write_packet(writer, &header, &[])
    }

    /// A request from its packet. Requests carry no audio.
    pub fn parse(header: &Map<String, Value>, pcm: &[u8]) -> Result<Self, ProtocolError> {
        if !pcm.is_empty() {
            return Err(INVALID);
        }
        match text(header, "type") {
            Some("speak") => {
                let number = |key: &str| header.get(key).and_then(Value::as_f64);
                let scales = Scales {
                    speed: number("speed").ok_or(INVALID)?,
                    volume: number("volume").ok_or(INVALID)?,
                    pitch: number("pitch").ok_or(INVALID)?,
                    intonation: number("intonation").ok_or(INVALID)?,
                };
                let style = header.get("style").and_then(Value::as_u64).and_then(|style| u32::try_from(style).ok()).ok_or(INVALID)?;
                let words = text(header, "text").ok_or(INVALID)?;
                if !scales.valid() || blank(words) || words.chars().count() > MAX_TEXT_CHARS || words.contains('\0') {
                    return Err(INVALID);
                }
                Ok(Request::Speak(Speak { id: id(header, "id").ok_or(INVALID)?, style, text: words.to_owned(), scales }))
            }
            Some("cancel") => Ok(Request::Cancel { through: id(header, "through").ok_or(INVALID)? }),
            Some("quit") => Ok(Request::Quit),
            _ => Err(INVALID),
        }
    }

    pub fn read(reader: &mut dyn Read) -> Result<Self, ProtocolError> {
        let (header, pcm) = read_packet(reader)?;
        Self::parse(&header, &pcm)
    }
}

impl Event {
    pub fn header(&self) -> Value {
        match self {
            Event::Ready(ready) => json!({
                "type": "ready", "protocol": PROTOCOL, "version": ready.version, "gpu": ready.gpu, "threads": ready.threads,
                "synthesis": ready.synthesis.name(), "rate": RATE,
                "voices": ready.voices.iter().map(|voice| json!({
                    "speaker_uuid": voice.speaker_uuid, "name": voice.name,
                    "styles": voice.styles.iter().map(|style| json!({ "id": style.id, "name": style.name })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            }),
            Event::Failed { code } => json!({ "type": "failed", "protocol": PROTOCOL, "code": code }),
            Event::Audio { id, .. } => json!({ "type": "audio", "id": id, "rate": RATE }),
            Event::End { id, cancelled } => json!({ "type": "end", "id": id, "cancelled": cancelled }),
            Event::Error { id, code } => json!({ "type": "error", "id": id, "code": code }),
            Event::Measured(measured) => json!({
                "type": "measured", "protocol": PROTOCOL, "audio_ms": measured.audio_ms, "elapsed_ms": measured.elapsed_ms,
                "first_part_ms": measured.first_part_ms, "gpu": measured.gpu,
            }),
            Event::Checked { version, gpu } => json!({ "type": "checked", "protocol": PROTOCOL, "version": version, "gpu": gpu }),
        }
    }

    pub fn write(&self, writer: &mut dyn Write) -> io::Result<()> {
        let pcm: &[u8] = match self {
            Event::Audio { pcm, .. } => pcm,
            _ => &[],
        };
        let header = self.header();
        // Only Audio can carry samples. Validate its header without copying the PCM;
        // write_packet checks the actual byte count and alignment before writing.
        Self::parse(header.as_object().expect("event header"), Vec::new()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.0))?;
        write_packet(writer, &header, pcm)
    }

    /// An event from its packet. Names and versions longer than 128 characters, or with
    /// control characters, are refused: they go to the screen.
    pub fn parse(header: &Map<String, Value>, pcm: Vec<u8>) -> Result<Self, ProtocolError> {
        let name = |value: Option<&Value>| value.and_then(Value::as_str).filter(|name| valid_name(name)).map(str::to_owned);
        let flag = |key: &str| header.get(key).and_then(Value::as_bool);
        let kind = text(header, "type").ok_or(INVALID)?;
        if kind != "audio" && !pcm.is_empty() {
            return Err(INVALID);
        }
        let protocol_ok = || header.get("protocol").and_then(Value::as_u64) == Some(PROTOCOL);
        match kind {
            "ready" => {
                let threads = header.get("threads").and_then(Value::as_u64).and_then(|threads| u16::try_from(threads).ok()).filter(|threads| (1..=MAX_THREADS).contains(threads)).ok_or(INVALID)?;
                let synthesis = text(header, "synthesis").and_then(Synthesis::parse).ok_or(INVALID)?;
                if !protocol_ok() || header.get("rate").and_then(Value::as_u64) != Some(u64::from(RATE)) {
                    return Err(INVALID);
                }
                let mut voices = Vec::new();
                for voice in header.get("voices").and_then(Value::as_array).ok_or(INVALID)? {
                    let speaker_uuid = voice.get("speaker_uuid").and_then(Value::as_str).filter(|uuid| valid_speaker_uuid(uuid)).ok_or(INVALID)?;
                    let mut styles = Vec::new();
                    for style in voice.get("styles").and_then(Value::as_array).ok_or(INVALID)? {
                        let id = style.get("id").and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok()).ok_or(INVALID)?;
                        styles.push(Style { id, name: name(style.get("name")).ok_or(INVALID)? });
                    }
                    voices.push(Voice { speaker_uuid: speaker_uuid.to_owned(), name: name(voice.get("name")).ok_or(INVALID)?, styles });
                }
                Ok(Event::Ready(Ready { version: name(header.get("version")).ok_or(INVALID)?, gpu: flag("gpu").ok_or(INVALID)?, threads, synthesis, voices }))
            }
            "failed" if protocol_ok() => Ok(Event::Failed { code: known_code(header, &codes::START).or_else(|| known_code(header, &codes::REQUEST)).ok_or(INVALID)? }),
            "audio" => {
                if header.get("rate").and_then(Value::as_u64) != Some(u64::from(RATE)) {
                    return Err(INVALID);
                }
                Ok(Event::Audio { id: id(header, "id").ok_or(INVALID)?, pcm })
            }
            "end" => Ok(Event::End { id: id(header, "id").ok_or(INVALID)?, cancelled: flag("cancelled").ok_or(INVALID)? }),
            "error" => Ok(Event::Error { id: id(header, "id").ok_or(INVALID)?, code: known_code(header, &codes::REQUEST).ok_or(INVALID)? }),
            "measured" if protocol_ok() => {
                let number = |key: &str| header.get(key).and_then(Value::as_u64).filter(|ms| *ms < 1 << 40).ok_or(INVALID);
                let elapsed_ms = number("elapsed_ms")?;
                let first_part_ms = number("first_part_ms")?;
                if first_part_ms > elapsed_ms {
                    return Err(INVALID);
                }
                Ok(Event::Measured(Measured { audio_ms: number("audio_ms")?, elapsed_ms, first_part_ms, gpu: flag("gpu").ok_or(INVALID)? }))
            }
            "checked" if protocol_ok() => Ok(Event::Checked { version: name(header.get("version")).ok_or(INVALID)?, gpu: flag("gpu").ok_or(INVALID)? }),
            _ => Err(INVALID),
        }
    }

    pub fn read(reader: &mut dyn Read) -> Result<Self, ProtocolError> {
        let (header, pcm) = read_packet(reader)?;
        Self::parse(&header, pcm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip_request(request: Request) {
        let mut bytes = Vec::new();
        request.write(&mut bytes).unwrap();
        assert_eq!(Request::read(&mut bytes.as_slice()).unwrap(), request);
    }

    fn round_trip_event(event: Event) {
        let mut bytes = Vec::new();
        event.write(&mut bytes).unwrap();
        assert_eq!(Event::read(&mut bytes.as_slice()).unwrap(), event);
    }

    #[test]
    fn invalid_requests_and_events_write_no_bytes() {
        let limit = 1 << 53;
        let speak = Speak { id: 1, style: 0, text: "a".into(), scales: Scales::default() };
        let mut bytes = Vec::new();
        for request in [
            Request::Cancel { through: limit },
            Request::Speak(Speak { id: limit, ..speak.clone() }),
            Request::Speak(Speak { text: " ".into(), ..speak.clone() }),
            Request::Speak(Speak { scales: Scales { speed: 3.0, ..Scales::default() }, ..speak }),
        ] {
            assert_eq!(request.write(&mut bytes).unwrap_err().kind(), io::ErrorKind::InvalidInput);
            assert!(bytes.is_empty());
        }
        let ready = Ready { version: "1".into(), gpu: false, threads: 1, synthesis: Synthesis::Parts, voices: Vec::new() };
        let bad_voice = Voice { speaker_uuid: "x".into(), name: "A".into(), styles: Vec::new() };
        for event in [
            Event::Ready(Ready { threads: 0, ..ready.clone() }),
            Event::Ready(Ready { voices: vec![bad_voice], ..ready }),
            Event::Checked { version: String::new(), gpu: false },
            Event::Measured(Measured { audio_ms: 1 << 40, elapsed_ms: 1, first_part_ms: 1, gpu: false }),
            Event::Failed { code: "unknown" },
            Event::Error { id: 1, code: codes::GPU_UNAVAILABLE },
            Event::Error { id: limit, code: codes::TEXT_INVALID },
            Event::Audio { id: limit, pcm: vec![1, 0] },
            Event::End { id: limit, cancelled: false },
        ] {
            assert_eq!(event.write(&mut bytes).unwrap_err().kind(), io::ErrorKind::InvalidInput);
            assert!(bytes.is_empty());
        }
        round_trip_request(Request::Cancel { through: limit - 1 });
        round_trip_event(Event::End { id: limit - 1, cancelled: false });
    }

    #[test]
    fn first_part_must_finish_within_the_total_time_in_both_directions() {
        let measurement = |first_part_ms| Event::Measured(Measured { audio_ms: 100, elapsed_ms: 0, first_part_ms, gpu: false });
        round_trip_event(measurement(0));
        let invalid = measurement(1);
        let mut bytes = Vec::new();
        assert_eq!(invalid.write(&mut bytes).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(bytes.is_empty());
        write_packet(&mut bytes, &invalid.header(), &[]).unwrap();
        assert_eq!(Event::read(&mut bytes.as_slice()), Err(INVALID));
    }

    #[test]
    fn an_unused_overflowing_number_invalidates_the_entire_packet() {
        for (number, valid) in [("1e308", true), ("1e999", false)] {
            let header = format!(r#"{{"type":"quit","pcm_bytes":0,"unused":{{"n":{number}}}}}"#);
            let mut bytes = MAGIC.to_vec();
            bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
            bytes.extend_from_slice(header.as_bytes());
            assert_eq!(Request::read(&mut bytes.as_slice()), if valid { Ok(Request::Quit) } else { Err(INVALID) });
        }
    }

    #[test]
    fn only_known_speed_steps_may_round_to_the_adjacent_float() {
        // Without serde_json/float_roundtrip, these 11 hundredth steps can shift by
        // one ULP. Exact equality still applies to every other field and step. Decimal
        // inputs near speed 0.5/2.0 and pitch 0.15 can also round across a boundary:
        // the range check uses the decoded f64, with no tolerance beyond the endpoints.
        for step in 0..=150 {
            let speed = 0.5 + f64::from(step) / 100.0;
            let mut expected = Speak { id: 7, style: 3, text: "a".into(), scales: Scales { speed, ..Scales::default() } };
            let mut bytes = Vec::new();
            Request::Speak(expected.clone()).write(&mut bytes).unwrap();
            let Request::Speak(actual) = Request::read(&mut bytes.as_slice()).unwrap() else { panic!("expected speak") };
            if actual.scales.speed != speed {
                expected.scales.speed = match step {
                    41 | 42 | 43 | 59 | 61 | 84 | 86 => speed.next_up(),
                    64 | 66 | 89 | 91 => speed.next_down(),
                    _ => speed,
                };
            }
            assert_eq!(actual, expected, "step {step}");
        }
    }

    #[test]
    fn requests_and_events_go_through_the_pipe_unchanged() {
        round_trip_request(Request::Speak(Speak { id: 7, style: 3, text: "こんにちは。\n元気？".into(), scales: Scales { speed: 1.25, ..Scales::default() } }));
        round_trip_request(Request::Cancel { through: 9 });
        round_trip_request(Request::Quit);
        let voices = vec![Voice { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9".into(), name: "ずんだもん".into(), styles: vec![Style { id: 3, name: "ノーマル".into() }] }];
        round_trip_event(Event::Ready(Ready { version: "0.17.1".into(), gpu: false, threads: 8, synthesis: Synthesis::Parts, voices }));
        round_trip_event(Event::Failed { code: codes::GPU_UNAVAILABLE });
        round_trip_event(Event::Audio { id: 7, pcm: vec![1, 0, 2, 0] });
        round_trip_event(Event::End { id: 7, cancelled: true });
        round_trip_event(Event::Error { id: 7, code: codes::TEXT_INVALID });
        round_trip_event(Event::Measured(Measured { audio_ms: 2000, elapsed_ms: 1000, first_part_ms: 40, gpu: true }));
        round_trip_event(Event::Checked { version: "0.17.1".into(), gpu: true });
    }

    #[test]
    fn packets_outside_the_contract_are_refused() {
        let invalid = |header: Value, pcm: &[u8]| {
            let mut bytes = Vec::new();
            write_packet(&mut bytes, &header, pcm).unwrap();
            (Request::read(&mut bytes.as_slice()).err(), Event::read(&mut bytes.as_slice()).err())
        };
        let speak = |change: &dyn Fn(&mut Value)| {
            let mut header = Request::Speak(Speak { id: 1, style: 3, text: "あ".into(), scales: Scales::default() }).header();
            change(&mut header);
            invalid(header, &[]).0
        };
        assert_eq!(speak(&|_| {}), None);
        assert_eq!(speak(&|h| h["text"] = json!("  ")), Some(INVALID), "nothing to say");
        assert_eq!(speak(&|h| h["text"] = json!("あ".repeat(MAX_TEXT_CHARS + 1))), Some(INVALID));
        assert_eq!(speak(&|h| h["speed"] = json!(3.0)), Some(INVALID), "out of VOICEVOX's range");
        assert_eq!(speak(&|h| h["style"] = json!(-1)), Some(INVALID));
        assert_eq!(speak(&|h| h["id"] = json!(1u64 << 60)), Some(INVALID));
        assert_eq!(invalid(json!({"type": "speak"}), &[1, 0]).0, Some(INVALID), "a request carries no audio");
        assert_eq!(invalid(json!({"type": "end", "id": 1, "cancelled": false}), &[1, 0]).1, Some(INVALID));
        assert_eq!(invalid(json!({"type": "failed", "protocol": 1, "code": "anything"}), &[]).1, Some(INVALID), "only fixed codes");
        assert_eq!(invalid(json!({"type": "error", "id": 1, "code": codes::GPU_UNAVAILABLE}), &[]).1, Some(INVALID), "a start code is not a request's");
        assert_eq!(invalid(json!({"type": "audio", "id": 1, "rate": 48000}), &[1, 0]).1, Some(INVALID));
        let ready = Event::Ready(Ready { version: "0.17.1".into(), gpu: false, threads: 8, synthesis: Synthesis::Parts, voices: Vec::new() }).header();
        assert_eq!(speak(&|h| h["text"] = json!(" \u{200b}　")), Some(INVALID));
        let mut voice = ready.clone();
        voice["voices"] = json!([{"speaker_uuid": "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9", "name": "A", "styles": [{"name": "B", "id": 1}]}]);
        assert_eq!(invalid(voice.clone(), &[]).1, None);
        for field in ["/voices/0/name", "/voices/0/styles/0/name"] {
            for spaces in [" ", "　"] {
                let mut bad = voice.clone();
                *bad.pointer_mut(field).unwrap() = json!(spaces);
                assert_eq!(invalid(bad, &[]).1, Some(INVALID));
            }
        }
        for uuid in ["-", "-ab--CD-", "388f246b08c41-4ac1-8e2d-5d79f3ff56d9", "388f246b-8c41-4ac1-8e2d-5d79f3ff56dz"] {
            voice["voices"][0]["speaker_uuid"] = json!(uuid);
            assert_eq!(invalid(voice.clone(), &[]).1, Some(INVALID));
        }
        let mut zero = ready.clone();
        zero["threads"] = json!(0);
        assert_eq!(invalid(zero, &[]).1, Some(INVALID), "never VOICEVOX's automatic threads");
        let mut control = ready;
        control["version"] = json!("0.17\u{7}");
        assert_eq!(invalid(control, &[]).1, Some(INVALID));

        assert_eq!(read_packet(&mut &b"VVC1\x02\0\0\0{}"[..]).unwrap_err(), INVALID, "another contract's magic");
        assert_eq!(read_packet(&mut &b"VVX1\x02\0\0\0[]"[..]).unwrap_err(), INVALID);
        assert_eq!(read_packet(&mut &b"VVX1"[..]).unwrap_err(), EOF);
        let mut odd = Vec::new();
        assert!(write_packet(&mut odd, &json!({"type": "audio"}), &[1]).is_err(), "half a sample");
    }

    #[test]
    fn scales_name_only_the_fields_away_from_their_defaults() {
        assert!(Scales::default().changed().is_empty());
        assert_eq!(Scales { pitch: -0.05, intonation: 1.5, ..Scales::default() }.changed(), vec![("pitchScale", -0.05), ("intonationScale", 1.5)]);
        assert!(!Scales { volume: f64::NAN, ..Scales::default() }.valid());
    }

    #[test]
    fn the_thread_counts_are_the_decided_ones() {
        assert_eq!((Device::Gpu.threads(), Device::Cpu.threads()), (4, 8));
        assert_eq!(Measured { audio_ms: 3300, elapsed_ms: 2000, first_part_ms: 50, gpu: true }.speed(), 1.65);
    }

    fn raw_packet(header_bytes: &[u8], pcm: &[u8]) -> Vec<u8> {
        let mut packet = Vec::with_capacity(8 + header_bytes.len() + pcm.len());
        packet.extend_from_slice(MAGIC);
        packet.extend_from_slice(&(header_bytes.len() as u32).to_le_bytes());
        packet.extend_from_slice(header_bytes);
        packet.extend_from_slice(pcm);
        packet
    }

    fn ready_header() -> Value {
        Event::Ready(Ready {
            version: "0.17.1".into(),
            gpu: false,
            threads: 8,
            synthesis: Synthesis::Parts,
            voices: vec![Voice { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9".into(), name: "ずんだもん".into(), styles: vec![Style { id: 3, name: "ノーマル".into() }] }],
        })
        .header()
    }

    fn parse_event_json(header: Value, pcm: Vec<u8>) -> Result<Event, ProtocolError> {
        let map = header.as_object().unwrap().clone();
        Event::parse(&map, pcm)
    }

    fn parse_request_json(header: Value, pcm: &[u8]) -> Result<Request, ProtocolError> {
        let map = header.as_object().unwrap().clone();
        Request::parse(&map, pcm)
    }

    #[test]
    fn scales_validate_all_endpoints_and_map_all_changed_fields() {
        let min_scales = Scales { speed: 0.5, volume: 0.0, pitch: -0.15, intonation: 0.0 };
        let max_scales = Scales { speed: 2.0, volume: 2.0, pitch: 0.15, intonation: 2.0 };
        assert!(min_scales.valid());
        assert!(max_scales.valid());
        for bad in [
            Scales { speed: 0.499, ..Scales::default() },
            Scales { speed: 2.001, ..Scales::default() },
            Scales { volume: -0.001, ..Scales::default() },
            Scales { volume: 2.001, ..Scales::default() },
            Scales { pitch: -0.151, ..Scales::default() },
            Scales { pitch: 0.151, ..Scales::default() },
            Scales { intonation: -0.001, ..Scales::default() },
            Scales { intonation: 2.001, ..Scales::default() },
            Scales { speed: f64::INFINITY, ..Scales::default() },
            Scales { intonation: f64::NEG_INFINITY, ..Scales::default() },
        ] {
            assert!(!bad.valid(), "{bad:?}");
        }
        assert_eq!(Scales { speed: 1.25, ..Scales::default() }.changed(), vec![("speedScale", 1.25)]);
        assert_eq!(Scales { volume: 0.5, ..Scales::default() }.changed(), vec![("volumeScale", 0.5)]);
        assert_eq!(Scales { speed: 1.25, volume: 0.5, pitch: -0.1, intonation: 1.5 }.changed(), vec![("speedScale", 1.25), ("volumeScale", 0.5), ("pitchScale", -0.1), ("intonationScale", 1.5)]);
    }

    #[test]
    fn speak_request_checks_text_boundaries_scales_ids_and_envelope() {
        let max_id = (1u64 << 53) - 1;
        let big_id = (1u64 << 32) + 7;
        let padded_4000 = format!(" {} ", "あ".repeat(MAX_TEXT_CHARS - 2));
        assert_eq!(padded_4000.chars().count(), MAX_TEXT_CHARS);

        let valid = Request::Speak(Speak { id: big_id, style: u32::MAX, text: padded_4000.clone(), scales: Scales { speed: 0.75, volume: 0.5, pitch: 0.1, intonation: 1.5 } });
        assert_eq!(parse_request_json(valid.header(), &[]).unwrap(), valid);

        let zero_req = Request::Speak(Speak { id: 0, style: 0, text: " あ ".into(), scales: Scales::default() });
        assert_eq!(parse_request_json(zero_req.header(), &[]).unwrap(), zero_req);

        let max_id_req = Request::Speak(Speak { id: max_id, style: 1, text: "あ".repeat(MAX_TEXT_CHARS), scales: Scales::default() });
        assert_eq!(parse_request_json(max_id_req.header(), &[]).unwrap(), max_id_req);

        // Non-empty PCM is refused even when every field of speak is valid.
        assert_eq!(parse_request_json(valid.header(), &[1, 0]), Err(INVALID));

        let mut cases: Vec<(&str, Value)> = Vec::new();
        let base = zero_req.header();
        let with = |mutate: &dyn Fn(&mut Value)| {
            let mut h = base.clone();
            mutate(&mut h);
            h
        };
        cases.push(("4001 with spaces", with(&|h| h["text"] = json!(format!(" {} ", "あ".repeat(MAX_TEXT_CHARS - 1))))));
        cases.push(("non-ascii space", with(&|h| h["text"] = json!("\u{3000}"))));
        cases.push(("interior nul", with(&|h| h["text"] = json!("a\0b"))));
        cases.push(("capitalized type", with(&|h| h["type"] = json!("Speak"))));
        cases.push(("id at 2^53", with(&|h| h["id"] = json!(1u64 << 53))));
        cases.push((
            "id missing with through",
            with(&|h| {
                h.as_object_mut().unwrap().remove("id");
                h["through"] = json!(1);
            }),
        ));
        cases.push(("style overflow", with(&|h| h["style"] = json!(u64::from(u32::MAX) + 1))));
        cases.push(("style string", with(&|h| h["style"] = json!("3"))));
        cases.push((
            "style missing",
            with(&|h| {
                h.as_object_mut().unwrap().remove("style");
            }),
        ));
        cases.push(("volume out of range", with(&|h| h["volume"] = json!(2.5))));
        cases.push(("pitch out of range", with(&|h| h["pitch"] = json!(-0.16))));
        cases.push(("intonation out of range", with(&|h| h["intonation"] = json!(-0.5))));
        for (label, header) in cases {
            assert_eq!(parse_request_json(header, &[]), Err(INVALID), "{label}");
        }
    }

    #[test]
    fn control_requests_check_bounds_key_selection_and_envelope() {
        let max_id = (1u64 << 53) - 1;
        assert_eq!(parse_request_json(json!({"type": "cancel", "through": 0}), &[]).unwrap(), Request::Cancel { through: 0 });
        assert_eq!(parse_request_json(json!({"type": "cancel", "through": max_id}), &[]).unwrap(), Request::Cancel { through: max_id });
        assert_eq!(parse_request_json(json!({"type": "cancel", "id": 5, "through": 9}), &[]).unwrap(), Request::Cancel { through: 9 });
        assert_eq!(parse_request_json(json!({"type": "quit", "through": 9}), &[]).unwrap(), Request::Quit);

        for (label, header, pcm) in [
            ("cancel at 2^53", json!({"type": "cancel", "through": 1u64 << 53}), &[][..]),
            ("cancel missing through", json!({"type": "cancel", "id": 5}), &[][..]),
            ("cancel string through", json!({"type": "cancel", "through": "1"}), &[][..]),
            ("cancel with pcm", json!({"type": "cancel", "through": 1}), &[1, 0][..]),
            ("quit uppercase", json!({"type": "QUIT"}), &[][..]),
            ("quit with pcm", json!({"type": "quit"}), &[1, 0][..]),
        ] {
            assert_eq!(parse_request_json(header, pcm), Err(INVALID), "{label}");
        }
    }

    #[test]
    fn ready_event_checks_names_uuids_threads_synthesis_and_lists() {
        let upper_uuid = "388F246B-8C41-4AC1-8E2D-5D79F3FF56D9";
        let max_name = "あ".repeat(128);
        let padded_name = " ずんだもん ";

        // Boundary valid Ready: threads=1 and 64, synthesis=whole, empty lists, duplicate ids/uuids, uppercase UUID, 128-char name, padded name.
        let mut h = ready_header();
        h["threads"] = json!(1);
        h["synthesis"] = json!("whole");
        h["version"] = json!(max_name);
        h["voices"] = json!([
            {"speaker_uuid": upper_uuid, "name": padded_name, "styles": [{"id": 0, "name": max_name}, {"id": u32::MAX, "name": "a"}, {"id": u32::MAX, "name": "b"}]},
            {"speaker_uuid": upper_uuid, "name": "二番目", "styles": []}
        ]);
        let Event::Ready(parsed) = parse_event_json(h, Vec::new()).unwrap() else { panic!("expected Ready") };
        assert_eq!(parsed.threads, 1);
        assert_eq!(parsed.synthesis, Synthesis::Whole);
        assert_eq!(parsed.version, max_name);
        assert_eq!(parsed.voices.len(), 2);
        assert_eq!(parsed.voices[0].speaker_uuid, upper_uuid);
        assert_eq!(parsed.voices[0].name, padded_name);
        assert_eq!(parsed.voices[0].styles.len(), 3);
        assert_eq!(parsed.voices[0].styles[0].id, 0);
        assert_eq!(parsed.voices[0].styles[1].id, u32::MAX);
        assert_eq!(parsed.voices[0].styles[2].id, u32::MAX);
        assert!(parsed.voices[1].styles.is_empty());

        let mut h64 = ready_header();
        h64["threads"] = json!(64);
        h64["voices"] = json!([]);
        let Event::Ready(parsed64) = parse_event_json(h64, Vec::new()).unwrap() else { panic!("expected Ready") };
        assert_eq!(parsed64.threads, 64);
        assert!(parsed64.voices.is_empty());

        let mut invalid_cases: Vec<(&str, Value)> = Vec::new();
        let base = ready_header();
        let with = |mutate: &dyn Fn(&mut Value)| {
            let mut h = base.clone();
            mutate(&mut h);
            h
        };
        invalid_cases.push(("threads 65", with(&|h| h["threads"] = json!(65))));
        invalid_cases.push(("threads u16 wrap", with(&|h| h["threads"] = json!(65537))));
        invalid_cases.push(("synthesis uppercase", with(&|h| h["synthesis"] = json!("WHOLE"))));
        invalid_cases.push(("protocol 2", with(&|h| h["protocol"] = json!(2))));
        invalid_cases.push(("rate 48000", with(&|h| h["rate"] = json!(48000))));
        invalid_cases.push(("empty version", with(&|h| h["version"] = json!(""))));
        invalid_cases.push(("129-char version", with(&|h| h["version"] = json!("a".repeat(129)))));
        invalid_cases.push(("version with nul", with(&|h| h["version"] = json!("0\u{0000}1"))));
        invalid_cases.push(("version with del", with(&|h| h["version"] = json!("0\x7f1"))));
        invalid_cases.push(("version with C1 control", with(&|h| h["version"] = json!("0\u{0085}1"))));
        invalid_cases.push(("empty uuid", with(&|h| h["voices"][0]["speaker_uuid"] = json!(""))));
        invalid_cases.push(("65-byte uuid", with(&|h| h["voices"][0]["speaker_uuid"] = json!("a".repeat(65)))));
        invalid_cases.push(("uuid bad tail char", with(&|h| h["voices"][0]["speaker_uuid"] = json!("388f246b-8c41-4ac1-8e2d-5d79f3ff56dg"))));
        invalid_cases.push(("uuid underscore", with(&|h| h["voices"][0]["speaker_uuid"] = json!("388f246b-8c41-4ac1-8e2d-5d79f3ff56d_"))));
        invalid_cases.push(("uuid bad upper G", with(&|h| h["voices"][0]["speaker_uuid"] = json!("388f246b-8c41-4ac1-8e2d-5d79f3ff56dG"))));
        invalid_cases.push((
            "second style missing id",
            with(&|h| {
                h["voices"][0]["styles"] = json!([{"id": 1, "name": "ok"}, {"name": "bad"}]);
            }),
        ));
        invalid_cases.push((
            "second style id overflow",
            with(&|h| {
                h["voices"][0]["styles"] = json!([{"id": 1, "name": "ok"}, {"id": u64::from(u32::MAX) + 1, "name": "bad"}]);
            }),
        ));
        invalid_cases.push((
            "second style empty name",
            with(&|h| {
                h["voices"][0]["styles"] = json!([{"id": 1, "name": "ok"}, {"id": 2, "name": ""}]);
            }),
        ));
        invalid_cases.push((
            "second voice missing styles",
            with(&|h| {
                h["voices"] = json!([
                    {"speaker_uuid": upper_uuid, "name": "ok", "styles": [{"id": 1, "name": "a"}]},
                    {"speaker_uuid": upper_uuid, "name": "bad"}
                ]);
            }),
        ));
        for (label, header) in invalid_cases {
            assert_eq!(parse_event_json(header, Vec::new()), Err(INVALID), "{label}");
        }
    }

    #[test]
    fn error_failed_audio_end_measured_and_checked_events_check_all_contracts() {
        let max_id = (1u64 << 53) - 1;
        let max_ms = (1u64 << 40) - 1;

        // Full code matrix across Failed (START + REQUEST) and Error (REQUEST only).
        for code in codes::START {
            assert_eq!(parse_event_json(json!({"type": "failed", "protocol": 1, "code": code}), Vec::new()).unwrap(), Event::Failed { code });
            assert_eq!(parse_event_json(json!({"type": "error", "id": 1, "code": code}), Vec::new()), Err(INVALID), "error rejects start code {code}");
        }
        for code in codes::REQUEST {
            assert_eq!(parse_event_json(json!({"type": "failed", "protocol": 1, "code": code}), Vec::new()).unwrap(), Event::Failed { code });
            assert_eq!(parse_event_json(json!({"type": "error", "id": 0, "code": code}), Vec::new()).unwrap(), Event::Error { id: 0, code });
            assert_eq!(parse_event_json(json!({"type": "error", "id": max_id, "code": code}), Vec::new()).unwrap(), Event::Error { id: max_id, code });
        }
        for (label, header, pcm) in [
            ("failed uppercase code", json!({"type": "failed", "protocol": 1, "code": "VOICEVOX_GPU_UNAVAILABLE"}), Vec::new()),
            ("failed prefix code", json!({"type": "failed", "protocol": 1, "code": "voicevox_gpu_unavailable_extra"}), Vec::new()),
            ("failed protocol 0", json!({"type": "failed", "protocol": 0, "code": codes::GPU_UNAVAILABLE}), Vec::new()),
            ("failed protocol 2", json!({"type": "failed", "protocol": 2, "code": codes::GPU_UNAVAILABLE}), Vec::new()),
            ("failed protocol str", json!({"type": "failed", "protocol": "1", "code": codes::GPU_UNAVAILABLE}), Vec::new()),
            ("failed protocol missing", json!({"type": "failed", "code": codes::GPU_UNAVAILABLE}), Vec::new()),
            ("failed with pcm", json!({"type": "failed", "protocol": 1, "code": codes::GPU_UNAVAILABLE}), vec![1, 0]),
            ("error with pcm", json!({"type": "error", "id": 1, "code": codes::TEXT_INVALID}), vec![1, 0]),
            ("error id 2^53", json!({"type": "error", "id": 1u64 << 53, "code": codes::TEXT_INVALID}), Vec::new()),
        ] {
            assert_eq!(parse_event_json(header, pcm), Err(INVALID), "{label}");
        }

        // End event boundaries and strict bool/type checks.
        assert_eq!(parse_event_json(json!({"type": "end", "id": 0, "cancelled": false}), Vec::new()).unwrap(), Event::End { id: 0, cancelled: false });
        assert_eq!(parse_event_json(json!({"type": "end", "id": max_id, "cancelled": true}), Vec::new()).unwrap(), Event::End { id: max_id, cancelled: true });
        for (label, header) in [
            ("end non-bool cancelled", json!({"type": "end", "id": 1, "cancelled": "false"})),
            ("end missing cancelled", json!({"type": "end", "id": 1})),
            ("end uppercase type", json!({"type": "END", "id": 1, "cancelled": false})),
            ("end id 2^53", json!({"type": "end", "id": 1u64 << 53, "cancelled": false})),
            ("end missing id with through", json!({"type": "end", "through": 1, "cancelled": false})),
        ] {
            assert_eq!(parse_event_json(header, Vec::new()), Err(INVALID), "{label}");
        }

        // Audio event boundaries and rate/type checks.
        assert_eq!(parse_event_json(json!({"type": "audio", "id": 0, "rate": RATE}), Vec::new()).unwrap(), Event::Audio { id: 0, pcm: Vec::new() });
        assert_eq!(parse_event_json(json!({"type": "audio", "id": max_id, "rate": RATE}), vec![1, 0]).unwrap(), Event::Audio { id: max_id, pcm: vec![1, 0] });
        for (label, header) in [
            ("audio rate 23999", json!({"type": "audio", "id": 1, "rate": 23999})),
            ("audio rate 24001", json!({"type": "audio", "id": 1, "rate": 24001})),
            ("audio rate missing", json!({"type": "audio", "id": 1})),
            ("audio rate str", json!({"type": "audio", "id": 1, "rate": "24000"})),
            ("audio uppercase type", json!({"type": "AUDIO", "id": 1, "rate": RATE})),
            ("audio id 2^53", json!({"type": "audio", "id": 1u64 << 53, "rate": RATE})),
        ] {
            assert_eq!(parse_event_json(header, Vec::new()), Err(INVALID), "{label}");
        }

        // Measured event boundaries, gpu=false, protocol, and PCM refusal.
        assert_eq!(
            parse_event_json(json!({"type": "measured", "protocol": 1, "audio_ms": 0, "elapsed_ms": max_ms, "first_part_ms": 0, "gpu": false}), Vec::new()).unwrap(),
            Event::Measured(Measured { audio_ms: 0, elapsed_ms: max_ms, first_part_ms: 0, gpu: false })
        );
        for (label, header, pcm) in [
            ("measured audio_ms 2^40", json!({"type": "measured", "protocol": 1, "audio_ms": 1u64 << 40, "elapsed_ms": 1, "first_part_ms": 1, "gpu": false}), Vec::new()),
            ("measured protocol 2", json!({"type": "measured", "protocol": 2, "audio_ms": 1, "elapsed_ms": 1, "first_part_ms": 1, "gpu": false}), Vec::new()),
            ("measured with pcm", json!({"type": "measured", "protocol": 1, "audio_ms": 1, "elapsed_ms": 1, "first_part_ms": 1, "gpu": false}), vec![1, 0]),
        ] {
            assert_eq!(parse_event_json(header, pcm), Err(INVALID), "{label}");
        }

        // Checked event boundaries, gpu=false, protocol, and PCM refusal.
        let v128 = "あ".repeat(128);
        assert_eq!(parse_event_json(json!({"type": "checked", "protocol": 1, "version": v128, "gpu": false}), Vec::new()).unwrap(), Event::Checked { version: v128, gpu: false });
        for (label, header, pcm) in [
            ("checked version empty", json!({"type": "checked", "protocol": 1, "version": "", "gpu": false}), Vec::new()),
            ("checked version 129", json!({"type": "checked", "protocol": 1, "version": "a".repeat(129), "gpu": false}), Vec::new()),
            ("checked version C1", json!({"type": "checked", "protocol": 1, "version": "1\u{0085}", "gpu": false}), Vec::new()),
            ("checked protocol 2", json!({"type": "checked", "protocol": 2, "version": "0.17.1", "gpu": false}), Vec::new()),
            ("checked with pcm", json!({"type": "checked", "protocol": 1, "version": "0.17.1", "gpu": false}), vec![1, 0]),
        ] {
            assert_eq!(parse_event_json(header, pcm), Err(INVALID), "{label}");
        }
    }

    #[test]
    fn packet_framing_checks_prefix_size_limits_and_body_consumption() {
        // Magic bytes: changing each byte (including the 4th) of an otherwise valid packet is refused.
        for pos in 0..4 {
            let mut bad_magic = raw_packet(br#"{"pcm_bytes":0}"#, &[]);
            bad_magic[pos] ^= 1;
            assert_eq!(read_packet(&mut bad_magic.as_slice()).unwrap_err(), INVALID, "magic byte {pos}");
        }
        // Header length 1, HEADER_LIMIT + 1, and high-byte non-zero fail before reading body (INVALID, not EOF).
        for length in [1u32, (HEADER_LIMIT + 1) as u32, (1u32 << 24) | 2] {
            let mut prefix = MAGIC.to_vec();
            prefix.extend_from_slice(&length.to_le_bytes());
            assert_eq!(read_packet(&mut prefix.as_slice()).unwrap_err(), INVALID, "length {length}");
        }

        // Exact HEADER_LIMIT (65536) succeeds in write_packet (with 32-bit LE length) and read_packet.
        let base_len = serde_json::to_vec(&json!({"type": "quit", "pad": "", "pcm_bytes": 0})).unwrap().len();
        let pad_exact = "a".repeat(HEADER_LIMIT - base_len);
        let mut exact_header_bytes = Vec::new();
        write_packet(&mut exact_header_bytes, &json!({"type": "quit", "pad": pad_exact}), &[]).unwrap();
        assert_eq!(&exact_header_bytes[4..8], &(HEADER_LIMIT as u32).to_le_bytes());
        let (parsed_header, parsed_pcm) = read_packet(&mut exact_header_bytes.as_slice()).unwrap();
        assert_eq!(parsed_header["type"], json!("quit"));
        assert!(parsed_pcm.is_empty());

        // HEADER_LIMIT + 1 fails in write_packet.
        let pad_over = "a".repeat(HEADER_LIMIT - base_len + 1);
        assert_eq!(write_packet(&mut Vec::new(), &json!({"type": "quit", "pad": pad_over}), &[]).unwrap_err().kind(), io::ErrorKind::InvalidInput);

        // Exact MAX_PCM_BYTES succeeds in write_packet and read_packet; MAX_PCM_BYTES + 2 fails in both.
        let max_pcm = vec![0u8; MAX_PCM_BYTES];
        let mut max_pcm_bytes = Vec::new();
        write_packet(&mut max_pcm_bytes, &json!({"type": "audio"}), &max_pcm).unwrap();
        let (_, read_max_pcm) = read_packet(&mut max_pcm_bytes.as_slice()).unwrap();
        assert_eq!(read_max_pcm.len(), MAX_PCM_BYTES);
        assert_eq!(write_packet(&mut Vec::new(), &json!({"type": "audio"}), &vec![0u8; MAX_PCM_BYTES + 2]).unwrap_err().kind(), io::ErrorKind::InvalidInput);

        // Direct read_packet checks: odd pcm_bytes, missing pcm_bytes, string pcm_bytes, over-limit pcm_bytes, truncated PCM body.
        for (label, header, pcm) in [
            ("odd pcm_bytes", br#"{"pcm_bytes":3}"#.as_slice(), &[1u8, 2, 3][..]),
            ("missing pcm_bytes", br#"{"type":"quit"}"#.as_slice(), &[][..]),
            ("string pcm_bytes", br#"{"pcm_bytes":"2"}"#.as_slice(), &[1u8, 2][..]),
            ("over MAX_PCM_BYTES", br#"{"pcm_bytes":96002}"#.as_slice(), &[][..]),
        ] {
            let raw = raw_packet(header, pcm);
            let mut cursor = raw.as_slice();
            assert_eq!(read_packet(&mut cursor).unwrap_err(), INVALID, "{label}");
            assert_eq!(cursor.len(), pcm.len(), "{label}: invalid declaration must not consume trailing bytes");
        }

        let truncated_pcm = raw_packet(br#"{"pcm_bytes":4}"#, &[1, 2]);
        let mut cursor = truncated_pcm.as_slice();
        assert_eq!(read_packet(&mut cursor).unwrap_err(), EOF);
        assert!(cursor.is_empty());
    }

    #[test]
    fn read_packet_retries_interrupted_reads_and_stops_on_other_errors() {
        enum Step {
            Chunk(usize),
            Interrupted,
            BrokenPipe,
        }
        struct ScriptedReader {
            data: Vec<u8>,
            pos: usize,
            steps: std::collections::VecDeque<Step>,
            calls: usize,
        }
        impl Read for ScriptedReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.calls += 1;
                match self.steps.pop_front() {
                    Some(Step::Interrupted) => Err(io::Error::from(io::ErrorKind::Interrupted)),
                    Some(Step::BrokenPipe) => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
                    Some(Step::Chunk(n)) => {
                        let take = n.min(buf.len()).min(self.data.len() - self.pos);
                        buf[..take].copy_from_slice(&self.data[self.pos..self.pos + take]);
                        self.pos += take;
                        Ok(take)
                    }
                    None => {
                        let take = buf.len().min(self.data.len() - self.pos);
                        buf[..take].copy_from_slice(&self.data[self.pos..self.pos + take]);
                        self.pos += take;
                        Ok(take)
                    }
                }
            }
        }

        let mut encoded = Vec::new();
        Event::Audio { id: 1, pcm: vec![1, 2, 3, 4] }.write(&mut encoded).unwrap();
        let mut reader = ScriptedReader {
            data: encoded,
            pos: 0,
            steps: std::collections::VecDeque::from([
                Step::Interrupted, // at filled == 0 of prefix
                Step::Chunk(3),
                Step::Interrupted, // at filled > 0 of prefix
                Step::Chunk(5),
                Step::Chunk(2), // split header across multiple reads
            ]),
            calls: 0,
        };
        let (header, pcm) = read_packet(&mut reader).unwrap();
        assert_eq!(header["id"], json!(1));
        assert_eq!(pcm, vec![1, 2, 3, 4]);

        // Non-Interrupted error returns EOF immediately without retrying.
        let mut err_reader = ScriptedReader { data: vec![0; 16], pos: 0, steps: std::collections::VecDeque::from([Step::BrokenPipe, Step::Chunk(16)]), calls: 0 };
        assert_eq!(read_packet(&mut err_reader).unwrap_err(), EOF);
        assert_eq!(err_reader.calls, 1);
    }

    #[test]
    fn write_packet_flushes_once_on_success_and_propagates_write_and_flush_errors() {
        enum WriteStep {
            Partial(usize),
            Interrupted,
            Err(io::ErrorKind),
        }
        struct ScriptedWriter {
            steps: std::collections::VecDeque<WriteStep>,
            flush_err: Option<io::ErrorKind>,
            written: Vec<u8>,
            flushes: usize,
        }
        impl Write for ScriptedWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                match self.steps.pop_front() {
                    Some(WriteStep::Interrupted) => Err(io::Error::from(io::ErrorKind::Interrupted)),
                    Some(WriteStep::Err(kind)) => Err(io::Error::from(kind)),
                    Some(WriteStep::Partial(n)) => {
                        let take = n.min(buf.len());
                        self.written.extend_from_slice(&buf[..take]);
                        Ok(take)
                    }
                    None => {
                        self.written.extend_from_slice(buf);
                        Ok(buf.len())
                    }
                }
            }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                if let Some(kind) = self.flush_err.take() {
                    return Err(io::Error::from(kind));
                }
                Ok(())
            }
        }

        // Partial writes + Interrupted succeed and flush exactly once.
        let mut ok_writer =
            ScriptedWriter { steps: std::collections::VecDeque::from([WriteStep::Interrupted, WriteStep::Partial(4), WriteStep::Partial(3)]), flush_err: None, written: Vec::new(), flushes: 0 };
        write_packet(&mut ok_writer, &json!({"type": "quit"}), &[]).unwrap();
        assert_eq!(ok_writer.flushes, 1);
        assert_eq!(Request::read(&mut ok_writer.written.as_slice()).unwrap(), Request::Quit);

        // Write failure propagates error and never calls flush.
        let mut fail_write =
            ScriptedWriter { steps: std::collections::VecDeque::from([WriteStep::Partial(4), WriteStep::Err(io::ErrorKind::BrokenPipe)]), flush_err: None, written: Vec::new(), flushes: 0 };
        assert_eq!(write_packet(&mut fail_write, &json!({"type": "quit"}), &[]).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(fail_write.flushes, 0);

        // Flush failure propagates error without retrying flush.
        let mut fail_flush = ScriptedWriter { steps: std::collections::VecDeque::new(), flush_err: Some(io::ErrorKind::BrokenPipe), written: Vec::new(), flushes: 0 };
        assert_eq!(write_packet(&mut fail_flush, &json!({"type": "quit"}), &[]).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(fail_flush.flushes, 1);
    }

    #[test]
    fn headers_serialize_exact_keys_and_full_width_values() {
        let wide = (1u64 << 32) + 5;
        let uuid1 = "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9";
        let uuid2 = "00000000-0000-0000-0000-000000000000";

        assert_eq!(
            Event::Measured(Measured { audio_ms: wide, elapsed_ms: 0, first_part_ms: wide + 1, gpu: false }).header(),
            json!({"type": "measured", "protocol": PROTOCOL, "audio_ms": wide, "elapsed_ms": 0, "first_part_ms": wide + 1, "gpu": false})
        );
        assert_eq!(
            Event::Measured(Measured { audio_ms: 1, elapsed_ms: wide + 2, first_part_ms: 1, gpu: true }).header(),
            json!({"type": "measured", "protocol": PROTOCOL, "audio_ms": 1, "elapsed_ms": wide + 2, "first_part_ms": 1, "gpu": true})
        );
        assert_eq!(Event::Checked { version: " \"0.17\\1\" ".into(), gpu: false }.header(), json!({"type": "checked", "protocol": PROTOCOL, "version": " \"0.17\\1\" ", "gpu": false}));
        assert_eq!(Event::Checked { version: "".into(), gpu: false }.header(), json!({"type": "checked", "protocol": PROTOCOL, "version": "", "gpu": false}));
        assert_eq!(Request::Quit.header(), json!({"type": "quit"}));
        assert_eq!(Request::Cancel { through: 0 }.header(), json!({"type": "cancel", "through": 0}));
        assert_eq!(Request::Cancel { through: wide }.header(), json!({"type": "cancel", "through": wide}));
        assert_eq!(Event::End { id: 0, cancelled: false }.header(), json!({"type": "end", "id": 0, "cancelled": false}));
        assert_eq!(Event::End { id: wide, cancelled: true }.header(), json!({"type": "end", "id": wide, "cancelled": true}));
        assert_eq!(Event::Error { id: 0, code: codes::STYLE_MISSING }.header(), json!({"type": "error", "id": 0, "code": codes::STYLE_MISSING}));
        assert_eq!(Event::Error { id: wide, code: codes::SYNTHESIS_FAILED }.header(), json!({"type": "error", "id": wide, "code": codes::SYNTHESIS_FAILED}));
        assert_eq!(Event::Failed { code: codes::MODEL_FAILED }.header(), json!({"type": "failed", "protocol": PROTOCOL, "code": codes::MODEL_FAILED}));
        assert_eq!(Event::Failed { code: codes::TEXT_INVALID }.header(), json!({"type": "failed", "protocol": PROTOCOL, "code": codes::TEXT_INVALID}));
        assert_eq!(Event::Audio { id: 0, pcm: vec![1, 0] }.header(), json!({"type": "audio", "id": 0, "rate": RATE}));
        assert_eq!(Event::Audio { id: wide, pcm: Vec::new() }.header(), json!({"type": "audio", "id": wide, "rate": RATE}));
        assert_eq!(
            Event::Ready(Ready {
                version: "0.17.1".into(),
                gpu: true,
                threads: 64,
                synthesis: Synthesis::Whole,
                voices: vec![
                    Voice { speaker_uuid: uuid1.into(), name: "A".into(), styles: vec![Style { id: 0, name: "s0".into() }, Style { id: u32::MAX, name: "s1".into() }] },
                    Voice { speaker_uuid: uuid2.into(), name: "B".into(), styles: vec![Style { id: 2, name: "s2".into() }] },
                ],
            })
            .header(),
            json!({
                "type": "ready", "protocol": PROTOCOL, "version": "0.17.1", "gpu": true, "threads": 64, "synthesis": "whole", "rate": RATE,
                "voices": [
                    {"speaker_uuid": uuid1, "name": "A", "styles": [{"id": 0, "name": "s0"}, {"id": u32::MAX, "name": "s1"}]},
                    {"speaker_uuid": uuid2, "name": "B", "styles": [{"id": 2, "name": "s2"}]}
                ]
            })
        );
        assert_eq!(
            Request::Speak(Speak { id: wide, style: u32::MAX, text: "あ".into(), scales: Scales { speed: 1.25, volume: 0.5, pitch: -0.1, intonation: 1.5 } }).header(),
            json!({"type": "speak", "id": wide, "style": u32::MAX, "text": "あ", "speed": 1.25, "volume": 0.5, "pitch": -0.1, "intonation": 1.5})
        );
    }
}
