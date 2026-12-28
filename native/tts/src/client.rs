//! speech.cpp's documented PCM API; no SDK defaults or model downloads.
//!
//! `POST /v1/audio/speech` with `response_format: "pcm"` streams signed 16-bit
//! little-endian mono PCM, its rate in `X-Sample-Rate`. Frames are handed on as
//! soon as whole samples arrive, before the response completes.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::cancel::CancelToken;
use crate::error::SpeechError;
use crate::events::{valid_rate, AudioFrame};
use crate::http::{self, Connection, HttpError, Response};
use crate::listener::{listener_missing, listener_monitors, Address, ListenerMonitors, ListenerWatch, Probe};
use crate::model_options::{parse_options, ModelOptions, SynthesisOptions, SAFE_SEED_MAX};
use crate::settings::{has_unsafe_control, is_blank, is_loopback_host, local_url, valid_style_tag, valid_voice_caption, SettingsError};
use crate::sync::Event;
use crate::code::Code;

/// What [`SpeechCppTts::warm_up`] asks to speak, cut to six frames of Qwen3-TTS (80 ms each).
/// One frame was too little to raise the GPU's clocks: with the GPU at a middle power state
/// between utterances, the next speech's first sound came 137 ms after its request with it and
/// 138 ms without it, and 79 ms after six frames (#556, RTX 4080 SUPER).
const WARM_UP_TEXT: &str = "The speech server gets ready.";
const WARM_UP_SECONDS: f64 = 0.48;
/// Hard ceiling on one speech.cpp utterance (matches [`Code::AudioDurationLimit`]).
const HARD_MAX_AUDIO_SECONDS: u64 = 60;

/// Upper bound on synthesized audio length for `text`, in milliseconds (#556).
///
/// Autoregressive TTS models can miss end-of-speech on an unlucky sampling draw and keep
/// emitting audio far past the sentence's length, blocking the single speech worker until later
/// microphone utterances expire. The budget leaves generous headroom (roughly 2.2x–4.5x normal
/// speaking speed plus leading/trailing silence) so normal and slow speech finishes untouched,
/// while bounding runaway generation well short of [`HARD_MAX_AUDIO_SECONDS`].
pub(crate) fn max_audio_duration_ms(text: &str) -> u64 {
    const BASE_MS: u64 = 3_500;
    const ASCII_MS: u64 = 150;
    const WIDE_MS: u64 = 350;
    const MIN_MS: u64 = 5_000;
    const MAX_MS: u64 = HARD_MAX_AUDIO_SECONDS * 1000;

    let mut total = BASE_MS;
    for ch in text.trim().chars() {
        let step = if ch.is_ascii() && !ch.is_ascii_digit() { ASCII_MS } else { WIDE_MS };
        total = total.saturating_add(step);
    }
    total.div_ceil(100).saturating_mul(100).clamp(MIN_MS, MAX_MS)
}

#[derive(Clone)]
pub struct SpeechCppTts {
    base_url: String,
    host: String,
    port: u16,
    loopback: bool,
    auth_key: Option<String>,
    timeout: Duration,
    first_audio_timeout: Duration,
    adaptive_reads: bool,
    monitors: ListenerMonitors,
    probe: Probe,
}

impl std::fmt::Debug for SpeechCppTts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeechCppTts").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

impl SpeechCppTts {
    /// Bound connection and control requests separately from PCM generation.
    /// External servers do not tell us which device is doing the work.
    pub fn new(base_url: &str) -> Result<Self, SettingsError> {
        let mut client = Self::with_timeouts(base_url, Duration::from_secs(2), Duration::from_secs(10))?;
        client.adaptive_reads = true;
        Ok(client)
    }

    pub fn with_timeouts(base_url: &str, timeout: Duration, first_audio_timeout: Duration) -> Result<Self, SettingsError> {
        let base_url = local_url(base_url)?;
        let parsed = astarot_net_transport::Url::parse(&base_url).map_err(|_| SettingsError("Use http:// for a local or LAN server, or https://"))?;
        let host = parsed.host.parse::<std::net::IpAddr>().map_or_else(|_| parsed.host.clone(), |ip| ip.to_string());
        let loopback = !parsed.tls && is_loopback_host(&host);
        Ok(Self {
            host,
            port: parsed.port,
            loopback,
            auth_key: None,
            base_url,
            timeout,
            first_audio_timeout,
            adaptive_reads: false,
            monitors: listener_monitors().clone(),
            probe: std::sync::Arc::new(listener_missing),
        })
    }

