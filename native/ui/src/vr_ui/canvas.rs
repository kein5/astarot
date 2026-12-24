//! A page drawn into memory for the overlay inside VR. The laser is its pointer.
use std::time::{Duration, Instant};

use astarot_core::vr_overlay::panes::{PaneInput, Picture};
use cpui::{App, Context, FontSet, Offscreen};
use segal_cpui::SegalTheme;

/// How many pixels of the picture stand for one of the page. The lenses show a page larger than a
/// monitor does.
const SCALE: f32 = 2.;
/// How soon a page that moves is drawn again.
const NEXT_FRAME: Duration = Duration::from_millis(16);
/// The frames a page may ask for in a row before it waits its turn.
const FRAMES: usize = 4;

pub(super) struct Canvas {
    target: Offscreen,
    ctx: Context,
    size: (f32, f32),
    /// How round its corners are. Nothing it draws reaches past them, such as the shade behind a
    /// question, which fills the whole page.
    radius: f32,
    /// When it is to be drawn without anything new.
    wake: Option<Instant>,
    /// Whether it looks different from the last picture that was taken.
    changed: bool,
    /// The state of the app it was last drawn with.
    pub drawn: Option<u64>,
}

impl Canvas {
    pub fn new(size: (f32, f32), radius: f32, theme: &SegalTheme, fonts: &FontSet) -> Result<Self, cpui::Error> {
        let mut ctx = Context::new(theme.to_cpui_theme());
        // The laser is on the page or it is not: no other window takes the focus from it.
        ctx.set_window_focused(true);
        Ok(Self { target: Offscreen::with_fonts(size.0, size.1, SCALE, fonts)?.transparent(true), ctx, size, radius, wake: None, changed: true, drawn: None })
    }

    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    pub fn wake(&self) -> Option<Instant> {
        self.wake
    }

    /// Whether it is to be drawn for `revision`. While nobody looks it keeps what it shows.
    pub fn is_due(&self, revision: u64, looked_at: bool, now: Instant) -> bool {
        self.drawn.is_none() || looked_at && (self.drawn != Some(revision) || self.wake.is_some_and(|wake| wake <= now))
    }

    /// Draws `app` until it is at rest. A press or a scroll is only in the first frame.
    pub fn draw(&mut self, app: &mut impl App, now: Instant) {
        self.wake = None;
        for frame in 1..=FRAMES {
            self.ctx.input.time = Some(now);
            let output = self.ctx.frame(&mut self.target, app);
            self.changed |= output.damaged > 0.;
            let input = &mut self.ctx.input;
            (input.pressed, input.released, input.cancel, input.scroll) = (false, false, false, 0.);
            self.wake = output.wake;
            if !output.repaint {
                break;
            }
            if frame == FRAMES {
                self.wake = Some(now + NEXT_FRAME);
            }
        }
    }

    /// Draws `app` with what the controller did on it.
    pub fn feed(&mut self, app: &mut impl App, input: PaneInput, now: Instant) {
        let place = |x: f64, y: f64| Some((x as f32 * self.size.0, y as f32 * self.size.1));
        let on = &mut self.ctx.input;
        match input {
            PaneInput::Move { x, y } => on.pointer = place(x, y),
            PaneInput::Down { x, y } => (on.pointer, on.pressed, on.down) = (place(x, y), true, true),
            PaneInput::Up { x, y } => (on.pointer, on.released, on.down) = (place(x, y), true, false),
            PaneInput::Scroll { x, y, by } => (on.pointer, on.scroll) = (place(x, y), by as f32 * self.size.1),
            PaneInput::Leave => {
                if on.down {
                    (on.cancel, on.released, on.down) = (true, true, false);
                    self.draw(app, now);
                }
                self.ctx.input.pointer = None;
            }
        }
        self.draw(app, now);
    }

    /// The page as it is now, when it looks different from the last time.
    pub fn take_picture(&mut self) -> Option<Picture> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        let shot = self.target.snapshot();
        let mut picture = Picture { rgba: straight_rgba(&shot.pixels), width: shot.width, height: shot.height };
        round_corners(&mut picture, self.radius * SCALE);
        Some(picture)
    }

    #[cfg(test)]
    pub fn again(&mut self) -> Picture {
        self.changed = true;
        self.take_picture().unwrap()
    }

    #[cfg(test)]
    pub fn context(&mut self) -> &mut Context {
        &mut self.ctx
    }
}

/// The colors of CPUI's pixels (`0xAARRGGBB`, already multiplied by their alpha) as SteamVR takes
/// them: not multiplied, so that a soft edge does not turn dark.
fn straight_rgba(pixels: &[u32]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &pixel in pixels {
        let [a, r, g, b] = pixel.to_be_bytes();
        let color = |c: u8| match a {
            0 | 255 => c,
            _ => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
        };
        rgba.extend([color(r), color(g), color(b), a]);
    }
    rgba
}

