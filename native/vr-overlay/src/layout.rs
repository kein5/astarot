//! Where on a subtitle's picture the laser hits, and how a stored position is rounded.

/// Python's `round(value, 4)` for the stored positions (ties to even on the scaled value).
pub fn round4(value: f64) -> f64 {
    (value * 1e4).round_ties_even() / 1e4
}

/// `computeOverlayIntersection`'s UV as a pixel of an overlay image (`uvToPixel`). The origin is
/// the bottom left, and v is measured in widths from the centre (as measured on hardware).
/// Both dimensions must be positive. An empty image has no pixel to hit.
pub fn uv_to_pixel(u: f64, v: f64, width: u32, height: u32) -> (i64, i64) {
    debug_assert!(width > 0 && height > 0);
    let (w, h) = (f64::from(width), f64::from(height));
    let x = u * w;
    let y = h / 2.0 - (v - 0.5) * w;
    let clamp = |value: f64, side: u32| (value as i64).max(0).min(i64::from(side) - 1);
    (clamp(x, width), clamp(y, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv_is_clamped_to_the_image() {
        assert_eq!(uv_to_pixel(-1.0, 3.0, 100, 50), (0, 0));
        assert_eq!(uv_to_pixel(2.0, -3.0, 100, 50), (99, 49));
    }
}
