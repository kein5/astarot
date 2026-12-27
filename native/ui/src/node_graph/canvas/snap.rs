//! Node origins are integers in graph space. Measure the attraction on the screen so
//! zooming in still allows small adjustments. Never feed a snapped point back into a drag.
use super::{Camera, Color, GRID_SPACING, Rect};

#[derive(Clone, Copy)]
pub(super) struct Position {
    pub xy: [i32; 2],
    guides: [Option<f32>; 2],
    grid: [bool; 2],
}

impl Position {
    pub fn paint(self, ui: &mut cpui::Ui<'_>, camera: Camera, view: Rect, color: Color) {
        // Each moving mark invalidates just its own strip of the canvas.
        let mut mark = |r: Rect, ink| {
            ui.stack().absolute().left(r.x).top(r.y).w(r.w).h(r.h).bg(ink).children(|_| {});
        };
        let (w, h) = (view.w, view.h);
        let (x, y) = camera.graph_to_local(self.xy[0] as f32, self.xy[1] as f32);
        for axis in 0..2 {
            let vertical = axis == 0;
            if let Some(line) = self.guides[axis] {
                let at = if vertical { camera.pan_x } else { camera.pan_y } + line * camera.zoom;
                let rect = if vertical { Rect::new(at - 0.75, 0., 1.5, h) } else { Rect::new(0., at - 0.75, w, 1.5) };
                mark(rect, color.alpha(0.88));
            } else if self.grid[axis] {
                let tick = if vertical { Rect::new(x - 1., y - 9., 2., 18.) } else { Rect::new(x - 9., y - 1., 18., 2.) };
                mark(tick, color);
            } else {
                // Keep the widget order stable across snap transitions so CPUI
                // does not invalidate the full overlay when a mark disappears.
                mark(Rect::new(0., 0., 0., 0.), color);
            }
        }
    }
}

/// Match like edges or centers to the closest visible card on each axis. A grid
/// mark takes over only where there is no alignment, and only near the mark.
pub(super) fn position(raw: (f32, f32), size: (f32, f32), others: impl Iterator<Item = Rect>, zoom: f32, free: bool) -> Position {
    let mut result = Position { xy: [0; 2], guides: [None; 2], grid: [false; 2] };
    let mut distance = [(5. / zoom).min(10.); 2];
    let origin = [raw.0, raw.1];
    let mut target = origin;
    if !free {
        for card in others {
            for (axis, (at, length, own)) in [(card.x, card.w, size.0), (card.y, card.h, size.1)].into_iter().enumerate() {
                for fraction in [0., 0.5, 1.] {
                    let line = at + fraction * length;
                    let candidate = line - fraction * own;
                    let delta = (candidate - origin[axis]).abs();
                    if delta < distance[axis] {
                        distance[axis] = delta;
                        target[axis] = candidate;
                        result.guides[axis] = Some(line);
                    }
                }
            }
        }
        for (axis, value) in target.iter_mut().enumerate() {
            let mark = (*value / GRID_SPACING).round() * GRID_SPACING;
            if result.guides[axis].is_none() && (mark - *value).abs() <= (2. / zoom).min(4.) {
                *value = mark;
                result.grid[axis] = true;
            }
        }
    }
    result.xy = target.map(|v| v.round().clamp(-50_000., 50_000.) as i32);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_resized_edges_and_centers_before_grid_or_hold_shift_for_exact_motion() {
        let card = Rect::new(23., 44., 300., 180.);
        let place = |x, y, free| position((x, y), (280., 100.), [card].into_iter(), 1., free);
        let edge = place(40., 122., false);
        assert_eq!(edge.xy, [43, 124]);
        assert_eq!(edge.guides, [Some(323.), Some(224.)]);
        assert_eq!(place(32., 82., false).xy, [33, 84]);
        assert_eq!(place(40., 122., true).xy, [40, 122]);
        assert_eq!(place(-39., 67., false).xy, [-40, 67]);
        assert_eq!(position((26., 44.), (280., 100.), [card].into_iter(), 2., false).xy, [26, 44]);
    }
}
