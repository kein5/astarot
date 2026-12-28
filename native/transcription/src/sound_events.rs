//! Offline sound-event cues for received audio, classified by CED-Tiny (ONNX Runtime).
//!
//! Run on the received-audio listener before speech segmentation. `feed` only downmixes,
//! resamples to 16 kHz and buffers 2-second windows; inference runs on a dedicated worker thread
//! via a non-blocking bounded channel so audio delivery is never stalled (ADR-012).
//!
//! No audio samples are logged or persisted beyond the active 2-second ring buffer.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};

use ort::session::Session;
use ort::value::Tensor;

use crate::pcm::Resampler;

/// Expected sample rate of CED-Tiny (`mispeech/ced-tiny`).
pub const SAMPLE_RATE: u32 = 16_000;
/// Window length fed to CED-Tiny: 2.0 seconds at 16 kHz.
pub const WINDOW_SAMPLES: usize = (SAMPLE_RATE as usize) * 2;
/// Stride between consecutive classification windows: 1.0 second at 16 kHz.
pub const HOP_SAMPLES: usize = SAMPLE_RATE as usize;
/// Number of AudioSet classes produced by CED-Tiny (`logits` output width).
pub const NUM_CLASSES: usize = 527;
/// Windows quieter than this normalized RMS (~ -46 dBFS) skip inference.
pub const SILENCE_RMS: f32 = 0.005;

/// Cooldown in hops (seconds) before the same transient cue can appear again.
const TRANSIENT_COOLDOWN_HOPS: u32 = 3;
/// Cooldown in hops (seconds) before `[Music]` can appear again, avoiding BGM spam.
const MUSIC_COOLDOWN_HOPS: u32 = 10;
/// Short global cooldown in hops between any two cues so captions do not flicker every second.
const GLOBAL_COOLDOWN_HOPS: u32 = 2;

/// AudioSet class indices for each cue category (verified against `mispeech/ced-tiny` `config.json`).
const APPLAUSE_CLASSES: &[usize] = &[
    63, // Clapping
    67, // Applause
];
const LAUGHTER_CLASSES: &[usize] = &[
    16, // Laughter
    17, // Baby laughter
    18, // Giggle
    19, // Snicker
    20, // Belly laugh
    21, // Chuckle
];
const KNOCK_CLASSES: &[usize] = &[
    359, // Knock
];
const CHIME_CLASSES: &[usize] = &[
    200, // Bell
    201, // Church bell
    205, // Chime
    206, // Wind chime
    355, // Doorbell
    356, // Ding-dong
    483, // Ding
];
const MUSIC_CLASSES: &[usize] = &[
    137, // Music
];

/// Per-category probability thresholds on CED-Tiny post-sigmoid outputs.
///
/// Calibrated from ESC-50 + speech/BGM measurements (#386): transient classes score well below
/// 0.5 in multi-label AudioSet tagging, while `Music` needs a higher bar to avoid speech leakage.
pub const APPLAUSE_THRESHOLD: f32 = 0.12;
pub const LAUGHTER_THRESHOLD: f32 = 0.12;
pub const KNOCK_THRESHOLD: f32 = 0.20;
pub const CHIME_THRESHOLD: f32 = 0.12;
pub const MUSIC_THRESHOLD: f32 = 0.55;

/// Sound cue categories shown on captions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    Applause,
    Laughter,
    Knock,
    Chime,
    Music,
}

impl Sound {
    const ALL: [Sound; 5] = [Sound::Applause, Sound::Laughter, Sound::Knock, Sound::Chime, Sound::Music];

    const fn index(self) -> usize {
        match self {
            Sound::Applause => 0,
            Sound::Laughter => 1,
            Sound::Knock => 2,
            Sound::Chime => 3,
            Sound::Music => 4,
        }
    }

