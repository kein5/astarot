//! Application icons for the shared node card.
pub use segal_cpui::node_card::*;
use cpui::{Color, LineCap, LineJoin, Path, Rect, StrokeStyle};

/// Vector icon glyph drawn inside the 38×38 header tile (1.6 px line art).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardIconGlyph {
    Mic,
    SpeakerListen,
    TextInput,
    FocusedTextInput,
    Ocr,
    Asr,
    Translate,
    Glossary,
    RateLimit,
    Debounce,
    TextReplace,
    TextTemplate,
    TextSplit,
    PhraseSource,
    Sleep,
    Counter,
    ToggleGate,
    Switch,
    LanguageDetect,
    RandomChoice,
    TriggerHotkey,
    TriggerInterval,
    TriggerAudioLevel,
    CaptionDelay,
    AudioGain,
    AudioDelay,
    AudioMixer,
    ScreenRegion,
    VoiceChanger,
    TalkAi,
    Speech,
    Caption,
    AvatarLink,
    Chatbox,
    Trimasel,
    VirtualMic,
    SpeakerOut,
    File,
    FileAppend,
    OscSend,
    Plugin,
}

/// The lines of an icon, given at its own size and drawn `zoom` times as large.
struct Lines {
    path: Path,
    center: (f32, f32),
    zoom: f32,
}

impl Lines {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        let (cx, cy) = self.center;
        (cx + (x - cx) * self.zoom, cy + (y - cy) * self.zoom)
    }

    fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
        self
    }

    fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
        self
    }

    fn cubic_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) -> &mut Self {
        let ((x1, y1), (x2, y2), (x, y)) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
        self
    }

    fn close(&mut self) -> &mut Self {
        self.path.close();
        self
    }
}

/// Draws a crisp 18×18 geometric line icon centered at `(cx, cy)` (1.6 px rounded strokes).
pub fn draw_kind_icon(p: &mut cpui::Painter<'_>, glyph: CardIconGlyph, center: (f32, f32), color: Color) {
    draw_kind_icon_zoomed(p, glyph, center, 1.0, color);
}

