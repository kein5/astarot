//! How the worker answers requests, apart from the C API: the loop over the requests, synthesis
//! in parts or by whole sentences, stopping, and the measurement of how fast parts render.
//!
//! The C API sits behind [`Synthesizer`], so this logic is tested with a stand-in, and the
//! worker binary only binds the functions it loads.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::{json, Value};

use crate::protocol::{codes, Event, Request, Scales, Speak, Synthesis, MAX_PCM_BYTES, RATE};

/// The frames rendered at a time: 28 of VOICEVOX's 93.75 frames a second, about 0.3 s (the
/// length measured in Issue #1061).
pub const PART_FRAMES: usize = 28;

/// The synthesis the worker drives. Every method returns a code of [`codes::REQUEST`] on failure.
pub trait Synthesizer {
    /// A sentence's intermediate representation (`VoicevoxAudioFeature`).
    type Features;

    /// The AudioQuery of `text` read in `style`, as JSON.
    fn audio_query(&self, text: &str, style: u32) -> Result<String, &'static str>;
    fn features(&self, query: &str, style: u32) -> Result<Self::Features, &'static str>;
    fn frames(&self, features: &Self::Features) -> usize;
    /// The frames `start..end` as 16-bit PCM.
    fn render(&self, features: &Self::Features, start: usize, end: usize) -> Result<Vec<u8>, &'static str>;
    /// The whole sentence as a WAV.
    fn whole(&self, query: &str, style: u32) -> Result<Vec<u8>, &'static str>;
}

/// The AudioQuery as the worker synthesizes it: 24 kHz mono ([`RATE`]), and the Scale fields
/// that were set away from their defaults. Nothing else in it changes, including the silence
/// before and after the speech; the app drops the near-silence before the first sound.
pub fn prepare_query(query: &str, scales: &Scales) -> Result<String, &'static str> {
    let mut value: Value = serde_json::from_str(query).map_err(|_| codes::SYNTHESIS_FAILED)?;
    let object = value.as_object_mut().ok_or(codes::SYNTHESIS_FAILED)?;
    object.insert("outputSamplingRate".into(), json!(RATE));
    object.insert("outputStereo".into(), json!(false));
    for (field, number) in scales.changed() {
        object.insert(field.into(), json!(number));
    }
    Ok(value.to_string())
}

/// The 16-bit PCM of a 24 kHz mono WAV.
pub fn wav_pcm(wav: &[u8]) -> Result<&[u8], &'static str> {
    const FAILED: &str = codes::SYNTHESIS_FAILED;
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err(FAILED);
    }
    let mut position = 12;
    let mut format_ok = false;
    while position + 8 <= wav.len() {
        let size = u32::from_le_bytes(wav[position + 4..position + 8].try_into().expect("four bytes")) as usize;
        let body = position + 8;
        let chunk = wav.get(body..body.checked_add(size).ok_or(FAILED)?).ok_or(FAILED)?;
        match &wav[position..position + 4] {
            b"fmt " => {
                let word = |at: usize| chunk.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
                let rate = chunk.get(4..8).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")));
                format_ok = word(0) == Some(1) && word(2) == Some(1) && rate == Some(RATE) && word(14) == Some(16);
            }
            b"data" if format_ok && !chunk.is_empty() && chunk.len().is_multiple_of(2) => return Ok(chunk),
            b"data" => return Err(FAILED),
            _ => {}
        }
        position = body.saturating_add(size).saturating_add(size % 2);
    }
    Err(FAILED)
}

/// What came of one request.
enum Outcome {
    Done,
    Cancelled,
}

/// The requests that arrived while one was synthesized, and the ids cancelled.
struct Inbox<'a> {
    requests: &'a Receiver<Request>,
    pending: VecDeque<Speak>,
    /// Every request up to this id ends (`cancel`).
    cancelled: Option<u64>,
    quitting: bool,
}

impl Inbox<'_> {
    fn take(&mut self, request: Request) {
        match request {
            Request::Speak(speak) => self.pending.push_back(speak),
            Request::Cancel { through } => self.cancelled = Some(self.cancelled.map_or(through, |earlier| earlier.max(through))),
            Request::Quit => self.quitting = true,
        }
    }

    /// Takes what has arrived, without waiting. A closed pipe stops nothing: what was asked for
    /// is finished, and the worker ends when nothing is left ([`Self::next`]). The app that went
    /// away ends the worker itself (it owns the process).
    fn poll(&mut self) {
        while let Ok(request) = self.requests.try_recv() {
            self.take(request);
        }
    }

    /// Whether the request `id` is to stop now.
    fn stops(&mut self, id: u64) -> bool {
        self.poll();
        self.quitting || self.cancelled.is_some_and(|through| id <= through)
    }

    /// The next request to synthesize, waiting for one. `None`: the worker is to end.
    fn next(&mut self) -> Option<Speak> {
        loop {
            if self.quitting {
                return None;
            }
            if let Some(speak) = self.pending.pop_front() {
                return Some(speak);
            }
            match self.requests.recv() {
                Ok(request) => self.take(request),
                Err(_) => return None,
            }
        }
    }
}

