//! Boundary for the window work a custom title bar needs from the OS.
//!
//! CPUI draws the title bar, and since 0.2.0 closes the window through `App::close_requested`,
//! opens the window menu and answers Alt+Space. This is what is left to the OS work: hit testing
//! that lets the OS move, resize and snap the window, the window menu on a right click on a
//! caption claimed by that hit testing, and hiding the window. The Windows implementation lives in
//! `astarot-app`. When CPUI grows these, the implementation can go and the callers stay.

use std::sync::Arc;

/// One of the three window buttons of the title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChromeButton {
    Minimize,
    Maximize,
    Close,
}

/// Where the title bar is, in logical pixels of the window's content. The buttons are flush right
/// in the order minimize, maximize, close.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromeMetrics {
    /// The bottom edge of the title bar from the top of the window, the frame's border included.
    pub bar_bottom: f32,
    /// The width of one window button.
    pub button_width: f32,
    /// The border drawn around the window: 0 while it is maximized.
    pub frame_inset: f32,
    /// Physical pixels per logical pixel.
    pub scale_factor: f32,
    /// The border's color as 0xRRGGBB. Where the OS draws a border of its own over the window
    /// (a rounded window on Windows 11), it is given this color.
    pub frame_color: u32,
}

/// A window's outer rectangle on the screen, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// What the pointer does on the window buttons, as the OS reports it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChromeInput {
    /// Whether the OS, not CPUI, delivers the pointer on the title bar: the title bar then draws
    /// hover and press from here.
    pub native_pointer: bool,
    /// Whether the OS rounds the window's corners: the border the app draws follows them.
    pub rounded_corners: bool,
    pub hovered: Option<ChromeButton>,
    pub pressed: Option<ChromeButton>,
    /// Buttons clicked since the last call, oldest first.
    pub clicked: Vec<ChromeButton>,
    /// Where the window is now, when it was moved or resized since the last call. Not reported
    /// while the window is minimized, nor for the place it was opened at.
    pub moved_to: Option<WindowRect>,
    /// Where a right click on the caption asked for the window menu, in logical pixels of the
    /// window: the title bar opens it with `Ui::show_window_menu`.
    pub window_menu: Option<(f32, f32)>,
}

/// Asks for a frame from any thread, when what [`WindowChrome::sync`] returns has changed.
pub type ChromeWaker = Arc<dyn Fn() + Send + Sync>;

/// OS window work for a title bar the app draws itself.
pub trait WindowChrome: Send + Sync {
    /// Called once a frame from the UI thread: tells where the title bar is and returns what the
    /// pointer did on its buttons.
    fn sync(&self, metrics: ChromeMetrics, waker: &ChromeWaker) -> ChromeInput;
    /// Hides the window and keeps it alive. Returns whether it is hidden.
    fn hide_window(&self) -> bool;
    /// Asks a hidden or minimized window to show itself again and come to the front. Returns
    /// whether there is a window that was asked. Never waits for the window: it may be called
    /// from any thread, also while the window's own thread is busy.
    fn show_window(&self) -> bool;
    /// Supplement CPUI focus when the desktop needs a separate activation request.
    fn request_focus(&self) {}
    /// Supplement CPUI on desktops where its window level request has no effect.
    fn set_always_on_top(&self, _enabled: bool) {}
    /// Whether the window is minimized now. `None` where this cannot be told.
    fn is_minimized(&self) -> Option<bool> {
        None
    }
    /// The primary monitor's work area (the screen less the taskbar), for a small window that
    /// opens in its middle or at its edge. `None` where this cannot be told: the system then
    /// places the window.
    fn work_area(&self) -> Option<WorkArea> {
        None
    }
}

/// A monitor's work area in physical pixels, with the monitor's scale (physical pixels per
/// logical pixel).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkArea {
    pub rect: WindowRect,
    pub scale: f64,
}