    /// Optional `Authorization: Bearer` key sent to an external speech server (ADR-030).
    /// Empty or invalid keys are ignored so no header is sent.
    pub fn with_auth_key(mut self, key: Option<String>) -> Self {
        self.auth_key = key
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty() && k.len() <= 4096 && k.bytes().all(|b| b.is_ascii_graphic()));
        self
    }

    fn auth_header(&self) -> Option<String> {
        self.auth_key.as_ref().map(|key| format!("Bearer {key}"))
    }

    /// Use another listener registry and probe (tests, or a second runtime).
    pub fn with_listener(mut self, monitors: ListenerMonitors, probe: Probe) -> Self {
        self.monitors = monitors;
        self.probe = probe;
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn address(&self) -> Address {
        (self.host.clone(), self.port)
    }

    /// Asks for half a second of speech and drops it (#556). Between utterances the GPU falls to
    /// a power state with lower clocks, and the next speech's first frames are made about twice
    /// as slowly; a short synthesis made just before it raises the clocks. Nothing is played, and
    /// the text and voice go only into the request body.
    /// `token` stops it, as speech that starts meanwhile does: the server then ends it once the
    /// connection closes, so that the speech does not wait behind it.
    pub fn warm_up(&self, voice: &str, language: &str, token: &CancelToken) -> Result<(), SpeechError> {
        let failed = transport_error;
        token.check()?;
        let interrupter = http::Interrupter::new();
        let cancel = interrupter.cancel();
        token.register(move || interrupter.interrupt());
        token.check()?;
        let mut connection = http::connect(&self.base_url, self.timeout, cancel).map_err(failed)?;
        token.check()?;
        connection.set_deadline(Some(Instant::now() + self.first_audio_timeout));
        let body = serde_json::json!({ "input": WARM_UP_TEXT, "voice": voice, "language": language, "response_format": "pcm", "max_seconds": WARM_UP_SECONDS });
        let auth = self.auth_header();
        let headers: Vec<(&str, &str)> = auth.as_deref().map(|v| ("Authorization", v)).into_iter().collect();
        connection.send("POST", "/v1/audio/speech", &headers, Some(("application/json", body.to_string().as_bytes()))).map_err(failed)?;
        let mut response = connection.response().map_err(failed)?;
        if response.status != 200 {
            return Err(SpeechError::http_status(response.status));
        }
        while !response.read_some(4096).map_err(failed)?.is_empty() {}
        Ok(())
    }

    /// Bounded, local-only readiness probe; never loads or synthesizes a model.
    pub fn check_health(&self) -> Result<(), SpeechError> {
        let document = self.get_json("/health", 4096, &CancelToken::new(), Code::SpeechServerNotReady)?;
        if document != serde_json::json!({"status": "ok"}) {
            return Err(SpeechError::new(Code::SpeechServerNotReady));
        }
        Ok(())
    }

    /// The one synthesis model's options, from `/v1/models` (at most 64 KiB).
    pub fn get_model_options(&self, token: Option<&CancelToken>) -> Result<ModelOptions, SpeechError> {
        let fallback = CancelToken::new();
        let document = self.get_json("/v1/models", 65536, token.unwrap_or(&fallback), Code::TtsModelOptionsUnavailable)?;
        parse_options(&document).map_err(|_| SpeechError::new(Code::TtsModelOptionsUnavailable))
    }

    /// A GET whose whole exchange ends within the timeout. Any failure is
    /// `error_code`, unless the token was cancelled first.
    fn get_json(&self, path: &str, limit: usize, token: &CancelToken, error_code: Code) -> Result<Value, SpeechError> {
        let deadline = Instant::now() + self.timeout;
        let fail = |token: &CancelToken| -> SpeechError {
            match token.check() {
                Err(cancelled) => cancelled,
                Ok(()) => SpeechError::new(error_code),
            }
        };
        token.check()?;
        let interrupter = http::Interrupter::new();
        let cancel = interrupter.cancel();
        token.register(move || interrupter.interrupt());
        token.check()?;
        let mut connection = http::connect_until(&self.base_url, self.timeout, deadline, cancel).map_err(|_| fail(token))?;
        token.check()?;
        if Instant::now() >= deadline {
            return Err(SpeechError::new(error_code));
        }
        let auth = self.auth_header();
        let headers: Vec<(&str, &str)> = auth.as_deref().map(|v| ("Authorization", v)).into_iter().collect();
        connection.send("GET", path, &headers, None).map_err(|_| fail(token))?;
        let mut response = connection.response().map_err(|_| fail(token))?;
        let body = response.read_body(limit).map_err(|_| fail(token))?;
        token.check()?;
        let body = match body {
            Some(body) if response.status == 200 => body,
            _ => return Err(SpeechError::new(error_code)),
        };
        serde_json::from_slice(&body).map_err(|_| SpeechError::new(error_code))
    }

    /// Start a speech request. Nothing is sent until the first frame is read,
    /// so the stream can be handed to an output that opens first.
    ///
    /// The text, voice, instructions, voice caption and tag go only into the request body. A tag
    /// goes before the text, in square brackets (`[calm]明日は晴れです。`).
    pub fn synthesize_stream(&self, text: &str, voice: &str, language: &str, token: &CancelToken, options: &SynthesisOptions) -> PcmStream {
        PcmStream {
            client: self.clone(),
            token: token.clone(),
            state: State::Pending(Box::new(Pending { text: text.to_owned(), voice: voice.to_owned(), language: language.to_owned(), options: options.clone() })),
        }
    }
}

