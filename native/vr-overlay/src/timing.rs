//! How long the subtitle overlays stay and how they fade, and how often the loop runs.
//!
//! Times are seconds on a monotonic clock, given by the caller, so tests can step through time.

/// How much of a subtitle overlay's opacity is left (`evaluateOpacityFade`): all of it for
/// `display_duration` seconds after the last update, then falling in a straight line to none
/// over `fadeout_duration`. A zero fade-out keeps it.
pub fn fade_ratio(now: f64, last_update: f64, display_duration: f64, fadeout_duration: f64) -> f64 {
    let elapsed = (now - last_update - display_duration).max(0.0);
    if fadeout_duration != 0.0 {
        (1.0 - elapsed / fadeout_duration).max(0.0)
    } else {
        1.0
    }
}

/// Whether a subtitle overlay can be seen: it never fades, or it has not faded out (`isVisible`).
pub fn subtitle_visible(fadeout_duration: f64, ratio: f64) -> bool {
    fadeout_duration == 0.0 || ratio > 0.0
}

/// The overlay loop's period (`mainloop`): fast while a window is held or a page of the app is
/// pointed at.
pub fn loop_interval(quick: bool) -> f64 {
    if quick { 1.0 / 60.0 } else { 1.0 / 16.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitles_stay_then_fade_linearly() {
        assert_eq!(fade_ratio(10.0, 5.0, 6.0, 2.0), 1.0);
        assert!((fade_ratio(12.0, 5.0, 6.0, 2.0) - 0.5).abs() < 1e-12);
        assert_eq!(fade_ratio(20.0, 5.0, 6.0, 2.0), 0.0);
        assert_eq!(fade_ratio(1e6, 5.0, 6.0, 0.0), 1.0);
        assert!(!subtitle_visible(2.0, 0.0) && subtitle_visible(0.0, 0.0));
    }

    #[test]
    fn the_loop_is_fast_while_it_is_used() {
        assert_eq!(loop_interval(true), 1.0 / 60.0);
        assert_eq!(loop_interval(false), 1.0 / 16.0);
    }
}