/// Clears what a picture has outside its round corners.
fn round_corners(picture: &mut Picture, radius: f32) {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let side = (radius.ceil() as usize).min(width / 2).min(height / 2);
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = (radius - x as f32 - 0.5, radius - y as f32 - 0.5);
            let inside = (radius - dx.hypot(dy) + 0.5).clamp(0., 1.);
            let most = (inside * 255.).round() as u8;
            for (x, y) in [(x, y), (width - 1 - x, y), (x, height - 1 - y), (width - 1 - x, height - 1 - y)] {
                let alpha = &mut picture.rgba[(y * width + x) * 4 + 3];
                *alpha = (*alpha).min(most);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::Ui;

    /// A page that asks for another frame `restless` times.
    struct Page {
        restless: usize,
        frames: usize,
        ground: cpui::Color,
    }

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.frames += 1;
            if self.restless > 0 {
                self.restless -= 1;
                ui.request_repaint();
            }
            ui.column().fill().bg(self.ground).children(|_| {});
        }
    }

    fn canvas() -> Canvas {
        Canvas::new((40., 40.), 8., &SegalTheme::default(), &FontSet::default()).unwrap()
    }

    #[test]
    fn a_page_is_drawn_until_it_rests_or_waits_its_turn() {
        let (mut canvas, now) = (canvas(), Instant::now());
        let mut page = Page { restless: 2, frames: 0, ground: cpui::Color::hex(0xffffff) };
        assert!(canvas.is_due(1, false, now), "it was never drawn");
        canvas.draw(&mut page, now);
        canvas.drawn = Some(1);
        assert_eq!((page.frames, canvas.wake()), (3, None));
        assert!(!canvas.is_due(1, true, now) && canvas.is_due(2, true, now) && !canvas.is_due(2, false, now));

        page.restless = usize::MAX;
        canvas.draw(&mut page, now);
        let wake = now + NEXT_FRAME;
        assert_eq!((page.frames, canvas.wake()), (3 + FRAMES, Some(wake)));
        assert!(!canvas.is_due(1, true, now) && canvas.is_due(1, true, wake) && !canvas.is_due(1, false, wake));
    }

    #[test]
    fn a_picture_is_taken_once_it_looks_different() {
        let (mut canvas, now) = (canvas(), Instant::now());
        let mut page = Page { restless: 0, frames: 0, ground: cpui::Color::hex(0xffffff) };
        canvas.draw(&mut page, now);
        let picture = canvas.take_picture().expect("the first");
        assert_eq!((picture.width, picture.height), (80, 80), "two pixels for one of the page");
        let alpha = |x: usize, y: usize| picture.rgba[(y * 80 + x) * 4 + 3];
        // The corner is as round on the picture as on the page: 16 of its pixels.
        assert_eq!((alpha(3, 3), alpha(6, 6), alpha(40, 40)), (0, 255, 255));
        canvas.draw(&mut page, now);
        assert!(canvas.take_picture().is_none(), "it looks the same");
        page.ground = cpui::Color::hex(0x000000);
        canvas.draw(&mut page, now);
        assert!(canvas.take_picture().is_some());
    }

    #[test]
    fn nothing_is_left_outside_the_round_corners() {
        let mut picture = Picture { rgba: vec![255; 40 * 30 * 4], width: 40, height: 30 };
        round_corners(&mut picture, 10.);
        let alpha = |x: usize, y: usize| picture.rgba[(y * 40 + x) * 4 + 3];
        for (x, y) in [(0, 0), (39, 0), (0, 29), (39, 29), (2, 2)] {
            assert_eq!(alpha(x, y), 0, "{x},{y}");
        }
        for (x, y) in [(20, 0), (0, 15), (39, 15), (20, 29), (5, 5)] {
            assert_eq!(alpha(x, y), 255, "{x},{y}");
        }
        let mut whole = 0.;
        for (x, y) in (0..30).flat_map(|y| (0..40).map(move |x| (x, y))) {
            whole += f64::from(alpha(x, y)) / 255.;
            assert!(alpha(x, y) == alpha(39 - x, y) && alpha(x, y) == alpha(x, 29 - y), "{x},{y}: the corners are alike");
        }
        // What is left of 40 by 30 after four corners of a circle of 10.
        let round = 40. * 30. - (4. - std::f64::consts::PI) * 100.;
        assert!((whole - round).abs() < 2., "{whole} {round}");
    }

    #[test]
    fn a_soft_edge_keeps_its_color() {
        // Opaque, clear, and a white that covers half.
        assert_eq!(straight_rgba(&[0xFF12_3456, 0x0000_0000, 0x8080_8080]), [0x12, 0x34, 0x56, 255, 0, 0, 0, 0, 255, 255, 255, 0x80]);
        assert_eq!(straight_rgba(&[0x8040_4040]), [128, 128, 128, 0x80], "to the nearest");
        // Rounding never leaves a color over its largest value.
        assert_eq!(straight_rgba(&[0x0303_0303]), [255, 255, 255, 3]);
    }
}