struct Pending {
    text: String,
    voice: String,
    language: String,
    options: SynthesisOptions,
}

#[derive(Serialize)]
struct SpeechBody<'a> {
    /// Name the checked model when applying a tag or a decoder.
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a str>,
    input: &'a str,
    voice: &'a str,
    language: &'a str,
    response_format: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice_caption: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codec_decoder: Option<&'a str>,
}

/// Later batches can take several times as long as the first. Only a whole
/// sample is progress. A listening port alone never renews this budget.
fn pcm_wait(longest: Duration) -> Duration {
    longest.saturating_mul(4).clamp(Duration::from_secs(2), Duration::from_secs(16))
}

struct Streaming {
    requested_at: Instant,
    longest_wait: Duration,
    response: Response,
    rate: u32,
    pending: Vec<u8>,
    samples: u64,
    budget_ms: u64,
    waiting_for_audio: bool,
    first_audio_deadline: Instant,
    owner: Option<crate::listener::ListenerMonitor>,
    watch_stopped: Event,
    watch: Option<ListenerWatch>,
}

enum State {
    Pending(Box<Pending>),
    Streaming(Box<Streaming>),
    Done,
}

/// Streamed speech: `AudioFrame`s of whole samples, then `None`.
///
/// Errors are safe codes: `invalid_text`, `http_<status>`, `expected_pcm`,
/// `invalid_sample_rate`, `first_audio_timeout`, `transport_error`,
/// `truncated_pcm`, `empty_pcm`, `truncated_http`, `audio_duration_limit`,
/// the option codes, or the token's reason once it is cancelled.
/// After an error or the end, the stream yields nothing more. Dropping it
/// closes the connection and ends the server watch.
pub struct PcmStream {
    client: SpeechCppTts,
    token: CancelToken,
    state: State,
}

/// Validates text and generation options shared by local TTS backends.
pub(crate) fn validate_speech_options(text: &str, options: &SynthesisOptions) -> Result<(), SpeechError> {
    if is_blank(text) || text.chars().count() > 4000 {
        return Err(SpeechError::new(Code::InvalidText));
    }
    if options.seed.is_some_and(|seed| seed > SAFE_SEED_MAX) {
        return Err(SpeechError::new(Code::InvalidSeed));
    }
    if options.instructions.chars().count() > 4000 || has_unsafe_control(&options.instructions) {
        return Err(SpeechError::new(Code::InvalidInstructions));
    }
    if !valid_voice_caption(&options.voice_caption) {
        return Err(SpeechError::new(Code::InvalidVoiceCaption));
    }
    if !valid_style_tag(&options.style_tag) {
        return Err(SpeechError::new(Code::InvalidStyleTag));
    }
    Ok(())
}

impl PcmStream {
    /// Close the connection and stop watching the server. Idempotent.
    pub fn close(&mut self) {
        if let State::Streaming(streaming) = std::mem::replace(&mut self.state, State::Done) {
            finish(*streaming);
        }
        self.state = State::Done;
    }

