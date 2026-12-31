//! SendInput sends the two halves of a supplementary character as separate VK_PACKET
//! keystrokes. winit collects UTF-16 only within one keystroke, but also accepts a
//! complete scalar in WM_CHAR. Keep the pair local to the receiving window.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_PACKET;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_SYSKEYDOWN,
};

#[derive(Default)]
pub(super) struct PacketText {
    packet: bool,
    high: Option<u16>,
}

impl PacketText {
    /// None consumes a leading surrogate. Pass ordinary keyboard and IME input through.
    pub(super) fn filter(&mut self, msg: u32, value: usize) -> Option<usize> {
        match msg {
            WM_KEYDOWN if value == VK_PACKET as usize => self.packet = true,
            WM_KEYUP if value == VK_PACKET as usize => self.packet = false,
            WM_CHAR if std::mem::take(&mut self.packet) => {
                let high = self.high.take();
                if (0xd800..=0xdbff).contains(&value) {
                    self.high = Some(value as u16);
                    return None;
                }
                if let Some(high) = high
                    && (0xdc00..=0xdfff).contains(&value)
                {
                    return Some(0x10000 + ((high as usize - 0xd800) << 10) + (value - 0xdc00));
                }
            }
            WM_KILLFOCUS | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_CHAR => *self = Self::default(),
            _ => {}
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(state: &mut PacketText, unit: usize) -> Option<usize> {
        let key = VK_PACKET as usize;
        assert_eq!(state.filter(WM_KEYDOWN, key), Some(key));
        let result = state.filter(WM_CHAR, unit);
        assert_eq!(state.filter(WM_KEYUP, key), Some(key));
        result
    }

    #[test]
    fn unicode_packets_preserve_mixed_text_and_leave_ordinary_keys_alone() {
        let mut state = PacketText::default();
        let text = "入力 A🐈🚀e\u{301}";
        let received: String = text
            .encode_utf16()
            .filter_map(|unit| packet(&mut state, usize::from(unit)))
            .map(|scalar| char::from_u32(scalar as u32).unwrap())
            .collect();
        assert_eq!(received, text);

        // A physical key interrupts a partial packet pair.
        assert_eq!(packet(&mut state, 0xd83d), None);
        for (msg, value) in [(WM_KEYDOWN, 0x41), (WM_CHAR, 0x61), (WM_KEYUP, 0x41)] {
            assert_eq!(state.filter(msg, value), Some(value));
        }
        assert_eq!(packet(&mut state, 0xdc08), Some(0xdc08));
    }

    #[test]
    fn packet_text_joins_only_adjacent_unicode_packets_in_the_same_window() {
        let mut state = PacketText::default();
        assert_eq!(packet(&mut state, 0x65e5), Some(0x65e5));
        assert_eq!(packet(&mut state, 0xd83d), None);
        assert_eq!(packet(&mut state, 0xdc08), Some(0x1f408));
        assert_eq!(packet(&mut state, 0xd83d), None);
        state.filter(WM_KILLFOCUS, 0);
        assert_eq!(packet(&mut state, 0xdc08), Some(0xdc08));
        assert_eq!(state.filter(WM_CHAR, 0xd83d), Some(0xd83d));
        assert_eq!(state.filter(WM_CHAR, 0xdc08), Some(0xdc08));
        assert_eq!(packet(&mut state, 0xd83d), None);
        assert_eq!(packet(&mut state, 0x41), Some(0x41));
        assert_eq!(packet(&mut state, 0xdc08), Some(0xdc08));
    }
}
