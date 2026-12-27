//! The RVC worker's pipe (`WorkerPipe`) and the voice audition, with the stand-in worker: what goes
//! through the pipe, how a stalled, ended or missing worker is told apart, and how an audition
//! hands the converted sample over.

mod common;

use std::time::{Duration, Instant};

use astarot_audio_routing::sync::monotonic_ns;
use astarot_voice_conversion::audition::{self, MAX_SAMPLE_BYTES};
use astarot_voice_conversion::process::{prepare_rvc, PreparedRvc};
use astarot_voice_conversion::protocol::{self as p, Block};
use astarot_voice_conversion::worker::WorkerPipe;
use astarot_voice_conversion::{Code, Error};
use common::{converted, eventually, worker, Voice, TIMEOUT};

/// The clock the packets are stamped with, started a while ago, as the app's has been.
fn clock_running() {
    monotonic_ns();
    std::thread::sleep(Duration::from_millis(100));
}

fn prepared(voice: &Voice, block_ms: Option<u32>) -> PreparedRvc {
    prepare_rvc(&voice.options(block_ms), &worker(), None).unwrap()
}

fn fine() -> Result<(), Error> {
    Ok(())
}

/// A caller's own failure, which the pipe and the audition carry back as it is.
#[derive(Debug, PartialEq)]
enum Caller {
    Gone,
    Conversion(String),
}

impl From<Error> for Caller {
    fn from(error: Error) -> Self {
        Caller::Conversion(error.code().to_owned())
    }
}

/// A block of the microphone that is not silence.
fn microphone(block: Block) -> Vec<u8> {
    (0..block.frames() as i16).flat_map(|n| (n % 100 * 7 + 1).to_le_bytes()).collect()
}

#[test]
fn the_pipe_carries_the_workers_packets_both_ways_and_ends_the_worker() {
    clock_running();
    let voice = Voice::new("gpu");
    let prepared = prepared(&voice, Some(40));
    let block = prepared.block.unwrap();
    let mut pipe = WorkerPipe::start(&prepared.worker, &prepared.args, None).unwrap();
    let (ready, pcm) = pipe.read(TIMEOUT, &mut fine).unwrap();
    assert_eq!(p::require_ready(&ready, &pcm, &prepared.session, block).unwrap(), ("gpu", 52));
    let audio = microphone(block);
    let mut info = p::input_info(&prepared.session, 0, monotonic_ns() as i64 - block.ns(), block).unwrap();
    pipe.send(p::encode_packet(&info, &audio).unwrap()).unwrap();
    let (answer, pcm) = pipe.read(TIMEOUT, &mut fine).unwrap();
    info.insert("pcm_bytes".into(), block.pcm_bytes().into());
    assert_eq!(p::require_output(&answer, &pcm, &info, &audio, monotonic_ns() as i64, p::DEVICE_MAX_AGE_NS, block).unwrap(), "converted");
    assert_eq!(pcm, converted(&audio));
    assert!(!pipe.exited());
    assert!(pipe.end(), "the worker's end is confirmed");
    assert!(pipe.exited());
    assert_eq!(pipe.send(audio).unwrap_err(), Code::VcWorkerEof, "an ended pipe takes nothing");
}