    fn start(&mut self, pending: Pending) -> Result<Streaming, SpeechError> {
        let Pending { text, voice, language, options } = pending;
        let token = &self.token;
        let client = &self.client;
        validate_speech_options(&text, &options)?;
        let mut seed = options.seed;
        let mut instructions = (!is_blank(&options.instructions)).then_some(options.instructions.as_str());
        let mut codec_decoder = options.codec_decoder.as_deref();
        let mut voice_caption = (!is_blank(&options.voice_caption)).then_some(options.voice_caption.as_str());
        let mut style_tag = (!is_blank(&options.style_tag)).then(|| options.style_tag.trim());
        let capability = if codec_decoder.is_some() || seed.is_some() || instructions.is_some() || voice_caption.is_some() || style_tag.is_some() {
            Some(client.get_model_options(Some(token))?)
        } else {
            None
        };
        if let Some(capability) = &capability {
            let leave_out = |refusal: Code| if options.saved { Ok(()) } else { Err(SpeechError::new(refusal)) };
            if let Some(value) = seed {
                let in_range = capability.seed.map(|limits| (limits.minimum..=limits.maximum).contains(&value));
                if in_range != Some(true) {
                    leave_out(if in_range.is_none() { Code::TtsSeedUnsupported } else { Code::TtsSeedOutOfRange })?;
                    seed = None;
                }
            }
            if instructions.is_some() && !capability.instructions {
                leave_out(Code::TtsInstructionsUnsupported)?;
                instructions = None;
            }
            if voice_caption.is_some() && !capability.voice_caption {
                leave_out(Code::TtsVoiceCaptionUnsupported)?;
                voice_caption = None;
            }
            // Only send a decoder the running model offers. PDD fixes its sampling
            // schedule, so SpeechBody deliberately has no steps or guidance fields.
            if !capability.codec_decoders.iter().any(|name| Some(name.as_str()) == codec_decoder) {
                codec_decoder = None;
            }
            // A model that does not read tags would read the tag aloud (Irodori-TTS v4 does).
            if style_tag.is_some() && !capability.tags {
                leave_out(Code::TtsTagsUnsupported)?;
                style_tag = None;
            }
        }
        // Compute the duration cap on the spoken text alone, before any silent `[style_tag]`.
        let budget_ms = max_audio_duration_ms(&text);
        let max_seconds = capability.as_ref().and_then(|c| c.max_seconds).and_then(|range| range.clamp_seconds(budget_ms));
        let input = match style_tag {
            Some(tag) => format!("[{tag}]{text}"),
            None => text,
        };
        // speech.cpp checks the seed, the instructions and the caption against the model it holds,
        // but a tag is text to it. A request with a tag names the model that was checked, so a
        // server that holds another model by the time it arrives, such as Irodori-TTS v4 started
        // on the same address, refuses it (404) rather than reading the tag aloud.
        let model = style_tag.or(codec_decoder).and(capability.as_ref()).map(|capability| capability.model.as_str());
        let transport = |error: HttpError, waiting: bool| -> SpeechError {
            if let Err(cancelled) = token.check() {
                return cancelled;
            }
            match error {
                HttpError::Timeout if waiting => SpeechError::new(Code::FirstAudioTimeout),
                error => transport_error(error),
            }
        };
        token.check()?;
        let address = client.address();
        // Capture the process generation before connecting, not after the first
        // PCM: a restarted server may already be using the same port.
        let owner = client.loopback.then(|| client.monitors.owned(&address)).flatten();
        let interrupter = http::Interrupter::new();
        let cancel = interrupter.cancel();
        // Shutting down wakes the reader and aborts a slow connect; the stream owns the final close.
        token.register(move || interrupter.interrupt());
        token.check()?;
        let mut connection: Connection = http::connect(&client.base_url, client.timeout, cancel).map_err(|e| transport(e, false))?;
        token.check()?;
        let body = serde_json::to_vec(&SpeechBody { model, input: &input, voice: &voice, language: &language, response_format: "pcm", seed, max_seconds, instructions, voice_caption, codec_decoder })
            .expect("strings and integers always serialize");
        let auth = client.auth_header();
        let headers: Vec<(&str, &str)> = auth.as_deref().map(|v| ("Authorization", v)).into_iter().collect();
        connection.send("POST", "/v1/audio/speech", &headers, Some(("application/json", &body))).map_err(|e| transport(e, false))?;
        let requested_at = Instant::now();
        let first_audio_deadline = requested_at + client.first_audio_timeout;
        connection.set_timeout(Some(client.first_audio_timeout));
        connection.set_deadline(Some(first_audio_deadline));
        let mut response = connection.response().map_err(|e| transport(e, true))?;
        if response.status != 200 {
            // A refusal's body is waited for no longer than a later chunk of audio, not for the rest
            // of the first audio's budget: a server that stalls in it would hold the one speech worker.
            response.set_deadline(Some(first_audio_deadline.min(Instant::now() + client.timeout)));
            let refused = refused_field(&mut response);
            // A cancel while a refusal's body is read fails the read, and is the answer then.
            token.check()?;
            return Err(refused.unwrap_or_else(|| SpeechError::http_status(response.status)));
        }
        let content_type = response.header("Content-Type").unwrap_or("");
        if !content_type.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("audio/pcm") {
            return Err(SpeechError::new(Code::ExpectedPcm));
        }
        let rate = response
            .header("X-Sample-Rate")
            .and_then(|rate| rate.trim().strip_prefix('+').unwrap_or(rate.trim()).parse::<u32>().ok())
            .filter(|rate| valid_rate(*rate))
            .ok_or(SpeechError::new(Code::InvalidSampleRate))?;
        Ok(Streaming { requested_at, longest_wait: Duration::ZERO, response, rate, pending: Vec::new(), samples: 0, budget_ms, waiting_for_audio: true, first_audio_deadline, owner, watch_stopped: Event::new(), watch: None })
    }

