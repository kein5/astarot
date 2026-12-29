//! Streaming RVC adjustments. The reference 2.2.231006 applies a three-point
//! scipy.signal.medfilt for Harvest when filter_radius > 2. Use that same
//! threshold and zero padding on the RMVPE track, before pitch quantization.
pub(super) fn smooth(track: &mut [f32], radius: u8) {
    if radius < 3 {
        return;
    }
    let mut left = 0.0_f32;
    for i in 0..track.len() {
        let mid = track[i];
        let right = track.get(i + 1).copied().unwrap_or_default();
        track[i] = left.min(mid).max(left.max(mid).min(right));
        left = mid;
    }
}

/// The saved pre-index features run at 50 Hz, the blended frames at 100 Hz.
pub(super) fn protect(features: &mut [f32], original: &[f32], dim: usize, pitch: &[f32], rate: f32) {
    for (i, (frame, &hz)) in features.chunks_exact_mut(dim).zip(pitch).enumerate() {
        if hz < 1.0 {
            let start = i / 2 * dim;
            for (value, &before) in frame.iter_mut().zip(&original[start..start + dim]) {
                *value = *value * rate + before * (1.0 - rate);
            }
        }
    }
}

// realtime_gui.py uses centered 40 ms frames every 10 ms with silent padding.
// Input and synthesis use different sample rates but the same frame clock.
fn envelope(samples: &[f32], hop: usize) -> Vec<f32> {
    (0..=samples.len() / hop)
        .map(|i| {
            let center = i * hop;
            let window = &samples[center.saturating_sub(2 * hop)..(center + 2 * hop).min(samples.len())];
            (window.iter().map(|v| v * v).sum::<f32>() / (4 * hop) as f32).sqrt()
        })
        .collect()
}

/// Interpolate to n+1 samples with aligned corners and discard the last sample,
/// as in RVC's real-time path. Apply the gain before alignment and crossfade.
pub(super) fn mix(input: &[f32], input_hop: usize, output: &mut [f32], output_hop: usize, rate: f32) {
    if rate == 1.0 {
        return;
    }
    let source = envelope(input, input_hop);
    let converted = envelope(output, output_hop);
    let count = output.len();
    for (i, sample) in output.iter_mut().enumerate() {
        let at = |values: &[f32]| {
            let pos = i * (values.len() - 1);
            let left = pos / count;
            let frac = (pos % count) as f32 / count as f32;
            values[left] + (values[(left + 1).min(values.len() - 1)] - values[left]) * frac
        };
        *sample *= (at(&source) / at(&converted).max(1e-3)).powf(1.0 - rate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_defaults_leave_pitch_and_audio_bit_exact() {
        let options = super::super::StreamOptions::default();
        assert_eq!((options.protect, options.filter_radius, options.rms_mix_rate), (0.5, 0, 1.0));
        let mut pitch = [0.0_f32, 120., 300., 130., 0.];
        let mut audio = [-0.0_f32, 0.012, -0.3, 0.1, 0.];
        let before = (pitch.map(f32::to_bits), audio.map(f32::to_bits));
        smooth(&mut pitch, options.filter_radius);
        mix(&[0.; 5], 1, &mut audio, 1, options.rms_mix_rate);
        assert_eq!((pitch.map(f32::to_bits), audio.map(f32::to_bits)), before);
    }

    #[test]
    fn reference_median_uses_three_samples_and_zero_padding() {
        let original = [150., 100., 500., 120., 90., 300.];
        for radius in 0..=7 {
            let mut track = original;
            smooth(&mut track, radius);
            assert_eq!(track, if radius < 3 { original } else { [100., 150., 120., 120., 120., 90.] });
        }
    }

    #[test]
    fn unvoiced_frames_use_the_unmodified_feature_at_half_rate() {
        let mut frames = [10., 10., 10., 10.];
        protect(&mut frames, &[2., 6.], 1, &[0., 100., 100., 0.], 0.25);
        assert_eq!(frames, [4., 10., 10., 7.]);
    }

    #[test]
    fn rms_gain_follows_the_input_and_clamps_the_denominator() {
        let mut out = [1.; 8];
        mix(&[0.25; 4], 1, &mut out, 2, 0.5);
        assert!(out.iter().all(|x| (*x - 0.5).abs() < 1e-6));
        let mut out = [1.; 4];
        mix(&[0., 0., 1., 1.], 1, &mut out, 1, 0.);
        for (actual, expected) in out.iter().zip([0., (1. / 3_f32).sqrt(), 0.5_f32.sqrt(), (2. / 3_f32).sqrt()]) {
            assert!((actual - expected).abs() < 1e-6);
        }
        let mut silence = [0.; 4];
        mix(&[1.; 4], 1, &mut silence, 1, 0.);
        assert_eq!(silence, [0.; 4]);

        // A nonzero signal below the reference floor must not be normalized to full volume.
        let mut quiet = [1e-5; 4];
        mix(&[1.; 4], 1, &mut quiet, 1, 0.);
        assert!((quiet[2] - 0.01).abs() < 1e-6);
    }
}
