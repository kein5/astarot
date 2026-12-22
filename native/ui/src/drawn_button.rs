//! Buttons with a face CPUI's own button cannot draw, such as the caps of a hotkey.
//!
//! The face is painted, and a real button without paint of its own lies over it: it takes the
//! pointer and the keyboard, draws the focus ring, and is what assistive technology reads.

use cpui::{Color, Font, Painter, Rect, Response, Sizing, Theme, Ui};
use segal_cpui::SegalTheme;

/// Draws `face` in a box `width` by `height`, and `button` over it. The button fills the box
/// when it is declared with the same height and `w_fill`.
pub(crate) fn drawn_button(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    (width, height): (Sizing, f32),
    face: impl FnOnce(&mut Painter<'_>),
    button: impl FnOnce(&mut Ui<'_>) -> Response,
) -> Response {
    let hover = theme.palette.secondary_hover;
    let radius = ui.theme().radius;
    ui.stack().w(width).h(height).rounded(radius).hover(|style| style.bg(hover)).children(|ui| {
        ui.canvas(Sizing::FILL, height).paint(face);
        let base = ui.theme();
        let clear = |color: Color| color.alpha(0.0);
        let unpainted = Theme {
            foreground: clear(base.foreground),
            muted_foreground: clear(base.muted_foreground),
            muted: clear(base.muted),
            secondary: clear(base.secondary),
            ..base
        };
        ui.with_theme(unpainted, button)
    })
}

/// The room between two caps.
const CAP_GAP: f32 = 4.0;
/// The room beside a cap's words.
const CAP_PADDING: f32 = 7.0;
/// How far a cap's lower edge shows: thicker than the others, so that it stands up as a key.
const CAP_EDGE: f32 = 3.0;

/// What a hotkey's button shows.
pub(crate) enum HotkeyFace<'a> {
    /// The keys, each on a cap of its own.
    Keys(&'a [String]),
    /// No key is set: quiet words.
    Unassigned(&'a str),
    /// The button waits for keys: words in a dashed frame.
    Waiting(&'a str),
}

impl HotkeyFace<'_> {
    fn font(&self, theme: &SegalTheme) -> Font {
        match self {
            Self::Keys(_) => Font::mono(theme.typography.description),
            Self::Unassigned(_) | Self::Waiting(_) => Font::ui(theme.typography.readout),
        }
    }

    /// How wide the face is, at the UI scaling `factor`.
    pub(crate) fn width(&self, ui: &mut Ui<'_>, theme: &SegalTheme, factor: f32) -> f32 {
        let font = self.font(theme);
        let measure = |text: &str| ui.font_system().measure(font, text).ceil();
        let margin = 2.0 * CAP_GAP * factor;
        match self {
            Self::Keys(keys) => {
                let caps: f32 = keys.iter().map(|key| cap_width(measure(key), factor)).sum();
                caps + CAP_GAP * factor * keys.len().saturating_sub(1) as f32 + margin
            }
            Self::Unassigned(words) => measure(words) + margin,
            Self::Waiting(words) => measure(words) + 2.0 * margin,
        }
    }

    pub(crate) fn paint(&self, painter: &mut Painter<'_>, theme: &SegalTheme, factor: f32, dimmed: bool) {
        let p = theme.palette;
        let shade = |color: Color| if dimmed { color.alpha(0.5) } else { color };
        let (width, height) = painter.size();
        let font = self.font(theme);
        let size = match self {
            Self::Keys(_) => theme.typography.description,
            Self::Unassigned(_) | Self::Waiting(_) => theme.typography.readout,
        };
        let line = size * 1.35;
        match self {
            Self::Keys(keys) => {
                let cap = (24.0 * factor).min(height);
                let top = ((height - cap) * 0.5).floor();
                let edge = CAP_EDGE * factor;
                let mut x = CAP_GAP * factor;
                for key in *keys {
                    let words = painter.measure(font, key).ceil();
                    let w = cap_width(words, factor);
                    painter.rounded(Rect::new(x, top, w, cap), 5.0 * factor, shade(p.field_border));
                    painter.rounded(Rect::new(x + 1.0, top + 1.0, w - 2.0, cap - 1.0 - edge), 4.0 * factor, shade(p.surface_elevated));
                    let at = (x + ((w - words) * 0.5).floor(), top + ((cap - edge - line) * 0.5).floor());
                    painter.text(font, at, key, shade(p.text));
                    x += w + CAP_GAP * factor;
                }
            }
            Self::Unassigned(words) => {
                let at = (CAP_GAP * factor, ((height - line) * 0.5).floor());
                painter.text(font, at, *words, shade(p.description_text));
            }
            Self::Waiting(words) => {
                dashed_frame(painter, Rect::new(0.5, 1.5, width - 1.0, height - 3.0), p.state_active);
                let at = (2.0 * CAP_GAP * factor, ((height - line) * 0.5).floor());
                painter.text(font, at, *words, p.text);
            }
        }
    }
}

fn cap_width(words: f32, factor: f32) -> f32 {
    (words + 2.0 * CAP_PADDING * factor).max(24.0 * factor).round()
}

fn dashed_frame(painter: &mut Painter<'_>, frame: Rect, color: Color) {
    const DASH: f32 = 5.0;
    const PERIOD: f32 = 9.0;
    let (right, bottom) = (frame.x + frame.w, frame.y + frame.h);
    let mut x = frame.x;
    while x < right {
        let end = (x + DASH).min(right);
        painter.line((x, frame.y), (end, frame.y), 1.0, color);
        painter.line((x, bottom), (end, bottom), 1.0, color);
        x += PERIOD;
    }
    let mut y = frame.y;
    while y < bottom {
        let end = (y + DASH).min(bottom);
        painter.line((frame.x, y), (frame.x, end), 1.0, color);
        painter.line((right, y), (right, end), 1.0, color);
        y += PERIOD;
    }
}