    fn next_frame(&mut self, streaming: &mut Streaming) -> Result<Option<(AudioFrame, bool)>, SpeechError> {
        let token = &self.token;
        let transport = |error: HttpError, waiting: bool| -> SpeechError {
            if let Err(cancelled) = token.check() {
                return cancelled;
            }
            match error {
                HttpError::Timeout if waiting => SpeechError::new(Code::FirstAudioTimeout),
                error => transport_error(error),
            }
        };
        // Output may have held the previous frame for playback. Count only
        // time spent waiting for the server, including HTTP chunk framing.
        let started = if streaming.waiting_for_audio {
            streaming.requested_at
        } else {
            let now = Instant::now();
            let wait = if self.client.adaptive_reads { pcm_wait(streaming.longest_wait) } else { self.client.timeout };
            streaming.response.set_deadline(Some(now + wait));
            now
        };
        loop {
            token.check()?;
            if streaming.waiting_for_audio && Instant::now() >= streaming.first_audio_deadline {
                return Err(SpeechError::new(Code::FirstAudioTimeout));
            }
            let chunk = streaming.response.read_some(4096).map_err(|e| transport(e, streaming.waiting_for_audio))?;
            token.check()?;
            if chunk.is_empty() {
                if !streaming.pending.is_empty() {
                    return Err(SpeechError::new(Code::TruncatedPcm));
                }
                if streaming.samples == 0 {
                    return Err(SpeechError::new(Code::EmptyPcm));
                }
                if streaming.response.length_remaining().is_some_and(|remaining| remaining != 0) {
                    return Err(SpeechError::new(Code::TruncatedHttp));
                }
                return Ok(None);
            }
            streaming.pending.extend_from_slice(&chunk);
            let complete = streaming.pending.len() / 2 * 2;
            if complete == 0 {
                continue;
            }
            streaming.longest_wait = streaming.longest_wait.max(started.elapsed());
            let incoming_samples = complete as u64 / 2;
            let hard_limit = streaming.rate as u64 * HARD_MAX_AUDIO_SECONDS;
            let soft_limit = (streaming.rate as u64).saturating_mul(streaming.budget_ms).div_ceil(1000).min(hard_limit);
            let capped = streaming.budget_ms < HARD_MAX_AUDIO_SECONDS * 1000 && streaming.samples.saturating_add(incoming_samples) >= soft_limit;
            if streaming.waiting_for_audio {
                streaming.waiting_for_audio = false;
                // Each next_frame sets one absolute deadline across partial reads.
                streaming.response.set_timeout(None);
                // The consumer may next be suspended inside a slow output
                // write; for loopback/owned servers, do not wait for the next
                // HTTP read to notice that the server is no longer there.
                // Remote LAN/HTTPS servers skip local listener-table and 20 ms
                // reconnect probing and rely on HTTP deadlines instead (ADR-030).
                if !capped && (self.client.loopback || streaming.owner.is_some()) {
                    streaming.watch = Some(self.client.monitors.watch(&self.client.address(), token, streaming.watch_stopped.clone(), self.client.probe.clone(), streaming.owner.clone()));
                }
                token.check()?;
            }
            let emit_bytes = if capped {
                let keep_samples = soft_limit.saturating_sub(streaming.samples);
                streaming.samples = soft_limit;
                (keep_samples as usize).saturating_mul(2).min(complete)
            } else {
                streaming.samples = streaming.samples.saturating_add(incoming_samples);
                if streaming.samples > hard_limit {
                    return Err(SpeechError::new(Code::AudioDurationLimit));
                }
                complete
            };
            let rest = streaming.pending.split_off(complete);
            let mut pcm = std::mem::replace(&mut streaming.pending, rest);
            pcm.truncate(emit_bytes);
            if pcm.is_empty() {
                return Ok(None);
            }
            return Ok(Some((AudioFrame::mono(pcm, streaming.rate).expect("whole samples at a validated rate"), capped)));
        }
    }
}