/// [`draw_kind_icon`], `zoom` times as large.
pub fn draw_kind_icon_zoomed(p: &mut cpui::Painter<'_>, glyph: CardIconGlyph, center: (f32, f32), zoom: f32, color: Color) {
    let (cx, cy) = center;
    let lines = || Lines { path: Path::new(), center, zoom };
    let place = |r: Rect| Rect::new(cx + (r.x - cx) * zoom, cy + (r.y - cy) * zoom, r.w * zoom, r.h * zoom);
    let stroke = StrokeStyle::new(1.6 * zoom).cap(LineCap::Round).join(LineJoin::Round);
    let mut path = lines();
    match glyph {
        CardIconGlyph::Mic => {
            // Capsule + stand arc + stem.
            p.rounded(place(Rect::new(cx - 3.2, cy - 8.0, 6.4, 10.0)), 3.2 * zoom, color.alpha(0.25));
            let mut cap = lines();
            cap.move_to(cx - 3.2, cy - 5.0)
                .line_to(cx - 3.2, cy - 1.0)
                .line_to(cx + 3.2, cy - 1.0)
                .line_to(cx + 3.2, cy - 5.0)
                .close();
            p.stroke_path(&cap.path, stroke, color);
            path.move_to(cx - 6.0, cy - 1.5)
                .cubic_to(cx - 6.0, cy + 4.5, cx + 6.0, cy + 4.5, cx + 6.0, cy - 1.5)
                .move_to(cx, cy + 3.5)
                .line_to(cx, cy + 7.5)
                .move_to(cx - 3.5, cy + 7.5)
                .line_to(cx + 3.5, cy + 7.5);
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::FocusedTextInput => {
            // A text field with an insertion caret.
            path.move_to(cx - 8.0, cy - 5.0)
                .line_to(cx + 8.0, cy - 5.0)
                .line_to(cx + 8.0, cy + 5.0)
                .line_to(cx - 8.0, cy + 5.0)
                .close()
                .move_to(cx - 5.0, cy)
                .line_to(cx, cy)
                .move_to(cx + 3.0, cy - 2.5)
                .line_to(cx + 3.0, cy + 2.5);
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::Asr => {
            // Five vertical waveform bars.
            for (dx, half_h) in [(-6.4, 2.5), (-3.2, 6.0), (0.0, 8.0), (3.2, 5.0), (6.4, 3.0)] {
                path.move_to(cx + dx, cy - half_h).line_to(cx + dx, cy + half_h);
            }
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::RateLimit => {
            // Hourglass throttle symbol.
            path.move_to(cx - 5.5, cy - 7.0)
                .line_to(cx + 5.5, cy - 7.0)
                .move_to(cx - 5.5, cy + 7.0)
                .line_to(cx + 5.5, cy + 7.0)
                .move_to(cx - 4.5, cy - 7.0)
                .line_to(cx + 4.5, cy + 7.0)
                .move_to(cx + 4.5, cy - 7.0)
                .line_to(cx - 4.5, cy + 7.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::Debounce => {
            // Filter funnel narrowing repeated pulses into a single output stem.
            path.move_to(cx - 6.5, cy - 6.5)
                .line_to(cx + 6.5, cy - 6.5)
                .line_to(cx + 1.5, cy + 0.5)
                .line_to(cx + 1.5, cy + 7.0)
                .line_to(cx - 1.5, cy + 5.0)
                .line_to(cx - 1.5, cy + 0.5)
                .close();
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::TextReplace => {
            // Two opposite replacement arrows.
            path.move_to(cx - 6.5, cy - 3.0)
                .line_to(cx + 6.5, cy - 3.0)
                .line_to(cx + 3.5, cy - 6.0)
                .move_to(cx + 6.5, cy + 3.0)
                .line_to(cx - 6.5, cy + 3.0)
                .line_to(cx - 3.5, cy + 6.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::TextTemplate => {
            // Curly braces `{}` for template placeholders.
            path.move_to(cx - 2.5, cy - 6.5)
                .line_to(cx - 5.0, cy - 6.5)
                .line_to(cx - 5.0, cy - 1.5)
                .line_to(cx - 7.0, cy)
                .line_to(cx - 5.0, cy + 1.5)
                .line_to(cx - 5.0, cy + 6.5)
                .line_to(cx - 2.5, cy + 6.5)
                .move_to(cx + 2.5, cy - 6.5)
                .line_to(cx + 5.0, cy - 6.5)
                .line_to(cx + 5.0, cy - 1.5)
                .line_to(cx + 7.0, cy)
                .line_to(cx + 5.0, cy + 1.5)
                .line_to(cx + 5.0, cy + 6.5)
                .line_to(cx + 2.5, cy + 6.5);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::TextSplit => {
            // Split line into two stacked segments with a dashed divider.
            path.move_to(cx - 6.5, cy - 5.0)
                .line_to(cx + 6.5, cy - 5.0)
                .move_to(cx - 7.0, cy)
                .line_to(cx - 2.0, cy)
                .move_to(cx + 2.0, cy)
                .line_to(cx + 7.0, cy)
                .move_to(cx - 6.5, cy + 5.0)
                .line_to(cx + 4.0, cy + 5.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::PhraseSource => {
            // Quote card emitting a preset line.
            path.move_to(cx - 6.5, cy - 5.5)
                .line_to(cx + 6.5, cy - 5.5)
                .line_to(cx + 6.5, cy + 4.5)
                .line_to(cx - 6.5, cy + 4.5)
                .close()
                .move_to(cx - 3.5, cy - 1.5)
                .line_to(cx + 3.5, cy - 1.5)
                .move_to(cx - 3.5, cy + 1.5)
                .line_to(cx + 1.5, cy + 1.5);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::Sleep => {
            // Clock face with hands.
            path.move_to(cx, cy - 7.0)
                .cubic_to(cx + 9.0, cy - 7.0, cx + 9.0, cy + 7.0, cx, cy + 7.0)
                .cubic_to(cx - 9.0, cy + 7.0, cx - 9.0, cy - 7.0, cx, cy - 7.0)
                .move_to(cx, cy - 4.0)
                .line_to(cx, cy)
                .line_to(cx + 3.5, cy + 2.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::Counter => {
            // Hash / tally grid `#`.
            path.move_to(cx - 2.5, cy - 6.5)
                .line_to(cx - 4.0, cy + 6.5)
                .move_to(cx + 4.0, cy - 6.5)
                .line_to(cx + 2.5, cy + 6.5)
                .move_to(cx - 6.5, cy - 2.2)
                .line_to(cx + 6.5, cy - 2.2)
                .move_to(cx - 6.5, cy + 2.2)
                .line_to(cx + 6.5, cy + 2.2);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::ToggleGate => {
            // Gate posts with hinged bar.
            path.move_to(cx - 6.0, cy - 6.5)
                .line_to(cx - 6.0, cy + 6.5)
                .move_to(cx + 6.0, cy - 6.5)
                .line_to(cx + 6.0, cy + 6.5)
                .move_to(cx - 6.0, cy)
                .line_to(cx + 4.5, cy - 4.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::Switch => {
            // Forking branch path splitting to two outputs.
            path.move_to(cx - 7.0, cy)
                .line_to(cx - 1.5, cy)
                .line_to(cx + 6.0, cy - 5.0)
                .move_to(cx - 1.5, cy)
                .line_to(cx + 6.0, cy + 5.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::LanguageDetect => {
            // Globe outline with meridian and equator.
            path.move_to(cx, cy - 7.0)
                .cubic_to(cx + 9.0, cy - 7.0, cx + 9.0, cy + 7.0, cx, cy + 7.0)
                .cubic_to(cx - 9.0, cy + 7.0, cx - 9.0, cy - 7.0, cx, cy - 7.0)
                .move_to(cx - 6.8, cy)
                .line_to(cx + 6.8, cy)
                .move_to(cx, cy - 7.0)
                .cubic_to(cx + 3.5, cy - 3.0, cx + 3.5, cy + 3.0, cx, cy + 7.0)
                .move_to(cx, cy - 7.0)
                .cubic_to(cx - 3.5, cy - 3.0, cx - 3.5, cy + 3.0, cx, cy + 7.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::RandomChoice => {
            // Die square with three diagonal pips.
            path.move_to(cx - 6.0, cy - 6.0)
                .line_to(cx + 6.0, cy - 6.0)
                .line_to(cx + 6.0, cy + 6.0)
                .line_to(cx - 6.0, cy + 6.0)
                .close();
            p.stroke_path(&path.path, stroke, color);
            for (dx, dy) in [(-3.0, -3.0), (0.0, 0.0), (3.0, 3.0)] {
                p.rounded(place(Rect::new(cx + dx - 1.1, cy + dy - 1.1, 2.2, 2.2)), 1.1 * zoom, color);
            }
        }
        CardIconGlyph::TriggerHotkey => {
            // Keycap outline with lightning trigger spark.
            path.move_to(cx - 6.5, cy - 5.5)
                .line_to(cx + 6.5, cy - 5.5)
                .line_to(cx + 6.5, cy + 5.5)
                .line_to(cx - 6.5, cy + 5.5)
                .close()
                .move_to(cx + 1.0, cy - 3.0)
                .line_to(cx - 1.5, cy + 0.5)
                .line_to(cx + 1.5, cy + 0.5)
                .line_to(cx - 1.0, cy + 3.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::TriggerInterval => {
            // Stopwatch circle with top crown and tick hand.
            path.move_to(cx - 2.5, cy - 7.5)
                .line_to(cx + 2.5, cy - 7.5)
                .move_to(cx, cy - 5.5)
                .cubic_to(cx + 8.0, cy - 5.5, cx + 8.0, cy + 7.0, cx, cy + 7.0)
                .cubic_to(cx - 8.0, cy + 7.0, cx - 8.0, cy - 5.5, cx, cy - 5.5)
                .move_to(cx, cy - 2.0)
                .line_to(cx, cy + 1.0)
                .line_to(cx + 3.0, cy + 1.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::TriggerAudioLevel => {
            // Rising audio level bars with horizontal threshold line.
            path.move_to(cx - 6.5, cy - 1.0)
                .line_to(cx + 6.5, cy - 1.0)
                .move_to(cx - 4.5, cy + 6.0)
                .line_to(cx - 4.5, cy + 2.0)
                .move_to(cx, cy + 6.0)
                .line_to(cx, cy - 3.0)
                .move_to(cx + 4.5, cy + 6.0)
                .line_to(cx + 4.5, cy - 6.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::CaptionDelay => {
            // Subtitle box with small delay arrow.
            path.move_to(cx - 7.0, cy - 5.0)
                .line_to(cx + 7.0, cy - 5.0)
                .line_to(cx + 7.0, cy + 4.5)
                .line_to(cx - 7.0, cy + 4.5)
                .close()
                .move_to(cx - 4.0, cy)
                .line_to(cx + 3.5, cy)
                .line_to(cx + 1.5, cy - 2.2)
                .move_to(cx + 3.5, cy)
                .line_to(cx + 1.5, cy + 2.2);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::AudioGain => {
            // Volume cone with plus/boost bar.
            path.move_to(cx - 6.5, cy - 2.0)
                .line_to(cx - 3.0, cy - 2.0)
                .line_to(cx + 0.5, cy - 5.5)
                .line_to(cx + 0.5, cy + 5.5)
                .line_to(cx - 3.0, cy + 2.0)
                .line_to(cx - 6.5, cy + 2.0)
                .close()
                .move_to(cx + 3.5, cy)
                .line_to(cx + 7.5, cy)
                .move_to(cx + 5.5, cy - 2.0)
                .line_to(cx + 5.5, cy + 2.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::AudioDelay => {
            // Stepped echo waveform lines.
            path.move_to(cx - 6.0, cy - 6.0)
                .line_to(cx - 6.0, cy + 6.0)
                .move_to(cx - 1.5, cy - 4.5)
                .line_to(cx - 1.5, cy + 4.5)
                .move_to(cx + 3.0, cy - 3.0)
                .line_to(cx + 3.0, cy + 3.0)
                .move_to(cx + 6.5, cy - 1.5)
                .line_to(cx + 6.5, cy + 1.5);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::AudioMixer => {
            // Two input arrows merging into one audio stream.
            path.move_to(cx - 6.5, cy - 4.5)
                .line_to(cx - 1.0, cy - 4.5)
                .line_to(cx + 1.5, cy)
                .line_to(cx + 6.5, cy)
                .move_to(cx - 6.5, cy + 4.5)
                .line_to(cx - 1.0, cy + 4.5)
                .line_to(cx + 1.5, cy)
                .move_to(cx + 4.0, cy - 2.5)
                .line_to(cx + 6.5, cy)
                .line_to(cx + 4.0, cy + 2.5);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::ScreenRegion => {
            // Dashed-corner crop viewfinder rectangle.
            path.move_to(cx - 6.5, cy - 2.5)
                .line_to(cx - 6.5, cy - 6.5)
                .line_to(cx - 2.5, cy - 6.5)
                .move_to(cx + 2.5, cy - 6.5)
                .line_to(cx + 6.5, cy - 6.5)
                .line_to(cx + 6.5, cy - 2.5)
                .move_to(cx + 6.5, cy + 2.5)
                .line_to(cx + 6.5, cy + 6.5)
                .line_to(cx + 2.5, cy + 6.5)
                .move_to(cx - 2.5, cy + 6.5)
                .line_to(cx - 6.5, cy + 6.5)
                .line_to(cx - 6.5, cy + 2.5);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::VoiceChanger => {
            // Three audio mixer sliders.
            for (dx, knob_y) in [(-5.5, -2.5), (0.0, 2.5), (5.5, -1.5)] {
                path.move_to(cx + dx, cy - 7.0).line_to(cx + dx, cy + 7.0);
                p.rounded(place(Rect::new(cx + dx - 2.0, cy + knob_y - 2.0, 4.0, 4.0)), 2.0 * zoom, color);
            }
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::TalkAi => {
            // A round bubble with a face: someone to talk with.
            path.move_to(cx - 4.8, cy + 4.6)
                .cubic_to(cx - 9.6, cy + 1.2, cx - 8.4, cy - 7.8, cx, cy - 7.8)
                .cubic_to(cx + 10.0, cy - 7.8, cx + 10.0, cy + 6.2, cx, cy + 6.2)
                .cubic_to(cx - 0.8, cy + 6.2, cx - 1.6, cy + 6.1, cx - 2.3, cy + 5.9)
                .line_to(cx - 6.4, cy + 7.8)
                .close()
                .move_to(cx - 2.5, cy - 3.0)
                .line_to(cx - 2.5, cy - 2.2)
                .move_to(cx + 2.5, cy - 3.0)
                .line_to(cx + 2.5, cy - 2.2)
                .move_to(cx - 3.0, cy + 0.9)
                .cubic_to(cx - 1.6, cy + 2.9, cx + 1.6, cy + 2.9, cx + 3.0, cy + 0.9);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::Speech => {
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
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::AvatarLink => {
            path.move_to(cx - 3.5, cy - 4.0)
                .cubic_to(cx - 3.5, cy - 9.0, cx + 3.5, cy - 9.0, cx + 3.5, cy - 4.0)
                .cubic_to(cx + 3.5, cy + 1.0, cx - 3.5, cy + 1.0, cx - 3.5, cy - 4.0)
                .move_to(cx - 7.0, cy + 7.0)
                .cubic_to(cx - 7.0, cy, cx + 7.0, cy, cx + 7.0, cy + 7.0);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::Trimasel => {
            path.move_to(cx - 7.0, cy - 6.0).line_to(cx + 7.0, cy - 6.0)
                .move_to(cx, cy - 6.0).line_to(cx, cy + 6.0)
                .move_to(cx + 3.0, cy + 2.0).line_to(cx + 5.0, cy + 4.0).line_to(cx + 9.0, cy);
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
            p.rounded(place(Rect::new(cx - 8.5, cy - 6.0, 4.0, 4.0)), 2.0 * zoom, color);
        }
        CardIconGlyph::SpeakerOut => {
            // Headphone / speaker monitor arc.
            path.move_to(cx - 6.5, cy + 2.0)
                .line_to(cx - 6.5, cy - 1.0)
                .cubic_to(cx - 6.5, cy - 7.5, cx + 6.5, cy - 7.5, cx + 6.5, cy - 1.0)
                .line_to(cx + 6.5, cy + 2.0);
            p.stroke_path(&path.path, stroke, color);
            p.rounded(place(Rect::new(cx - 8.2, cy + 0.5, 3.6, 6.2)), 1.5 * zoom, color);
            p.rounded(place(Rect::new(cx + 4.6, cy + 0.5, 3.6, 6.2)), 1.5 * zoom, color);
        }
        CardIconGlyph::File => {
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
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::FileAppend => {
            // Document outline with plus sign for local append.
            path.move_to(cx - 5.5, cy - 7.5)
                .line_to(cx + 2.0, cy - 7.5)
                .line_to(cx + 6.0, cy - 3.5)
                .line_to(cx + 6.0, cy + 7.5)
                .line_to(cx - 5.5, cy + 7.5)
                .close()
                .move_to(cx - 2.5, cy + 2.0)
                .line_to(cx + 2.5, cy + 2.0)
                .move_to(cx, cy - 0.5)
                .line_to(cx, cy + 4.5);
            p.stroke_path(&path.path, stroke, color);
        }
        CardIconGlyph::OscSend => {
            // Local UDP packet / signal arrow.
            path.move_to(cx - 6.5, cy + 2.0)
                .line_to(cx + 5.5, cy - 4.0)
                .line_to(cx + 1.0, cy + 6.0)
                .line_to(cx - 1.0, cy + 1.5)
                .close();
            p.stroke_path(&path.path, stroke, color);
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
            p.stroke_path(&path.path, stroke, color);
        }
    }
}
