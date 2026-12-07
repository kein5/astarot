//! Boundary for the window work a custom title bar needs from the OS.
//!
//! CPUI draws the title bar; this is what CPUI 0.1.4 cannot do for it: hit testing that lets the
//! OS move, resize and snap the window, hiding the window, and a close request that takes the
//! same path as Alt+F4. The Windows implementation lives in `astarot-app`. When CPUI grows these,
//! the implementation can go and the callers stay.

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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
}

/// Asks for a frame from any thread, when what [`WindowChrome::sync`] returns has changed.
pub type ChromeWaker = Arc<dyn Fn() + Send + Sync>;

/// OS window work for a title bar the app draws itself.
pub trait WindowChrome: Send + Sync {
    /// Called once a frame from the UI thread: tells where the title bar is and returns what the
    /// pointer did on its buttons.
    fn sync(&self, metrics: ChromeMetrics, waker: &ChromeWaker) -> ChromeInput;
    /// Asks the window to close as Alt+F4 does, so that `App::close_requested` decides. Returns
    /// `false` when there is no such path here: the caller then asks `close_requested` itself.
    fn request_close(&self) -> bool;
    /// Hides the window and keeps it alive. Returns whether it is hidden.
    fn hide_window(&self) -> bool;
    /// Asks a hidden or minimized window to show itself again and come to the front. Returns
    /// whether there is a window that was asked. Never waits for the window: it may be called
    /// from any thread, also while the window's own thread is busy.
    fn show_window(&self) -> bool;
    /// Whether the window is minimized now. `None` where this cannot be told.
    fn is_minimized(&self) -> Option<bool> {
        None
    }
}

/// No OS work: CPUI's own pointer drives the title bar, and closing quits.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopWindowChrome;

impl WindowChrome for NoopWindowChrome {
    fn sync(&self, _metrics: ChromeMetrics, _waker: &ChromeWaker) -> ChromeInput {
        ChromeInput::default()
    }

    fn request_close(&self) -> bool {
        false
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
        assert!(!chrome.request_close());
        assert!(!chrome.hide_window());
        assert!(!chrome.show_window());
    }
}