/// The most bytes of a refusal's body read for the field it names. speech.cpp's are a few hundred.
/// A body of this many bytes or more is not read further and keeps its status.
const REFUSAL_LIMIT: usize = 8192;

/// The field a 400 refusal of speech.cpp names (`{"error": {"param": ...}}`), as this crate's code:
/// the voice caption, the instructions or the text, which the model takes only up to a number of
/// tokens (#1998). `None` for any other answer, whose status stands. Only the field's name is read:
/// the message can quote the text, and it is not kept.
fn refused_field(response: &mut Response) -> Option<SpeechError> {
    if response.status != 400 {
        return None;
    }
    // `read_body` reads one byte past its limit to tell a longer body, so it stops at `REFUSAL_LIMIT`.
    let body = response.read_body(REFUSAL_LIMIT - 1).ok()??;
    let document: Value = serde_json::from_slice(&body).ok()?;
    let code = match document.get("error")?.get("param")?.as_str()? {
        "voice_caption" => Code::TtsVoiceCaptionRefused,
        "instructions" => Code::TtsInstructionsRefused,
        "input" => Code::TtsTextRefused,
        _ => return None,
    };
    Some(SpeechError::new(code))
}

fn finish(streaming: Streaming) {
    streaming.watch_stopped.set();
    if let Some(watch) = &streaming.watch {
        watch.close();
        watch.join();
    }
    // Dropping the response closes the connection.
}

impl Iterator for PcmStream {
    type Item = Result<AudioFrame, SpeechError>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut streaming = match std::mem::replace(&mut self.state, State::Done) {
            State::Done => return None,
            State::Pending(pending) => match self.start(*pending) {
                Ok(streaming) => Box::new(streaming),
                Err(error) => return Some(Err(error)),
            },
            State::Streaming(streaming) => streaming,
        };
        match self.next_frame(&mut streaming) {
            Ok(Some((frame, false))) => {
                self.state = State::Streaming(streaming);
                Some(Ok(frame))
            }
            Ok(Some((frame, true))) => {
                finish(*streaming);
                Some(Ok(frame))
            }
            Ok(None) => {
                finish(*streaming);
                None
            }
            Err(error) => {
                finish(*streaming);
                Some(Err(error))
            }
        }
    }
}

impl Drop for PcmStream {
    fn drop(&mut self) {
        self.close();
    }
}

