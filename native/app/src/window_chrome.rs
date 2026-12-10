//! Windows work for the title bar ASTAROT draws itself (`segal_cpui::title_bar`).
//!
//! CPUI 0.1.4 opens a window without decorations but leaves these to the app, so they are done
//! here, on the window's own procedure, until CPUI can:
//!
//! - **Hit testing** (`WM_NCHITTEST`). The title bar answers as a caption and its buttons as
//!   caption buttons, so Windows moves, snaps and maximizes the window itself, and CPUI's own
//!   resize band (5 px, 14 px at the corners) no longer takes the top of the buttons. The top
//!   5 px of the bar and the corner's own 2 px still resize. The maximize button answers `HTMAXBUTTON`, which brings Windows 11's
//!   snap layouts.
//! - **The buttons' pointer.** A caption button gets no client mouse messages, so hover, press
//!   and click are followed here and handed to the title bar through [`WindowChrome::sync`].
//! - **The system menu.** Alt+Space goes to Windows instead of winit, which swallows it. A right
//!   click on the caption opens the same menu here: Windows does not do it for a caption that
//!   is only claimed by hit testing.
//! - **Round corners.** Windows 11 rounds a window without a frame only when asked
//!   (`DWMWA_WINDOW_CORNER_PREFERENCE`), and not while it is snapped; the title bar bends its
//!   border to match, and the
//!   border Windows draws over a rounded window gets the same color (`DWMWA_BORDER_COLOR`).
//! - **Hiding** the window (`SW_HIDE`), for closing to the tray, and showing it again, for the
//!   tray's "open".
//! - **One way to close.** The close button posts `WM_CLOSE`, as Alt+F4 and the system menu do,
//!   so `App::close_requested` decides for all of them.
//! - **The window's place.** The window is put where it was saved, to the pixel, when it is
//!   found, and each later move or resize is reported through [`WindowChrome::sync`] so the
//!   app can save it (`crate::window_geometry`).
//!
//! Everything is in [`win32`], behind [`astarot_platform::WindowChrome`]. Other systems keep the
//! system's decorations and get [`NoopWindowChrome`](astarot_platform::NoopWindowChrome).
//!
//! # What it touches of winit and CPUI
//!
//! It subclasses the window (`SetWindowSubclass`), so it sees each message before winit. It
//! answers only the messages listed in [`win32::chrome_proc`]; all others reach winit unchanged.
//! Three of them winit never sees: `WM_SYSKEYDOWN`, `WM_SYSCHAR` and `WM_SYSKEYUP` for Alt+Space.
//! CPUI is not told that the window is hidden; it draws again when the window is shown.

use std::sync::Arc;

use astarot_platform::{WindowChrome, WindowRect};

/// Whether ASTAROT draws its own title bar here. Windows only: Linux keeps the system's.
pub const CUSTOM_TITLE_BAR: bool = cfg!(windows);

