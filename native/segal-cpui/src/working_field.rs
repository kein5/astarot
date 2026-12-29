//! What a choice field shows while the thing it chooses is on its way: a turning ring, the words
//! and how far it is, on the field itself. A thin bar along its lower edge moves with the work.
//! The field keeps its height, so that nothing under it moves when the work starts and ends.

use cpui::accesskit::Role;
use cpui::{Color, ColorStop, GradientShape, Rect, Sizing, Theme, Ui};

use crate::state_mark::{ItemMark, mark_turn, paint_item_mark};
use crate::tokens::SegalTheme;

/// The work a field waits for.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldWork {
    /// What is done, as "Downloading the model…".
    pub words: String,
    /// How far it is, from 0 to 1. `None` where nobody can tell.
    pub fraction: Option<f32>,
    /// `words` with how far it is, to show: "Downloading the model… (45%)".
    pub with_amount: Option<String>,
    /// Whether it brings what this field chooses. The words then stand in the place of the value.
    /// A field that only waits for other work keeps its value, and has the ring beside it.
    pub own: bool,
}

/// The bar at the lower edge.
const BAR: f32 = 2.;
/// The part of the bar that is lit, or that the light on it takes, and how long it crosses.
const SEGMENT: f32 = 0.4;
const PERIOD: f32 = 1.6;
/// The room at the right end of a field, for its arrow.
const ARROW: f32 = 28.;

/// Draws `field`, a choice field as wide as its container, and `work` on it. The caller disables the field while it takes no choice.
pub fn working_field<R>(ui: &mut Ui<'_>, theme: &SegalTheme, work: Option<&FieldWork>, field: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let base = ui.theme();
    let own = work.is_some_and(|work| work.own);
    let (result, response) = ui.stack().w_fill().children_with_response(|ui| {
        // The words of the work stand where the value does.
        let under = if own { Theme { foreground: base.foreground.alpha(0.), ..base } } else { base };
        let result = ui.with_theme(under, field);
        if let Some(work) = work {
            face(ui, theme, &base, work);
        }
        result
    });
    if let Some(work) = work.filter(|work| !work.own) {
        ui.tooltip(&response, &work.words);
    }
    result
}

fn face(ui: &mut Ui<'_>, theme: &SegalTheme, base: &Theme, work: &FieldWork) {
    let side = (base.font_size * 0.95).round();
    let turn = mark_turn(ui, theme, ItemMark::Starting);
    let ring = |ui: &mut Ui<'_>| {
        ui.canvas(side, side).paint(|p| paint_item_mark(p, theme, ItemMark::Starting, (0., 0.), side, turn));
    };
    let line = ui.row().w_fill().h_fill().pl(base.spacing * 1.5).pr(ARROW).gap(theme.spacing.small).items_center();
    if !work.own {
        line.justify_end().children(ring);
        return;
    }
    line.children(|ui| {
        ring(ui);
        // Said once and not again with each step: the bar has the amount.
        ui.text(work.with_amount.as_ref().unwrap_or(&work.words)).truncate().aria_role(Role::Status).aria_label(&work.words).text_size(base.font_size).text_color(theme.palette.text);
    });
    let fraction = work.fraction.map(|fraction| ui.animate("work-done", fraction.clamp(0., 1.)));
    let at = if theme.motion.continuous_enabled(ui) {
        ui.request_repaint();
        (ui.elapsed().as_secs_f32() / PERIOD).fract()
    } else {
        0.5
    };
    let bar = ui.column().w_fill().h_fill().px(base.radius).pb(1.).justify_end();
    bar.children(|ui| {
        let canvas = ui.canvas(Sizing::FILL, BAR).aria_role(Role::ProgressIndicator).aria_label(&work.words);
        let canvas = match work.fraction {
            Some(fraction) => canvas.aria_range(f64::from((fraction * 100.).round()), 0., 100.),
            None => canvas,
        };
        canvas.paint(|p| {
            let (w, h) = p.size();
            let lit = theme.palette.state_active;
            p.rounded(Rect::new(0., 0., w, h), h / 2., theme.palette.track);
            match fraction {
                // The part that is done, and a light that runs along it.
                Some(done) => {
                    let done = (w * done).max(h);
                    p.rounded(Rect::new(0., 0., done, h), h / 2., lit);
                    let light = lit.mix(theme.palette.text, 0.7);
                    sweep(p, done, h, at, light);
                }
                None => sweep(p, w, h, at, lit),
            }
        });
    });
}

