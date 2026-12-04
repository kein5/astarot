//! The output volume of the speech and of the converted voice (#1835, decision 2 (a) of
//! 2026-12-04): a gain on the PCM an output is given, after everything that makes the voice and
//! before the output and its monitor, so that both hear the same.
//!
//! The volume is a percent, read once for each block ([`VolumeLevel`]). 100 leaves the bytes as
//! they are. Below it, each sample is scaled down, so it never clips. Above it, a limiter keeps
//! every sample under [`CEILING`]: the gain goes down at once for a frame that would go over, and
//! comes back over [`RELEASE_S`], so a louder voice is not clipped. A change of the volume is
//! spread over the block it first applies to, so that the step is not heard as a click.

use std::borrow::Cow;
use std::sync::Arc;

/// What an output's volume is now, in percent: read once for each block.
pub type VolumeLevel = Arc<dyn Fn() -> u16 + Send + Sync>;

/// The volume that leaves the voice as it is made.
pub const UNITY: u16 = 100;
/// The loudest volume a stage applies; a larger one is taken as this.
pub const MAX_PERCENT: u16 = 400;
/// The loudest the limiter lets a sample be: about −0.5 dBFS, under full scale, with room for the
/// resampling after it.
pub const CEILING: f32 = 30_900.0;
/// How long the limiter takes to give back most (1 − 1/e) of the gain it held back.
pub const RELEASE_S: f32 = 0.1;
/// The limiter's hold this close to none is none, so that a stage at 100 leaves the bytes again.
const SETTLED: f32 = 1e-4;

/// One stream's volume: its gain now and its limiter. A stream is one utterance of the speech, or
/// one session of the conversion.
pub struct VolumeStage {
    /// The gain now; `None` until the first block, which takes the volume without a ramp.
    gain: Option<f32>,
    /// What the limiter leaves of the gain: 1 while it holds nothing back.
    limit: f32,
    /// What is left of the limiter's hold after one frame.
    release: f32,
}

impl VolumeStage {
    pub fn new(sample_rate: u32) -> Self {
        let frames = RELEASE_S * sample_rate.max(1) as f32;
        Self { gain: None, limit: 1.0, release: (-1.0 / frames).exp() }
    }