/// The chrome of the main window, found by its `title` among the windows of the UI thread the
/// first time [`WindowChrome::sync`] runs. The window is then put at `opening`, if one is given.
pub fn main_window_chrome(title: &str, opening: Option<WindowRect>) -> Arc<dyn WindowChrome> {
    #[cfg(windows)]
    {
        let chrome = win32::Win32Chrome::for_title(title);
        Arc::new(match opening {
            Some(rect) => chrome.opening_at(rect),
            None => chrome,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (title, opening);
        Arc::new(astarot_platform::NoopWindowChrome)
    }
}

/// Where a point of the title bar's rows belongs. Pure, so it is tested without a window.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod hit {
    /// What a point in the window is, as far as the title bar decides it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Hit {
        /// Below the title bar or outside the window: not ours to say.
        Elsewhere,
        Caption,
        Minimize,
        Maximize,
        Close,
        Top,
        Left,
        TopLeft,
        TopRight,
    }

    /// The title bar in physical pixels of the window's client area.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Layout {
        /// Rows above this are the title bar. 0: not known yet.
        pub bar_bottom: i32,
        pub button_width: i32,
        /// The border on the right of the close button, which is the close button's to hit.
        pub frame_inset: i32,
        /// How far from the top a press resizes the window instead of moving it.
        pub top_band: i32,
        /// How far from the left a press resizes the window.
        pub side_band: i32,
        /// How far from the corner, along an edge, a press resizes by the corner.
        pub corner: i32,
        /// The square at the top right corner that resizes instead of closing.
        pub close_corner: i32,
    }

    /// CPUI's band on the left, right and bottom edges, in logical pixels: kept on the left of
    /// the title bar, where CPUI no longer gets the pointer.
    pub const SIDE_BAND: f32 = 5.0;
    /// CPUI's reach of a corner along an edge, in logical pixels.
    pub const CORNER: f32 = 14.0;
    /// The band at the top of the title bar that resizes, in logical pixels: as wide as CPUI's
    /// on the other edges.
    pub const TOP_BAND: f32 = 5.0;
    /// The square at the top right corner that resizes by that corner, in logical pixels. The
    /// close button gives up this much and no more: a press a little inside the corner closes.
    pub const CLOSE_CORNER: f32 = 2.0;

    impl Layout {
        pub fn new(bar_bottom: f32, button_width: f32, frame_inset: f32, scale: f32) -> Self {
            let px = |logical: f32| (logical * scale).round() as i32;
            Self {
                bar_bottom: px(bar_bottom),
                button_width: px(button_width),
                frame_inset: px(frame_inset),
                top_band: px(TOP_BAND).max(1),
                side_band: px(SIDE_BAND).max(1),
                corner: px(CORNER).max(1),
                close_corner: px(CLOSE_CORNER).max(1),
            }
        }
    }

    /// What the point (`x`, `y`) of a client area `width` wide is. `resizable` is false while
    /// the window is maximized: no band resizes it then, and the buttons reach the screen's edge.
    pub fn test(layout: Layout, width: i32, x: i32, y: i32, resizable: bool) -> Hit {
        if layout.bar_bottom <= 0 || y < 0 || y >= layout.bar_bottom || x < 0 || x >= width {
            return Hit::Elsewhere;
        }
        // The very corner resizes, as a window's corner does.
        if resizable && x >= width - layout.close_corner && y < layout.close_corner {
            return Hit::TopRight;
        }
        // Otherwise the buttons win over every band: the top of each button is the button.
        let buttons_right = width - layout.frame_inset;
        let from_right = (buttons_right - 1 - x).max(0) / layout.button_width.max(1);
        match from_right {
            0 => return Hit::Close,
            1 => return Hit::Maximize,
            2 => return Hit::Minimize,
            _ => {}
        }
        if resizable {
            if x < layout.side_band {
                return if y < layout.corner { Hit::TopLeft } else { Hit::Left };
            }
            if y < layout.top_band {
                return if x < layout.corner { Hit::TopLeft } else { Hit::Top };
            }
        }
        Hit::Caption
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// 860 px wide at 100%: bar 1 + 34, buttons 44, border 1.
        fn layout() -> Layout {
            Layout::new(35.0, 44.0, 1.0, 1.0)
        }

        #[test]
        fn buttons_take_their_whole_box_up_to_the_window_corner() {
            let l = layout();
            // The audit pressed 2 px from the top right corner and the window resized.
            assert_eq!(test(l, 860, 857, 2, true), Hit::Close);
            assert_eq!(test(l, 860, 857, 0, true), Hit::Close, "the top row left of the corner");
            assert_eq!(test(l, 860, 859, 2, true), Hit::Close, "the right column below the corner");
            // Only the corner's own 2 px square resizes.
            assert_eq!(test(l, 860, 859, 0, true), Hit::TopRight);
            assert_eq!(test(l, 860, 858, 1, true), Hit::TopRight);
            assert_eq!(test(l, 860, 815, 0, true), Hit::Close);
            assert_eq!(test(l, 860, 814, 0, true), Hit::Maximize);
            assert_eq!(test(l, 860, 771, 34, true), Hit::Maximize);
            assert_eq!(test(l, 860, 770, 0, true), Hit::Minimize);
            assert_eq!(test(l, 860, 727, 34, true), Hit::Minimize);
            assert_eq!(test(l, 860, 726, 17, true), Hit::Caption);
        }

        #[test]
        fn bar_moves_the_window_except_a_thin_band_at_the_top_and_left() {
            let l = layout();
            assert_eq!(test(l, 860, 400, 5, true), Hit::Caption);
            assert_eq!(test(l, 860, 400, 4, true), Hit::Top, "5 px, as on the other edges");
            assert_eq!(test(l, 860, 400, 0, true), Hit::Top);
            assert_eq!(test(l, 860, 13, 2, true), Hit::TopLeft);
            assert_eq!(test(l, 860, 14, 2, true), Hit::Top);
            assert_eq!(test(l, 860, 4, 13, true), Hit::TopLeft);
            assert_eq!(test(l, 860, 4, 14, true), Hit::Left);
            assert_eq!(test(l, 860, 5, 14, true), Hit::Caption);
        }

        #[test]
        fn maximized_window_has_no_bands() {
            let l = Layout::new(34.0, 44.0, 0.0, 1.0);
            assert_eq!(test(l, 1920, 0, 0, false), Hit::Caption);
            assert_eq!(test(l, 1920, 400, 0, false), Hit::Caption);
            assert_eq!(test(l, 1920, 1919, 0, false), Hit::Close, "the corner of the screen closes");
            assert_eq!(test(l, 1920, 1875, 33, false), Hit::Maximize);
        }

        #[test]
        fn below_the_bar_and_before_the_first_frame_nothing_is_claimed() {
            let l = layout();
            assert_eq!(test(l, 860, 400, 35, true), Hit::Elsewhere);
            assert_eq!(test(l, 860, 859, 35, true), Hit::Elsewhere, "CPUI resizes by the right edge");
            assert_eq!(test(l, 860, -1, 5, true), Hit::Elsewhere);
            assert_eq!(test(l, 860, 860, 5, true), Hit::Elsewhere);
            assert_eq!(test(Layout::default(), 860, 400, 5, true), Hit::Elsewhere);
        }

        #[test]
        fn layout_follows_the_display_scale() {
            let l = Layout::new(35.0, 44.0, 1.0, 1.25);
            assert_eq!((l.bar_bottom, l.button_width, l.frame_inset), (44, 55, 1));
            assert_eq!((l.top_band, l.side_band, l.corner, l.close_corner), (6, 6, 18, 3));
            assert_eq!(test(l, 1075, 1072, 2, true), Hit::TopRight);
            assert_eq!(test(l, 1075, 1071, 2, true), Hit::Close);
            assert_eq!(test(l, 1075, 1072, 3, true), Hit::Close);
            // 1075 px wide: close 1019..1075 with the border, maximize 964..1019, minimize 909..964.
            assert_eq!(test(l, 1075, 1019, 10, true), Hit::Close);
            assert_eq!(test(l, 1075, 1018, 10, true), Hit::Maximize);
            assert_eq!(test(l, 1075, 963, 10, true), Hit::Minimize);
            assert_eq!(test(l, 1075, 908, 10, true), Hit::Caption);
        }

        #[test]
        fn window_narrower_than_its_buttons_is_all_buttons() {
            let l = Layout::new(35.0, 44.0, 1.0, 1.0);
            assert_eq!(test(l, 100, 0, 10, true), Hit::Minimize);
            assert_eq!(test(l, 100, 99, 10, true), Hit::Close);
        }
    }
}

