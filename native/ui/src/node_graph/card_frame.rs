//! Application icons for the shared node card.
pub use segal_cpui::node_card::*;
use cpui::{Color, FillRule, LineCap, LineJoin, Path, Rect, StrokeStyle};

/// Vector icon glyph drawn inside the 38×38 header tile (1.6 px line art).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardIconGlyph {
    Mic,
    SpeakerListen,
    TextInput,
    Ocr,
    Asr,
    Translate,
    Glossary,
    VoiceChanger,
    TalkAi,
    Voicevox,
    Irodori,
    Caption,
    Chatbox,
    VirtualMic,
    SpeakerOut,
    SubtitleFile,
    Plugin,
}

/// Draws a crisp 18×18 geometric line icon centered at `(cx, cy)` (1.6 px rounded strokes).
pub fn draw_kind_icon(p: &mut cpui::Painter<'_>, glyph: CardIconGlyph, center: (f32, f32), color: Color) {
    let (cx, cy) = center;
    let stroke = StrokeStyle::new(1.6).cap(LineCap::Round).join(LineJoin::Round);
    let mut path = Path::new();
    match glyph {
        CardIconGlyph::Mic => {
            // Capsule + stand arc + stem.
            p.rounded(Rect::new(cx - 3.2, cy - 8.0, 6.4, 10.0), 3.2, color.alpha(0.25));
            let mut cap = Path::new();
            cap.move_to(cx - 3.2, cy - 5.0)
                .line_to(cx - 3.2, cy - 1.0)
                .line_to(cx + 3.2, cy - 1.0)
                .line_to(cx + 3.2, cy - 5.0)
                .close();
            p.stroke_path(&cap, stroke, color);
            path.move_to(cx - 6.0, cy - 1.5)
                .cubic_to(cx - 6.0, cy + 4.5, cx + 6.0, cy + 4.5, cx + 6.0, cy - 1.5)
                .move_to(cx, cy + 3.5)
                .line_to(cx, cy + 7.5)
                .move_to(cx - 3.5, cy + 7.5)
                .line_to(cx + 3.5, cy + 7.5);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::SpeakerListen => {
            // Speaker cone + two sound waves.
            path.move_to(cx - 7.5, cy - 2.5)
                .line_to(cx - 4.0, cy - 2.5)
                .line_to(cx, cy - 6.0)
                .line_to(cx, cy + 6.0)
                .line_to(cx - 4.0, cy + 2.5)
                .line_to(cx - 7.5, cy + 2.5)
                .close()
                .move_to(cx + 3.0, cy - 3.0)
                .cubic_to(cx + 5.2, cy - 1.0, cx + 5.2, cy + 1.0, cx + 3.0, cy + 3.0)
                .move_to(cx + 5.5, cy - 5.5)
                .cubic_to(cx + 8.5, cy - 2.0, cx + 8.5, cy + 2.0, cx + 5.5, cy + 5.5);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::TextInput => {
            // Compact keyboard frame + cursor bar.
            path.move_to(cx - 8.0, cy - 5.0)
                .line_to(cx + 8.0, cy - 5.0)
                .line_to(cx + 8.0, cy + 5.0)
                .line_to(cx - 8.0, cy + 5.0)
                .close()
                .move_to(cx - 5.0, cy - 1.5)
                .line_to(cx - 2.5, cy - 1.5)
                .move_to(cx - 0.5, cy - 1.5)
                .line_to(cx + 2.0, cy - 1.5)
                .move_to(cx + 4.0, cy - 1.5)
                .line_to(cx + 5.5, cy - 1.5)
                .move_to(cx - 4.0, cy + 2.0)
                .line_to(cx + 4.0, cy + 2.0);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Ocr => {
            // Viewfinder brackets + text line.
            path.move_to(cx - 7.5, cy - 3.5)
                .line_to(cx - 7.5, cy - 7.0)
                .line_to(cx - 3.5, cy - 7.0)
                .move_to(cx + 3.5, cy - 7.0)
                .line_to(cx + 7.5, cy - 7.0)
                .line_to(cx + 7.5, cy - 3.5)
                .move_to(cx - 7.5, cy + 3.5)
                .line_to(cx - 7.5, cy + 7.0)
                .line_to(cx - 3.5, cy + 7.0)
                .move_to(cx + 3.5, cy + 7.0)
                .line_to(cx + 7.5, cy + 7.0)
                .line_to(cx + 7.5, cy + 3.5)
                .move_to(cx - 4.0, cy)
                .line_to(cx + 4.0, cy);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Asr => {
            // Five vertical waveform bars.
            for (dx, half_h) in [(-6.4, 2.5), (-3.2, 6.0), (0.0, 8.0), (3.2, 5.0), (6.4, 3.0)] {
                path.move_to(cx + dx, cy - half_h).line_to(cx + dx, cy + half_h);
            }
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Translate => {
            // Bidirectional horizontal arrows.
            path.move_to(cx - 7.0, cy - 3.0)
                .line_to(cx + 7.0, cy - 3.0)
                .line_to(cx + 3.5, cy - 6.5)
                .move_to(cx + 7.0, cy - 3.0)
                .line_to(cx + 3.5, cy + 0.5)
                .move_to(cx + 7.0, cy + 3.5)
                .line_to(cx - 7.0, cy + 3.5)
                .line_to(cx - 3.5, cy)
                .move_to(cx - 7.0, cy + 3.5)
                .line_to(cx - 3.5, cy + 7.0);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Glossary => {
            // Open book / dictionary pages.
            path.move_to(cx, cy - 5.5)
                .line_to(cx, cy + 6.5)
                .move_to(cx, cy - 5.5)
                .cubic_to(cx - 3.0, cy - 7.0, cx - 6.0, cy - 7.0, cx - 7.5, cy - 5.5)
                .line_to(cx - 7.5, cy + 5.5)
                .cubic_to(cx - 5.0, cy + 4.5, cx - 2.0, cy + 5.0, cx, cy + 6.5)
                .move_to(cx, cy - 5.5)
                .cubic_to(cx + 3.0, cy - 7.0, cx + 6.0, cy - 7.0, cx + 7.5, cy - 5.5)
                .line_to(cx + 7.5, cy + 5.5)
                .cubic_to(cx + 5.0, cy + 4.5, cx + 2.0, cy + 5.0, cx, cy + 6.5);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::VoiceChanger => {
            // Three audio mixer sliders.
            for (dx, knob_y) in [(-5.5, -2.5), (0.0, 2.5), (5.5, -1.5)] {
                path.move_to(cx + dx, cy - 7.0).line_to(cx + dx, cy + 7.0);
                p.rounded(Rect::new(cx + dx - 2.0, cy + knob_y - 2.0, 4.0, 4.0), 2.0, color);
            }
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::TalkAi => {
            // Four-point sparkle star.
            path.move_to(cx, cy - 8.0)
                .cubic_to(cx + 1.0, cy - 1.5, cx + 1.5, cy - 1.0, cx + 8.0, cy)
                .cubic_to(cx + 1.5, cy + 1.0, cx + 1.0, cy + 1.5, cx, cy + 8.0)
                .cubic_to(cx - 1.0, cy + 1.5, cx - 1.5, cy + 1.0, cx - 8.0, cy)
                .cubic_to(cx - 1.5, cy - 1.0, cx - 1.0, cy - 1.5, cx, cy - 8.0)
                .close();
            p.fill_path(&path, FillRule::NonZero, color.alpha(0.25));
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Voicevox => {
            // Speech bubble with waveform bars inside.
            path.move_to(cx - 7.0, cy - 5.5)
                .line_to(cx + 7.0, cy - 5.5)
                .line_to(cx + 7.0, cy + 3.5)
                .line_to(cx - 1.0, cy + 3.5)
                .line_to(cx - 5.0, cy + 7.0)
                .line_to(cx - 5.0, cy + 3.5)
                .line_to(cx - 7.0, cy + 3.5)
                .close()
                .move_to(cx - 3.0, cy - 1.0)
                .line_to(cx - 3.0, cy + 0.5)
                .move_to(cx, cy - 2.8)
                .line_to(cx, cy + 1.5)
                .move_to(cx + 3.0, cy - 1.5)
                .line_to(cx + 3.0, cy + 0.8);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Irodori => {
            // Music/voice note with curved wave.
            path.move_to(cx - 2.0, cy + 5.0)
                .line_to(cx - 2.0, cy - 6.0)
                .line_to(cx + 6.0, cy - 7.5)
                .line_to(cx + 6.0, cy + 3.0);
            p.stroke_path(&path, stroke, color);
            p.rounded(Rect::new(cx - 6.2, cy + 2.5, 5.2, 4.4), 2.2, color);
            p.rounded(Rect::new(cx + 1.8, cy + 0.8, 5.2, 4.4), 2.2, color);
        }
        CardIconGlyph::Caption => {
            // Subtitle frame with two caption lines at bottom.
            path.move_to(cx - 8.0, cy - 5.5)
                .line_to(cx + 8.0, cy - 5.5)
                .line_to(cx + 8.0, cy + 5.5)
                .line_to(cx - 8.0, cy + 5.5)
                .close()
                .move_to(cx - 5.0, cy + 0.5)
                .line_to(cx + 2.0, cy + 0.5)
                .move_to(cx - 5.0, cy + 3.2)
                .line_to(cx + 5.0, cy + 3.2);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Chatbox => {
            // Chat bubble with send arrow.
            path.move_to(cx - 7.5, cy - 1.0)
                .line_to(cx + 7.5, cy - 6.0)
                .line_to(cx + 2.0, cy + 7.0)
                .line_to(cx - 1.0, cy + 1.0)
                .close()
                .move_to(cx - 1.0, cy + 1.0)
                .line_to(cx + 7.5, cy - 6.0);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::VirtualMic => {
            // Audio jack / virtual cable routing.
            path.move_to(cx - 7.0, cy - 4.0)
                .line_to(cx - 2.0, cy - 4.0)
                .cubic_to(cx + 2.0, cy - 4.0, cx - 2.0, cy + 4.0, cx + 2.0, cy + 4.0)
                .line_to(cx + 7.0, cy + 4.0)
                .move_to(cx + 4.5, cy + 1.5)
                .line_to(cx + 7.0, cy + 4.0)
                .line_to(cx + 4.5, cy + 6.5);
            p.stroke_path(&path, stroke, color);
            p.rounded(Rect::new(cx - 8.5, cy - 6.0, 4.0, 4.0), 2.0, color);
        }
        CardIconGlyph::SpeakerOut => {
            // Headphone / speaker monitor arc.
            path.move_to(cx - 6.5, cy + 2.0)
                .line_to(cx - 6.5, cy - 1.0)
                .cubic_to(cx - 6.5, cy - 7.5, cx + 6.5, cy - 7.5, cx + 6.5, cy - 1.0)
                .line_to(cx + 6.5, cy + 2.0);
            p.stroke_path(&path, stroke, color);
            p.rounded(Rect::new(cx - 8.2, cy + 0.5, 3.6, 6.2), 1.5, color);
            p.rounded(Rect::new(cx + 4.6, cy + 0.5, 3.6, 6.2), 1.5, color);
        }
        CardIconGlyph::SubtitleFile => {
            // Document outline with folded corner and text lines.
            path.move_to(cx - 5.5, cy - 7.5)
                .line_to(cx + 2.0, cy - 7.5)
                .line_to(cx + 6.0, cy - 3.5)
                .line_to(cx + 6.0, cy + 7.5)
                .line_to(cx - 5.5, cy + 7.5)
                .close()
                .move_to(cx + 2.0, cy - 7.5)
                .line_to(cx + 2.0, cy - 3.5)
                .line_to(cx + 6.0, cy - 3.5)
                .move_to(cx - 3.0, cy)
                .line_to(cx + 3.2, cy)
                .move_to(cx - 3.0, cy + 3.2)
                .line_to(cx + 2.2, cy + 3.2);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Plugin => {
            // Electric plug icon.
            path.move_to(cx - 3.0, cy - 7.5)
                .line_to(cx - 3.0, cy - 3.0)
                .move_to(cx + 3.0, cy - 7.5)
                .line_to(cx + 3.0, cy - 3.0)
                .move_to(cx - 5.5, cy - 3.0)
                .line_to(cx + 5.5, cy - 3.0)
                .line_to(cx + 5.5, cy + 0.5)
                .cubic_to(cx + 5.5, cy + 4.5, cx - 5.5, cy + 4.5, cx - 5.5, cy + 0.5)
                .close()
                .move_to(cx, cy + 4.0)
                .line_to(cx, cy + 7.5);
            p.stroke_path(&path, stroke, color);
        }
    }
}