/// `transport_error`, with how the answer failed (#861): `socket`, `ended_early` or `malformed`
/// ([`http::Fault`]); `stalled` when a send or a receive passed its time limit (after the first
/// audio, the limit for a stalled stream); `interrupted` when an interrupt woke it without a
/// cancel.
fn transport_error(error: HttpError) -> SpeechError {
    match error {
        HttpError::Timeout => SpeechError::transport("stalled"),
        HttpError::Interrupted => SpeechError::transport("interrupted"),
        HttpError::Transport(fault) => SpeechError::transport(fault.word()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_audio_duration_scales_with_text_and_respects_bounds() {
        // Short phrases keep a 5 s floor regardless of surrounding whitespace.
        assert_eq!(max_audio_duration_ms("  Hi  "), 5_000);
        assert_eq!(max_audio_duration_ms("はい"), 5_000);
        // 38 ASCII chars -> 3500 + 38 * 150 = 9200 ms.
        assert_eq!(max_audio_duration_ms(&"a".repeat(38)), 9_200);
        // 41 ASCII chars + 1 non-ASCII char -> 3500 + 6150 + 350 = 10000 ms.
        assert_eq!(max_audio_duration_ms(&format!("{}é", "a".repeat(41))), 10_000);
        // Digits count as wide characters because each digit is spoken as a word.
        assert_eq!(max_audio_duration_ms("1234567890"), 7_000);
        // 25 Japanese chars -> 3500 + 25 * 350 = 12250 -> rounded up to 12300 ms.
        assert_eq!(max_audio_duration_ms(&"あ".repeat(25)), 12_300);
        // Very long text saturates at the 60 s hard ceiling.
        assert_eq!(max_audio_duration_ms(&"a".repeat(1000)), 60_000);
    }

    #[test]
    fn pcm_wait_bounds_both_fast_and_slow_generation() {
        assert_eq!(pcm_wait(Duration::from_millis(100)), Duration::from_secs(2));
        assert_eq!(pcm_wait(Duration::from_secs(3)), Duration::from_secs(12));
        assert_eq!(pcm_wait(Duration::from_secs(9)), Duration::from_secs(16));
    }

    #[test]
    fn expanded_ipv6_loopback_host_is_normalized_for_listener_matching() {
        let client = SpeechCppTts::new("http://[0:0:0:0:0:0:0:1]:8080").unwrap();
        assert_eq!(client.host, "::1");
        assert!(client.loopback);
    }

    #[test]
    fn check_health_bounds_slow_drip_tls_handshake_to_timeout() {
        let (port, stop_tx, server) = crate::http::tests::spawn_slow_drip_tls_server();
        let client = SpeechCppTts::with_timeouts(
            &format!("https://127.0.0.1:{port}"),
            Duration::from_millis(220),
            Duration::from_secs(1),
        )
        .unwrap();
        let started = Instant::now();
        let err = client.check_health().unwrap_err();
        let elapsed = started.elapsed();
        let _ = stop_tx.send(());
        let _ = server.join();
        assert_eq!(err.code(), Code::SpeechServerNotReady.as_str());
        assert!(elapsed < Duration::from_millis(1200), "check_health waited {elapsed:?}");
    }

    #[test]
    fn optional_bearer_auth_is_sent_on_requests_and_redacted_in_debug() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let recorded = seen.clone();
        let server = std::thread::spawn(move || {
            for idx in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                recorded.lock().unwrap().push(req);
                let reply: &[u8] = match idx {
                    0 | 1 => b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}",
                    _ => b"HTTP/1.1 200 OK\r\nContent-Type: audio/pcm\r\nX-Sample-Rate: 24000\r\nContent-Length: 4\r\nConnection: close\r\n\r\n\x01\x00\x02\x00",
                };
                stream.write_all(reply).unwrap();
            }
        });

        let base = format!("http://127.0.0.1:{port}");
        let plain = SpeechCppTts::new(&base).unwrap();
        plain.check_health().unwrap();

        let key = "test-bearer-value";
        let authed = SpeechCppTts::new(&base).unwrap().with_auth_key(Some(key.into()));
        assert!(!format!("{authed:?}").contains(key));
        authed.check_health().unwrap();
        authed.warm_up("v", "ja", &CancelToken::new()).unwrap();
        let frames: Vec<_> = authed.synthesize_stream("hello", "v", "ja", &CancelToken::new(), &SynthesisOptions::default()).collect();
        assert_eq!(frames.len(), 1);
        assert!(frames[0].is_ok());

        server.join().unwrap();
        let requests = seen.lock().unwrap();
        assert!(!requests[0].to_ascii_lowercase().contains("authorization:"), "plain request must omit Authorization");
        let expected_header = format!("Authorization: Bearer {key}\r\n");
        for (i, req) in requests[1..].iter().enumerate() {
            assert!(req.contains(&expected_header), "request {} missing Bearer header: {req}", i + 1);
        }
    }
}