#[cfg(windows)]
pub mod win32 {
    use std::sync::{Arc, Mutex, MutexGuard};

    use astarot_platform::{ChromeButton, ChromeInput, ChromeMetrics, ChromeWaker, WindowChrome, WindowRect};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_SPACE,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, EnableMenuItem, EnumThreadWindows, GetClientRect, GetSystemMenu, GetWindowRect, SWP_NOACTIVATE,
        SWP_NOZORDER, SetWindowPos, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_WINDOWPOSCHANGED,
        GetWindowTextLengthW, GetWindowTextW, HTCAPTION, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsIconic,
        IsZoomed, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED, PostMessageW, RegisterWindowMessageW, SC_CLOSE, SC_MAXIMIZE,
        SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, SIZE_MINIMIZED, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        SetMenuDefaultItem, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_CLOSE, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
        WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEHOVER, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
        WM_NCRBUTTONDBLCLK, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_SHOWWINDOW, WM_SIZE, WM_SYSCHAR,
        WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use super::hit::{self, Hit, Layout};

    /// Tells this subclass from any other on the window.
    const SUBCLASS_ID: usize = 0x4153_5452; // "ASTR"
    /// Bit 29 of a key message's `lParam`: Alt is down.
    const ALT_DOWN: LPARAM = 1 << 29;