impl WorkArea {
    /// Where a window of `size` logical pixels stands in the middle of the area, in logical
    /// pixels of the area's monitor. A window larger than the area starts at its top left.
    pub fn centre(&self, size: (f32, f32)) -> (f32, f32) {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let (x, y) = (f64::from(self.rect.x) / scale, f64::from(self.rect.y) / scale);
        let (width, height) = (f64::from(self.rect.width) / scale, f64::from(self.rect.height) / scale);
        let left = x + ((width - f64::from(size.0)) / 2.0).max(0.0);
        let top = y + ((height - f64::from(size.1)) / 2.0).max(0.0);
        (left as f32, top as f32)
    }

    /// Where a window of `size` logical pixels stands in the area's bottom right corner, `gap`
    /// logical pixels in from both edges: beside the tray on Windows' usual taskbar. A window
    /// larger than the area starts at its top left.
    pub fn bottom_right(&self, size: (f32, f32), gap: (f32, f32)) -> (f32, f32) {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let (x, y) = (f64::from(self.rect.x) / scale, f64::from(self.rect.y) / scale);
        let (width, height) = (f64::from(self.rect.width) / scale, f64::from(self.rect.height) / scale);
        let left = x + (width - f64::from(size.0) - f64::from(gap.0)).max(0.0);
        let top = y + (height - f64::from(size.1) - f64::from(gap.1)).max(0.0);
        (left as f32, top as f32)
    }
}

/// No OS work: CPUI's own pointer drives the title bar.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopWindowChrome;

impl WindowChrome for NoopWindowChrome {
    fn sync(&self, _metrics: ChromeMetrics, _waker: &ChromeWaker) -> ChromeInput {
        ChromeInput::default()
    }

    fn hide_window(&self) -> bool {
        false
    }

    fn show_window(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_chrome_leaves_everything_to_the_caller() {
        let chrome = NoopWindowChrome;
        let waker: ChromeWaker = Arc::new(|| {});
        let metrics = ChromeMetrics {
            bar_bottom: 35.0,
            button_width: 44.0,
            frame_inset: 1.0,
            scale_factor: 1.0,
            frame_color: 0x4e3d5d,
        };
        assert_eq!(chrome.sync(metrics, &waker), ChromeInput::default());
        assert!(!chrome.hide_window());
        assert!(!chrome.show_window());
        assert_eq!(chrome.work_area(), None);
    }

    #[test]
    fn a_window_stands_in_the_middle_of_the_work_area_in_logical_pixels() {
        let area = WorkArea { rect: WindowRect { x: 0, y: 0, width: 1920, height: 1040 }, scale: 1.0 };
        assert_eq!(area.centre((480.0, 160.0)), (720.0, 440.0));
        // A monitor to the right at 125%: its own logical pixels.
        let right = WorkArea { rect: WindowRect { x: 1920, y: 0, width: 2560, height: 1520 }, scale: 1.25 };
        assert_eq!(right.centre((480.0, 160.0)), (1536.0 + 784.0, 528.0));
        // Larger than the area: at its top left, not off it.
        assert_eq!(area.centre((4000.0, 3000.0)), (0.0, 0.0));
    }

    #[test]
    fn a_window_stands_in_the_bottom_right_corner_of_the_work_area() {
        let area = WorkArea { rect: WindowRect { x: 0, y: 0, width: 1920, height: 1040 }, scale: 1.0 };
        assert_eq!(area.bottom_right((340.0, 420.0), (12.0, 52.0)), (1568.0, 568.0));
        let right = WorkArea { rect: WindowRect { x: 1920, y: 0, width: 2560, height: 1520 }, scale: 1.25 };
        assert_eq!(right.bottom_right((340.0, 420.0), (12.0, 52.0)), (1536.0 + 1696.0, 744.0));
        assert_eq!(area.bottom_right((4000.0, 3000.0), (12.0, 52.0)), (0.0, 0.0));
    }
}