    /// `pcm`, signed 16-bit little-endian with `channels` interleaved, at `percent`. The same
    /// bytes while the volume is 100 and the limiter holds nothing back. The channels of a frame
    /// share one gain, and a byte left over after the last whole sample stays as it is.
    pub fn apply<'a>(&mut self, pcm: &'a [u8], channels: u16, percent: u16) -> Cow<'a, [u8]> {
        let target = f32::from(percent.min(MAX_PERCENT)) / f32::from(UNITY);
        let from = *self.gain.get_or_insert(target);
        if from == 1.0 && target == 1.0 && self.limit == 1.0 {
            return Cow::Borrowed(pcm);
        }
        let (samples, rest) = pcm.as_chunks::<2>();
        let channels = usize::from(channels.max(1));
        let frames = samples.len().div_ceil(channels) as f32;
        let mut out = Vec::with_capacity(pcm.len());
        for (index, frame) in samples.chunks(channels).enumerate() {
            // The last frame is at the volume asked for exactly (`along` is then 1): at 100, no
            // limiter starts on a gain a rounding left over 1.
            let along = (index + 1) as f32 / frames;
            let gain = from * (1.0 - along) + target * along;
            self.limit = 1.0 - (1.0 - self.limit) * self.release;
            if 1.0 - self.limit < SETTLED {
                self.limit = 1.0;
            }
            let peak = frame.iter().map(|sample| i16::from_le_bytes(*sample).unsigned_abs()).max().unwrap_or(0);
            let loudest = f32::from(peak) * gain;
            if gain > 1.0 && loudest * self.limit > CEILING {
                self.limit = CEILING / loudest;
            }
            for sample in frame {
                let scaled = (f32::from(i16::from_le_bytes(*sample)) * gain * self.limit).round();
                out.extend_from_slice(&(scaled.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16).to_le_bytes());
            }
        }
        out.extend_from_slice(rest);
        self.gain = Some(target);
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{CEILING, VolumeStage};
    use std::borrow::Cow;

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn samples(pcm: &[u8]) -> Vec<i16> {
        pcm.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect()
    }

    #[test]
    fn at_100_the_bytes_are_left_as_they_are() {
        let mut stage = VolumeStage::new(48000);
        let mut block = pcm(&[1000, -32768, 32767, 0]);
        block.push(7);
        let out = stage.apply(&block, 1, 100);
        assert!(matches!(out, Cow::Borrowed(_)), "the bytes were copied");
        assert_eq!(out.as_ref(), block.as_slice());
    }

    #[test]
    fn a_lower_volume_scales_each_sample_down_and_keeps_a_stray_byte() {
        let mut stage = VolumeStage::new(48000);
        let mut block = pcm(&[1000, -1000, 3, -32768, 32767]);
        block.push(9);
        let out = stage.apply(&block, 1, 50);
        assert_eq!(samples(&out), [500, -500, 2, -16384, 16384]);
        assert_eq!(out.last(), Some(&9), "the byte after the last sample");
        assert_eq!(samples(&stage.apply(&pcm(&[1000]), 1, 0)), [0], "0 is silence");
    }

    #[test]
    fn the_first_block_takes_the_volume_and_a_change_is_spread_over_the_next() {
        let mut stage = VolumeStage::new(48000);
        let quiet = pcm(&[1000; 4]);
        assert_eq!(samples(&stage.apply(&quiet, 1, 200)), [2000; 4], "no ramp from 100 at the start");
        assert_eq!(samples(&stage.apply(&quiet, 1, 50)), [1625, 1250, 875, 500], "from 200 to 50 over the block");
        assert_eq!(samples(&stage.apply(&quiet, 1, 50)), [500; 4]);
        // Back to 100: the ramp, then the bytes as they are.
        assert_eq!(samples(&stage.apply(&quiet, 1, 100)), [625, 750, 875, 1000]);
        assert!(matches!(stage.apply(&quiet, 1, 100), Cow::Borrowed(_)));
    }

    #[test]
    fn the_channels_of_a_frame_share_one_gain() {
        let mut stage = VolumeStage::new(48000);
        let stereo = pcm(&[1000, -400, 1000, -400]);
        assert_eq!(samples(&stage.apply(&stereo, 2, 100)), [1000, -400, 1000, -400]);
        // Two frames: the ramp moves once a frame, not once a sample.
        assert_eq!(samples(&stage.apply(&stereo, 2, 200)), [1500, -600, 2000, -800]);
        // A loud left channel holds the right one back with it.
        let out = samples(&stage.apply(&pcm(&[30000, 3000]), 2, 200));
        assert_eq!(out, [CEILING as i16, 3090]);
    }

    #[test]
    fn a_louder_voice_is_held_under_the_ceiling_and_comes_back_after_its_peaks() {
        let rate = 48000;
        let mut stage = VolumeStage::new(rate);
        let loud = pcm(&[20000, -25000, 20000]);
        let out = samples(&stage.apply(&loud, 1, 200));
        assert!(out.iter().all(|s| f32::from(s.unsigned_abs()) <= CEILING), "{out:?}");
        assert_eq!(out[1], -(CEILING as i16), "the loudest sample sits on the ceiling");
        // Right after the peak, quiet samples are still held back; after a second, they are not.
        let quiet = pcm(&[1000]);
        assert!(samples(&stage.apply(&quiet, 1, 200))[0] < 2000);
        let second = pcm(&vec![1000; rate as usize]);
        let out = samples(&stage.apply(&second, 1, 200));
        assert_eq!(out.last(), Some(&2000), "the limiter gave its hold back");
        // Most of it within the release time.
        let at_release = out[(super::RELEASE_S * rate as f32) as usize];
        assert!(at_release > 1500, "{at_release}");
    }

    #[test]
    fn the_limiter_only_ever_holds_back_more_and_only_above_100() {
        let mut stage = VolumeStage::new(48000);
        // A peak holds the gain back to about half; a frame under the ceiling at that hold keeps it,
        // and is not made louder for being under the ceiling.
        assert_eq!(samples(&stage.apply(&pcm(&[30000]), 1, 200)), [CEILING as i16]);
        let held = samples(&stage.apply(&pcm(&[20000]), 1, 200))[0];
        assert!((20500..20700).contains(&held), "{held}");
        // On the way back to 100, the last frame is at 100: a loud sample there plays as it is.
        let mut stage = VolumeStage::new(48000);
        stage.apply(&pcm(&[1000]), 1, 50);
        assert_eq!(samples(&stage.apply(&pcm(&[32000, 32000]), 1, 100)), [24000, 32000]);
        assert_eq!(samples(&stage.apply(&pcm(&[-32768, 32767]), 1, 100)), [-32768, 32767]);
    }

    #[test]
    fn a_stage_back_at_100_returns_the_bytes_once_its_limiter_has_let_go() {
        let rate = 1000;
        let mut stage = VolumeStage::new(rate);
        stage.apply(&pcm(&[30000]), 1, 200);
        let block = pcm(&[1000; 10]);
        assert!(matches!(stage.apply(&block, 1, 100), Cow::Owned(_)), "still held back");
        let second = pcm(&vec![1000; rate as usize]);
        stage.apply(&second, 1, 100);
        assert!(matches!(stage.apply(&block, 1, 100), Cow::Borrowed(_)));
    }

    /// Samples across the whole range, the extremes among them.
    fn sweep() -> Vec<i16> {
        (i16::MIN..=i16::MAX).step_by(97).chain([i16::MIN, -1, 0, 1, i16::MAX]).collect()
    }

    #[test]
    fn no_sample_is_louder_than_it_was_or_than_the_ceiling() {
        // Volumes up, down and past the largest, so that the ramps and the limiter's hold and
        // release meet every kind of sample.
        for channels in [1, 2] {
            let mut stage = VolumeStage::new(48000);
            for percent in [0, 50, 100, 200, 400, 1000, 150, 100, 37, 200, 100] {
                for block in sweep().chunks(64) {
                    let out = samples(&stage.apply(&pcm(block), channels, percent));
                    assert_eq!(out.len(), block.len());
                    for (before, after) in block.iter().zip(out) {
                        assert!(after.unsigned_abs() <= before.unsigned_abs().max(CEILING as u16), "{before} became {after} at {percent}");
                    }
                }
            }
        }
    }

    #[test]
    fn at_or_below_100_no_sample_gets_louder() {
        let block = pcm(&sweep());
        for percent in 0..=100 {
            let out = samples(&VolumeStage::new(48000).apply(&block, 1, percent));
            for (before, after) in sweep().into_iter().zip(out) {
                assert!(after.unsigned_abs() <= before.unsigned_abs(), "{before} became {after} at {percent}");
            }
        }
    }
}
