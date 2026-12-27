use super::{Core, Fault, Session, pcm};
use astarot_transcription::pcm as samples;
use astarot_tts::{AudioFrame, Code, SpeechError, playback::Frames};
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
    time::Duration,
};

pub(super) const BLOCK: usize = 1920;
impl Session {
    pub(super) fn effect_block(&self, block: Vec<u8>) -> Result<Vec<u8>, Fault> {
        match self.exchange(Duration::from_millis(20), move |tx, rx| {
            pcm().write(tx, &block)?;
            pcm().read(rx)
        }) {
            Err(Fault::Timeout) => Ok(vec![0; BLOCK]),
            other => other,
        }
    }
    pub(crate) fn speech_frames(self: Arc<Self>, mut input: Frames, core: Weak<Core>) -> Frames {
        let mut queue = VecDeque::new();
        let mut ended = false;
        let mut failed = false;
        Box::new(std::iter::from_fn(move || {
            if failed {
                return None;
            }
            while !ended && queue.len() < BLOCK {
                match input.next() {
                    Some(Ok(frame)) => {
                        let mono = samples::to_mono(
                            &samples::samples(frame.pcm()),
                            usize::from(frame.channels()),
                        );
                        queue.extend(samples::bytes(&samples::ratecv(
                            &mono,
                            frame.sample_rate(),
                            48000,
                        )));
                    }
                    Some(Err(e)) => {
                        failed = true;
                        return Some(Err(e));
                    }
                    None => ended = true,
                }
            }
            if queue.is_empty() {
                return None;
            }
            let size = queue.len().min(BLOCK);
            let mut block: Vec<_> = queue.drain(..size).collect();
            block.resize(BLOCK, 0);
            if core.upgrade().is_none_or(|c| {
                c.speaks_into_virtual_mic() != self.virtual_mic
                    || c.voice().is_none_or(|v| v.muted())
            }) {
                self.stop();
            }
            let Ok(mut reply) = self.effect_block(block) else {
                failed = true;
                return Some(Err(SpeechError::new(Code::AudioOutputError)));
            };
            reply.truncate(size);
            Some(AudioFrame::mono(reply, 48000).map_err(|_| SpeechError::new(Code::ExpectedPcm)))
        }))
    }
}