#[test]
fn a_worker_that_does_not_answer_is_given_up_at_the_deadline_and_the_callers_check_comes_first() {
    clock_running();
    let voice = Voice::new("stall");
    let prepared = prepared(&voice, Some(40));
    let block = prepared.block.unwrap();
    let pipe = WorkerPipe::start(&prepared.worker, &prepared.args, None).unwrap();
    pipe.read(TIMEOUT, &mut fine).unwrap();
    let info = p::input_info(&prepared.session, 0, monotonic_ns() as i64 - block.ns(), block).unwrap();
    pipe.send(p::encode_packet(&info, &microphone(block)).unwrap()).unwrap();
    let began = Instant::now();
    assert_eq!(pipe.read(Duration::from_millis(200), &mut fine).unwrap_err(), Code::VcWorkerStalled);
    assert!(began.elapsed() >= Duration::from_millis(200));
    // The caller's own failure comes back as it is, without waiting for the worker.
    let began = Instant::now();
    assert_eq!(pipe.read::<Caller>(TIMEOUT, &mut || Err(Caller::Gone)).unwrap_err(), Caller::Gone);
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_packet_that_comes_after_the_caller_gave_up_is_not_taken() {
    let voice = Voice::new("gpu");
    let prepared = prepared(&voice, Some(40));
    let pipe = WorkerPipe::start(&prepared.worker, &prepared.args, None).unwrap();
    // The caller's first check lets the read go on once the worker has written its ready packet;
    // the next one, made on the packet, gives up.
    let mut checks = 0;
    let read = pipe.read::<Caller>(TIMEOUT, &mut || {
        checks += 1;
        if checks > 1 {
            return Err(Caller::Gone);
        }
        eventually("the worker's start", || voice.asked_block() == "40");
        std::thread::sleep(Duration::from_millis(100));
        Ok(())
    });
    assert_eq!(read.unwrap_err(), Caller::Gone);
    // The packet was taken and dropped: nothing more comes.
    assert_eq!(pipe.read(Duration::from_millis(300), &mut fine).unwrap_err(), Code::VcWorkerStalled);
}

#[test]
fn a_worker_that_ends_is_the_end_of_its_pipe() {
    let voice = Voice::new("exit");
    let prepared = prepared(&voice, Some(40));
    let mut pipe = WorkerPipe::start(&prepared.worker, &prepared.args, None).unwrap();
    pipe.read(TIMEOUT, &mut fine).unwrap();
    // Its output closed: the read says so, and so does every read after.
    assert_eq!(pipe.read(TIMEOUT, &mut fine).unwrap_err(), Code::VcWorkerEof);
    assert_eq!(pipe.read(TIMEOUT, &mut fine).unwrap_err(), Code::VcWorkerEof);
    eventually("the worker's end", || pipe.exited());
    // Its input closed too: once a write has failed, nothing more is taken.
    eventually("a refused send", || pipe.send(vec![0; 64 * 1024]).is_err());
    assert!(pipe.end());
}

#[test]
fn nothing_is_read_from_a_worker_after_it_broke_the_pipes_contract() {
    // Past bytes that are not a packet, the stream cannot be trusted to be in step again, even
    // though a whole packet follows.
    let voice = Voice::new("garbage");
    let prepared = prepared(&voice, Some(40));
    let mut pipe = WorkerPipe::start(&prepared.worker, &prepared.args, None).unwrap();
    assert_eq!(pipe.read(TIMEOUT, &mut fine).unwrap_err(), Code::VcPacketInvalid);
    assert_eq!(pipe.read(TIMEOUT, &mut fine).unwrap_err(), Code::VcWorkerEof);
    assert!(pipe.end());
}

#[test]
fn a_worker_runs_in_the_folder_it_is_given() {
    let voice = Voice::new("gpu");
    let prepared = prepared(&voice, Some(40));
    // The runtime named relative to the folder the worker runs in: what it writes there lands
    // in that folder.
    let mut args = prepared.args.clone();
    let at = args.iter().position(|arg| arg == "--runtime").unwrap();
    args[at + 1] = ".".into();
    let folder = tempfile::tempdir().unwrap();
    let mut pipe = WorkerPipe::start(&prepared.worker, &args, Some(folder.path())).unwrap();
    pipe.read(TIMEOUT, &mut fine).unwrap();
    assert_eq!(std::fs::read_to_string(folder.path().join("asked-block-ms")).unwrap(), "40");
    assert!(pipe.end());
}

/// What an audition handed over: each block with its state.
type Written = Vec<(Vec<u8>, &'static str)>;

fn audition(prepared: &PreparedRvc, sample: &[u8]) -> (Result<(), Error>, Written) {
    let mut written = Vec::new();
    let result = audition::convert_sample(
        prepared,
        &mut || Ok(sample.to_vec()),
        &mut |pcm, state| {
            written.push((pcm.to_vec(), state));
            Ok(())
        },
        &fine,
    );
    (result, written)
}

#[test]
fn an_audition_converts_the_sample_in_blocks_at_its_pace_with_a_silent_tail() {
    // The app's clock has run for longer than an answer may come after its block (2 s): each
    // block is stamped with when it would have been captured.
    monotonic_ns();
    std::thread::sleep(Duration::from_millis(2100));
    let voice = Voice::new("gpu");
    let prepared = prepared(&voice, Some(40));
    let block = prepared.block.unwrap();
    // 100 ms of sound, and half a sample at the end, which is dropped.
    let sample: Vec<u8> = (0..4800i16).flat_map(|n| (n % 100 + 1).to_le_bytes()).chain([7]).collect();
    let began = Instant::now();
    let (result, written) = audition(&prepared, &sample);
    result.unwrap();
    // 100 ms, the worker's 52 ms and one block more, in whole blocks of 40 ms: five.
    assert_eq!(written.len(), 5);
    assert!(written.iter().all(|(pcm, state)| pcm.len() == block.pcm_bytes() && *state == "converted"));
    let mut whole = sample[..9600].to_vec();
    whole.resize(5 * block.pcm_bytes(), 0);
    assert_eq!(written.iter().flat_map(|(pcm, _)| pcm.clone()).collect::<Vec<_>>(), converted(&whole));
    // Handed over at the pace it plays: the fifth block once 200 ms had passed.
    assert!(began.elapsed() >= Duration::from_millis(200));
}

#[test]
fn an_audition_takes_the_block_the_worker_chose() {
    clock_running();
    let voice = Voice::new("gpu");
    let prepared = prepared(&voice, None);
    assert_eq!(prepared.block, None);
    let (result, written) = audition(&prepared, &vec![1; 4800]);
    result.unwrap();
    assert_eq!(voice.asked_block(), "auto");
    let chosen = Block::default().pcm_bytes();
    assert!(!written.is_empty() && written.iter().all(|(pcm, _)| pcm.len() == chosen), "the worker's 80 ms");
}

#[test]
fn silence_from_the_worker_reaches_the_caller_as_silence() {
    clock_running();
    let voice = Voice::new("silence");
    let (result, written) = audition(&prepared(&voice, Some(40)), &vec![1; 4800]);
    result.unwrap();
    assert!(!written.is_empty() && written.iter().all(|(pcm, state)| *state == "vad_silence" && pcm.iter().all(|&b| b == 0)));
}

#[test]
fn the_callers_own_failures_end_the_audition_as_they_are() {
    clock_running();
    let voice = Voice::new("gpu");
    let prepared = prepared(&voice, Some(40));
    let sample = vec![1u8; 4800];
    let mut nothing = |_: &[u8], _: &'static str| -> Result<(), Caller> { Ok(()) };
    // Gone before it starts: no worker, no sample.
    let mut made = false;
    let result = audition::convert_sample(
        &prepared,
        &mut || {
            made = true;
            Ok(sample.clone())
        },
        &mut nothing,
        &|| Err(Caller::Gone),
    );
    assert_eq!((result, made), (Err(Caller::Gone), false));
    // The sample could not be made.
    assert_eq!(audition::convert_sample(&prepared, &mut || Err(Caller::Gone), &mut nothing, &|| Ok(())), Err(Caller::Gone));
    // The output failed: nothing after the first block.
    let mut blocks = 0;
    let result = audition::convert_sample(
        &prepared,
        &mut || Ok(sample.clone()),
        &mut |_, _| {
            blocks += 1;
            Err(Caller::Gone)
        },
        &|| Ok(()),
    );
    assert_eq!((result, blocks), (Err(Caller::Gone), 1));
    // Gone while it plays.
    let began = Instant::now();
    let result = audition::convert_sample(&prepared, &mut || Ok(sample.clone()), &mut nothing, &|| if began.elapsed() > Duration::from_millis(50) { Err(Caller::Gone) } else { Ok(()) });
    assert_eq!(result, Err(Caller::Gone));
}

#[test]
fn a_sample_longer_than_ten_seconds_is_refused() {
    clock_running();
    let voice = Voice::new("gpu");
    let prepared = prepared(&voice, Some(40));
    let (result, written) = audition(&prepared, &vec![0; MAX_SAMPLE_BYTES + 2]);
    assert_eq!(result.unwrap_err(), Code::VoiceAuditionSampleInvalid);
    assert!(written.is_empty());
    // Ten seconds are taken: the caller stops it after its first block.
    let result = audition::convert_sample(&prepared, &mut || Ok(vec![1; MAX_SAMPLE_BYTES]), &mut |_, _| Err(Caller::Gone), &|| Ok(()));
    assert_eq!(result, Err(Caller::Gone));
}

#[test]
fn a_worker_that_cannot_convert_ends_the_audition_with_what_it_said() {
    for (behaviour, code) in [("fail:vc_gpu_unavailable", "vc_gpu_unavailable"), ("block:120", "vc_ready_invalid")] {
        let voice = Voice::new(behaviour);
        let (result, written) = audition(&prepared(&voice, Some(40)), &vec![1; 4800]);
        assert_eq!(result.unwrap_err().code(), code, "{behaviour}");
        assert!(written.is_empty(), "{behaviour}");
    }
}

#[test]
fn a_worker_that_cannot_be_started_is_vc_worker_failed() {
    let voice = Voice::new("gpu");
    let missing = voice.dir.path().join("no-worker");
    assert!(WorkerPipe::start(&missing, &[], None).is_err());
    let mut prepared = prepared(&voice, Some(40));
    prepared.worker = missing;
    let mut made = false;
    let result = audition::convert_sample(
        &prepared,
        &mut || {
            made = true;
            Ok(Vec::new())
        },
        &mut |_, _| Ok(()),
        &fine,
    );
    assert_eq!((result.unwrap_err(), made), (Code::VcWorkerFailed.into(), false));
}

#[test]
fn an_audition_gives_up_on_a_worker_that_stops_answering() {
    clock_running();
    let voice = Voice::new("stall");
    let began = Instant::now();
    let (result, written) = audition(&prepared(&voice, Some(40)), &vec![1; 4800]);
    assert_eq!(result.unwrap_err(), Code::VcWorkerStalled);
    // Its two seconds for an answer, not a moment longer than it takes.
    assert!(began.elapsed() >= Duration::from_secs(2) && began.elapsed() < Duration::from_secs(10));
    assert!(written.is_empty());
}

#[cfg(unix)]
#[test]
fn end_gives_a_worker_a_brief_grace_to_exit_cleanly_on_eof() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("clean-eof");
    let script = dir.path().join("eof-worker.sh");
    common::script(
        &script,
        &format!(
            "trap 'echo term > \"{}\"; exit 143' TERM\ncat >/dev/null\necho eof > \"{}\"\n",
            marker.display(),
            marker.display(),
        ),
    );
    let mut pipe = WorkerPipe::start(&script, &[], None).unwrap();
    assert!(pipe.end(), "EOF grace lets the worker exit cleanly");
    assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "eof");
}