    #[derive(Default)]
    struct State {
        /// The window, once found and subclassed. 0 before that and after it is destroyed.
        hwnd: isize,
        /// Whether Windows rounds the window's corners at our asking (Windows 11).
        rounded: bool,
        /// The color last given to the border Windows draws over a rounded window, as 0xRRGGBB.
        frame_color: Option<u32>,
        /// How often the window was hidden: a request to show it counts only if none came since.
        hides: usize,
        /// The request to show the window that `show_window` made and the window has not seen
        /// yet: how often the window had been hidden when it was made.
        pending_show: Option<usize>,
        layout: Layout,
        hovered: Option<ChromeButton>,
        pressed: Option<ChromeButton>,
        clicked: Vec<ChromeButton>,
        waker: Option<ChromeWaker>,
        /// Where to put the window when it is found.
        opening: Option<WindowRect>,
        /// Whether the user is dragging the window or one of its edges: its place is read once,
        /// when the drag ends.
        sizing: bool,
        /// The window's rectangle as last read, minimized states left out.
        rect: Option<WindowRect>,
        /// The rectangle to report at the next `sync`: the window moved or was resized.
        moved_to: Option<WindowRect>,
    }

    struct Shared {
        /// The title of the window to find, as UTF-16.
        title: Vec<u16>,
        state: Mutex<State>,
    }

    impl Shared {
        /// Never held across a call into Windows: a call may send the window a message, which
        /// comes back in here.
        fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        fn hwnd(&self) -> Option<HWND> {
            let hwnd = self.state().hwnd;
            (hwnd != 0).then_some(hwnd as HWND)
        }

        /// Changes what the pointer does on the buttons and, if that changed anything, asks for
        /// a frame.
        fn update(&self, change: impl FnOnce(&mut State)) {
            let waker = {
                let mut state = self.state();
                let before = (state.hovered, state.pressed, state.clicked.len());
                change(&mut state);
                let after = (state.hovered, state.pressed, state.clicked.len());
                (before != after).then(|| state.waker.clone()).flatten()
            };
            if let Some(wake) = waker {
                wake();
            }
        }
    }

    /// The Windows implementation of [`WindowChrome`].
    pub struct Win32Chrome {
        shared: Arc<Shared>,
    }

    impl Win32Chrome {
        /// For the window titled `title` on the thread that first calls [`WindowChrome::sync`].
        pub fn for_title(title: &str) -> Self {
            Self {
                shared: Arc::new(Shared {
                    title: title.encode_utf16().collect(),
                    state: Mutex::new(State::default()),
                }),
            }
        }

        /// Puts the window at `rect` when it is found: its outer rectangle in physical pixels.
        #[must_use]
        pub fn opening_at(self, rect: WindowRect) -> Self {
            self.shared.state().opening = Some(rect);
            self
        }

        /// Subclasses `hwnd`, which must belong to the calling thread. Returns whether it did.
        ///
        /// # Safety
        ///
        /// `hwnd` must be a window of the calling thread.
        pub unsafe fn attach(&self, hwnd: HWND) -> bool {
            if self.shared.hwnd().is_some() {
                return false;
            }
            // Before the subclass sees the window's messages: opening at the saved place is no
            // move to report. CPUI was asked for the same place in its own logical pixels,
            // which lands beside it where monitors differ in scale.
            let opening = self.shared.state().opening.take();
            if let Some(rect) = opening {
                // Twice at most. A move onto a monitor of another scale makes winit size the
                // window anew inside the first call, to keep its logical size, which may leave
                // it a pixel beside the saved one. By the second call the scale is the
                // monitor's, and the rectangle is taken as it is.
                for _ in 0..2 {
                    if window_rect(hwnd) == Some(rect) {
                        break;
                    }
                    unsafe {
                        SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            rect.x,
                            rect.y,
                            rect.width as i32,
                            rect.height as i32,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
            }
            let rect = window_rect(hwnd);
            // The window keeps one reference, given back in `WM_NCDESTROY`.
            let reference = Arc::into_raw(Arc::clone(&self.shared));
            let installed =
                unsafe { SetWindowSubclass(hwnd, Some(chrome_proc), SUBCLASS_ID, reference as usize) };
            if installed == 0 {
                drop(unsafe { Arc::from_raw(reference) });
                return false;
            }
            // Windows 11 leaves a window without a frame square unless asked; older versions
            // refuse the attribute and the border stays square.
            let preference = DWMWCP_ROUND;
            let rounded = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    (&raw const preference).cast(),
                    std::mem::size_of_val(&preference) as u32,
                )
            } >= 0;
            let mut state = self.shared.state();
            (state.hwnd, state.rounded, state.rect) = (hwnd as isize, rounded, rect);
            true
        }

