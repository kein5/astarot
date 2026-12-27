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

impl Core {
    pub(crate) fn stop_microphone_plugins(&self) {
        self.plugins.lock_state().media.retain(|_, r| {
            !matches!(
                r.kind.as_str(),
                "audio.mic" | "audio.recognize" | "audio.convert"
            )
        });
    }
    pub(crate) fn filter_microphone(
        self: &Arc<Self>,
        pcm: &mut [u8],
        captured: std::time::Instant,
    ) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> {
        if let Some(asr) = self.media_session("audio.recognize")
            && captured >= asr.started
            && pcm.len() == BLOCK
            && asr.active()
            && self.voice().is_some_and(|v| !v.muted())
            && let Some(queue) = asr.recognition.get()
            && queue.try_send((captured, pcm.to_vec())).is_err()
        {
            asr.stop();
        }
        let Some(session) = self
            .media_session("audio.mic")
            .or_else(|| self.media_session("audio.convert"))
        else {
            if self.media_armed("audio.mic") || self.media_armed("audio.convert") {
                pcm.fill(0);
                return Some(Arc::new(|| false));
            }
            return None;
        };
        let weak = Arc::downgrade(self);
        let valid: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new({
            let session = session.clone();
            move || {
                session.active()
                    && weak
                        .upgrade()
                        .is_some_and(|c| c.voice().is_some_and(|v| !v.muted()))
            }
        });
        if captured < session.started || !valid() || pcm.len() != BLOCK {
            pcm.fill(0);
            return Some(Arc::new(|| false));
        }
        match session.effect_block(pcm.to_vec()) {
            Ok(reply) if valid() => pcm.copy_from_slice(&reply),
            _ => pcm.fill(0),
        }
        Some(valid)
    }
}
