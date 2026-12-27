//! A short sample converted by an RVC worker of its own, for the voice audition of the RVC
//! catalog (#415), and a saved phrase's speech converted the same way before it is kept as the
//! phrase's audio (#1746, [`convert_within`]).
//!
//! The worker is started first, since loading its networks takes seconds; the sample is made
//! meanwhile. Once the worker is ready, the sample goes to it in blocks at the pace it plays, as
//! a microphone's would, and each checked answer goes to the caller's output. A silent tail lets
//! the worker's own delay play out. Nothing is kept, and the worker ends with the audition. No
//! microphone, managed route or output device is touched here: the caller writes the answers.

use std::thread;
use std::time::Duration;

use serde_json::json;
use astarot_audio_routing::sync::monotonic_ns;

use astarot_error_codes::DiagnosticCause;

use crate::code::Code;
use crate::error::Error;
use crate::process::PreparedRvc;
use crate::protocol as p;
use crate::worker::{WorkerPipe, END_CHECK_LIMIT};

/// How long the worker may take to load its networks (and, on its first start with a model and
/// GPU, to time the GPU for its block, #531), as on the device route.
pub const READY_TIMEOUT: Duration = Duration::from_secs(astarot_audio_routing::windows_route::READY_TIMEOUT_S);
/// How long one block's answer may take. A block plays later than on the live route, so a slower
/// PC is heard converting rather than refused.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_AGE_NS: i64 = 2_000_000_000;
/// The longest sample: 10 seconds of 48 kHz mono s16le.
pub const MAX_SAMPLE_BYTES: usize = 10 * p::RATE as usize * 2;
/// The longest saved phrase's speech (#1746): 30 seconds of 48 kHz mono s16le, as long as a
/// phrase's audio may be.
pub const MAX_SPEECH_BYTES: usize = 30 * p::RATE as usize * 2;

/// Converts `sample` (48 kHz mono s16le, made by `make_sample` while the worker loads) and hands
/// each answer to `write` with its state (`converted` or `vad_silence`, which is silence).
/// `check` is asked often and ends the audition with its error. The callers' failures are their
/// own and come back as they are; the worker's and the pipe's are made into the caller's `E`.
/// The worker has ended when this returns.
pub fn convert_sample<E: From<Error>>(
    prepared: &PreparedRvc,
    make_sample: &mut dyn FnMut() -> Result<Vec<u8>, E>,
    write: &mut dyn FnMut(&[u8], &'static str) -> Result<(), E>,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<(), E> {
    convert_within(prepared, MAX_SAMPLE_BYTES, make_sample, write, check)
}

/// [`convert_sample`] of a sample of at most `limit` bytes.
pub fn convert_within<E: From<Error>>(
    prepared: &PreparedRvc,
    limit: usize,
    make_sample: &mut dyn FnMut() -> Result<Vec<u8>, E>,
    write: &mut dyn FnMut(&[u8], &'static str) -> Result<(), E>,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<(), E> {
    check()?;
    let mut worker = match WorkerPipe::start(&prepared.worker, &prepared.args, None) {
        Ok(worker) => worker,
        Err(error) => {
            let failed = Error::caused(Code::VcWorkerFailed, DiagnosticCause::io("voice_conversion.audition", "spawn_failed", &error));
            crate::error::log_cause(&failed);
            return Err(failed.into());
        }
    };
    let result = converse(&worker, prepared, limit, make_sample, write, check);
    let ended = if result.is_ok() { worker.end_within(END_CHECK_LIMIT) } else { worker.end() };
    match result {
        Ok(()) if !ended => {
            let failed = Error::caused(
                Code::VcCleanupFailed,
                DiagnosticCause::new("voice_conversion.audition", "worker_not_gone_by_limit"),
            );
            crate::error::log_cause(&failed);
            Err(failed.into())
        }
        other => other,
    }
}

fn converse<E: From<Error>>(
    worker: &WorkerPipe,
    prepared: &PreparedRvc,
    limit: usize,
    make_sample: &mut dyn FnMut() -> Result<Vec<u8>, E>,
    write: &mut dyn FnMut(&[u8], &'static str) -> Result<(), E>,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<(), E> {
    let mut sample = make_sample()?;
    if sample.len() > limit {
        return Err(Error::new(Code::VoiceAuditionSampleInvalid).into());
    }
    check()?;
    let mut checked = || check();
    let (info, pcm) = worker.read(READY_TIMEOUT, &mut checked)?;
    let block = prepared.block.or_else(|| p::ready_block(&info)).unwrap_or_default();
    let (_, latency) = p::require_ready(&info, &pcm, &prepared.session, block)?;
    with_tail(&mut sample, latency, block);
    let begun = monotonic_ns() as i64;
    let mut previous = 0;
    for (sequence, chunk) in sample.chunks(block.pcm_bytes()).enumerate() {
        // Handed over once it would have been captured, as the live route's blocks are.
        let due = begun + (sequence as i64 + 1) * block.ns();
        loop {
            check()?;
            let left = due - monotonic_ns() as i64;
            if left <= 0 {
                break;
            }
            thread::sleep(Duration::from_nanos(left.min(5_000_000) as u64));
        }
        let start = (monotonic_ns() as i64 - block.ns()).max(previous + 1);
        previous = start;
        let mut info = p::input_info(&prepared.session, sequence as u64, start, block)?;
        worker.send(p::encode_packet(&info, chunk)?)?;
        let (answer, converted) = worker.read(ANSWER_TIMEOUT, &mut checked)?;
        info.insert("pcm_bytes".into(), json!(block.pcm_bytes()));
        let state = p::require_output(&answer, &converted, &info, chunk, monotonic_ns() as i64, MAX_AGE_NS, block)?;
        check()?;
        write(&converted, state)?;
    }
    Ok(())
}

/// Silence after the sample for the worker's delay and one block more, then whole blocks. An odd
/// byte at the end, half a sample, is dropped.
fn with_tail(sample: &mut Vec<u8>, latency_ms: i64, block: p::Block) {
    sample.truncate(sample.len() & !1);
    let frames = sample.len() / 2 + usize::try_from(latency_ms.clamp(0, p::MAX_LATENCY_MS)).unwrap_or(0) * (p::RATE as usize / 1000) + block.frames();
    let blocks = frames.div_ceil(block.frames());
    sample.resize(blocks * block.pcm_bytes(), 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_ends_in_whole_blocks_after_the_workers_delay() {
        let block = p::Block::from_ms(80).unwrap();
        // 100 ms of sound, 52 ms of delay and a block: 232 ms, so three blocks.
        let mut sample = vec![1u8; 4800 * 2];
        with_tail(&mut sample, 52, block);
        assert_eq!(sample.len(), 3 * block.pcm_bytes());
        assert!(sample[4800 * 2..].iter().all(|&b| b == 0), "the tail is silence");
        // Half a sample at the end is dropped, not joined to the silence.
        let mut odd = vec![1u8; 3];
        with_tail(&mut odd, 0, block);
        assert_eq!((odd.len(), odd[2]), (2 * block.pcm_bytes(), 0));
    }
}
