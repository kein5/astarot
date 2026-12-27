//! Collect exactly ten seconds on the selected microphone, entirely in memory.
use super::*;
use astarot_transcription::{capture::Target, pcm};
use std::sync::atomic::{AtomicBool, AtomicU32};

const SECONDS: usize = 10;

#[derive(Default)]
struct Clip {
    format: Option<(u32, u16)>,
    mono: Vec<i16>,
}

impl Clip {
    fn append(&mut self, samples: &[i16], rate: u32, channels: u16, progress: &AtomicU32) -> Result<bool, ()> {
        if !(8000..=384000).contains(&rate)
            || channels == 0
            || !samples.len().is_multiple_of(channels as usize)
            || *self.format.get_or_insert((rate, channels)) != (rate, channels)
        {
            return Err(());
        }
        let remaining = SECONDS * rate as usize - self.mono.len();
        let length = samples.len().min(remaining.saturating_mul(channels as usize));
        self.mono.extend(pcm::to_mono(&samples[..length], channels as usize));
        progress.store((self.mono.len() / rate as usize) as u32, Ordering::Release);
        Ok(self.mono.len() == SECONDS * rate as usize)
    }

    fn finish(self) -> Option<Vec<i16>> {
        let (rate, _) = self.format?;
        if self.mono.len() != SECONDS * rate as usize || pcm::rms(&self.mono) == 0 {
            return None;
        }
        Some(pcm::ratecv(&self.mono, rate, RATE))
    }
}

fn record(
    platform: &dyn CapturePlatform,
    target: Target,
    progress: Arc<AtomicU32>,
    current: &dyn Fn() -> bool,
) -> Option<Vec<i16>> {
    if !current() {
        return None;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let failed = tx.clone();
    let mut clip = Clip::default();
    let mut capture = platform
        .open(
            Source::Mic,
            &target,
            Duration::from_secs(5),
            Box::new(move |samples, rate, channels, _| {
                let result = match clip.append(samples, rate, channels, &progress) {
                    Ok(false) => return true,
                    Ok(true) => Some(std::mem::take(&mut clip)),
                    Err(()) => None,
                };
                let _ = tx.try_send(result);
                false
            }),
            Box::new(move |_| {
                let _ = failed.try_send(None);
            }),
        )
        .ok()?;
    let until = Instant::now() + Duration::from_secs(15);
    let mut result = None;
    while current() && Instant::now() < until {
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(clip) => {
                result = clip;
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        }
    }
    capture.request_stop();
    if !capture.stop() || !current() {
        return None;
    }
    result?.finish()
}

/// A single registration. Cancellation and the final rename share one decision.
#[derive(Default)]
pub struct VoiceEnrollment {
    pub(super) cancelled: AtomicBool,
    committed: Mutex<bool>,
}

impl VoiceEnrollment {
    pub fn cancel(&self) {
        let committed = self.committed.lock().unwrap();
        if !*committed {
            self.cancelled.store(true, Ordering::Release);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(super) fn commit(&self, save: impl FnOnce() -> bool) -> bool {
        let mut committed = self.committed.lock().unwrap();
        if *committed || self.is_cancelled() {
            return false;
        }
        *committed = save();
        *committed
    }
}

impl Core {
    pub fn start_voice_enrollment(
        self: &Arc<Self>,
        enrollment: Arc<VoiceEnrollment>,
        progress: Arc<AtomicU32>,
    ) -> Option<thread::JoinHandle<bool>> {
        let epoch = self.delivery_epoch();
        let guard = self.transcription().publication_guard(Source::Mic);
        let core = self.clone();
        thread::Builder::new()
            .spawn(move || {
                let current = || {
                    !enrollment.is_cancelled()
                        && guard()
                        && core.delivery_epoch() == epoch
                        && !core.shutdown_requested()
                        && !core.mic_held_back()
                        && core.own_voice_on()
                        && core.recognition_stopped()
                };
                let Ok(_edit) = core.realtime().voice_edit.try_lock() else {
                    return false;
                };
                if !current() || core.has_own_voice_data() {
                    return false;
                }
                let Some(tools) = core.voice_tools(&core.asr_selection(Source::Mic).model) else {
                    return false;
                };
                let Ok(lease) = core.microphone.claim_for_talk() else {
                    return false;
                };
                let platform = (core.services().transcription.capture)(core.config().environment());
                let settings = core.config().read(SETTINGS_KEY);
                let Ok(endpoint) = core.capture_endpoint(&settings.mic, Source::Mic, platform.as_ref()) else {
                    return false;
                };
                if core.carries_own_voice(&endpoint.name) {
                    return false;
                }
                let Some(audio) = record(platform.as_ref(), Target::Endpoint(endpoint), progress, &current) else {
                    return false;
                };
                drop(lease);
                current() && core.save_enrollment(tools, &audio, &enrollment, &current)
            })
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_and_commit_are_mutually_exclusive() {
        let cancelled = VoiceEnrollment::default();
        cancelled.cancel();
        assert!(!cancelled.commit(|| panic!("must not rename")));
        let saved = VoiceEnrollment::default();
        assert!(saved.commit(|| true));
        saved.cancel();
        assert!(!saved.is_cancelled());
        assert!(!saved.commit(|| panic!("must not save twice")));
    }

    #[test]
    fn trim_last_stereo_chunk_and_convert_once() {
        let mut clip = Clip::default();
        let progress = AtomicU32::default();
        assert_eq!(clip.append(&vec![100; 9 * 32000], 16000, 2, &progress), Ok(false));
        assert_eq!(progress.load(Ordering::Acquire), 9);
        assert_eq!(clip.append(&vec![100; 33000], 16000, 2, &progress), Ok(true));
        assert_eq!(progress.load(Ordering::Acquire), 10);
        assert_eq!(clip.mono.len(), 160000);
        // Linear interpolation stops at the last input sample.
        assert_eq!(clip.finish().unwrap().len(), 1 + 159999 * RATE as usize / 16000);
    }

    #[test]
    fn reject_silence_short_and_changed_format() {
        let mut clip = Clip::default();
        let progress = AtomicU32::default();
        assert_eq!(clip.append(&[1; 256], 16000, 1, &progress), Ok(false));
        assert!(clip.append(&[1; 256], 48000, 1, &progress).is_err());
        assert!(clip.finish().is_none());
        let mut clip = Clip::default();
        assert_eq!(clip.append(&vec![0; 80000], 8000, 1, &progress), Ok(true));
        assert!(clip.finish().is_none());
    }

    #[test]
    fn cancelled_capture_releases_the_microphone_and_discards_partial_audio() {
        let fake = astarot_test_fakes::transcription_capture::FakeCapture::default();
        let target = Target::Endpoint(fake.add_endpoint(Source::Mic, "alsa.mic", "USB"));
        let progress = Arc::new(AtomicU32::new(u32::MAX));
        assert!(record(&fake, target.clone(), progress.clone(), &|| false).is_none());
        assert!(fake.opened().is_empty());
        assert!(
            record(&fake, target, progress.clone(), &|| progress.load(Ordering::Acquire)
                == u32::MAX)
            .is_none()
        );
        assert_eq!(progress.load(Ordering::Acquire), 0);
        assert_eq!(fake.running(Source::Mic), 0);
    }
}