        /// The window this chrome works on, once found.
        pub fn hwnd(&self) -> Option<HWND> {
            self.shared.hwnd()
        }

        fn find_and_attach(&self) {
            struct Search<'a> {
                title: &'a [u16],
                found: HWND,
            }
            unsafe extern "system" fn by_title(hwnd: HWND, lparam: LPARAM) -> i32 {
                let search = unsafe { &mut *(lparam as *mut Search<'_>) };
                let len = unsafe { GetWindowTextLengthW(hwnd) };
                if len <= 0 || len as usize != search.title.len() {
                    return 1;
                }
                let mut text = vec![0u16; len as usize + 1];
                let copied = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
                if copied > 0 && text[..copied as usize] == *search.title {
                    search.found = hwnd;
                    return 0;
                }
                1
            }
            let mut search = Search {
                title: &self.shared.title,
                found: std::ptr::null_mut(),
            };
            unsafe {
                EnumThreadWindows(GetCurrentThreadId(), Some(by_title), &mut search as *mut Search<'_> as LPARAM);
                if !search.found.is_null() {
                    self.attach(search.found);
                }
            }
        }
    }

    impl WindowChrome for Win32Chrome {
        fn sync(&self, metrics: ChromeMetrics, waker: &ChromeWaker) -> ChromeInput {
            if self.shared.hwnd().is_none() {
                self.find_and_attach();
            }
            // Windows draws a border of its own over a window it rounds. It gets the title
            // bar's color, so the two are one line.
            let recolor = {
                let mut state = self.shared.state();
                let stale = state.rounded && state.frame_color != Some(metrics.frame_color);
                stale.then(|| {
                    state.frame_color = Some(metrics.frame_color);
                    state.hwnd as HWND
                })
            };
            if let Some(hwnd) = recolor {
                let rgb = metrics.frame_color;
                // COLORREF is 0x00BBGGRR.
                let color: u32 = ((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff);
                unsafe {
                    DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_BORDER_COLOR as u32,
                        (&raw const color).cast(),
                        std::mem::size_of_val(&color) as u32,
                    );
                }
            }
            // Windows 11 draws a snapped window's corners square although it rounds the window
            // otherwise: the border must not bend then.
            let snapped = self.shared.hwnd().is_some_and(is_snapped);
            let mut state = self.shared.state();
            state.layout =
                Layout::new(metrics.bar_bottom, metrics.button_width, metrics.frame_inset, metrics.scale_factor);
            state.waker = Some(Arc::clone(waker));
            ChromeInput {
                native_pointer: state.hwnd != 0,
                rounded_corners: state.rounded && !snapped,
                hovered: state.hovered,
                pressed: state.pressed,
                clicked: std::mem::take(&mut state.clicked),
                moved_to: state.moved_to.take(),
            }
        }

        fn request_close(&self) -> bool {
            let Some(hwnd) = self.shared.hwnd() else {
                return false;
            };
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0 }
        }

        fn hide_window(&self) -> bool {
            let Some(hwnd) = self.shared.hwnd() else {
                return false;
            };
            // Never hide a window that could not be asked back: closing then quits instead.
            if show_message().is_none() {
                return false;
            }
            // A request to show the window that is still on its way was made before this: it
            // must not bring the window back afterwards.
            self.shared.state().hides += 1;
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            true
        }

        fn show_window(&self) -> bool {
            let Some(hwnd) = self.shared.hwnd() else {
                return false;
            };
            // Posted, not done here: the caller may be the tray's thread, and showing a window
            // from another thread waits for the thread that owns it. The window shows itself
            // when it gets the message; a caller is never held up by a busy window.
            // Without the message there is no way to ask: the caller keeps the action.
            let Some(message) = show_message() else {
                return false;
            };
            // The request itself is kept here, with how often the window had been hidden when
            // it was made. The message carries nothing: it only tells the window to look.
            let before = {
                let mut state = self.shared.state();
                let hides = state.hides;
                state.pending_show.replace(hides)
            };
            let posted = unsafe { PostMessageW(hwnd, message, 0, 0) != 0 };
            if !posted {
                self.shared.state().pending_show = before;
            }
            posted
        }

        fn is_minimized(&self) -> Option<bool> {
            let hwnd = self.shared.hwnd()?;
            // SAFETY: a plain query of a window of this process; a window that is gone is not
            // minimized.
            Some(unsafe { IsIconic(hwnd) != 0 })
        }

        fn work_area(&self) -> Option<astarot_platform::WorkArea> {
            let (_, primary) = crate::window_geometry::win32::monitors();
            let monitor = primary?;
            let area = monitor.work_area;
            Some(astarot_platform::WorkArea {
                rect: WindowRect { x: area.x, y: area.y, width: area.width, height: area.height },
                scale: monitor.scale,
            })
        }
    }

