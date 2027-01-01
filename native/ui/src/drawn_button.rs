//! Buttons with a face CPUI's own button cannot draw, such as the caps of a hotkey.
//!
//! A real button takes pointer and keyboard input, draws the focus ring and supplies the
//! accessible name. A canvas paints the face over the button.

use cpui::{Color, Font, FontWeight, Painter, Rect, Response, Sizing, Theme, Ui};
use segal_cpui::SegalTheme;

/// Draws `face` over `button` in a box `width` by `height`. The button fills the box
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
        let base = ui.theme();
        let clear = |color: Color| color.alpha(0.0);
        let unpainted = Theme {
            foreground: clear(base.foreground),
            muted_foreground: clear(base.muted_foreground),
            muted: clear(base.muted),
            secondary: clear(base.secondary),
            ..base
        };
        let response = ui.with_theme(unpainted, button);
        // CPUI's toggle replaces the muted color's alpha on hover, even when it starts at zero.
        ui.canvas(Sizing::FILL, height).pointer_events_none().paint(face);
        response
    })
}

/// The room between two caps.
const CAP_GAP: f32 = 4.0;
/// The room beside a cap's words, as in CPUI's own caps (`Ui::kbd`), which Quick Chat's window has.
const CAP_PADDING: f32 = 5.0;
/// How much higher a cap is than its words are large, as in CPUI's own caps. Neither grows with the
/// scale of the app: only the words do.
const CAP_ROOM: f32 = 8.0;

/// How strongly a cap tints what it lies on. A tint of the words' color shows on the row's own
/// ground, on its ground under the pointer and on that of the row in use alike.
const CAP_TINT: f32 = 0.14;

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
            Self::Keys(_) => Font::ui(theme.typography.description).weight(FontWeight::MEDIUM),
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
                let caps: f32 = keys.iter().map(|key| cap_width(theme, measure(key))).sum();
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
                let cap = cap_height(theme).min(height);
                let top = ((height - cap) * 0.5).floor();
                let mut x = CAP_GAP * factor;
                for key in *keys {
                    let words = painter.measure(font, key).ceil();
                    let w = cap_width(theme, words);
                    painter.rounded(Rect::new(x, top, w, cap), theme.radii.small, p.text.alpha(if dimmed { CAP_TINT * 0.5 } else { CAP_TINT }));
                    let at = (x + ((w - words) * 0.5).floor(), top + ((cap - line) * 0.5).floor());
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

fn cap_height(theme: &SegalTheme) -> f32 {
    (theme.typography.description + CAP_ROOM).round()
}

/// At least as wide as high: a single letter's cap is square.
fn cap_width(theme: &SegalTheme, words: f32) -> f32 {
    (words + 2.0 * CAP_PADDING).max(cap_height(theme)).round()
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

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::accesskit::Role;
    use cpui::{App, Context, Offscreen};
    use segal_cpui::{contrast_ratio, tint_over};

    /// CPUI's own caps in a row, and the width of the button's face for the same keys.
    struct Caps {
        theme: SegalTheme,
        factor: f32,
        keys: Vec<String>,
        face: f32,
    }

    impl App for Caps {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.face = HotkeyFace::Keys(&self.keys).width(ui, &self.theme, self.factor);
            ui.row().gap(CAP_GAP * self.factor).children(|ui| {
                for key in &self.keys {
                    ui.kbd(key);
                }
            });
        }
    }

    #[test]
    fn the_caps_of_a_hotkey_have_the_size_of_the_apps_other_caps() {
        for scale in [100, 125, 150, 200] {
            let theme = SegalTheme::lilac().with_ui_scaling(scale);
            let factor = scale as f32 / 100.;
            let keys = ["Ctrl", "Shift", "Q"].map(str::to_owned).to_vec();
            let mut caps = Caps { theme, factor, keys, face: 0. };
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut target = Offscreen::new(900., 200., 1.).unwrap();
            for _ in 0..2 {
                let _ = ctx.frame(&mut target, &mut caps);
            }
            let nodes = ctx.accessibility().nodes;
            let own: Vec<_> = nodes.iter().filter(|(_, n)| n.role() == Role::Label && n.value().is_some_and(|v| caps.keys.iter().any(|k| k == v)))
                .filter_map(|(_, n)| n.bounds()).collect();
            assert_eq!(own.len(), 3, "{scale}%");
            assert!((own[0].height() as f32 - cap_height(&theme)).abs() <= 1., "{scale}% {own:?} {}", cap_height(&theme));
            assert_eq!(own[2].width().round(), own[2].height().round(), "{scale}%: one letter's cap is square");
            let row = (own[2].x1 - own[0].x0) as f32 + 2. * CAP_GAP * factor;
            // Each of the three may be rounded, and each measured width too.
            assert!((caps.face - row).abs() <= 6., "{scale}% {} {row}", caps.face);
        }
    }

    /// A cap keeps its shape and its words stay readable on every ground a row of settings has:
    /// its own, the one under the pointer and the one of the row in use.
    #[test]
    fn a_cap_stands_out_on_every_ground_of_its_row_in_every_theme() {
        for preset in segal_cpui::themes::ALL_PRESETS {
            let p = SegalTheme::from_colors(preset.colors).palette;
            for ground in [p.surface, p.secondary_hover, p.selected] {
                let cap = tint_over(p.text.alpha(CAP_TINT), ground);
                assert!(contrast_ratio(cap, ground) > 1.2, "{} {ground:?} {}", preset.id, contrast_ratio(cap, ground));
                assert!(contrast_ratio(p.text, cap) > 4.5, "{} {ground:?} {}", preset.id, contrast_ratio(p.text, cap));
            }
        }
    }
}
