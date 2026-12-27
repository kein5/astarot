//! The few Python and NumPy behaviours the reference results depend on.

/// Python's `str.isspace()` for one character (bidirectional class WS, B or S, or
/// category Zs). Differs from `char::is_whitespace` in U+001C–U+001F.
pub fn py_isspace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{1f}' | ' ' | '\u{85}' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// Python's `str.strip()` without arguments.
pub fn py_strip(text: &str) -> &str {
    text.trim_matches(py_isspace)
}

/// Python's `round(x, ndigits)`: correctly rounded to `ndigits` decimals (half to even
/// on the exact binary value), read back as a double.
pub fn py_round(x: f64, ndigits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    // Rust formats the exact decimal expansion and rounds it half to even, as dtoa does.
    format!("{x:.ndigits$}").parse().unwrap_or(x)
}

/// NumPy's pairwise summation of `float32` (`pairwise_sum_FLOAT`): the same blocks as
/// for doubles, with `float` accumulators.
pub fn pairwise_sum_f32(a: &[f32]) -> f32 {
    let n = a.len();
    if n < 8 {
        let mut res = -0.0f32;
        for &v in a {
            res += v;
        }
        res
    } else if n <= 128 {
        let mut r = [0f32; 8];
        r.copy_from_slice(&a[..8]);
        let mut i = 8;
        while i < n - (n % 8) {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        res
    } else {
        let mut n2 = n / 2;
        n2 -= n2 % 8;
        pairwise_sum_f32(&a[..n2]) + pairwise_sum_f32(&a[n2..])
    }
}

/// NumPy's pairwise summation of `float64` (`pairwise_sum_DOUBLE`, block size 128).
fn pairwise_sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut res = -0.0;
        for &v in a {
            res += v;
        }
        res
    } else if n <= 128 {
        let mut r = [0f64; 8];
        r.copy_from_slice(&a[..8]);
        let mut i = 8;
        while i < n - (n % 8) {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        res
    } else {
        let mut n2 = n / 2;
        n2 -= n2 % 8;
        pairwise_sum(&a[..n2]) + pairwise_sum(&a[n2..])
    }
}

/// `np.mean` of a 1-D `float64` array: the pairwise sum over all of it, divided by the
/// count.
pub fn np_mean(a: &[f64]) -> f64 {
    if a.is_empty() {
        return f64::NAN;
    }
    pairwise_sum(a) / a.len() as f64
}

/// `np.round(x, decimals)` for a `float64` scalar: `rint(x * 10**d) / 10**d`.
pub fn np_round(x: f64, decimals: i32) -> f64 {
    let f = 10f64.powi(decimals);
    (x * f).round_ties_even() / f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_matches_python() {
        assert_eq!(py_strip("\u{1c} a b\u{3000}"), "a b");
        assert_eq!(py_strip("\u{200b}x"), "\u{200b}x");
        // ASCII control separators U+001C–U+001F are whitespace in Python, U+001B is not.
        for c in ['\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}', '\u{85}', '\u{202f}'] {
            assert!(py_isspace(c), "expected U+{:04X} to be whitespace", c as u32);
        }
        for c in ['\u{1b}', '\u{86}'] {
            assert!(!py_isspace(c), "expected U+{:04X} not to be whitespace", c as u32);
        }
        assert_eq!(py_strip("\u{1f}\u{85}\u{202f}x\u{1b}\u{86}"), "x\u{1b}\u{86}");
    }

    #[test]
    fn round_is_correctly_rounded() {
        assert_eq!(py_round(0.123455, 5), 0.12345); // 0.123455 is just below the half
        assert_eq!(py_round(2.675, 2), 2.67);
        assert_eq!(py_round(0.5, 0), 0.0);
        // Python returns infinities and NaN unchanged.
        assert_eq!(py_round(f64::INFINITY, 2), f64::INFINITY);
        assert_eq!(py_round(f64::NEG_INFINITY, 2), f64::NEG_INFINITY);
        assert!(py_round(f64::NAN, 2).is_nan());
    }

    // The expected sums and means are what NumPy 1.26.4 returned for the same arrays.

    #[test]
    fn float32_sums_are_pairwise_like_numpy() {
        // Fewer than eight values are added in order, starting from -0.0 so all -0.0 stays -0.0.
        assert_eq!(pairwise_sum_f32(&[0.1; 5]), 0.5);
        assert!(pairwise_sum_f32(&[-0.0f32, -0.0f32]).is_sign_negative());
        // Exactly eight values already use the 8-lane tree (sequential sum loses both 1.0s at 2^24).
        let eight = [16_777_216.0f32, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0];
        assert_eq!(pairwise_sum_f32(&eight), 16_777_218.0f32);
        // From eight on there are eight running sums, so many small values are not lost
        // against a large one as they are when added one by one.
        let mut values = vec![1e-8f32; 101];
        values[0] = 1.0;
        assert_eq!(pairwise_sum_f32(&values) as f64, 1.0000008344650269);
        assert_eq!(values.iter().sum::<f32>(), 1.0);
        // Past 128 values each half is summed on its own.
        let mut values = vec![1e-8f32; 300];
        values[0] = 1.0;
        assert_eq!(pairwise_sum_f32(&values) as f64, 1.0000029802322388);
    }

    #[test]
    fn the_mean_of_doubles_sums_pairwise_like_numpy() {
        let values: Vec<f64> = (0..300).map(|i| 0.1 * (i % 7) as f64).collect();
        assert_eq!(np_mean(&values), 0.29900000000000004);
        assert_eq!(values.iter().sum::<f64>() / 300.0, 0.2989999999999999); // in order
        assert_eq!(np_mean(&[0.1, 0.2, 0.3]), 0.20000000000000004);
        assert!(np_mean(&[]).is_nan());
        // Fewer than eight -0.0 values keep a negative zero mean.
        let neg_zero = np_mean(&[-0.0, -0.0]);
        assert_eq!(neg_zero, 0.0);
        assert!(neg_zero.is_sign_negative());
        // Exactly eight values use the 8-lane tree (sequential sum loses both 1.0s at 1e16).
        let eight = [1e16, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0];
        assert_eq!(np_mean(&eight), 10_000_000_000_000_002.0 / 8.0);
    }

    #[test]
    fn numpy_s_round_scales_then_rounds_half_to_even() {
        assert_eq!(np_round(0.125, 2), 0.12);
        assert_eq!([np_round(2.5, 0), np_round(3.5, 0)], [2.0, 4.0]);
        // Python's round() gives 2.67: it rounds the exact binary value, just below 2.675.
        assert_eq!(np_round(2.675, 2), 2.68);
        assert_eq!(np_round(0.123455, 5), 0.12346);
        // Negative decimal places round to powers of ten, and extreme scales are not clamped.
        assert_eq!(np_round(1234.0, -2), 1200.0);
        assert!(np_round(-0.1, 0).is_sign_negative());
        assert!(np_round(1.0, 309).is_nan());
        assert_eq!(np_round(1e308, -309), 0.0);
    }
}
