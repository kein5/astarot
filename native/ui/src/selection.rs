use std::time::Duration;

use cpui::{MotionEffect, Response, Ui};
use segal_cpui::{MotionCurve, SegalTheme};

/// Segal's sidebar rows do not take custom faces. Keep our painted rows and
/// their focus targets still, and slide only the selection between them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Selection {
    last: Option<cpui::Id>,
    target: f32,
    travel: Option<(Duration, f32)>,
}

impl Selection {
    fn position(&mut self, now: Duration, seconds: f32) -> f32 {
        let Some((start, from)) = self.travel else { return self.target };
        let elapsed = now.saturating_sub(start).as_secs_f32();
        if elapsed >= seconds {
            self.travel = None;
            return self.target;
        }
        from + (self.target - from) * MotionCurve::EaseOutQuint.sample(elapsed / seconds)
    }

    fn offset(&mut self, now: Duration, seconds: f32, target: f32, changed: bool) -> f32 {
        if self.target != target {
            // Resizing or scrolling the same row should never start a slide.
            self.travel = (changed && seconds > 0.).then(|| (now, self.position(now, seconds)));
            self.target = target;
        }
        self.position(now, seconds) - target
    }

    fn movement(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, id: cpui::Id, target: f32) -> f32 {
        let changed = self.last.replace(id).is_some_and(|old| old != id);
        let seconds = if ui.theme().motion_enabled(MotionEffect::Feedback) {
            theme.motion.effective_normal()
        } else {
            0.
        };
        let offset = self.offset(ui.elapsed(), seconds, target, changed);
        if self.travel.is_some() {
            ui.request_repaint();
        }
        offset
    }

    pub(crate) fn row(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        selected: bool,
        draw: impl FnOnce(&mut Ui<'_>, bool) -> Response,
    ) -> Response {
        ui.stack().w_fill().children(|ui| {
            let previous = ui.local("page-row", || None::<(cpui::Id, f32)>);
            let mut dy = 0.;
            if selected {
                if let Some((id, y)) = previous {
                    dy = self.movement(ui, theme, id, y);
                } else {
                    *self = Self::default();
                }
            }
            let response = draw(ui, dy != 0.);
            let rect = response.rect();
            // A pointer already shows where the user chose to go. Start the selected
            // row in place next frame, just as when it first appears. Keyboard activation
            // keeps the slide and the widget's own focus ring.
            let pointer_click = response.clicked() && response.released();
            let measured = (rect.h > 0. && !pointer_click).then_some((response.id(), rect.y));
            ui.local_mut("page-row", || measured, |row| *row = measured);
            if dy != 0. {
                ui.row().absolute().top(0.).left(0.).w(rect.w).h(rect.h).offset(0., dy)
                    .rounded(theme.radii.control)
                    .bg(theme.palette.selected.alpha(0.36))
                    .border(1., theme.palette.primary.alpha(0.8));
            }
            response
        })
    }
}

/// Two pages within a setting. The page needs each response to restore
/// keyboard focus and reveal a search result, so keep CPUI's radio items.
pub(crate) fn tabs<V: Copy + PartialEq>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    value: &mut V,
    label: astarot_i18n::Key,
    hint: Option<astarot_i18n::Key>,
    items: [(V, astarot_i18n::Key); 2],
) -> [Response; 2] {
    ui.stack().children(|ui| {
        let initial = || (Selection::default(), [None::<(cpui::Id, cpui::Rect)>; 2]);
        let (mut slide, previous) = ui.local("page-tabs", initial);
        let mut colors = ui.theme();
        let index = usize::from(items[1].0 == *value);
        // Keep the same child order throughout the transition so keyboard
        // focus stays on the radio group. Only one card should be visible.
        ui.stack().absolute().inset(0.).children(|ui| {
            if let Some((id, rect)) = previous[index] {
                let dx = slide.movement(ui, theme, id, rect.x);
                if dx != 0. {
                    ui.row().absolute().inset(0.).bg(colors.muted).rounded(colors.radius);
                    ui.row().absolute().left(rect.x + dx).top(rect.y).w(rect.w).h(rect.h)
                        .rounded(colors.radius_sm).bg(colors.surface).shadow(4., 1., colors.shadow);
                    colors.muted = colors.muted.alpha(0.);
                    colors.surface = colors.surface.alpha(0.);
                    colors.shadow = colors.shadow.alpha(0.);
                }
            } else {
                slide = Selection::default();
            }
        });
        colors.motion = 0.;
        let mut buttons = None;
        ui.with_theme(colors, |ui| {
            let group = ui.segmented(value).small().aria_label(label);
            let group = if let Some(hint) = hint { group.aria_description(hint) } else { group };
            group.children(|group| {
                buttons = Some(items.map(|(value, title)| group.item(value, title).response()));
            });
        });
        let buttons = buttons.expect("segmented builds both tabs");
        let origin = ui.canvas(cpui::Sizing::FILL, cpui::Sizing::FILL).pointer_events_none().paint(|_| {}).rect();
        let measured = buttons.map(|button| {
            let mut rect = button.rect();
            rect.x -= origin.x;
            rect.y -= origin.y;
            (rect.w > 0. && rect.h > 0.).then_some((button.id(), rect))
        });
        ui.local_mut("page-tabs", initial, |state| *state = (slide, measured));
        buttons
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_switch_follows_segal_and_can_reverse_or_stop_immediately() {
        let mut slide = Selection::default();
        let motion = SegalTheme::default().motion;
        let seconds = motion.effective_normal();
        assert_eq!(seconds, 0.2);
        let at = Duration::from_millis;
        assert_eq!(slide.offset(at(0), seconds, 10., false), 0.);
        for (t, distance) in motion.selection_path(100.) {
            let now = Duration::from_secs_f32(t);
            let offset = slide.offset(now, seconds, 110., t == 0.);
            assert!((offset + 100. - distance).abs() < 0.001);
        }
        assert_eq!(slide.offset(at(300), seconds, 10., true), 100.);
        let halfway = slide.offset(at(400), seconds, 10., false);
        assert_eq!(halfway, 3.125);
        assert_eq!(slide.offset(at(400), seconds, 110., true), halfway - 100.);
        assert_eq!(slide.offset(at(410), 0., 110., false), 0.);
        assert_eq!(slide.offset(at(420), 0., 10., true), 0.);
        assert_eq!(slide.offset(at(430), seconds, 60., false), 0.);
    }
}
