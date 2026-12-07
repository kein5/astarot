//! Where a window goes when it is opened: at its saved place, or centred the first time.
//!
//! One rule for every shell that opens a window from `MAIN_WINDOW_GEOMETRY` or
//! `SETTINGS_WINDOW_GEOMETRY`: the Tauri app (`src-tauri/src/window_placement.rs`) and the CPUI
//! app (`native/app/src/window_geometry.rs`) both ask [`place`], so a window saved by one opens
//! at the same place in the other. The rules are the ones the UI used
//! (`src-ui/logics/common/useWindow.ts`, `windowGeometry.ts`), except that a first launch is
//! centred on its monitor instead of put at the top left.

use super::bootstrap::{BUILT_IN_GEOMETRY, WindowGeometry};

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn contains(&self, x: i32, y: i32) -> bool {
        i64::from(x) >= i64::from(self.x)
            && i64::from(y) >= i64::from(self.y)
            && i64::from(x) < i64::from(self.x) + i64::from(self.width)
            && i64::from(y) < i64::from(self.y) + i64::from(self.height)
    }
}

/// A monitor: its whole area, the part the taskbar leaves free, and its display scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub bounds: Rect,
    pub work_area: Rect,
    pub scale: f64,
}

/// Where the window goes. `fallback` is the monitor used when the saved place is on none of
/// `monitors` (a monitor unplugged since) and on a first launch: the one the window is on.
/// `None` when no monitor is known; the window then stays where it was made.
pub fn place(saved: Option<WindowGeometry>, monitors: &[Monitor], fallback: Option<Monitor>) -> Option<WindowGeometry> {
    let first = saved.is_none_or(|geometry| geometry == BUILT_IN_GEOMETRY);
    let geometry = saved.unwrap_or(BUILT_IN_GEOMETRY);
    let monitor = if first {
        fallback.or_else(|| monitors.first().copied())?
    } else {
        monitors.iter().copied().find(|m| m.bounds.contains(geometry.x, geometry.y)).or(fallback).or_else(|| monitors.first().copied())?
    };
    // The first window keeps clear of the taskbar; a saved one keeps to the monitor's bounds.
    let area = if first { monitor.work_area } else { monitor.bounds };
    let scale = if first && monitor.scale > 1.0 { monitor.scale } else { 1.0 };
    let size = |value: u32, limit: u32| ((f64::from(value) * scale).round() as u32).min(limit).max(1);
    let width = size(geometry.width, area.width);
    let height = size(geometry.height, area.height);
    let clamp = |at: i32, length: u32, start: i32, span: u32| -> i32 {
        let end = i64::from(start) + i64::from(span) - i64::from(length);
        (i64::from(at).min(end).max(i64::from(start))) as i32
    };
    let (x, y) = if first {
        (
            area.x + (area.width.saturating_sub(width) / 2) as i32,
            area.y + (area.height.saturating_sub(height) / 2) as i32,
        )
    } else {
        (clamp(geometry.x, width, area.x, area.width), clamp(geometry.y, height, area.y, area.height))
    };
    Some(WindowGeometry { x, y, width, height })
}

/// The monitor a window at `geometry` is on, as [`place`] finds it: the one that holds its top
/// left corner.
pub fn monitor_of(geometry: WindowGeometry, monitors: &[Monitor]) -> Option<Monitor> {
    monitors.iter().copied().find(|m| m.bounds.contains(geometry.x, geometry.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }
    const fn g(x: i32, y: i32, width: u32, height: u32) -> WindowGeometry {
        WindowGeometry { x, y, width, height }
    }
    const MAIN: Monitor = Monitor { bounds: rect(0, 0, 1920, 1080), work_area: rect(0, 0, 1920, 1040), scale: 1.0 };
    const RIGHT: Monitor = Monitor { bounds: rect(1920, 0, 1280, 800), work_area: rect(1920, 0, 1280, 760), scale: 1.25 };

    #[test]
    fn a_first_launch_is_centred_in_the_work_area_and_sized_in_css_pixels() {
        assert_eq!(place(None, &[MAIN], Some(MAIN)), Some(g(525, 193, 870, 654)));
        assert_eq!(place(Some(BUILT_IN_GEOMETRY), &[MAIN], Some(MAIN)), Some(g(525, 193, 870, 654)));
        // 870x654 CSS pixels are 1088x818 at 125%; the height stops at the taskbar.
        assert_eq!(place(None, &[MAIN, RIGHT], Some(RIGHT)), Some(g(1920 + 96, 0, 1088, 760)));
    }

    #[test]
    fn a_saved_geometry_is_restored_as_it_was() {
        assert_eq!(place(Some(g(40, 30, 870, 654)), &[MAIN, RIGHT], Some(MAIN)), Some(g(40, 30, 870, 654)));
        assert_eq!(place(Some(g(2000, 10, 700, 500)), &[MAIN, RIGHT], Some(MAIN)), Some(g(2000, 10, 700, 500)));
        // The top left of the monitor, once saved, is kept (it is not the built-in geometry).
        assert_eq!(place(Some(g(0, 0, 1088, 818)), &[MAIN], Some(MAIN)), Some(g(0, 0, 1088, 818)));
    }

    #[test]
    fn a_saved_place_off_every_monitor_comes_back_onto_one() {
        // The right monitor was unplugged: onto the one the window is on, inside its bounds.
        assert_eq!(place(Some(g(2500, 300, 870, 654)), &[MAIN], Some(MAIN)), Some(g(1920 - 870, 300, 870, 654)));
        assert_eq!(place(Some(g(-5000, -5000, 870, 654)), &[MAIN], Some(MAIN)), Some(g(0, 0, 870, 654)));
        // Hanging over the bottom right edge, and larger than the monitor.
        assert_eq!(place(Some(g(1500, 900, 870, 654)), &[MAIN], Some(MAIN)), Some(g(1050, 426, 870, 654)));
        assert_eq!(place(Some(g(10, 10, 4000, 3000)), &[MAIN], Some(MAIN)), Some(g(0, 0, 1920, 1080)));
    }

    #[test]
    fn without_a_monitor_the_window_stays_where_it_was_made() {
        assert_eq!(place(Some(g(40, 30, 870, 654)), &[], None), None);
        // Without the window's own monitor, the first one listed is used.
        assert_eq!(place(None, &[MAIN], None), Some(g(525, 193, 870, 654)));
    }

    #[test]
    fn a_window_is_on_the_monitor_that_holds_its_top_left_corner() {
        assert_eq!(monitor_of(g(40, 30, 870, 654), &[MAIN, RIGHT]), Some(MAIN));
        assert_eq!(monitor_of(g(1920, 0, 870, 654), &[MAIN, RIGHT]), Some(RIGHT));
        assert_eq!(monitor_of(g(-10, 0, 870, 654), &[MAIN, RIGHT]), None);
    }
}