    const fn classes(self) -> &'static [usize] {
        match self {
            Sound::Applause => APPLAUSE_CLASSES,
            Sound::Laughter => LAUGHTER_CLASSES,
            Sound::Knock => KNOCK_CLASSES,
            Sound::Chime => CHIME_CLASSES,
            Sound::Music => MUSIC_CLASSES,
        }
    }

    /// Probability threshold on the maximum AudioSet class score for this cue.
    pub const fn threshold(self) -> f32 {
        match self {
            Sound::Applause => APPLAUSE_THRESHOLD,
            Sound::Laughter => LAUGHTER_THRESHOLD,
            Sound::Knock => KNOCK_THRESHOLD,
            Sound::Chime => CHIME_THRESHOLD,
            Sound::Music => MUSIC_THRESHOLD,
        }
    }

    const fn cooldown_hops(self) -> u32 {
        match self {
            Sound::Music => MUSIC_COOLDOWN_HOPS,
            Sound::Applause | Sound::Laughter | Sound::Knock | Sound::Chime => TRANSIENT_COOLDOWN_HOPS,
        }
    }

    const fn is_transient(self) -> bool {
        !matches!(self, Sound::Music)
    }
}

/// Computes the per-category maximum score from CED-Tiny's 527-class output vector.
pub fn category_scores(scores: &[f32]) -> [f32; 5] {
    let mut out = [0.0_f32; 5];
    for sound in Sound::ALL {
        let max_score = sound
            .classes()
            .iter()
            .filter_map(|&idx| scores.get(idx).copied())
            .filter(|v| v.is_finite())
            .fold(0.0_f32, f32::max);
        out[sound.index()] = max_score;
    }
    out
}