fn write_audio(out: &mut dyn Write, id: u64, pcm: &[u8]) -> io::Result<()> {
    for chunk in pcm.chunks(MAX_PCM_BYTES) {
        Event::Audio { id, pcm: chunk.to_vec() }.write(out)?;
    }
    Ok(())
}

/// One request in parts: the next part is rendered only when the request still stands, so a
/// stop takes effect within one part.
fn in_parts<S: Synthesizer>(synth: &S, speak: &Speak, inbox: &mut Inbox<'_>, out: &mut dyn Write) -> io::Result<Result<Outcome, &'static str>> {
    let query = match synth.audio_query(&speak.text, speak.style).and_then(|query| prepare_query(&query, &speak.scales)) {
        Ok(query) => query,
        Err(code) => return Ok(Err(code)),
    };
    if inbox.stops(speak.id) {
        return Ok(Ok(Outcome::Cancelled));
    }
    let features = match synth.features(&query, speak.style) {
        Ok(features) => features,
        Err(code) => return Ok(Err(code)),
    };
    let frames = synth.frames(&features);
    let mut start = 0;
    while start < frames {
        if inbox.stops(speak.id) {
            return Ok(Ok(Outcome::Cancelled));
        }
        let end = (start + PART_FRAMES).min(frames);
        match synth.render(&features, start, end) {
            Ok(pcm) => write_audio(out, speak.id, &pcm[..pcm.len() / 2 * 2])?,
            Err(code) => return Ok(Err(code)),
        }
        start = end;
    }
    Ok(Ok(Outcome::Done))
}

/// One request as a whole sentence. The C API cannot stop it midway; a request cancelled while
/// it runs ends without its audio.
fn whole<S: Synthesizer>(synth: &S, speak: &Speak, inbox: &mut Inbox<'_>, out: &mut dyn Write) -> io::Result<Result<Outcome, &'static str>> {
    let wav = synth.audio_query(&speak.text, speak.style).and_then(|query| prepare_query(&query, &speak.scales)).and_then(|query| {
        if inbox.stops(speak.id) {
            Ok(None)
        } else {
            synth.whole(&query, speak.style).map(Some)
        }
    });
    let wav = match wav {
        Ok(Some(wav)) => wav,
        Ok(None) => return Ok(Ok(Outcome::Cancelled)),
        Err(code) => return Ok(Err(code)),
    };
    let pcm = match wav_pcm(&wav) {
        Ok(pcm) => pcm,
        Err(code) => return Ok(Err(code)),
    };
    if inbox.stops(speak.id) {
        return Ok(Ok(Outcome::Cancelled));
    }
    write_audio(out, speak.id, pcm)?;
    Ok(Ok(Outcome::Done))
}

/// Answers `requests` until a quit or the end of the pipe. Only an error writing `out` (the app
/// went away) ends it early.
pub fn serve<S: Synthesizer>(synth: &S, synthesis: Synthesis, requests: &Receiver<Request>, out: &mut dyn Write) -> io::Result<()> {
    let mut inbox = Inbox { requests, pending: VecDeque::new(), cancelled: None, quitting: false };
    while let Some(speak) = inbox.next() {
        let outcome = if inbox.stops(speak.id) {
            Ok(Outcome::Cancelled)
        } else {
            match synthesis {
                Synthesis::Parts => in_parts(synth, &speak, &mut inbox, out)?,
                Synthesis::Whole => whole(synth, &speak, &mut inbox, out)?,
            }
        };
        match outcome {
            Ok(Outcome::Done) => Event::End { id: speak.id, cancelled: false }.write(out)?,
            Ok(Outcome::Cancelled) => Event::End { id: speak.id, cancelled: true }.write(out)?,
            Err(code) => Event::Error { id: speak.id, code }.write(out)?,
        }
    }
    Ok(())
}

/// The text read once before the measurement: the first part of a synthesis takes longer (on
/// DirectML, while the graphs are prepared).
pub const WARM_UP_TEXT: &str = "こんにちは。";
/// The text of the measurement: two short sentences of about 4 s of audio.
pub const MEASURE_TEXT: &str = "今日はいい天気ですね。少し散歩に出かけてみませんか。";
/// The measurement stops after this much audio: enough parts to see the speed, and short on a
/// slow PC.
pub const MEASURE_AUDIO_MS: u64 = 2_000;

/// How fast parts render, in a process that reads nothing aloud: `(audio_ms, elapsed_ms,
/// first_part_ms)`. Only parts are synthesized; a whole sentence is never tried, as it slows
/// later parts in the same process (ADR-019, the decision note). `clock` is a monotonic time.
pub fn measure<S: Synthesizer>(synth: &S, style: u32, clock: &dyn Fn() -> Duration) -> Result<(u64, u64, u64), &'static str> {
    let ms = |duration: Duration| duration.as_millis().min(u128::from(u64::MAX)) as u64;
    let warm_up = prepare_query(&synth.audio_query(WARM_UP_TEXT, style)?, &Scales::default())?;
    let features = synth.features(&warm_up, style)?;
    synth.render(&features, 0, synth.frames(&features).min(PART_FRAMES))?;
    drop(features);

    let started = clock();
    let query = prepare_query(&synth.audio_query(MEASURE_TEXT, style)?, &Scales::default())?;
    let features = synth.features(&query, style)?;
    let frames = synth.frames(&features);
    let (mut samples, mut first_part, mut start) = (0u64, None, 0);
    while start < frames && samples * 1000 < MEASURE_AUDIO_MS * u64::from(RATE) {
        let end = (start + PART_FRAMES).min(frames);
        samples += synth.render(&features, start, end)?.len() as u64 / 2;
        first_part.get_or_insert_with(|| ms(clock().saturating_sub(started)));
        start = end;
    }
    let elapsed = ms(clock().saturating_sub(started));
    if samples == 0 {
        return Err(codes::SYNTHESIS_FAILED);
    }
    Ok((samples * 1000 / u64::from(RATE), elapsed, first_part.unwrap_or(elapsed)))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::mpsc::{channel, Sender};

    use super::*;
    use crate::protocol::read_packet;

    /// A synthesizer of `frames` frames per text whose parts are 2 samples a frame. `on_render`
    /// runs before each part with the number of parts rendered before it, to send requests while
    /// a synthesis runs.
    struct Fake<'a> {
        frames: usize,
        calls: RefCell<Vec<String>>,
        renders: Cell<usize>,
        on_render: Box<dyn Fn(usize) + 'a>,
        fail: Option<(&'static str, &'static str)>,
    }

    impl<'a> Fake<'a> {
        fn new(frames: usize) -> Self {
            Fake { frames, calls: RefCell::new(Vec::new()), renders: Cell::new(0), on_render: Box::new(|_| {}), fail: None }
        }

        fn failing(&self, step: &str) -> Result<(), &'static str> {
            match self.fail {
                Some((at, code)) if at == step => Err(code),
                _ => Ok(()),
            }
        }
    }

    impl Synthesizer for Fake<'_> {
        type Features = usize;

        fn audio_query(&self, text: &str, style: u32) -> Result<String, &'static str> {
            self.calls.borrow_mut().push(format!("query {style} {text}"));
            self.failing("query")?;
            Ok(json!({"speedScale": 1.0, "prePhonemeLength": 0.1, "outputSamplingRate": 48000, "outputStereo": true}).to_string())
        }

        fn features(&self, query: &str, _style: u32) -> Result<usize, &'static str> {
            self.calls.borrow_mut().push(format!("features {query}"));
            self.failing("features")?;
            Ok(self.frames)
        }

        fn frames(&self, features: &usize) -> usize {
            *features
        }

        fn render(&self, _features: &usize, start: usize, end: usize) -> Result<Vec<u8>, &'static str> {
            self.calls.borrow_mut().push(format!("render {start}..{end}"));
            (self.on_render)(self.renders.get());
            self.renders.set(self.renders.get() + 1);
            self.failing("render")?;
            Ok(vec![1; (end - start) * 4])
        }

        fn whole(&self, _query: &str, _style: u32) -> Result<Vec<u8>, &'static str> {
            self.calls.borrow_mut().push("whole".into());
            self.failing("whole")?;
            Ok(wav(&vec![2; self.frames * 4]))
        }
    }

    fn wav(pcm: &[u8]) -> Vec<u8> {
        let mut data = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        data.extend(16u32.to_le_bytes());
        data.extend(1u16.to_le_bytes());
        data.extend(1u16.to_le_bytes());
        data.extend(RATE.to_le_bytes());
        data.extend((RATE * 2).to_le_bytes());
        data.extend(2u16.to_le_bytes());
        data.extend(16u16.to_le_bytes());
        data.extend(b"data");
        data.extend((pcm.len() as u32).to_le_bytes());
        data.extend(pcm);
        data
    }

    fn speak(id: u64, text: &str) -> Request {
        Request::Speak(Speak { id, style: 3, text: text.into(), scales: Scales::default() })
    }

    /// The events written, with the audio as its length.
    fn events(out: &[u8]) -> Vec<String> {
        let mut reader = out;
        let mut found = Vec::new();
        while !reader.is_empty() {
            let (header, pcm) = read_packet(&mut reader).unwrap();
            found.push(match Event::parse(&header, pcm).unwrap() {
                Event::Audio { id, pcm } => format!("audio {id} {}", pcm.len()),
                Event::End { id, cancelled } => format!("end {id}{}", if cancelled { " cancelled" } else { "" }),
                Event::Error { id, code } => format!("error {id} {code}"),
                other => format!("{other:?}"),
            });
        }
        found
    }

    fn run(synth: &Fake<'_>, synthesis: Synthesis, requests: Vec<Request>) -> Vec<String> {
        let (sender, receiver) = channel();
        for request in requests {
            sender.send(request).unwrap();
        }
        drop(sender);
        let mut out = Vec::new();
        serve(synth, synthesis, &receiver, &mut out).unwrap();
        events(&out)
    }

    #[test]
    fn parts_come_about_every_third_of_a_second_until_the_end() {
        let synth = Fake::new(70);
        assert_eq!(run(&synth, Synthesis::Parts, vec![speak(1, "こんにちは。")]), ["audio 1 112", "audio 1 112", "audio 1 56", "end 1"]);
        let calls = synth.calls.borrow();
        assert_eq!(calls[0], "query 3 こんにちは。");
        assert!(calls[1].contains("\"outputSamplingRate\":24000") && calls[1].contains("\"outputStereo\":false"), "{}", calls[1]);
        assert_eq!(calls[2..], ["render 0..28", "render 28..56", "render 56..70"]);
        assert!(!calls.iter().any(|call| call == "whole"), "a process in parts never synthesizes a whole sentence");
    }

    #[test]
    fn a_cancel_stops_at_the_next_part_and_ends_what_was_queued() {
        let (sender, receiver) = channel::<Request>();
        let inside: Sender<Request> = sender.clone();
        let mut synth = Fake::new(200);
        // Request 1 renders parts 0 and 1, then request 3 renders parts 2 to 9 (200 frames).
        synth.on_render = Box::new(move |part| match part {
            1 => inside.send(Request::Cancel { through: 2 }).unwrap(),
            9 => inside.send(Request::Quit).unwrap(),
            _ => {}
        });
        for request in [speak(1, "あ"), speak(2, "い"), speak(3, "う")] {
            sender.send(request).unwrap();
        }
        let mut out = Vec::new();
        serve(&synth, Synthesis::Parts, &receiver, &mut out).unwrap();
        let found = events(&out);
        assert_eq!(found[..3], ["audio 1 112", "audio 1 112", "end 1 cancelled"]);
        assert_eq!(found[3], "end 2 cancelled", "a queued request ends without audio");
        assert_eq!(found.last().unwrap(), "end 3", "a later request still runs");
        assert_eq!(synth.calls.borrow().iter().filter(|call| call.starts_with("query 3 い")).count(), 0);
    }

    #[test]
    fn a_quit_ends_the_synthesis_between_parts() {
        let (sender, receiver) = channel::<Request>();
        let quit = Cell::new(Some(sender.clone()));
        let mut synth = Fake::new(200);
        synth.on_render = Box::new(move |part| {
            if part == 0
                && let Some(sender) = quit.take()
            {
                sender.send(Request::Quit).unwrap();
            }
        });
        sender.send(speak(1, "あ")).unwrap();
        sender.send(speak(2, "い")).unwrap();
        let mut out = Vec::new();
        serve(&synth, Synthesis::Parts, &receiver, &mut out).unwrap();
        assert_eq!(events(&out), ["audio 1 112", "end 1 cancelled"], "nothing after the quit");
    }

    #[test]
    fn failures_answer_their_request_with_a_fixed_code() {
        let mut synth = Fake::new(40);
        synth.fail = Some(("render", codes::SYNTHESIS_FAILED));
        assert_eq!(run(&synth, Synthesis::Parts, vec![speak(1, "あ")]), ["error 1 voicevox_synthesis_failed"]);
        synth.fail = Some(("query", codes::STYLE_MISSING));
        assert_eq!(run(&synth, Synthesis::Parts, vec![speak(1, "あ")]), ["error 1 voicevox_style_missing"]);
        synth.fail = Some(("whole", codes::TEXT_INVALID));
        assert_eq!(run(&synth, Synthesis::Whole, vec![speak(4, "あ")]), ["error 4 voicevox_text_invalid"]);
    }

    #[test]
    fn whole_sentences_come_as_one_answer_and_only_in_a_whole_process() {
        let synth = Fake::new(30);
        assert_eq!(run(&synth, Synthesis::Whole, vec![speak(1, "あ"), speak(2, "い")]), ["audio 1 120", "end 1", "audio 2 120", "end 2"]);
        assert!(!synth.calls.borrow().iter().any(|call| call.starts_with("render")));
        // A request cancelled before it starts never reaches the synthesizer.
        let synth = Fake::new(30);
        assert_eq!(run(&synth, Synthesis::Whole, vec![Request::Cancel { through: 1 }, speak(1, "あ")]), ["end 1 cancelled"]);
        assert!(synth.calls.borrow().is_empty());
    }

    #[test]
    fn the_query_keeps_its_fields_and_gets_the_changed_scales() {
        let query = r#"{"speedScale":1.0,"pitchScale":0.0,"prePhonemeLength":0.1,"outputSamplingRate":44100,"outputStereo":true,"accent_phrases":[]}"#;
        let prepared: Value = serde_json::from_str(&prepare_query(query, &Scales { speed: 1.5, ..Scales::default() }).unwrap()).unwrap();
        assert_eq!(prepared["speedScale"], json!(1.5));
        assert_eq!(prepared["pitchScale"], json!(0.0));
        assert_eq!(prepared["prePhonemeLength"], json!(0.1), "the silence before the speech stays");
        assert_eq!((prepared["outputSamplingRate"].clone(), prepared["outputStereo"].clone()), (json!(24000), json!(false)));
        assert_eq!(prepared["accent_phrases"], json!([]));
        assert_eq!(prepare_query("[]", &Scales::default()).unwrap_err(), codes::SYNTHESIS_FAILED);
    }

    #[test]
    fn only_a_24_khz_mono_wav_is_read() {
        let complete = wav(&[1, 0, 2, 0]);
        for missing in 1..=4 {
            assert_eq!(wav_pcm(&complete[..complete.len() - missing]), Err(codes::SYNTHESIS_FAILED));
        }
        assert!(wav_pcm(&wav(&[])).is_err());
        assert!(wav_pcm(&wav(&[1, 0, 2])).is_err());
        assert_eq!(wav_pcm(&wav(&[1, 0, 2, 0])).unwrap(), &[1, 0, 2, 0]);
        let mut stereo = wav(&[1, 0, 2, 0]);
        stereo[22] = 2;
        assert!(wav_pcm(&stereo).is_err());
        let mut rate = wav(&[1, 0]);
        rate[24..28].copy_from_slice(&48000u32.to_le_bytes());
        assert!(wav_pcm(&rate).is_err());
        assert!(wav_pcm(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(wav_pcm(b"nope").is_err());
    }

    #[test]
    fn the_measurement_renders_parts_only_and_stops_after_two_seconds_of_audio() {
        // 28 frames give 112 bytes (56 samples) here, so two seconds need 858 parts; give the
        // text fewer frames and count what it rendered.
        let synth = Fake::new(100);
        let now = Cell::new(Duration::ZERO);
        let clock = || {
            now.set(now.get() + Duration::from_millis(5));
            now.get()
        };
        let (audio_ms, elapsed_ms, first_part_ms) = measure(&synth, 3, &clock).unwrap();
        assert_eq!(audio_ms, 200 * 1000 / u64::from(RATE), "100 frames of 2 samples");
        assert_eq!((first_part_ms, elapsed_ms), (5, 10), "the clock is read at the start, the first part and the end");
        let calls = synth.calls.borrow();
        assert_eq!(calls[0], format!("query 3 {WARM_UP_TEXT}"));
        assert_eq!(calls[2], "render 0..28", "the warm-up renders one part");
        assert!(calls.contains(&format!("query 3 {MEASURE_TEXT}")));
        assert!(!calls.iter().any(|call| call == "whole"), "a whole sentence is never tried");
    }

    #[test]
    fn the_measurement_ends_once_it_has_two_seconds_of_audio() {
        let synth = Fake::new(1_000_000);
        let clock = || Duration::ZERO;
        let (audio_ms, _, _) = measure(&synth, 3, &clock).unwrap();
        assert!((MEASURE_AUDIO_MS..MEASURE_AUDIO_MS + 10).contains(&audio_ms), "{audio_ms}");
        let mut failing = Fake::new(100);
        failing.fail = Some(("features", codes::STYLE_MISSING));
        assert_eq!(measure(&failing, 3, &clock).unwrap_err(), codes::STYLE_MISSING);
    }

    #[test]
    fn wav_pcm_checks_format_tag_bit_depth_and_chunk_order() {
        let mut float_fmt = wav(&[1, 0, 2, 0]);
        float_fmt[20..22].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(wav_pcm(&float_fmt), Err(codes::SYNTHESIS_FAILED));

        let mut bit24 = wav(&[1, 0, 2, 0]);
        bit24[34..36].copy_from_slice(&24u16.to_le_bytes());
        assert_eq!(wav_pcm(&bit24), Err(codes::SYNTHESIS_FAILED));

        let mut data_before_fmt = b"RIFF\0\0\0\0WAVEdata".to_vec();
        data_before_fmt.extend(4u32.to_le_bytes());
        data_before_fmt.extend([1, 0, 2, 0]);
        data_before_fmt.extend(&wav(&[])[12..36]);
        assert_eq!(wav_pcm(&data_before_fmt), Err(codes::SYNTHESIS_FAILED));

        let mut second_fmt_bad = wav(&[1, 0, 2, 0])[..36].to_vec();
        second_fmt_bad.extend(b"fmt ");
        second_fmt_bad.extend(16u32.to_le_bytes());
        second_fmt_bad.extend(1u16.to_le_bytes());
        second_fmt_bad.extend(2u16.to_le_bytes());
        second_fmt_bad.extend(RATE.to_le_bytes());
        second_fmt_bad.extend((RATE * 4).to_le_bytes());
        second_fmt_bad.extend(4u16.to_le_bytes());
        second_fmt_bad.extend(16u16.to_le_bytes());
        second_fmt_bad.extend(b"data");
        second_fmt_bad.extend(4u32.to_le_bytes());
        second_fmt_bad.extend([1, 0, 2, 0]);
        assert_eq!(wav_pcm(&second_fmt_bad), Err(codes::SYNTHESIS_FAILED));
    }

    #[test]
    fn measure_stops_at_exact_two_seconds_and_truncates_non_negative_elapsed_ms() {
        struct ExactTwoSeconds {
            renders: Cell<usize>,
        }
        impl Synthesizer for ExactTwoSeconds {
            type Features = usize;
            fn audio_query(&self, _text: &str, _style: u32) -> Result<String, &'static str> {
                Ok("{}".into())
            }
            fn features(&self, _query: &str, _style: u32) -> Result<usize, &'static str> {
                Ok(PART_FRAMES * 3)
            }
            fn frames(&self, features: &usize) -> usize {
                *features
            }
            fn render(&self, _features: &usize, start: usize, end: usize) -> Result<Vec<u8>, &'static str> {
                self.renders.set(self.renders.get() + 1);
                if start == 0 && end == PART_FRAMES {
                    Ok(vec![0; (MEASURE_AUDIO_MS as usize * RATE as usize / 1000) * 2])
                } else {
                    Ok(vec![0; 4])
                }
            }
            fn whole(&self, _query: &str, _style: u32) -> Result<Vec<u8>, &'static str> {
                unreachable!()
            }
        }

        let synth = ExactTwoSeconds { renders: Cell::new(0) };
        let times = [Duration::from_micros(5_000), Duration::from_micros(6_900), Duration::from_micros(3_000)];
        let step = Cell::new(0);
        let clock = || {
            let i = step.get();
            step.set(i + 1);
            times[i]
        };
        let (audio_ms, elapsed_ms, first_part_ms) = measure(&synth, 3, &clock).unwrap();
        assert_eq!(audio_ms, MEASURE_AUDIO_MS);
        assert_eq!(synth.renders.get(), 2, "one warm-up render and one exact two-second render");
        assert_eq!(first_part_ms, 1, "1900 us truncates to 1 ms");
        assert_eq!(elapsed_ms, 0, "clock going backward saturates to 0");
    }

    #[test]
    fn inbox_tracks_highest_cancel_and_preserves_id_zero_and_order() {
        let synth = Fake::new(10);
        // Without any cancel, id 0 runs normally; duplicate ids keep FIFO order on pipe close.
        assert_eq!(run(&synth, Synthesis::Parts, vec![speak(0, "あ"), speak(0, "い")]), ["audio 0 40", "end 0", "audio 0 40", "end 0"]);

        // Cancel high-water mark increases on larger through and never shrinks on smaller through.
        let synth = Fake::new(10);
        assert_eq!(run(&synth, Synthesis::Parts, vec![Request::Cancel { through: 5 }, Request::Cancel { through: 2 }, speak(4, "あ"), speak(6, "い")]), ["end 4 cancelled", "audio 6 40", "end 6"]);
        let synth = Fake::new(10);
        assert_eq!(run(&synth, Synthesis::Parts, vec![Request::Cancel { through: 2 }, Request::Cancel { through: 5 }, speak(4, "あ")]), ["end 4 cancelled"]);
    }

    #[test]
    fn in_parts_renders_trailing_single_frame_and_preserves_partial_audio_on_mid_failure() {
        assert_eq!(run(&Fake::new(0), Synthesis::Parts, vec![speak(1, "あ")]), ["end 1"]);
        assert_eq!(run(&Fake::new(28), Synthesis::Parts, vec![speak(1, "あ")]), ["audio 1 112", "end 1"]);
        assert_eq!(run(&Fake::new(29), Synthesis::Parts, vec![speak(1, "あ")]), ["audio 1 112", "audio 1 4", "end 1"]);

        struct FailSecondPart<'a> {
            on_second: Box<dyn Fn() + 'a>,
        }
        impl Synthesizer for FailSecondPart<'_> {
            type Features = usize;
            fn audio_query(&self, _text: &str, _style: u32) -> Result<String, &'static str> {
                Ok("{}".into())
            }
            fn features(&self, _query: &str, _style: u32) -> Result<usize, &'static str> {
                Ok(56)
            }
            fn frames(&self, features: &usize) -> usize {
                *features
            }
            fn render(&self, _features: &usize, start: usize, end: usize) -> Result<Vec<u8>, &'static str> {
                if start == 0 {
                    Ok(vec![1; (end - start) * 4])
                } else {
                    (self.on_second)();
                    Err(codes::SYNTHESIS_FAILED)
                }
            }
            fn whole(&self, _query: &str, _style: u32) -> Result<Vec<u8>, &'static str> {
                unreachable!()
            }
        }

        let (sender, receiver) = channel();
        let cancel_sender = Cell::new(Some(sender.clone()));
        let synth = FailSecondPart {
            on_second: Box::new(move || {
                if let Some(tx) = cancel_sender.take() {
                    tx.send(Request::Cancel { through: 1 }).unwrap();
                }
            }),
        };
        sender.send(speak(1, "あ")).unwrap();
        drop(sender);
        let mut out = Vec::new();
        serve(&synth, Synthesis::Parts, &receiver, &mut out).unwrap();
        assert_eq!(events(&out), ["audio 1 112", "error 1 voicevox_synthesis_failed"]);
    }

    struct FailAfterBytes {
        limit: usize,
        written: Vec<u8>,
    }

    impl Write for FailAfterBytes {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.written.len() + buf.len() > self.limit {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"));
            }
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_audio_splits_at_max_pcm_bytes_and_propagates_write_errors() {
        let mut empty_out = Vec::new();
        write_audio(&mut empty_out, 1, &[]).unwrap();
        assert!(empty_out.is_empty());

        for (size, expected) in [
            (MAX_PCM_BYTES - 2, vec![format!("audio 1 {}", MAX_PCM_BYTES - 2)]),
            (MAX_PCM_BYTES, vec![format!("audio 1 {MAX_PCM_BYTES}")]),
            (MAX_PCM_BYTES + 2, vec![format!("audio 1 {MAX_PCM_BYTES}"), "audio 1 2".into()]),
            (MAX_PCM_BYTES * 2, vec![format!("audio 1 {MAX_PCM_BYTES}"), format!("audio 1 {MAX_PCM_BYTES}")]),
        ] {
            let mut out = Vec::new();
            write_audio(&mut out, 1, &vec![0u8; size]).unwrap();
            assert_eq!(events(&out), expected, "size {size}");
        }

        let mut single_packet = Vec::new();
        write_audio(&mut single_packet, 1, &vec![0u8; MAX_PCM_BYTES]).unwrap();
        let mut writer = FailAfterBytes { limit: single_packet.len(), written: Vec::new() };
        let err = write_audio(&mut writer, 1, &vec![0u8; MAX_PCM_BYTES + 2]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(events(&writer.written), [format!("audio 1 {MAX_PCM_BYTES}")]);
    }

    #[test]
    fn whole_checks_cancel_around_synthesis_prioritizes_wav_error_and_propagates_write_error() {
        struct WholeControl<'a> {
            on_query: Box<dyn Fn() + 'a>,
            on_whole: Box<dyn Fn() -> Result<Vec<u8>, &'static str> + 'a>,
            whole_called: Cell<bool>,
        }
        impl Synthesizer for WholeControl<'_> {
            type Features = ();
            fn audio_query(&self, _text: &str, _style: u32) -> Result<String, &'static str> {
                (self.on_query)();
                Ok("{}".into())
            }
            fn features(&self, _query: &str, _style: u32) -> Result<(), &'static str> {
                unreachable!()
            }
            fn frames(&self, _features: &()) -> usize {
                unreachable!()
            }
            fn render(&self, _features: &(), _start: usize, _end: usize) -> Result<Vec<u8>, &'static str> {
                unreachable!()
            }
            fn whole(&self, _query: &str, _style: u32) -> Result<Vec<u8>, &'static str> {
                self.whole_called.set(true);
                (self.on_whole)()
            }
        }

        // Cancel during audio_query skips whole().
        let (sender, receiver) = channel();
        let cancel_tx = Cell::new(Some(sender.clone()));
        let synth = WholeControl {
            on_query: Box::new(move || {
                if let Some(tx) = cancel_tx.take() {
                    tx.send(Request::Cancel { through: 1 }).unwrap();
                }
            }),
            on_whole: Box::new(|| Ok(wav(&[1, 0, 2, 0]))),
            whole_called: Cell::new(false),
        };
        sender.send(speak(1, "あ")).unwrap();
        drop(sender);
        let mut out = Vec::new();
        serve(&synth, Synthesis::Whole, &receiver, &mut out).unwrap();
        assert_eq!(events(&out), ["end 1 cancelled"]);
        assert!(!synth.whole_called.get());

        // Cancel during whole() drops audio on valid WAV.
        let (sender, receiver) = channel();
        let cancel_tx = Cell::new(Some(sender.clone()));
        let synth = WholeControl {
            on_query: Box::new(|| {}),
            on_whole: Box::new(move || {
                if let Some(tx) = cancel_tx.take() {
                    tx.send(Request::Cancel { through: 1 }).unwrap();
                }
                Ok(wav(&[1, 0, 2, 0]))
            }),
            whole_called: Cell::new(false),
        };
        sender.send(speak(1, "あ")).unwrap();
        drop(sender);
        let mut out = Vec::new();
        serve(&synth, Synthesis::Whole, &receiver, &mut out).unwrap();
        assert_eq!(events(&out), ["end 1 cancelled"]);
        assert!(synth.whole_called.get());

        // Invalid WAV returned while cancelled still reports wav_pcm error.
        let (sender, receiver) = channel();
        let cancel_tx = Cell::new(Some(sender.clone()));
        let synth = WholeControl {
            on_query: Box::new(|| {}),
            on_whole: Box::new(move || {
                if let Some(tx) = cancel_tx.take() {
                    tx.send(Request::Cancel { through: 1 }).unwrap();
                }
                Ok(b"not a wav".to_vec())
            }),
            whole_called: Cell::new(false),
        };
        sender.send(speak(1, "あ")).unwrap();
        drop(sender);
        let mut out = Vec::new();
        serve(&synth, Synthesis::Whole, &receiver, &mut out).unwrap();
        assert_eq!(events(&out), ["error 1 voicevox_synthesis_failed"]);

        // Write failure in whole() propagates immediately instead of returning Done.
        let (_sender, receiver) = channel();
        let mut inbox = Inbox { requests: &receiver, pending: VecDeque::new(), cancelled: None, quitting: false };
        let req = Speak { id: 1, style: 3, text: "あ".into(), scales: Scales::default() };
        let mut failing_out = FailAfterBytes { limit: 0, written: Vec::new() };
        let Err(err) = whole(&Fake::new(10), &req, &mut inbox, &mut failing_out) else {
            panic!("expected write error");
        };
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }
}
