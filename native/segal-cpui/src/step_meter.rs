//! A quiet, determinate readout for a short sequence of steps.
use crate::SegalTheme;
use cpui::{Font, Rect, Response, Sizing, Ui, accesskit::Role};

/// Show completed steps without animation. The caller supplies the localized name.
/// An empty sequence has no progress, so render only the count in that case.
/// Put a separate, labelled action beside the meter to open details.
pub fn step_meter(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, completed: usize, total: usize) -> Response {
    let completed = completed.min(total);
    let count = format!("{completed}/{total}");
    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
    let colors = theme.palette;
    let font = Font::ui(13. * scale);
    let meter =
        ui.canvas(Sizing::FILL, 24. * scale).aria_role(Role::ProgressIndicator).aria_label(label).aria_value(&count);
    let meter = if total == 0 { meter } else { meter.aria_range(completed as f64, 0., total as f64) };
    meter.paint(|p| {
        let (width, height) = p.size();
        let x = (width - p.measure(font, &count)).max(0.);
        let y = height / 2.;
        let ink = if total > 0 && completed == total { colors.success } else { colors.primary_hover };
        let span = x - 10. * scale;
        // Too narrow for a bar: the count stands alone, in the middle.
        let x = if span < 10. { x / 2. } else { x };
        p.text(font, (x, y - 7. * scale), &count, colors.secondary_text);
        if total == 0 || span < 10. {
            return;
        }
        let r = 1.5 * scale;
        p.rounded(Rect::new(0., y - r, span, r * 2.), r, colors.track);
        if completed > 0 {
            p.rounded(Rect::new(0., y - r, span * (completed as f32 / total as f32), r * 2.), r, ink);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct Example(SegalTheme, usize, usize);
    impl App for Example {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            step_meter(ui, &self.0, "Preparation", self.1, self.2);
        }
    }

    #[test]
    fn readout_has_the_same_label_and_progress_at_all_widths() {
        for (scale, width) in [(100, 230.), (200, 280.), (200, 66.)] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(scale);
            let mut target = Offscreen::new(width, 64., 1.).unwrap();
            let mut ctx = Context::new(theme.to_cpui_theme());
            for (done, total) in [(0, 4), (2, 4), (4, 4), (5, 4), (0, 0)] {
                let mut app = Example(theme, done, total);
                ctx.frame(&mut target, &mut app);
                let tree = ctx.accessibility();
                let node = tree.nodes.iter().map(|(_, n)| n).find(|n| n.role() == Role::ProgressIndicator).unwrap();
                assert_eq!(node.label(), Some("Preparation"));
                assert_eq!(node.value(), Some(format!("{}/{}", done.min(total), total).as_str()));
                assert_eq!(node.numeric_value(), (total > 0).then_some(done.min(total) as f64));
            }
        }
    }
}