    /// Whether Windows holds `hwnd` snapped to a side or a corner of the screen.
    ///
    /// `IsWindowArranged` is looked up at run time: it is missing from `user32` before Windows
    /// 10 1903, where importing it would keep the program from starting.
    fn is_snapped(hwnd: HWND) -> bool {
        type IsWindowArranged = unsafe extern "system" fn(HWND) -> i32;
        static LOOKUP: std::sync::OnceLock<Option<IsWindowArranged>> = std::sync::OnceLock::new();
        let function = LOOKUP.get_or_init(|| unsafe {
            let user32: Vec<u16> = "user32.dll\0".encode_utf16().collect();
            let address = GetProcAddress(GetModuleHandleW(user32.as_ptr()), c"IsWindowArranged".as_ptr().cast())?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, IsWindowArranged>(address))
        });
        function.is_some_and(|is_arranged| unsafe { is_arranged(hwnd) } != 0)
    }

    /// The window's outer rectangle in physical pixels, or `None` while it is minimized (Windows
    /// then keeps it far off the screen) or cannot be read.
    fn window_rect(hwnd: HWND) -> Option<WindowRect> {
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe {
            if IsIconic(hwnd) != 0 || GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
        }
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        (width > 0 && height > 0).then_some(WindowRect { x: rect.left, y: rect.top, width: width as u32, height: height as u32 })
    }

    /// Reads where the window is and, if that is new, keeps it for the next `sync` and asks for
    /// a frame.
    fn note_place(shared: &Shared, hwnd: HWND) {
        let Some(rect) = window_rect(hwnd) else {
            return;
        };
        let waker = {
            let mut state = shared.state();
            if state.rect == Some(rect) {
                return;
            }
            (state.rect, state.moved_to) = (Some(rect), Some(rect));
            state.waker.clone()
        };
        if let Some(wake) = waker {
            wake();
        }
    }

    /// The message that asks the window to show itself, registered once with Windows. `None`
    /// when Windows refused to register it: 0 would be `WM_NULL`, which a window takes and
    /// ignores.
    fn show_message() -> Option<u32> {
        static MESSAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        let message = *MESSAGE.get_or_init(|| {
            let name: Vec<u16> = "astarot-app::show-main-window\0".encode_utf16().collect();
            unsafe { RegisterWindowMessageW(name.as_ptr()) }
        });
        (message != 0).then_some(message)
    }

    fn button_of(hit_code: WPARAM) -> Option<ChromeButton> {
        match hit_code as u32 {
            HTMINBUTTON => Some(ChromeButton::Minimize),
            HTMAXBUTTON => Some(ChromeButton::Maximize),
            HTCLOSE => Some(ChromeButton::Close),
            _ => None,
        }
    }