/// Selects the strongest cue above threshold from CED-Tiny's 527-class output vector.
///
/// Transient events (`Applause`, `Laughter`, `Knock`, `Chime`) take priority over ambient `Music`
/// so clapping or laughing over BGM still emits the transient cue. Among multiple transient hits,
/// the candidate with the largest relative margin (`score / threshold`) wins.
pub fn pick_sound(scores: &[f32]) -> Option<Sound> {
    if scores.len() < NUM_CLASSES {
        return None;
    }
    let grouped = category_scores(scores);
    let best_transient = Sound::ALL
        .into_iter()
        .filter(|s| s.is_transient())
        .filter_map(|s| {
            let score = grouped[s.index()];
            (score >= s.threshold()).then_some((s, score / s.threshold()))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s);
    if best_transient.is_some() {
        return best_transient;
    }
    let music = grouped[Sound::Music.index()];
    (music >= Sound::Music.threshold()).then_some(Sound::Music)
}

/// Loads and runs the bundled CED-Tiny ONNX model on CPU (1 intra-op thread).
pub struct CedTinyClassifier {
    session: Session,
}

impl CedTinyClassifier {
    /// Opens `model_path` using the process's shared ONNX Runtime environment.
    pub fn load(model_path: &Path) -> Result<Self, String> {
        if !model_path.is_file() {
            return Err(format!("CED-Tiny model not found: {}", model_path.display()));
        }
        let env = astarot_onnx_runtime::environment().map_err(|e| e.to_string())?;
        let mut builder = Session::builder(env)
            .map_err(|e| e.to_string())?
            .with_log_level(ort::logging::LogLevel::Fatal)
            .map_err(|e| e.to_string())?
            .with_intra_threads(1)
            .map_err(|e| e.to_string())?
            .with_inter_threads(1)
            .map_err(|e| e.to_string())?
            .with_execution_providers([ort::ep::CPU::default().build().error_on_failure()])
            .map_err(|e| e.to_string())?;
        let session = builder.commit_from_file(model_path).map_err(|e| e.to_string())?;
        Ok(Self { session })
    }

    /// Runs CED-Tiny on a mono 16 kHz float32 waveform (`[-1.0, 1.0]`) and returns 527 class scores.
    pub fn scores(&mut self, waveform_16k: &[f32]) -> Result<Vec<f32>, String> {
        if waveform_16k.is_empty() {
            return Ok(vec![0.0; NUM_CLASSES]);
        }
        let tensor = Tensor::from_array(([1_usize, waveform_16k.len()], waveform_16k.to_vec()))
            .map_err(|e| e.to_string())?;
        let outputs = self.session.run(ort::inputs!["waveform" => tensor]).map_err(|e| e.to_string())?;
        let (_, slice) = outputs["logits"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        Ok(slice.to_vec())
    }

    /// Classifies a mono 16 kHz float32 waveform into a single cue, if any exceeds threshold.
    pub fn classify(&mut self, waveform_16k: &[f32]) -> Result<Option<Sound>, String> {
        Ok(pick_sound(&self.scores(waveform_16k)?))
    }
}

/// Custom window classifier hook used by tests without a model file on disk.
pub type WindowClassifier = Arc<dyn Fn(&[f32]) -> Option<Sound> + Send + Sync>;

#[derive(Clone)]
enum Backend {
    CedTiny(PathBuf),
    Sync(WindowClassifier),
    #[cfg(test)]
    Async(WindowClassifier),
}

/// Validity of a sound window from audio capture through caption delivery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Epoch {
    pub publication: u64,
    pub switch: u64,
    pub delivery: u64,
}

/// Configuration handed to audio listeners for sound-event detection.
#[derive(Clone)]
pub struct Observer {
    pub enabled: Arc<dyn Fn() -> bool + Send + Sync>,
    pub epoch: Arc<dyn Fn() -> Epoch + Send + Sync>,
    pub show: Arc<dyn Fn(Sound, Epoch) + Send + Sync>,
    backend: Backend,
}

impl Observer {
    /// Creates an observer backed by the bundled CED-Tiny ONNX model at `model_path`.
    pub fn with_model(
        enabled: Arc<dyn Fn() -> bool + Send + Sync>,
        epoch: Arc<dyn Fn() -> Epoch + Send + Sync>,
        show: Arc<dyn Fn(Sound, Epoch) + Send + Sync>,
        model_path: PathBuf,
    ) -> Self {
        Self { enabled, epoch, show, backend: Backend::CedTiny(model_path) }
    }

    /// Creates an observer backed by a synchronous in-memory classifier (for deterministic tests).
    pub fn with_classifier(
        enabled: Arc<dyn Fn() -> bool + Send + Sync>,
        show: Arc<dyn Fn(Sound) + Send + Sync>,
        classifier: WindowClassifier,
    ) -> Self {
        Self { enabled, epoch: Arc::new(Epoch::default), show: Arc::new(move |sound, _| show(sound)), backend: Backend::Sync(classifier) }
    }

    #[cfg(test)]
    fn with_async_classifier(
        enabled: Arc<dyn Fn() -> bool + Send + Sync>,
        show: Arc<dyn Fn(Sound) + Send + Sync>,
        classifier: WindowClassifier,
    ) -> Self {
        Self { enabled, epoch: Arc::new(Epoch::default), show: Arc::new(move |sound, _| show(sound)), backend: Backend::Async(classifier) }
    }
}

#[derive(Default)]
struct Cooldowns {
    global: u32,
    per_sound: [u32; 5],
}

impl Cooldowns {
    fn advance(&mut self, hops: u32) {
        self.global = self.global.saturating_sub(hops);
        for value in &mut self.per_sound {
            *value = value.saturating_sub(hops);
        }
    }

    fn admit(&mut self, sound: Sound) -> bool {
        if self.global > 0 || self.per_sound[sound.index()] > 0 {
            return false;
        }
        self.global = GLOBAL_COOLDOWN_HOPS;
        self.per_sound[sound.index()] = sound.cooldown_hops();
        true
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

struct Job {
    epoch: Epoch,
    hop: u64,
    generation: u64,
    window: Vec<f32>,
}

struct Worker {
    tx: Option<SyncSender<Job>>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    fn spawn(backend: Backend, observer: Observer, generation: Arc<AtomicU64>) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Job>(1);
        let handle = thread::Builder::new()
            .name("astarot-sound-events".to_string())
            .spawn(move || {
                let mut ced: Option<CedTinyClassifier> = None;
                let mut load_failed = false;
                let mut cooldowns = Cooldowns::default();
                let mut last_hop = 0;
                let mut last_generation = generation.load(Ordering::SeqCst);
                while let Ok(job) = rx.recv() {
                    if job.generation != last_generation {
                        cooldowns.reset();
                        last_hop = 0;
                        last_generation = job.generation;
                    }
                    if generation.load(Ordering::SeqCst) != job.generation
                        || (observer.epoch)() != job.epoch || !(observer.enabled)() {
                        continue;
                    }
                    // Audio time includes silent hops and windows skipped by the bounded queue.
                    cooldowns.advance(u32::try_from(job.hop.saturating_sub(last_hop)).unwrap_or(u32::MAX));
                    last_hop = job.hop;
                    let detected = match &backend {
                        Backend::CedTiny(path) => {
                            if load_failed {
                                continue;
                            }
                            if ced.is_none() {
                                match CedTinyClassifier::load(path) {
                                    Ok(model) => ced = Some(model),
                                    Err(_) => {
                                        load_failed = true;
                                        continue;
                                    }
                                }
                            }
                            ced.as_mut().and_then(|model| model.classify(&job.window).ok()).flatten()
                        }
                        Backend::Sync(classifier) => classifier(&job.window),
                        #[cfg(test)]
                        Backend::Async(classifier) => classifier(&job.window),
                    };
                    if generation.load(Ordering::SeqCst) != job.generation
                        || (observer.epoch)() != job.epoch || !(observer.enabled)() {
                        continue;
                    }
                    if let Some(sound) = detected && cooldowns.admit(sound) {
                        (observer.show)(sound, job.epoch);
                    }
                }
            })
            .ok();
        Self { tx: handle.as_ref().map(|_| tx), handle }
    }

    fn offer(&self, job: Job) {
        if let Some(tx) = &self.tx {
            match tx.try_send(job) {
                Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Streaming sound-event detector attached to a received-audio listener.
pub(crate) struct Detector {
    rate: u32,
    resampler: Option<Resampler>,
    ring: VecDeque<f32>,
    since_hop: usize,
    epoch: Epoch,
    hop: u64,
    sync_cooldowns: Cooldowns,
    generation: Arc<AtomicU64>,
    worker: Option<Worker>,
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            rate: 0,
            resampler: None,
            ring: VecDeque::with_capacity(WINDOW_SAMPLES),
            since_hop: 0,
            epoch: Epoch::default(),
            hop: 0,
            sync_cooldowns: Cooldowns::default(),
            generation: Arc::new(AtomicU64::new(0)),
            worker: None,
        }
    }
}

impl Drop for Detector {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.worker.take();
    }
}

impl Detector {
    /// Drops buffered audio and invalidates any in-flight classification window.
    pub(crate) fn reset(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.rate = 0;
        self.resampler = None;
        self.ring.clear();
        self.since_hop = 0;
        self.hop = 0;
        self.sync_cooldowns.reset();
    }

    #[cfg(test)]
    fn feed(&mut self, observer: &Observer, samples: &[i16], rate: u32, channels: usize) {
        self.feed_in(observer, (observer.epoch)(), samples, rate, channels);
    }

    pub(crate) fn feed_in(&mut self, observer: &Observer, epoch: Epoch, samples: &[i16], rate: u32, channels: usize) {
        if epoch != (observer.epoch)() || !(observer.enabled)() || rate < 8000 || channels == 0 {
            self.reset();
            return;
        }
        if self.rate != rate || self.epoch != epoch {
            self.reset();
            self.epoch = epoch;
            self.rate = rate;
            self.resampler = Some(Resampler::new(rate, SAMPLE_RATE));
        }

        let mono: Vec<f32> = samples
            .chunks_exact(channels)
            .map(|frame| {
                let sum: f32 = frame.iter().map(|&s| f32::from(s) / 32768.0).sum();
                sum / (channels as f32)
            })
            .collect();
        let resampled = match self.resampler.as_mut() {
            Some(r) => r.process(&mono),
            None => mono,
        };

        for sample in resampled {
            if self.ring.len() == WINDOW_SAMPLES {
                self.ring.pop_front();
            }
            self.ring.push_back(sample);
            self.since_hop += 1;
            if self.ring.len() == WINDOW_SAMPLES && self.since_hop >= HOP_SAMPLES {
                self.since_hop = 0;
                self.dispatch(observer);
            }
        }
    }

    fn dispatch(&mut self, observer: &Observer) {
        self.hop += 1;
        let window: Vec<f32> = self.ring.iter().copied().collect();
        if rms(&window) < SILENCE_RMS {
            self.sync_cooldowns.advance(1);
            return;
        }
        match &observer.backend {
            Backend::Sync(classifier) => {
                self.sync_cooldowns.advance(1);
                if let Some(sound) = classifier(&window) && self.sync_cooldowns.admit(sound) {
                    (observer.show)(sound, self.epoch);
                }
            }
            Backend::CedTiny(_) => {
                let gen_id = self.generation.load(Ordering::SeqCst);
                let worker = self.worker.get_or_insert_with(|| {
                    Worker::spawn(observer.backend.clone(), observer.clone(), Arc::clone(&self.generation))
                });
                worker.offer(Job { generation: gen_id, epoch: self.epoch, hop: self.hop, window });
            }
            #[cfg(test)]
            Backend::Async(_) => {
                let gen_id = self.generation.load(Ordering::SeqCst);
                let worker = self.worker.get_or_insert_with(|| {
                    Worker::spawn(observer.backend.clone(), observer.clone(), Arc::clone(&self.generation))
                });
                worker.offer(Job { generation: gen_id, epoch: self.epoch, hop: self.hop, window });
            }
        }
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let energy: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (energy / samples.len() as f64).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Barrier, Mutex};

    fn loud_pcm(rate: u32, channels: usize, seconds: usize) -> Vec<i16> {
        (0..rate as usize * seconds)
            .flat_map(|i| {
                let x = (8000.0 * (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(rate)).sin()) as i16;
                std::iter::repeat_n(x, channels)
            })
            .collect()
    }

    #[test]
    fn pick_sound_applies_thresholds_and_prefers_transient_over_music() {
        let mut scores = vec![0.0_f32; NUM_CLASSES];
        assert_eq!(pick_sound(&scores), None);

        // Music alone above threshold emits Music.
        scores[137] = 0.65;
        assert_eq!(pick_sound(&scores), Some(Sound::Music));

        // Applause over Music prefers Applause.
        scores[63] = 0.25;
        assert_eq!(pick_sound(&scores), Some(Sound::Applause));

        // Laughter with higher relative margin beats Applause.
        scores[16] = 0.48;
        assert_eq!(pick_sound(&scores), Some(Sound::Laughter));

        // Knock and Chime each map from their AudioSet classes.
        let mut knock = vec![0.0_f32; NUM_CLASSES];
        knock[359] = 0.30;
        assert_eq!(pick_sound(&knock), Some(Sound::Knock));

        let mut chime = vec![0.0_f32; NUM_CLASSES];
        chime[355] = 0.20;
        assert_eq!(pick_sound(&chime), Some(Sound::Chime));

        // Truncated or NaN vectors never emit.
        assert_eq!(pick_sound(&[1.0; 10]), None);
        let mut nan = vec![0.0_f32; NUM_CLASSES];
        nan[67] = f32::NAN;
        assert_eq!(pick_sound(&nan), None);
    }

    #[test]
    fn detector_resamples_gates_silence_and_applies_cooldowns() {
        let seen_lengths = Arc::new(Mutex::new(Vec::new()));
        let lengths = Arc::clone(&seen_lengths);
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let out = Arc::clone(&emitted);

        let observer = Observer::with_classifier(
            Arc::new(|| true),
            Arc::new(move |s| out.lock().unwrap().push(s)),
            Arc::new(move |w| {
                lengths.lock().unwrap().push(w.len());
                Some(Sound::Applause)
            }),
        );
        let mut detector = Detector::default();

        // 3 seconds of silence at 48 kHz stereo: silence gate skips the classifier.
        detector.feed(&observer, &vec![0_i16; 48000 * 2 * 3], 48000, 2);
        assert!(seen_lengths.lock().unwrap().is_empty());
        assert!(emitted.lock().unwrap().is_empty());

        // 6 seconds of loud audio at 48 kHz stereo -> resampled to 16 kHz, 2s window, 1s hop.
        let loud = loud_pcm(48000, 2, 6);
        for chunk in loud.chunks(960 * 2) {
            detector.feed(&observer, chunk, 48000, 2);
        }
        assert!(seen_lengths.lock().unwrap().iter().all(|&n| n == WINDOW_SAMPLES));
        // Cooldown (3 hops) suppresses back-to-back repeats within 3 seconds.
        assert_eq!(emitted.lock().unwrap().len(), 2, "expected 2 cues over 6s with 3s cooldown");
    }

    #[test]
    fn music_cooldown_is_longer_than_transient_cooldown() {
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let out = Arc::clone(&emitted);
        let observer = Observer::with_classifier(
            Arc::new(|| true),
            Arc::new(move |s| out.lock().unwrap().push(s)),
            Arc::new(|_| Some(Sound::Music)),
        );
        let mut detector = Detector::default();
        // 8 seconds at 16 kHz mono produces 7 windows (at t=2..8s): Music fires only once (10s cooldown).
        detector.feed(&observer, &loud_pcm(16000, 1, 8), 16000, 1);
        assert_eq!(*emitted.lock().unwrap(), [Sound::Music]);
    }

    #[test]
    fn worker_counts_silent_hops_without_classifying_them() {
        let (tx, rx) = mpsc::channel();
        let observer = Observer::with_async_classifier(
            Arc::new(|| true),
            Arc::new(move |s| tx.send(s).unwrap()),
            Arc::new(|_| Some(Sound::Music)),
        );
        let mut detector = Detector::default();
        detector.ring = vec![0.5; WINDOW_SAMPLES].into();
        detector.dispatch(&observer);
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), Sound::Music);
        detector.ring.make_contiguous().fill(0.0);
        for _ in 1..MUSIC_COOLDOWN_HOPS {
            detector.dispatch(&observer);
        }
        detector.ring.make_contiguous().fill(0.5);
        detector.dispatch(&observer);
        drop(detector.worker.take());
        assert_eq!(rx.try_recv(), Ok(Sound::Music));
    }

    #[test]
    fn worker_rejects_a_window_after_a_switch_cycle_between_chunks() {
        let switch = Arc::new(AtomicU64::new(0));
        let read = switch.clone();
        let (tx, rx) = mpsc::channel();
        let mut observer = Observer::with_async_classifier(
            Arc::new(|| true),
            Arc::new(move |s| tx.send(s).unwrap()),
            Arc::new(move |_| {
                // Switch off and back on before classification returns, without feeding PCM.
                switch.fetch_add(2, Ordering::SeqCst);
                Some(Sound::Knock)
            }),
        );
        observer.epoch = Arc::new(move || Epoch { switch: read.load(Ordering::SeqCst), ..Epoch::default() });
        let mut detector = Detector::default();
        detector.feed(&observer, &loud_pcm(16000, 1, 2), 16000, 1);
        drop(detector.worker.take());
        assert_eq!((observer.epoch)().switch, 2);
        assert!(rx.try_recv().is_err());
        detector.feed(&observer, &loud_pcm(16000, 1, 1), 16000, 1);
        assert!(detector.ring.len() < WINDOW_SAMPLES);
    }

    #[test]
    fn async_worker_drops_in_flight_result_after_reset_or_disable() {
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let entered_w = Arc::clone(&entered);
        let release_w = Arc::clone(&release);
        let enabled = Arc::new(AtomicBool::new(true));
        let enabled_c = Arc::clone(&enabled);
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let out = Arc::clone(&emitted);

        let observer = Observer::with_async_classifier(
            Arc::new(move || enabled_c.load(Ordering::SeqCst)),
            Arc::new(move |s| out.lock().unwrap().push(s)),
            Arc::new(move |_| {
                entered_w.wait();
                release_w.wait();
                Some(Sound::Laughter)
            }),
        );
        let mut detector = Detector::default();
        detector.feed(&observer, &loud_pcm(16000, 1, 2), 16000, 1);
        entered.wait();
        // Revoke while inference is in flight.
        enabled.store(false, Ordering::SeqCst);
        detector.reset();
        release.wait();
        drop(detector);
        assert!(emitted.lock().unwrap().is_empty(), "revoked inference must not emit");
    }

    #[test]
    fn missing_model_never_panics_and_emits_nothing() {
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let out = Arc::clone(&emitted);
        let observer = Observer::with_model(
            Arc::new(|| true),
            Arc::new(Epoch::default),
            Arc::new(move |s, _| out.lock().unwrap().push(s)),
            PathBuf::from("/nonexistent/ced-tiny/model.onnx"),
        );
        let mut detector = Detector::default();
        detector.feed(&observer, &loud_pcm(16000, 1, 3), 16000, 1);
        drop(detector);
        assert!(emitted.lock().unwrap().is_empty());
    }
}
