//! Offline cues for received audio. Run on the listener, before speech segmentation.
//! No samples survive a 10 ms window. Thresholds are provisional, not confidence scores.

use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Applause,
    Knock,
    Chime,
}

#[derive(Clone)]
pub struct Observer {
    pub enabled: Arc<dyn Fn() -> bool + Send + Sync>,
    pub show: Arc<dyn Fn(Sound) + Send + Sync>,
}

#[derive(Default)]
pub(crate) struct Detector {
    rate: u32,
    count: u32,
    power: f64,
    crossings: u32,
    positive: bool,
    burst: u32,
    peak: u32,
    gap: u32,
    strikes: u32,
    noisy: bool,
    tone: u32,
    stable: u32,
    cooldown: u32,
}

impl Detector {
    pub(crate) fn feed(&mut self, observer: &Observer, samples: &[i16], rate: u32, channels: usize) {
        if !(observer.enabled)() || rate < 8000 || channels == 0 {
            *self = Self::default();
            return;
        }
        if self.rate != rate {
            *self = Self { rate, ..Default::default() };
        }
        for frame in samples.chunks_exact(channels) {
            let x = frame.iter().map(|&x| f64::from(x)).sum::<f64>() / channels as f64;
            self.power += x * x;
            self.crossings += u32::from((x > 0.) != self.positive);
            self.positive = x > 0.;
            self.count += 1;
            if self.count >= rate / 100 {
                let loud = self.power >= 600.0_f64.powi(2) * f64::from(self.count);
                let crossings = self.crossings;
                self.count = 0;
                self.power = 0.;
                self.crossings = 0;
                if let Some(sound) = self.window(loud, crossings) {
                    (observer.show)(sound);
                    *self = Self { rate, cooldown: 300, ..Default::default() };
                }
            }
        }
    }

    fn window(&mut self, loud: bool, crossings: u32) -> Option<Sound> {
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return None;
        }
        if loud {
            if self.burst == 0 && !(5..=45).contains(&self.gap) {
                self.strikes = 0;
            }
            self.gap = 0;
            self.burst = self.burst.saturating_add(1);
            self.peak = self.peak.max(crossings);
            // A steady ringing pitch around 600–2000 Hz for at least 300 ms.
            if !(12..=40).contains(&crossings) || self.tone.abs_diff(crossings) > 1 {
                self.tone = crossings;
                self.stable = 0;
            } else {
                self.stable += 1;
                if self.stable >= 30 {
                    return Some(Sound::Chime);
                }
            }
        } else {
            self.stable = 0;
            self.gap = self.gap.saturating_add(1);
            if (1..=8).contains(&self.burst) {
                // Repeated broadband transients suggest clapping, lower ones a knock.
                let noisy = self.peak >= 48;
                if noisy != self.noisy {
                    self.strikes = 0;
                }
                self.noisy = noisy;
                self.strikes += 1;
            } else if self.burst > 0 {
                self.strikes = 0;
            }
            self.burst = 0;
            self.peak = 0;
            if self.gap == 5 && self.strikes >= 3 {
                return Some(if self.noisy { Sound::Applause } else { Sound::Knock });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn detect(rate: u32, channels: usize, hz: f64, on: usize, off: usize, repeats: usize) -> Vec<Sound> {
        let found = Arc::new(Mutex::new(Vec::new()));
        let out = found.clone();
        let observer = Observer { enabled: Arc::new(|| true), show: Arc::new(move |s| out.lock().unwrap().push(s)) };
        let mut detector = Detector::default();
        for _ in 0..repeats {
            let samples: Vec<_> = (0..(on + off) * rate as usize / 100)
                .flat_map(|i| {
                    let x = if i < on * rate as usize / 100 {
                        (4000. * (std::f64::consts::TAU * hz * i as f64 / rate as f64).sin()) as i16
                    } else {
                        0
                    };
                    std::iter::repeat_n(x, channels)
                })
                .collect();
            for chunk in samples.chunks(113 * channels) {
                detector.feed(&observer, chunk, rate, channels);
            }
        }
        let result = found.lock().unwrap().clone();
        result
    }

    #[test]
    fn repeated_strikes_and_ringing_cross_buffer_boundaries() {
        assert_eq!(detect(48000, 2, 4000., 3, 12, 10), [Sound::Applause]);
        assert_eq!(detect(16000, 1, 300., 4, 20, 3), [Sound::Knock]);
        assert_eq!(detect(44100, 2, 900., 100, 0, 2), [Sound::Chime]);
    }

    #[test]
    fn silence_single_hits_far_apart_hits_and_low_drones_are_ignored() {
        for (hz, on, off, n) in [(0., 100, 0, 1), (4000., 3, 20, 1), (300., 4, 50, 4), (200., 100, 0, 1)] {
            assert!(detect(16000, 1, hz, on, off, n).is_empty());
        }
    }
}