    /// The hit-test code for the screen point in `lparam`, or `None` to let winit answer.
    fn hit_test(shared: &Shared, hwnd: HWND, lparam: LPARAM) -> Option<u32> {
        let layout = shared.state().layout;
        // Signed: a monitor left of or above the primary one has negative coordinates.
        let mut point = POINT {
            x: i32::from(lparam as u32 as u16 as i16),
            y: i32::from((lparam as u32 >> 16) as u16 as i16),
        };
        let mut client = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let resizable = unsafe {
            if ScreenToClient(hwnd, &mut point) == 0 || GetClientRect(hwnd, &mut client) == 0 {
                return None;
            }
            IsZoomed(hwnd) == 0
        };
        match hit::test(layout, client.right - client.left, point.x, point.y, resizable) {
            Hit::Elsewhere => None,
            Hit::Caption => Some(HTCAPTION),
            Hit::Minimize => Some(HTMINBUTTON),
            Hit::Maximize => Some(HTMAXBUTTON),
            Hit::Close => Some(HTCLOSE),
            Hit::Top => Some(HTTOP),
            Hit::Left => Some(HTLEFT),
            Hit::TopLeft => Some(HTTOPLEFT),
            Hit::TopRight => Some(HTTOPRIGHT),
        }
    }

    /// Opens the window's system menu at the screen point (`x`, `y`) and carries out what is
    /// chosen, as a right click on a system title bar does. Returns when the menu has closed.
    fn show_system_menu(hwnd: HWND, x: i32, y: i32) {
        unsafe {
            let menu = GetSystemMenu(hwnd, 0);
            if menu.is_null() {
                return;
            }
            let maximized = IsZoomed(hwnd) != 0;
            let enable = |command: u32, enabled: bool| {
                EnableMenuItem(menu, command, MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED });
            };
            enable(SC_RESTORE, maximized);
            enable(SC_MOVE, !maximized);
            enable(SC_SIZE, !maximized);
            enable(SC_MINIMIZE, true);
            enable(SC_MAXIMIZE, !maximized);
            enable(SC_CLOSE, true);
            SetMenuDefaultItem(menu, SC_CLOSE, 0);
            let command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, hwnd, std::ptr::null());
            if command != 0 {
                // Through the window as any system command: winit follows minimize and restore,
                // and Close ends in `WM_CLOSE`.
                PostMessageW(hwnd, WM_SYSCOMMAND, command as WPARAM, 0);
            }
        }
    }

    /// Asks for `WM_NCMOUSELEAVE` once the pointer leaves the non-client area.
    fn track_leave(hwnd: HWND) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE | TME_NONCLIENT,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            TrackMouseEvent(&mut track);
        }
    }

    /// The window procedure in front of winit's.
    ///
    /// Answers itself, without winit:
    /// - `WM_NCHITTEST` over the title bar.
    /// - `WM_NCMOUSEMOVE`, `WM_NCMOUSEHOVER`, `WM_NCLBUTTONDOWN`, `WM_NCLBUTTONUP`,
    ///   `WM_NCLBUTTONDBLCLK` and the right button's three, on a window button only: Windows
    ///   would draw and track its own caption buttons for them.
    /// - `WM_NCRBUTTONDOWN` and `WM_NCRBUTTONUP` on the caption: the release opens the system
    ///   menu.
    /// - The registered message of `show_window`: shows the window and brings it to the front.
    /// - `WM_SYSKEYDOWN`, `WM_SYSCHAR`, `WM_SYSKEYUP` for Alt+Space: `DefWindowProcW` turns them
    ///   into the system menu, where winit would report a Space key.
    ///
    /// Only watches, and passes on: `WM_NCMOUSELEAVE`, `WM_MOUSEMOVE`, `WM_SIZE`,
    /// `WM_SHOWWINDOW`, `WM_ENTERSIZEMOVE`, `WM_EXITSIZEMOVE`, `WM_WINDOWPOSCHANGED`,
    /// `WM_NCDESTROY`.
    ///
    /// # Safety
    ///
    /// Called by Windows with the `Arc<Shared>` reference [`Win32Chrome::attach`] gave it.
    pub(super) unsafe extern "system" fn chrome_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        reference: usize,
    ) -> LRESULT {
        let shared = unsafe { &*(reference as *const Shared) };
        if show_message() == Some(msg) {
            // Asked through `show_window`, from any thread: back from hidden or minimized,
            // unless the window was hidden again after the asking.
            // Only a request this chrome made counts: the message's name is known to any
            // program, and none of them may bring the window to the front through it. What
            // such a message carries is not read, so it can neither make a request nor use
            // one up wrongly: at most it lets the window see its own request a little early.
            let ours = {
                let mut state = shared.state();
                let hides = state.hides;
                state.pending_show.take() == Some(hides)
            };
            if ours {
                unsafe {
                    ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                    SetForegroundWindow(hwnd);
                }
            }
            return 0;
        }
        match msg {
            WM_NCHITTEST => {
                if let Some(code) = hit_test(shared, hwnd, lparam) {
                    return code as LRESULT;
                }
            }
            WM_NCMOUSEMOVE | WM_NCMOUSEHOVER => {
                let button = button_of(wparam);
                shared.update(|state| {
                    state.hovered = button;
                    // A press that left its button is given up, as on a caption button.
                    if state.pressed != button {
                        state.pressed = None;
                    }
                });
                if button.is_some() {
                    track_leave(hwnd);
                    return 0;
                }
            }
            WM_NCMOUSELEAVE => shared.update(|state| (state.hovered, state.pressed) = (None, None)),
            // The pointer went from a button straight into the content.
            WM_MOUSEMOVE => shared.update(|state| (state.hovered, state.pressed) = (None, None)),
            // Minimized or hidden under the pointer: nothing is under it when the window is back.
            WM_SIZE if wparam == SIZE_MINIMIZED as WPARAM => {
                shared.update(|state| (state.hovered, state.pressed) = (None, None));
                // The app's next turn reads that the window is minimized, also when nothing on
                // the buttons changed: CPUI runs `update` on a wake only.
                let waker = shared.state().waker.clone();
                if let Some(wake) = waker {
                    wake();
                }
            }
            WM_SHOWWINDOW if wparam == 0 => {
                shared.update(|state| (state.hovered, state.pressed) = (None, None));
            }
            // A drag of the window or an edge is one move: its end is what counts.
            WM_ENTERSIZEMOVE => shared.state().sizing = true,
            WM_EXITSIZEMOVE => {
                shared.state().sizing = false;
                note_place(shared, hwnd);
            }
            // Every other way a window moves: maximize and restore, a snap from the keyboard,
            // a program. Read after winit has seen the message.
            WM_WINDOWPOSCHANGED => {
                let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
                if !shared.state().sizing {
                    note_place(shared, hwnd);
                }
                return result;
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                if let Some(button) = button_of(wparam) {
                    shared.update(|state| (state.hovered, state.pressed) = (Some(button), Some(button)));
                    track_leave(hwnd);
                    return 0;
                }
            }
            WM_NCLBUTTONUP => {
                if let Some(button) = button_of(wparam) {
                    shared.update(|state| {
                        if state.pressed.take() == Some(button) {
                            state.clicked.push(button);
                        }
                    });
                    return 0;
                }
            }
            WM_NCRBUTTONDOWN | WM_NCRBUTTONUP | WM_NCRBUTTONDBLCLK => {
                if button_of(wparam).is_some() {
                    return 0;
                }
                if wparam == HTCAPTION as WPARAM {
                    if msg == WM_NCRBUTTONUP {
                        let x = i32::from(lparam as u32 as u16 as i16);
                        let y = i32::from((lparam as u32 >> 16) as u16 as i16);
                        show_system_menu(hwnd, x, y);
                    }
                    return 0;
                }
            }
            WM_SYSKEYDOWN | WM_SYSKEYUP if wparam == VK_SPACE as WPARAM && lparam & ALT_DOWN != 0 => {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            WM_SYSCHAR if wparam == b' ' as WPARAM && lparam & ALT_DOWN != 0 => {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            WM_NCDESTROY => {
                let result = unsafe {
                    RemoveWindowSubclass(hwnd, Some(chrome_proc), SUBCLASS_ID);
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                };
                {
                    let mut state = shared.state();
                    *state = State::default();
                }
                // The reference the window kept.
                drop(unsafe { Arc::from_raw(reference as *const Shared) });
                return result;
            }
            _ => {}
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

}
