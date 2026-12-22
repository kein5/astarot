//! Where the VR panel's page is captured, how its size is set and how the controllers' mouse
//! input reaches it ([`window_capture.py`], [`window_capture_linux.py`]).
//!
//! The core runs in the app's process, so the app hands the page over here directly (#1491):
//! nothing is looked up by name, written to a file or sent through a socket.
//!
//! The app (`native/app/src/vr_panel.rs`, `native/ui-vr/src/host.rs`) renders the page off-screen on
//! every OS. It hands each repaint to a [`PageHandoff`], and the sizes and the mouse come back to it
//! as [`PageCommand`]s.
//!
//! `WindowSurface` is for a page in a window of the app, as the Tauri app of 0.8.x had on Windows: a
//! window parked off-screen, whose handle the app gives to `WindowSurface::attach` when it makes the
//! window and takes back with `WindowSurface::detach` before it destroys it. The window is
//! photographed with `PrintWindow`, and the mouse goes to its WebView2 input window
//! (`Chrome_RenderWidgetHostHWND`) with `PostMessageW`, so the system's cursor does not move.
//!
//! [`window_capture.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/window_capture.py
//! [`window_capture_linux.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/window_capture_linux.py

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A captured picture: BGRA, tightly packed, only the page (the window frame cut away).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub bgra: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The mouse input the controller's laser makes on the page, in the captured picture's pixels
/// (the page's client area; (-1, -1) is outside it). The left button is the trigger; the wheel
/// is the stick, in Windows wheel units (120 a notch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerInput {
    Move { x: i64, y: i64, pressed: bool },
    Down { x: i64, y: i64 },
    Up { x: i64, y: i64 },
    Wheel { x: i64, y: i64, delta: i64 },
}

/// Outside the page: moving or letting go here makes no click and ends the hover (`_OUTSIDE_XY`).
pub const OUTSIDE: (i64, i64) = (-1, -1);

/// GDK scrolls about 50 px for 1.0, down positive; Windows 120 a notch (about 100 px in
/// WebView2) (`_WHEEL_UNITS_PER_GDK_DELTA`).
pub const WHEEL_UNITS_PER_GDK_DELTA: f64 = -60.0;

/// The VR page's window, found again when it is made again.
pub trait PanelSurface: Send + Sync {
    /// Whether the page can be captured here at all (`vrPanelSupported`).
    fn available(&self) -> bool;
    /// The page's current window, or `None` while the app has none.
    fn find(&self) -> Option<u64>;
    fn alive(&self, window: u64) -> bool;
    /// A picture of the page. May block while the page paints (on a capture thread).
    fn capture(&self, window: u64) -> Option<Frame>;
    /// Asks for the page to be `width` x `height` logical px. Returns the picture size that
    /// means the change is done.
    fn resize(&self, window: u64, width: u32, height: u32) -> (u32, u32);
    /// Mouse input into the page (`mouseMove`, `mouseDown`, `mouseUp`, `mouseWheel`). It does
    /// not move the system's cursor; a page that is gone ignores it.
    fn pointer(&self, _window: u64, _input: PointerInput) {}
}

/// What the page that is handed over is asked to do (Linux): its size, and the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageCommand {
    /// Lay the page out at `width` x `height` logical px.
    Resize { width: u32, height: u32 },
    Pointer(PointerInput),
}

/// Takes the commands for the page with this number. It runs on the core's threads, so the app
/// only queues each one for the page's own thread, where it checks that the page is still the
/// one the number names.
pub type PageCommands = Arc<dyn Fn(u64, PageCommand) + Send + Sync>;

struct Page {
    instance: u64,
    /// The newest picture, `None` until the page first paints.
    frame: Option<Frame>,
    commands: PageCommands,
}

/// A page the app renders itself and hands over one picture at a time (Linux, where a Wayland
/// client can neither place a window off-screen nor read another window). One page at a time;
/// a page made again gets a new number, so the overlay notices it.
#[derive(Default)]
pub struct PageHandoff {
    page: Mutex<Option<Page>>,
    numbers: AtomicU64,
}

