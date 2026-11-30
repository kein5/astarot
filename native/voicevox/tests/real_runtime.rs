//! The worker with the official VOICEVOX files, on the PC that runs the test. Ignored by default:
//! the files are downloads under their own terms, never part of the repository or CI.
//!
//! ```text
//! ASTAROT_VOICEVOX_RUNTIME=<runtime folder with lib/> ASTAROT_VOICEVOX_MODEL=<0.vvm> \
//!   cargo test --manifest-path native/voicevox/Cargo.toml --features worker --test real_runtime -- --ignored
//! ```
//!
//! `ASTAROT_VOICEVOX_DEVICE=gpu` tries the GPU route (Windows with the DirectML build); the CPU
//! route otherwise.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use astarot_voicevox::protocol::{Event, Request, Scales, Speak, Synthesis};

struct Setup {
    runtime: PathBuf,
    model: PathBuf,
    device: String,
}

fn setup() -> Setup {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_else(|| panic!("set {name} to run this test"));
    Setup { runtime: var("ASTAROT_VOICEVOX_RUNTIME"), model: var("ASTAROT_VOICEVOX_MODEL"), device: std::env::var("ASTAROT_VOICEVOX_DEVICE").unwrap_or_else(|_| "cpu".into()) }
}

fn worker() -> Command {
    Command::new(env!("CARGO_BIN_EXE_astarot-voicevox-worker"))
}

fn spawn(setup: &Setup, synthesis: Synthesis) -> (Child, Event) {
    let mut child = worker()
        .args([
            "--runtime".as_ref(),
            setup.runtime.as_os_str(),
            "--model".as_ref(),
            setup.model.as_os_str(),
            "--device".as_ref(),
            setup.device.as_ref(),
            "--synthesis".as_ref(),
            synthesis.name().as_ref(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let ready = Event::read(child.stdout.as_mut().unwrap()).unwrap();
    (child, ready)
}

fn send(child: &mut Child, request: Request) {
    let input = child.stdin.as_mut().unwrap();
    request.write(input).unwrap();
    input.flush().unwrap();
}

/// The audio of request `id` until its end, and whether it was cancelled.
fn collect(child: &mut Child, id: u64) -> (Vec<u8>, bool, usize) {
    let (mut pcm, mut packets) = (Vec::new(), 0);
    loop {
        match Event::read(child.stdout.as_mut().unwrap()).unwrap() {
            Event::Audio { id: of, pcm: part } if of == id => {
                pcm.extend(part);
                packets += 1;
            }
            Event::End { id: of, cancelled } if of == id => return (pcm, cancelled, packets),
            other => panic!("unexpected {other:?}"),
        }
    }
}

fn first_style(ready: &Event) -> u32 {
    let Event::Ready(ready) = ready else { panic!("not ready: {ready:?}") };
    ready.voices[0].styles[0].id
}

#[test]
#[ignore = "needs the official VOICEVOX files (ASTAROT_VOICEVOX_RUNTIME, ASTAROT_VOICEVOX_MODEL)"]
fn the_check_and_the_measurement_run_apart_from_reading_aloud() {
    let setup = setup();
    let check = worker().args(["--check".as_ref(), "--runtime".as_ref(), setup.runtime.as_os_str(), "--device".as_ref(), setup.device.as_ref()]).output().unwrap();
    let event = Event::read(&mut check.stdout.as_slice()).unwrap();
    assert!(matches!(check.status.code(), Some(0 | 3)), "{event:?}");
    assert!(matches!(event, Event::Checked { .. }), "{event:?}");

    let measured = worker()
        .args(["--measure".as_ref(), "--runtime".as_ref(), setup.runtime.as_os_str(), "--model".as_ref(), setup.model.as_os_str(), "--device".as_ref(), setup.device.as_ref()])
        .output()
        .unwrap();
    assert!(measured.status.success());
    let Event::Measured(measured) = Event::read(&mut measured.stdout.as_slice()).unwrap() else { panic!("no measurement") };
    assert!(measured.audio_ms >= 1_000, "{measured:?}");
    eprintln!("measured: {measured:?}, {:.2} times real time", measured.speed());
}

#[test]
#[ignore = "needs the official VOICEVOX files (ASTAROT_VOICEVOX_RUNTIME, ASTAROT_VOICEVOX_MODEL)"]
fn parts_come_early_and_a_cancel_stops_them() {
    let setup = setup();
    let (mut child, ready) = spawn(&setup, Synthesis::Parts);
    let style = first_style(&ready);
    let text = "こんにちは、今日はアプリの中のボイスボックスで読み上げています。";
    let started = Instant::now();
    send(&mut child, Request::Speak(Speak { id: 1, style, text: text.into(), scales: Scales::default() }));
    let Event::Audio { id: 1, pcm } = Event::read(child.stdout.as_mut().unwrap()).unwrap() else { panic!("no audio first") };
    let first = started.elapsed();
    assert!(!pcm.is_empty());
    let (rest, cancelled, packets) = collect(&mut child, 1);
    assert!(!cancelled && packets >= 3, "{packets} parts");
    assert!(pcm.len() + rest.len() > 24_000 * 2, "more than a second of audio");
    eprintln!("first part after {first:?}");

    // A cancel during a long text ends it at the next part.
    send(&mut child, Request::Speak(Speak { id: 2, style, text: text.repeat(4), scales: Scales::default() }));
    let Event::Audio { id: 2, .. } = Event::read(child.stdout.as_mut().unwrap()).unwrap() else { panic!("no audio") };
    send(&mut child, Request::Cancel { through: 2 });
    let (_, cancelled, _) = collect(&mut child, 2);
    assert!(cancelled);
    send(&mut child, Request::Quit);
    assert!(child.wait().unwrap().success());
}

#[test]
#[ignore = "needs the official VOICEVOX files (ASTAROT_VOICEVOX_RUNTIME, ASTAROT_VOICEVOX_MODEL)"]
fn whole_sentences_and_failures_answer_with_their_codes() {
    let setup = setup();
    let (mut child, ready) = spawn(&setup, Synthesis::Whole);
    let style = first_style(&ready);
    send(&mut child, Request::Speak(Speak { id: 1, style, text: "こんにちは。".into(), scales: Scales { speed: 1.5, ..Scales::default() } }));
    let (pcm, cancelled, _) = collect(&mut child, 1);
    assert!(!cancelled && pcm.len() > 4_800, "{} bytes", pcm.len());
    send(&mut child, Request::Speak(Speak { id: 2, style: 999_999, text: "こんにちは。".into(), scales: Scales::default() }));
    assert_eq!(Event::read(child.stdout.as_mut().unwrap()).unwrap(), Event::Error { id: 2, code: "voicevox_style_missing" });
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "a closed input ends the worker");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut rest = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
}

#[test]
#[ignore = "needs the official VOICEVOX files (ASTAROT_VOICEVOX_RUNTIME, ASTAROT_VOICEVOX_MODEL)"]
fn a_missing_runtime_file_has_its_own_code() {
    let setup = setup();
    let empty = tempfile::tempdir().unwrap();
    let output = worker().args(["--runtime".as_ref(), empty.path().as_os_str(), "--model".as_ref(), setup.model.as_os_str(), "--device".as_ref(), "cpu".as_ref()]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(Event::read(&mut output.stdout.as_slice()).unwrap(), Event::Failed { code: "voicevox_runtime_incomplete" });
}
