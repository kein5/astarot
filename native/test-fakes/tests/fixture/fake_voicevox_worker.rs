//! A stand-in for `astarot-voicevox-worker`, for the voice tests: the same arguments and pipe
//! contract ("VVX1"), no C API, no ONNX Runtime and no voice model. It is never part of an
//! application build.
//!
//! - `--measure`: answers that parts render as many times faster than real time as the number in
//!   `<runtime>/speed` says (2 without the file), or fails with the code in `<runtime>/fail`.
//! - Reading aloud: answers ready with Zundamon's normal style, then reads every text as 0.1 s of
//!   near-silence and one loud part per character, in the mode it was started with. Each request
//!   is appended to `<runtime>/asked` as `<mode> <style>`, never its text.
//! - Either way, the file name of the voice model it was started with is appended to
//!   `<runtime>/models` as `measure <file>` or `read <file>`.

use std::io::Write;
use std::sync::mpsc::channel;

use astarot_voicevox::protocol::{Event, Measured, Ready, Request, Style, Synthesis, Voice};
use astarot_voicevox::synthesis::{serve, Synthesizer};

mod exiting;

fn argument(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

struct Fake {
    runtime: std::path::PathBuf,
    synthesis: Synthesis,
}

impl Synthesizer for Fake {
    type Features = usize;

    fn audio_query(&self, text: &str, style: u32) -> Result<String, &'static str> {
        let mut asked = std::fs::OpenOptions::new().create(true).append(true).open(self.runtime.join("asked")).unwrap();
        writeln!(asked, "{} {style}", self.synthesis.name()).unwrap();
        Ok(format!("{{\"characters\":{}}}", text.chars().count()))
    }

    fn features(&self, query: &str, _style: u32) -> Result<usize, &'static str> {
        let characters = serde_json::from_str::<serde_json::Value>(query).ok().and_then(|query| query["characters"].as_u64()).unwrap_or(1) as usize;
        // 0.1 s of near-silence, then 28 frames (one part) per character.
        Ok(9 + 28 * characters)
    }

    fn frames(&self, features: &usize) -> usize {
        *features
    }

    fn render(&self, _features: &usize, start: usize, end: usize) -> Result<Vec<u8>, &'static str> {
        // 256 samples a frame: silence for the first 9 frames, loud after.
        Ok((start..end).flat_map(|frame| if frame < 9 { [0u8, 0].repeat(256) } else { [0x00, 0x40].repeat(256) }).collect())
    }

    fn whole(&self, query: &str, style: u32) -> Result<Vec<u8>, &'static str> {
        let frames = self.features(query, style)?;
        let pcm = self.render(&frames, 0, frames)?;
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(24_000u32.to_le_bytes());
        wav.extend(48_000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend((pcm.len() as u32).to_le_bytes());
        wav.extend(pcm);
        Ok(wav)
    }
}

fn main() {
    exiting::ignore_sigterm_while_exiting();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = std::path::PathBuf::from(argument(&args, "--runtime").expect("--runtime"));
    let measuring = args.first().map(String::as_str) == Some("--measure");
    let model = std::path::PathBuf::from(argument(&args, "--model").expect("--model"));
    let mut models = std::fs::OpenOptions::new().create(true).append(true).open(runtime.join("models")).unwrap();
    writeln!(models, "{} {}", if measuring { "measure" } else { "read" }, model.file_name().unwrap().to_string_lossy()).unwrap();
    let mut out = std::io::stdout().lock();
    if measuring {
        if let Ok(code) = std::fs::read_to_string(runtime.join("fail")) {
            let code = astarot_voicevox::protocol::codes::START.into_iter().find(|known| *known == code.trim()).expect("a start code");
            Event::Failed { code }.write(&mut out).unwrap();
            std::process::exit(1);
        }
        let speed: f64 = std::fs::read_to_string(runtime.join("speed")).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(2.0);
        Event::Measured(Measured { audio_ms: (speed * 1000.0) as u64, elapsed_ms: 1000, first_part_ms: 40, gpu: argument(&args, "--device").as_deref() == Some("gpu") }).write(&mut out).unwrap();
        return;
    }
    let synthesis = argument(&args, "--synthesis").and_then(|name| Synthesis::parse(&name)).unwrap_or(Synthesis::Parts);
    let voices = vec![Voice { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9".into(), name: "ずんだもん".into(), styles: vec![Style { id: 3, name: "ノーマル".into() }] }];
    let gpu = argument(&args, "--device").as_deref() == Some("gpu");
    Event::Ready(Ready { version: "0.17.1".into(), gpu, threads: if gpu { 4 } else { 8 }, synthesis, voices }).write(&mut out).unwrap();
    let (sender, requests) = channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        while let Ok(request) = Request::read(&mut input) {
            let quit = request == Request::Quit;
            if sender.send(request).is_err() || quit {
                return;
            }
        }
    });
    let _ = serve(&Fake { runtime, synthesis }, synthesis, &requests, &mut out);
}