impl PageHandoff {
    /// Starts handing over a new page, in place of any before it, and returns its number (never
    /// 0). The commands for it go to `commands`.
    pub fn attach(&self, commands: PageCommands) -> u64 {
        let instance = self.numbers.fetch_add(1, Ordering::Relaxed) + 1;
        *self.page.lock().unwrap() = Some(Page { instance, frame: None, commands });
        instance
    }

    /// The page's newest picture. A picture of a page that is no longer handed over is dropped.
    pub fn publish(&self, instance: u64, frame: Frame) {
        if let Some(page) = self.page.lock().unwrap().as_mut().filter(|page| page.instance == instance) {
            page.frame = Some(frame);
        }
    }

    /// The page is gone. Its last picture goes with it: it can show the conversation.
    pub fn detach(&self, instance: u64) {
        let mut page = self.page.lock().unwrap();
        if page.as_ref().is_some_and(|page| page.instance == instance) {
            *page = None;
        }
    }

    /// Sends `command` to page `window`, outside the lock, if it is still the one handed over.
    fn send(&self, window: u64, command: PageCommand) {
        let commands = self.page.lock().unwrap().as_ref().filter(|page| page.instance == window).map(|page| Arc::clone(&page.commands));
        if let Some(commands) = commands {
            commands(window, command);
        }
    }
}

impl PanelSurface for PageHandoff {
    fn available(&self) -> bool {
        true
    }

    fn find(&self) -> Option<u64> {
        self.page.lock().unwrap().as_ref().map(|page| page.instance)
    }

    fn alive(&self, window: u64) -> bool {
        self.page.lock().unwrap().as_ref().is_some_and(|page| page.instance == window)
    }

    fn capture(&self, window: u64) -> Option<Frame> {
        self.page.lock().unwrap().as_ref().filter(|page| page.instance == window).and_then(|page| page.frame.clone())
    }

    fn resize(&self, window: u64, width: u32, height: u32) -> (u32, u32) {
        self.send(window, PageCommand::Resize { width, height });
        (width, height)
    }

    fn pointer(&self, window: u64, input: PointerInput) {
        self.send(window, PageCommand::Pointer(input));
    }
}

#[cfg(windows)]
pub use imp::WindowSurface;

/// What the app hands its VR page to on this platform: its window on Windows, its pictures
/// elsewhere. The app keeps one, with no page at first, for as long as it runs, and gives it to
/// each core it starts ([`crate::engine::Options::surface`]).
#[cfg(windows)]
pub type Native = WindowSurface;
/// What the app hands its VR page to on this platform: its window on Windows, its pictures
/// elsewhere. The app keeps one, with no page at first, for as long as it runs, and gives it to
/// each core it starts ([`crate::engine::Options::surface`]).
#[cfg(not(windows))]
pub type Native = PageHandoff;

