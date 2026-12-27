//! Only the microphone session that opted in retains a rolling PCM window.
//! The buffer belongs to one connection, so mute and reconnect reset the clock.
use super::{RATE, VecDeque};
use serde_json::Value;

pub trait Verification: Send + Sync {
    fn start(&self, namespace: &str, item: &str, audio: Vec<i16>);
    fn single_speaker(&self, namespace: &str, item: &str);
    fn matches(&self, namespace: &str, item: &str, text: &str) -> bool;
}

#[derive(Default)]
pub(super) struct Window {
    audio: VecDeque<i16>,
    sent: u64,
}

impl Window {
    pub fn append(&mut self, block: &[i16]) {
        self.sent += block.len() as u64;
        self.audio.extend(block);
        self.audio.drain(..self.audio.len().saturating_sub(60 * RATE as usize));
    }

    pub fn clip(&self, start: f64, end: f64) -> Option<Vec<i16>> {
        // The server reports milliseconds as a decimal. Compare integer sample
        // positions so an end at the last sample survives rounding in JSON.
        if !(start >= 0. && end > start) { return None; }
        let index = |ms: f64| ((ms * RATE as f64 / 1000.).round() as u64)
            .checked_sub(self.sent - self.audio.len() as u64)
            .and_then(|n| usize::try_from(n).ok());
        let (a, b) = (index(start)?, index(end)?);
        (a < b && b <= self.audio.len()).then(|| self.audio.range(a..b).copied().collect())
    }
}

// The display hides brief interruptions. For verification inspect every raw turn.
pub(super) fn alone(event: &Value) -> bool {
    let Some(turns) = event["speakers"].as_array() else { return false };
    let [turn] = turns.as_slice() else { return false };
    matches!((turn["speaker"].as_str(), turn["start_ms"].as_f64(), turn["end_ms"].as_f64()),
        (Some(id), Some(a), Some(b)) if !id.is_empty() && a >= 0. && b - a >= 2000.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn exact_range_or_no_clip() {
        let mut w = Window::default();
        w.append(&[1; 24]);
        w.append(&[2; 24]);
        assert_eq!(w.clip(1., 2.).unwrap(), [2; 24]);
        assert!(w.clip(-1., 1.).is_none() && w.clip(0., 3.).is_none());
        w.append(&vec![0; 60 * RATE as usize]);
        assert!(w.clip(1., 2.).is_none());
    }
    #[test]
    fn even_a_brief_second_voice_requires_review() {
        let a = json!({"speaker":"A","start_ms":0,"end_ms":2500});
        let b = json!({"speaker":"B","start_ms":500,"end_ms":600});
        assert!(alone(&json!({"speakers":[a]})));
        for turns in [json!([]), json!([a, b]), json!([b]), Value::Null] {
            assert!(!alone(&json!({"speakers":turns})));
        }
    }
}