/// A light that crosses the first `w` pixels of the bar and fades to both its sides. `at` is how
/// far it is, from just outside the left end to just outside the right one.
fn sweep(p: &mut cpui::Painter<'_>, w: f32, h: f32, at: f32, color: Color) {
    let length = w * SEGMENT;
    let start = at * (w + length) - length;
    let (left, right) = (start.max(0.), (start + length).min(w));
    if right - left < 1. {
        return;
    }
    // The strength of the light at the ends of what is seen of it, and at its middle.
    let strength = |x: f32| (1. - ((x - start) / length * 2. - 1.).abs()).clamp(0., 1.);
    let place = |x: f32| (x - left) / (right - left);
    let middle = (start + length / 2.).clamp(left, right);
    let stops = [left, middle, right].map(|x| ColorStop::new(color.alpha(color.a * strength(x)), place(x)));
    p.fill_gradient(Rect::new(left, 0., right - left, h), h / 2., GradientShape::Linear(90.), &stops);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, accesskit::Node};
    use std::time::{Duration, Instant};

    struct Form {
        theme: SegalTheme,
        work: Option<FieldWork>,
    }

    impl App for Form {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            ui.column().fill().bg(theme.palette.surface).p(16.).gap(8.).children(|ui| {
                working_field(ui, &theme, self.work.as_ref(), |ui| {
                    ui.select(&mut "model", &[("model", "Model A")]).w_fill().disabled(self.work.is_some()).aria_label("Model").response()
                });
                ui.button("After");
            });
        }
    }

    fn work(fraction: Option<f32>, own: bool) -> FieldWork {
        FieldWork { words: "Downloading".into(), fraction, with_amount: fraction.map(|part| format!("Downloading ({}%)", (part * 100.) as u32)), own }
    }

    struct Stage {
        ctx: Context,
        target: Offscreen,
        form: Form,
        start: Instant,
    }

    impl Stage {
        fn new(theme: SegalTheme, work: Option<FieldWork>) -> Self {
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            Self { ctx, target: Offscreen::new(320., 140., 1.).unwrap(), form: Form { theme, work }, start: Instant::now() }
        }

        /// The pixels at `ms`, and whether another display-synced frame was asked for.
        fn at(&mut self, ms: u64) -> (Vec<u32>, bool) {
            self.ctx.input.time = Some(self.start + Duration::from_millis(ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.form);
            let out = self.ctx.frame(&mut self.target, &mut self.form);
            assert_eq!(out.wake, None);
            (self.target.snapshot().pixels.to_vec(), out.repaint)
        }

        fn node(&mut self, role: Role) -> Option<Node> {
            self.ctx.accessibility().nodes.into_iter().map(|(_, node)| node).find(|node| node.role() == role)
        }

        fn top_after(&mut self) -> f64 {
            self.node(Role::Button).and_then(|node| node.bounds()).expect("the button under the field").y0
        }
    }

    #[test]
    fn nothing_moves_when_the_work_starts_and_ends() {
        for percent in [100, 200] {
            let theme = SegalTheme::lilac().with_ui_scaling(percent);
            let places: Vec<f64> = [None, Some(work(None, true)), Some(work(Some(0.45), true)), Some(work(None, false))].into_iter().map(|work| {
                let mut stage = Stage::new(theme, work);
                stage.at(0);
                stage.top_after()
            }).collect();
            assert!(places.iter().all(|place| *place == places[0]), "{percent}%: {places:?}");
        }
    }

    #[test]
    fn the_bar_goes_with_the_work_and_keeps_moving() {
        let mut stage = Stage::new(SegalTheme::lilac(), Some(work(Some(0.2), true)));
        let (first, wakes) = stage.at(0);
        assert!(wakes && stage.at(400).0 != first, "the light runs along the part that is done");
        for part in [0.2, 0.7] {
            stage.form.work = Some(work(Some(part), true));
            stage.at(1000);
            let bar = stage.node(Role::ProgressIndicator).expect("the bar");
            assert_eq!(bar.numeric_value(), Some(f64::from((part * 100.).round())));
        }
        stage.form.work = Some(work(None, true));
        stage.at(2000);
        assert_eq!(stage.node(Role::ProgressIndicator).expect("the bar").numeric_value(), None, "nobody knows how far it is");
        stage.form.work = None;
        stage.at(3000);
        assert!(stage.node(Role::ProgressIndicator).is_none());
    }

    #[test]
    fn less_motion_leaves_a_still_bar() {
        let mut stage = Stage::new(SegalTheme::lilac().with_reduced_motion(true), Some(work(None, true)));
        let (first, wakes) = stage.at(0);
        assert!(!wakes);
        assert_eq!(stage.at(700).0, first);
    }

    #[test]
    fn unfocused_window_pauses_the_bar() {
        let mut stage = Stage::new(SegalTheme::lilac(), Some(work(None, true)));
        stage.ctx.set_window_focused(false);
        let (first, repaints) = stage.at(0);
        assert!(!repaints);
        assert_eq!(stage.at(700).0, first);
    }

    #[test]
    fn a_field_that_waits_for_other_work_keeps_its_value() {
        let mut stage = Stage::new(SegalTheme::lilac(), Some(work(None, false)));
        stage.at(0);
        assert!(stage.node(Role::Status).is_none() && stage.node(Role::ProgressIndicator).is_none());
        assert_eq!(stage.node(Role::ComboBox).expect("the field").value(), Some("Model A"));
    }
}