#[cfg(windows)]
mod imp {
    use super::{Frame, PanelSurface, PointerInput};
    use crate::gdi::SelectedObject;
    use std::sync::Mutex;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::core::BOOL;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDIBits, GetWindowDC, HDC, ReleaseDC,
    };
    use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetClassNameW, GetClientRect, GetWindowRect, IsIconic, IsWindow, PostMessageW,
        SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_MOUSEWHEEL,
    };

    const PW_RENDERFULLCONTENT: u32 = 2;
    const MK_LBUTTON: usize = 1;
    /// The WebView2 child window that takes the input.
    const RENDER_WIDGET_CLASS: &str = "Chrome_RenderWidgetHostHWND";

    /// The VR page's window, as the app hands it over (#1491).
    #[derive(Default)]
    pub struct WindowSurface {
        /// The page's window, from when the app made it until it destroys it.
        window: Mutex<Option<u64>>,
        /// (page window, its input window), found once.
        target: Mutex<Option<(u64, u64)>>,
    }

    impl WindowSurface {
        /// The app made the page's window (its `HWND`).
        pub fn attach(&self, window: u64) {
            *self.window.lock().unwrap() = Some(window);
        }

        /// The app is about to destroy the page's window. A window handed over after it stays.
        pub fn detach(&self, window: u64) {
            let mut current = self.window.lock().unwrap();
            if *current == Some(window) {
                *current = None;
            }
        }
    }

    fn hwnd(window: u64) -> HWND {
        HWND(window as usize as *mut core::ffi::c_void)
    }

    /// Draws into a bitmap compatible with `source` and reads it back, top row first, as BGRA;
    /// every handle is released. `draw` paints into the memory DC while the bitmap is selected,
    /// and the bitmap is read once it is selected out again, as `GetDIBits` requires (#1354).
    /// `None` when GDI refuses a step or `draw` fails.
    fn draw_and_read(source: HDC, width: i32, height: i32, draw: impl FnOnce(HDC) -> bool) -> Option<Vec<u8>> {
        unsafe {
            let memory = CreateCompatibleDC(Some(source));
            if memory.is_invalid() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(source, width, height);
            let pixels = if bitmap.is_invalid() {
                None
            } else {
                let drawn = match SelectedObject::select(memory, bitmap.into()) {
                    // The bitmap leaves the DC when the guard goes, at the end of this arm.
                    Some(_selected) => draw(memory),
                    None => false,
                };
                let pixels = drawn
                    .then(|| {
                        let mut info = BITMAPINFO {
                            bmiHeader: BITMAPINFOHEADER {
                                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                biWidth: width,
                                biHeight: -height,
                                biPlanes: 1,
                                biBitCount: 32,
                                biCompression: BI_RGB.0,
                                ..Default::default()
                            },
                            ..Default::default()
                        };
                        let mut pixels = vec![0u8; (width * height * 4) as usize];
                        let rows = GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
                        (rows == height).then_some(pixels)
                    })
                    .flatten();
                let _ = DeleteObject(bitmap.into());
                pixels
            };
            let _ = DeleteDC(memory);
            pixels
        }
    }

    unsafe extern "system" fn find_render_widget(child: HWND, found: LPARAM) -> BOOL {
        let mut name = [0u16; 64];
        let length = unsafe { GetClassNameW(child, &mut name) }.max(0) as usize;
        if String::from_utf16_lossy(&name[..length]) == RENDER_WIDGET_CLASS {
            unsafe { *(found.0 as *mut usize) = child.0 as usize };
            return BOOL(0);
        }
        BOOL(1)
    }

    impl WindowSurface {
        /// In WebView2 the descendant `Chrome_RenderWidgetHostHWND` takes the input (`_target`);
        /// without one, the window itself.
        fn target(&self, window: u64) -> HWND {
            let mut cached = self.target.lock().unwrap();
            if let Some((page, input)) = *cached
                && page == window
                && unsafe { IsWindow(Some(hwnd(input))) }.as_bool()
            {
                return hwnd(input);
            }
            let mut found: usize = 0;
            unsafe {
                let _ = EnumChildWindows(Some(hwnd(window)), Some(find_render_widget), LPARAM(&mut found as *mut usize as isize));
            }
            if found == 0 {
                return hwnd(window);
            }
            *cached = Some((window, found as u64));
            hwnd(found as u64)
        }
    }

    impl PanelSurface for WindowSurface {
        fn available(&self) -> bool {
            true
        }

        fn find(&self) -> Option<u64> {
            let window = (*self.window.lock().unwrap())?;
            self.alive(window).then_some(window)
        }

        fn alive(&self, window: u64) -> bool {
            unsafe { IsWindow(Some(hwnd(window))) }.as_bool()
        }

        fn capture(&self, window: u64) -> Option<Frame> {
            let hwnd = hwnd(window);
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    return None;
                }
                let mut rect = RECT::default();
                GetWindowRect(hwnd, &mut rect).ok()?;
                let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
                if width <= 0 || height <= 0 {
                    return None;
                }
                let hdc = GetWindowDC(Some(hwnd));
                if hdc.is_invalid() {
                    return None;
                }
                let pixels = draw_and_read(hdc, width, height, |memory| PrintWindow(hwnd, memory, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool());
                ReleaseDC(Some(hwnd), hdc);
                let pixels = pixels?;
                // Only the client area, which the input coordinates use.
                let mut client = RECT::default();
                GetClientRect(hwnd, &mut client).ok()?;
                let mut origin = POINT::default();
                let _ = ClientToScreen(hwnd, &mut origin);
                let (left, top) = (origin.x - rect.left, origin.y - rect.top);
                let (cw, ch) = (client.right.min(width - left), client.bottom.min(height - top));
                if left < 0 || top < 0 || cw <= 0 || ch <= 0 {
                    return None;
                }
                let mut bgra = Vec::with_capacity((cw * ch * 4) as usize);
                for row in top..top + ch {
                    let start = ((row * width + left) * 4) as usize;
                    bgra.extend_from_slice(&pixels[start..start + (cw * 4) as usize]);
                }
                Some(Frame { bgra, width: cw as u32, height: ch as u32 })
            }
        }

        fn pointer(&self, window: u64, input: PointerInput) {
            let target = self.target(window);
            let lparam = |x: i64, y: i64| LPARAM((((y as i32 & 0xFFFF) << 16) | (x as i32 & 0xFFFF)) as isize);
            unsafe {
                let _ = match input {
                    PointerInput::Move { x, y, pressed } => {
                        PostMessageW(Some(target), WM_MOUSEMOVE, WPARAM(if pressed { MK_LBUTTON } else { 0 }), lparam(x, y))
                    }
                    PointerInput::Down { x, y } => PostMessageW(Some(target), WM_LBUTTONDOWN, WPARAM(MK_LBUTTON), lparam(x, y)),
                    PointerInput::Up { x, y } => PostMessageW(Some(target), WM_LBUTTONUP, WPARAM(0), lparam(x, y)),
                    PointerInput::Wheel { x, y, delta } => {
                        // WM_MOUSEWHEEL carries screen coordinates.
                        let mut point = POINT { x: x as i32, y: y as i32 };
                        let _ = ClientToScreen(target, &mut point);
                        let wparam = WPARAM((((delta as i32) & 0xFFFF) as usize) << 16);
                        PostMessageW(Some(target), WM_MOUSEWHEEL, wparam, lparam(i64::from(point.x), i64::from(point.y)))
                    }
                };
            }
        }

        fn resize(&self, window: u64, width: u32, height: u32) -> (u32, u32) {
            let hwnd = hwnd(window);
            unsafe {
                let dpi = GetDpiForWindow(hwnd);
                let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
                let target = ((f64::from(width) * scale).round_ties_even() as i32, (f64::from(height) * scale).round_ties_even() as i32);
                let (mut rect, mut client) = (RECT::default(), RECT::default());
                let _ = GetWindowRect(hwnd, &mut rect);
                let _ = GetClientRect(hwnd, &mut client);
                if (client.right, client.bottom) != target {
                    let frame_w = (rect.right - rect.left) - client.right;
                    let frame_h = (rect.bottom - rect.top) - client.bottom;
                    let _ = SetWindowPos(hwnd, None, 0, 0, target.0 + frame_w, target.1 + frame_h,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
                }
                (target.0.max(0) as u32, target.1.max(0) as u32)
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::Graphics::Gdi::{CreateSolidBrush, FillRect, GetDC};

        #[test]
        fn a_bitmap_is_read_after_it_leaves_the_dc_it_was_drawn_in() {
            unsafe {
                let screen = GetDC(None);
                assert!(!screen.is_invalid(), "the screen's DC");
                let brush = CreateSolidBrush(COLORREF(0x001E_140A)); // red 10, green 20, blue 30
                let area = RECT { left: 0, top: 0, right: 3, bottom: 2 };
                let pixels = draw_and_read(screen, 3, 2, |memory| FillRect(memory, &area, brush) != 0);
                let failed = draw_and_read(screen, 3, 2, |_| false);
                let _ = DeleteObject(brush.into());
                ReleaseDC(None, screen);
                let pixels = pixels.expect("drawn and read");
                assert_eq!(pixels.len(), 3 * 2 * 4);
                assert!(pixels.chunks_exact(4).all(|pixel| pixel[..3] == [30, 20, 10]), "{pixels:?}");
                assert_eq!(failed, None, "nothing is read when drawing fails");
            }
        }

        #[test]
        fn the_window_the_app_hands_over_is_the_page_until_it_is_taken_back() {
            use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
            let surface = WindowSurface::default();
            assert_eq!(surface.find(), None, "nothing is looked up by its title");
            let desktop = unsafe { GetDesktopWindow() }.0 as usize as u64;
            surface.attach(desktop);
            assert_eq!(surface.find(), Some(desktop));
            surface.detach(desktop + 4);
            assert_eq!(surface.find(), Some(desktop), "taking back another window leaves this one");
            surface.detach(desktop);
            assert_eq!(surface.find(), None);
            // A handle that names no window is not the page.
            surface.attach(0x10);
            assert_eq!(surface.find(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(value: u8) -> Frame {
        Frame { bgra: vec![value; 8], width: 2, height: 1 }
    }

    /// A page whose commands are written down.
    fn attached(handoff: &PageHandoff) -> (u64, Arc<Mutex<Vec<(u64, PageCommand)>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&sent);
        let instance = handoff.attach(Arc::new(move |window, command| record.lock().unwrap().push((window, command))));
        (instance, sent)
    }

    #[test]
    fn a_page_is_found_once_it_is_handed_over_and_shows_its_newest_picture() {
        let handoff = PageHandoff::default();
        assert!(handoff.available());
        assert_eq!(handoff.find(), None);
        let (page, _) = attached(&handoff);
        assert_ne!(page, 0);
        assert_eq!(handoff.find(), Some(page));
        assert!(handoff.alive(page));
        assert_eq!(handoff.capture(page), None, "nothing before the page paints");
        handoff.publish(page, frame(1));
        handoff.publish(page, frame(2));
        assert_eq!(handoff.capture(page), Some(frame(2)));
        assert_eq!(handoff.capture(page), Some(frame(2)), "the picture stays until the next one");
        assert_eq!(handoff.capture(page + 1), None);
    }

    #[test]
    fn a_page_made_again_is_a_new_page_and_the_old_one_is_gone() {
        let handoff = PageHandoff::default();
        let (old, old_sent) = attached(&handoff);
        handoff.publish(old, frame(1));
        let (new, new_sent) = attached(&handoff);
        assert_ne!(old, new);
        assert!(!handoff.alive(old));
        assert_eq!(handoff.find(), Some(new));
        assert_eq!(handoff.capture(new), None, "the old page's picture is not the new page's");
        // What the old page still sends or is sent goes nowhere.
        handoff.publish(old, frame(3));
        assert_eq!(handoff.capture(old), None);
        handoff.pointer(old, PointerInput::Down { x: 1, y: 2 });
        handoff.detach(old);
        assert_eq!(handoff.find(), Some(new), "taking back the old page leaves the new one");
        assert!(old_sent.lock().unwrap().is_empty());
        assert!(new_sent.lock().unwrap().is_empty());
    }

    #[test]
    fn sizes_and_the_mouse_go_to_the_page_with_its_number() {
        let handoff = PageHandoff::default();
        let (page, sent) = attached(&handoff);
        assert_eq!(handoff.resize(page, 1628, 880), (1628, 880));
        handoff.pointer(page, PointerInput::Move { x: 3, y: 4, pressed: true });
        handoff.pointer(page, PointerInput::Wheel { x: 3, y: 4, delta: -120 });
        assert_eq!(*sent.lock().unwrap(), [
            (page, PageCommand::Resize { width: 1628, height: 880 }),
            (page, PageCommand::Pointer(PointerInput::Move { x: 3, y: 4, pressed: true })),
            (page, PageCommand::Pointer(PointerInput::Wheel { x: 3, y: 4, delta: -120 })),
        ]);
    }

    #[test]
    fn a_page_taken_back_leaves_no_picture_and_takes_no_commands() {
        let handoff = PageHandoff::default();
        let (page, sent) = attached(&handoff);
        handoff.publish(page, frame(1));
        handoff.detach(page);
        assert_eq!(handoff.find(), None);
        assert!(!handoff.alive(page));
        assert_eq!(handoff.capture(page), None, "the last picture, which can show the conversation, is gone");
        handoff.resize(page, 10, 10);
        handoff.pointer(page, PointerInput::Up { x: 0, y: 0 });
        assert!(sent.lock().unwrap().is_empty());
    }

    #[test]
    fn a_command_may_lock_the_handoff_again() {
        // The app's command handler may look at the handoff (or the core may capture) while a
        // command is sent: the lock is not held then.
        let handoff = Arc::new(PageHandoff::default());
        let inside = Arc::clone(&handoff);
        let seen = Arc::new(Mutex::new(None));
        let record = Arc::clone(&seen);
        let page = handoff.attach(Arc::new(move |window, _| *record.lock().unwrap() = Some(inside.alive(window))));
        handoff.resize(page, 1, 1);
        assert_eq!(*seen.lock().unwrap(), Some(true));
    }
}

