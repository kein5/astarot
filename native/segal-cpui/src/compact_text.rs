//! Abbreviate identifiers, never sentences. Keep the full label for assistive
//! technology and the tooltip. Widths must come from the font used for painting.
use unicode_segmentation::UnicodeSegmentation;

/// Keep both ends, giving the start one more grapheme when the count is odd.
/// A lone ellipsis denotes a space too narrow for both ends.
pub fn middle_ellipsis(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    if measure(text) <= width {
        return text.into();
    }
    if measure("…") > width {
        return String::new();
    }
    let mut left = 0;
    let mut right = text.len();
    let mut available = text.graphemes(true);
    let mut best = String::from("…");
    let mut take_left = true;
    while let Some(piece) = if take_left { available.next() } else { available.next_back() } {
        if take_left {
            left += piece.len();
        } else {
            right -= piece.len();
        }
        if left == right {
            break;
        }
        if right < text.len() {
            let candidate = format!("{}…{}", &text[..left], &text[right..]);
            if measure(&candidate) > width {
                break;
            }
            best = candidate;
        }
        take_left = !take_left;
    }
    best
}

/// Keep the beginning of a sentence when a fixed-height row cannot grow.
/// Prefer wrapping when possible. Pair this with the complete accessible text and hint.
pub fn sentence_prefix(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    if measure(text) <= width {
        return text.into();
    }
    if measure("…") > width {
        return String::new();
    }
    let mut best = String::from("…");
    for (i, _) in text.grapheme_indices(true).skip(1) {
        let next = format!("{}…", &text[..i]);
        if measure(&next) > width {
            break;
        }
        best = next;
    }
    best
}

/// The y to give [`cpui::Painter::text`] so one line reads as centered on `center_y`.
///
/// CPUI centers a line's capitals in a box as tall as the font's ascent plus descent,
/// starting at the y it is given. That box is taller than the font size by an amount
/// each font chooses: 1.36 times the size in Noto Sans, 1.45 in Noto Sans CJK JP.
/// A factor guessed for one font leaves the text low or high in the next, so ask the
/// fonts the window draws with. Take them from [`cpui::Ui::font_system`] before the
/// canvas borrows the `Ui`. The baseline still snaps to a device pixel.
pub(crate) fn centered_line_top(fonts: &cpui::FontSystem, font: cpui::Font, center_y: f32) -> f32 {
    let metrics = fonts.metrics(font);
    center_y - (metrics.ascent + metrics.descent) / 2.
}

/// A one-line identifier with its original name available on hover and keyboard focus.
/// Use a stable key for each label, even if two labels currently show the same value.
/// Only abbreviated labels join the Tab order. For selectable text, prefer wrapping.
pub fn identifier_label(
    ui: &mut cpui::Ui<'_>,
    key: impl std::hash::Hash,
    text: &str,
    font: cpui::Font,
    color: cpui::Color,
) -> cpui::Response {
    identifier_label_with_focus(ui, key, text, font, color).0
}

/// Also report whether the label participates in keyboard navigation on this pass.
/// A closed Tab order must include exactly the canvases that can receive focus.
pub fn identifier_label_with_focus(
    ui: &mut cpui::Ui<'_>,
    key: impl std::hash::Hash,
    text: &str,
    font: cpui::Font,
    color: cpui::Color,
) -> (cpui::Response, bool) {
    ui.key(key, |ui| {
        let clipped = ui.local("clipped", || false);
        let mut next = clipped;
        let canvas = ui
            .canvas(cpui::Sizing::FILL, (font.size * 1.5).ceil())
            .aria_role(cpui::accesskit::Role::Label)
            .aria_label(text);
        let response = if clipped { canvas.focusable() } else { canvas }.paint(|p| {
            let (w, _) = p.size();
            if w <= 0. {
                return;
            }
            let fitted = middle_ellipsis(text, w, |v| p.measure(font, v));
            next = fitted != text;
            // `at` is the top of the font's own line, and the canvas is as tall as one: from its
            // top, the words stand in its middle, level with what is beside them.
            p.text(font, (0., 0.), &fitted, color);
        });
        if next != clipped {
            ui.local_mut("clipped", || false, |value| *value = next);
            ui.request_repaint();
        }
        if next {
            ui.tooltip(&response, text);
        }
        (response, clipped)
    })
}
#[cfg(test)]
mod tests {
    #[test]
    fn only_clipped_labels_take_focus_and_both_inputs_reveal_the_full_name() {
        use cpui::{App, Context, Font, Key, Offscreen, Ui, accesskit::Role};
        const LONG: &str = "recordings/長いフォルダー名/👩‍💻-か\u{3099}-ja.wav";
        struct Sample;
        impl App for Sample {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let color = ui.theme().foreground;
                ui.column().fill().children(|ui| {
                    identifier_label(ui, 0, "short", Font::mono(14.), color);
                    identifier_label(ui, 1, LONG, Font::mono(14.), color);
                });
            }
        }
        let mut app = Sample;
        let mut ctx = Context::new(crate::SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(180., 180., 1.).unwrap();
        let mut now = std::time::Instant::now();
        for phase in 0..4 {
            match phase {
                1 => ctx.input.pointer = Some((25., 32.)),
                2 => ctx.input.pointer = None,
                3 => ctx.input.keys.push(Key::Tab),
                _ => {}
            }
            for _ in 0..8 {
                now += std::time::Duration::from_millis(40);
                ctx.input.time = Some(now);
                ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let (id, _) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Label && n.label() == Some(LONG)).unwrap();
            if phase == 3 {
                assert_eq!(*id, tree.focus);
            }
            if phase == 1 || phase == 3 {
                assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Tooltip));
                assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(LONG)));
            }
        }
    }
    use super::*;
    #[test]
    fn keeps_graphemes_and_measures_the_joined_label() {
        let fit = |s: &str, w| middle_ellipsis(s, w, |s| s.graphemes(true).count() as f32);
        assert_eq!(fit("既定のワークフロー", 6.), "既定の…ロー");
        assert_eq!(fit("model-12.bin", 7.), "mod…bin");
        assert_eq!(fit("👩‍💻長い名前か\u{3099}", 3.), "👩‍💻…か\u{3099}");
        assert_eq!(sentence_prefix("👩‍💻か\u{3099}です", 3., |s| s.graphemes(true).count() as f32), "👩‍💻か\u{3099}…");
        assert_eq!(fit("abc", 2.), "…");
        assert_eq!(fit("xyz", 0.), "");
        assert_eq!(fit("short", 5.), "short");
        assert_eq!(middle_ellipsis("ab長いfile", 5., |s| s.len() as f32), "a…e");
    }
}
