//! The Windows window chrome on a real window, driven by the messages Windows itself sends.
//!
//! Messages are sent straight to the window, so nothing here needs the window to be in the
//! foreground or the pointer to be moved: the test window stays hidden except where showing it
//! is what is tested.
#![cfg(windows)]

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use astarot_app::single_instance::focus_window_by_title;
use astarot_app::window_chrome::main_window_chrome;
use astarot_app::window_chrome::win32::Win32Chrome;
use astarot_platform::{
    ChromeButton, ChromeMetrics, ChromeWaker, Platform, TrayAction, TrayOutcome, WindowChrome, WindowRect,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetWindowRect, HTCAPTION,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
    HTCLIENT, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsIconic, IsWindowVisible,
    IsZoomed,
    MSG, PM_REMOVE, PeekMessageW, RegisterClassExW, RegisterWindowMessageW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOWNOACTIVATE, SendMessageW, ShowWindow, WM_CLOSE, WM_MOUSEMOVE, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
    WM_NCRBUTTONUP, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

const ALT_DOWN: LPARAM = 1 << 29;
const VK_SPACE: WPARAM = 0x20;

thread_local! {
    /// What reached the window's own procedure, behind the chrome: `(message, wparam)`.
    static SEEN: RefCell<Vec<(u32, WPARAM)>> = const { RefCell::new(Vec::new()) };
}

/// Stands in for winit's window procedure. It records the messages the tests ask about and
/// keeps the ones that would open a menu or destroy the window from doing so.
unsafe extern "system" fn recording_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE | WM_SYSCOMMAND | WM_SYSKEYDOWN | WM_SYSCHAR | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP | WM_NCRBUTTONUP
        | WM_NCMOUSEMOVE => {
            SEEN.with(|seen| seen.borrow_mut().push((msg, wparam)));
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A hidden top-level window with a title of its own, and the chrome that finds it by that title.
struct TestWindow {
    hwnd: HWND,
    chrome: Win32Chrome,
    waker: ChromeWaker,
    wakes: Arc<AtomicU32>,
}

/// The title bar of an 860 px wide window at 100%: bar to 35, buttons 44, border 1.
const METRICS: ChromeMetrics = ChromeMetrics {
    bar_bottom: 35.0,
    button_width: 44.0,
    frame_inset: 1.0,
    scale_factor: 1.0,
    frame_color: 0x4e3d5d,
};

/// Handles the messages waiting for this thread's windows.
fn pump_messages() {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
    }
}

/// A hidden top-level window titled `title` on this thread, with [`recording_proc`].
fn bare_window(title: &str) -> HWND {
        let class = wide("astarot-window-chrome-test");
        let hwnd = unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let definition = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(recording_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            // Fails when another test of this process registered it already, which is fine.
            RegisterClassExW(&definition);
            CreateWindowExW(
                0,
                class.as_ptr(),
                wide(title).as_ptr(),
                WS_OVERLAPPEDWINDOW,
                120,
                120,
                900,
                600,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null(), "test window");
        hwnd
}

impl TestWindow {
    fn new(name: &str) -> Self {
        let title = format!("astarot-window-chrome-test-{name}-{}", std::process::id());
        let hwnd = bare_window(&title);
        let wakes = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&wakes);
        let window = Self {
            hwnd,
            chrome: Win32Chrome::for_title(&title),
            waker: Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
            wakes,
        };
        // The first sync finds the window by its title on this thread, as the app's first frame does.
        assert!(window.sync().native_pointer, "the chrome found and subclassed the window");
        assert_eq!(window.chrome.hwnd(), Some(hwnd));
        SEEN.with(|seen| seen.borrow_mut().clear());
        window
    }

    fn sync(&self) -> astarot_platform::ChromeInput {
        self.chrome.sync(METRICS, &self.waker)
    }

    fn client_width(&self) -> i32 {
        let mut rect = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(self.hwnd, &mut rect) };
        rect.right - rect.left
    }

    /// What Windows is told the client point (`x`, `y`) is.
    fn hit(&self, x: i32, y: i32) -> u32 {
        let mut point = POINT { x, y };
        unsafe { ClientToScreen(self.hwnd, &mut point) };
        let lparam = ((point.y as u16 as u32) << 16 | point.x as u16 as u32) as LPARAM;
        unsafe { SendMessageW(self.hwnd, WM_NCHITTEST, 0, lparam) as u32 }
    }

    fn send(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        unsafe { SendMessageW(self.hwnd, msg, wparam, lparam) }
    }

    fn pump(&self) {
        pump_messages();
    }

    fn seen(&self, msg: u32) -> Vec<WPARAM> {
        SEEN.with(|seen| seen.borrow().iter().filter(|(m, _)| *m == msg).map(|(_, w)| *w).collect())
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

#[test]
fn title_bar_answers_as_caption_and_caption_buttons() {
    let window = TestWindow::new("hit");
    let w = window.client_width();
    assert!(w > 400, "client width {w}");

    assert_eq!(window.hit(300, 17), HTCAPTION, "the bar moves the window");
    assert_eq!(window.hit(300, 5), HTCAPTION);
    assert_eq!(window.hit(300, 4), HTTOP, "the top 5 px resize, as the other edges do");
    assert_eq!(window.hit(300, 0), HTTOP);
    assert_eq!(window.hit(2, 1), HTTOPLEFT);
    assert_eq!(window.hit(2, 20), HTLEFT);

    // Buttons, flush right. The corner's own 2 px resize; right beside them the button closes.
    assert_eq!(window.hit(w - 1, 0), HTTOPRIGHT);
    assert_eq!(window.hit(w - 2, 1), HTTOPRIGHT);
    assert_eq!(window.hit(w - 3, 0), HTCLOSE);
    assert_eq!(window.hit(w - 1, 2), HTCLOSE);
    assert_eq!(window.hit(w - 3, 2), HTCLOSE, "where the audit's press resized the window");
    assert_eq!(window.hit(w - 1 - 22, 17), HTCLOSE);
    assert_eq!(window.hit(w - 1 - 44 - 22, 17), HTMAXBUTTON, "snap layouts hang off this answer");
    assert_eq!(window.hit(w - 1 - 44 - 22, 0), HTMAXBUTTON);
    assert_eq!(window.hit(w - 1 - 88 - 22, 0), HTMINBUTTON);
    assert_eq!(window.hit(w - 1 - 132 - 1, 17), HTCAPTION);

    // Below the bar the chrome says nothing: the window's own procedure answers.
    assert_eq!(window.hit(300, 35), HTCLIENT);
    assert_eq!(window.hit(w - 2, 200), HTCLIENT, "CPUI keeps the other edges");
}

#[test]
fn maximized_window_has_no_resize_bands() {
    let window = TestWindow::new("maximized");
    unsafe { ShowWindow(window.hwnd, SW_MAXIMIZE) };
    window.pump();
    assert_ne!(unsafe { IsZoomed(window.hwnd) }, 0);
    let maximized = ChromeMetrics {
        bar_bottom: 34.0,
        frame_inset: 0.0,
        ..METRICS
    };
    window.chrome.sync(maximized, &window.waker);
    let w = window.client_width();
    assert_eq!(window.hit(300, 0), HTCAPTION);
    assert_eq!(window.hit(0, 0), HTCAPTION);
    assert_eq!(window.hit(w - 1, 0), HTCLOSE, "the corner of the screen closes");
    unsafe { ShowWindow(window.hwnd, SW_RESTORE) };
}

#[test]
fn pointer_on_the_buttons_is_followed_and_kept_from_the_window() {
    let window = TestWindow::new("pointer");
    let wakes = || window.wakes.load(Ordering::SeqCst);
    let close = HTCLOSE as WPARAM;
    let minimize = HTMINBUTTON as WPARAM;
    let maximize = HTMAXBUTTON as WPARAM;

    window.send(WM_NCMOUSEMOVE, close, 0);
    let input = window.sync();
    assert_eq!((input.hovered, input.pressed), (Some(ChromeButton::Close), None));
    assert_eq!(wakes(), 1, "a frame is asked for when the hover changes");
    window.send(WM_NCMOUSEMOVE, close, 0);
    assert_eq!(wakes(), 1, "and not while it stays");

    window.send(WM_NCLBUTTONDOWN, close, 0);
    assert_eq!(window.sync().pressed, Some(ChromeButton::Close));
    window.send(WM_NCLBUTTONUP, close, 0);
    let input = window.sync();
    assert_eq!(input.clicked, [ChromeButton::Close]);
    assert_eq!(input.pressed, None);
    assert!(window.sync().clicked.is_empty(), "a click is handed over once");

    // A press that ends on another button is no click.
    window.send(WM_NCLBUTTONDOWN, minimize, 0);
    window.send(WM_NCMOUSEMOVE, maximize, 0);
    window.send(WM_NCLBUTTONUP, maximize, 0);
    let input = window.sync();
    assert!(input.clicked.is_empty());
    assert_eq!(input.hovered, Some(ChromeButton::Maximize));

    // A double click presses again: two fast clicks on maximize are two clicks.
    window.send(WM_NCLBUTTONDOWN, maximize, 0);
    window.send(WM_NCLBUTTONUP, maximize, 0);
    window.send(WM_NCLBUTTONDBLCLK, maximize, 0);
    window.send(WM_NCLBUTTONUP, maximize, 0);
    assert_eq!(window.sync().clicked, [ChromeButton::Maximize, ChromeButton::Maximize]);

    window.send(WM_NCLBUTTONDOWN, minimize, 0);
    window.send(WM_NCMOUSELEAVE, 0, 0);
    let input = window.sync();
    assert_eq!((input.hovered, input.pressed), (None, None), "leaving gives the press up");
    window.send(WM_NCMOUSEMOVE, close, 0);
    window.send(WM_MOUSEMOVE, 0, 0);
    assert_eq!(window.sync().hovered, None, "moving into the content ends the hover");

    // None of the button messages reached the window: Windows would draw its own buttons.
    assert!(window.seen(WM_NCMOUSEMOVE).is_empty());
    assert!(window.seen(WM_NCLBUTTONDOWN).is_empty());
    assert!(window.seen(WM_NCLBUTTONUP).is_empty());
    window.send(WM_NCRBUTTONUP, close, 0);
    assert!(window.seen(WM_NCRBUTTONUP).is_empty());

    // On the caption the left button's do: Windows moves the window from them.
    window.send(WM_NCMOUSEMOVE, HTCAPTION as WPARAM, 0);
    window.send(WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
    assert_eq!(window.seen(WM_NCMOUSEMOVE), [HTCAPTION as WPARAM]);
    assert_eq!(window.seen(WM_NCLBUTTONDOWN), [HTCAPTION as WPARAM]);
    // Elsewhere in the frame the right button's do too.
    window.send(WM_NCRBUTTONUP, HTTOP as WPARAM, 0);
    assert_eq!(window.seen(WM_NCRBUTTONUP), [HTTOP as WPARAM]);
}

#[test]
fn alt_space_goes_on_to_the_window_where_cpui_opens_the_menu() {
    let window = TestWindow::new("menu");
    window.send(WM_SYSKEYDOWN, VK_SPACE, ALT_DOWN);
    window.send(WM_SYSCHAR, b' ' as WPARAM, ALT_DOWN);
    // winit reports Alt+Space, and CPUI opens the window menu for it.
    assert_eq!(window.seen(WM_SYSKEYDOWN), [VK_SPACE]);
    assert_eq!(window.seen(WM_SYSCHAR), [b' ' as WPARAM]);
    assert!(window.seen(WM_SYSCOMMAND).is_empty(), "the chrome opens no menu of its own");
}

#[test]
fn a_right_click_on_the_caption_asks_for_the_window_menu_where_it_was() {
    let window = TestWindow::new("caption-menu");
    let (x, y) = (300, 12);
    let mut point = POINT { x, y };
    unsafe { ClientToScreen(window.hwnd, &mut point) };
    let lparam = ((point.y as u16 as u32) << 16 | point.x as u16 as u32) as LPARAM;
    window.send(WM_NCRBUTTONUP, HTCAPTION as WPARAM, lparam);
    assert!(window.seen(WM_NCRBUTTONUP).is_empty(), "Windows opens nothing for a caption claimed by hit testing");
    assert_eq!(window.wakes.load(Ordering::SeqCst), 1, "a frame is asked for to open it");
    // In logical pixels of the window, in the scale of the frame it is handed to: the display's
    // scale may have changed since the click.
    let moved = ChromeMetrics { scale_factor: 1.5, ..METRICS };
    let input = window.chrome.sync(moved, &window.waker);
    assert_eq!(input.window_menu, Some((x as f32 / 1.5, y as f32 / 1.5)));
    assert_eq!(window.sync().window_menu, None, "handed over once");
    assert!(window.seen(WM_SYSCOMMAND).is_empty());
}

#[test]
fn window_hides_and_comes_back() {
    let window = TestWindow::new("hide");
    unsafe { ShowWindow(window.hwnd, SW_SHOWNOACTIVATE) };
    assert_ne!(unsafe { IsWindowVisible(window.hwnd) }, 0);
    assert!(window.chrome.hide_window());
    assert_eq!(unsafe { IsWindowVisible(window.hwnd) }, 0, "hidden");
    assert_eq!(window.chrome.hwnd(), Some(window.hwnd), "and alive");
    assert!(window.chrome.show_window());
    assert_eq!(unsafe { IsWindowVisible(window.hwnd) }, 0, "asked, not waited for");
    window.pump();
    assert_ne!(unsafe { IsWindowVisible(window.hwnd) }, 0);
    assert!(window.chrome.hide_window());
}

#[test]
fn minimizing_the_window_wakes_the_app_although_nothing_was_hovered() {
    let window = TestWindow::new("minimize-wake");
    unsafe { ShowWindow(window.hwnd, SW_SHOWNOACTIVATE) };
    let before = window.wakes.load(Ordering::SeqCst);
    unsafe { ShowWindow(window.hwnd, SW_MINIMIZE) };
    assert!(window.wakes.load(Ordering::SeqCst) > before, "the app's next turn reads the minimize");
    unsafe { ShowWindow(window.hwnd, SW_RESTORE) };
}

#[test]
fn hover_does_not_outlive_a_minimized_or_hidden_window() {
    let window = TestWindow::new("stale");
    unsafe { ShowWindow(window.hwnd, SW_SHOWNOACTIVATE) };
    window.send(WM_NCMOUSEMOVE, HTMINBUTTON as WPARAM, 0);
    assert_eq!(window.sync().hovered, Some(ChromeButton::Minimize));
    unsafe { ShowWindow(window.hwnd, SW_MINIMIZE) };
    assert_eq!(window.sync().hovered, None, "minimized from under the pointer");
    unsafe { ShowWindow(window.hwnd, SW_RESTORE) };

    window.send(WM_NCLBUTTONDOWN, HTCLOSE as WPARAM, 0);
    assert_eq!(window.sync().pressed, Some(ChromeButton::Close));
    assert!(window.chrome.hide_window());
    let input = window.sync();
    assert_eq!((input.hovered, input.pressed), (None, None), "hidden from under the pointer");
}

#[test]
fn second_launch_brings_back_a_window_hidden_to_the_tray() {
    // The second instance asks the first to show its window by the main window's title.
    let window = TestWindow::new("relaunch");
    let title = format!("astarot-window-chrome-test-relaunch-{}", std::process::id());
    unsafe { ShowWindow(window.hwnd, SW_SHOWNOACTIVATE) };
    assert!(window.chrome.hide_window());
    assert_eq!(unsafe { IsWindowVisible(window.hwnd) }, 0);
    focus_window_by_title(&title);
    assert_ne!(unsafe { IsWindowVisible(window.hwnd) }, 0, "found by title although hidden");
    assert!(window.chrome.hide_window());
}

#[test]
fn tray_open_brings_back_a_window_hidden_to_the_tray() {
    // What a tray icon will call: the platform's tray action, with the app's chrome in it.
    let title = format!("astarot-window-chrome-test-tray-{}", std::process::id());
    let mut platform = Platform::noop("0.8.0-test", true);
    platform.chrome = main_window_chrome(&title, None);
    assert_eq!(
        platform.tray_action(TrayAction::OpenMainWindow),
        TrayOutcome::ForApp(TrayAction::OpenMainWindow),
        "before the first frame there is no window to show"
    );
    let hwnd = bare_window(&title);
    assert!(platform.chrome.sync(METRICS, &(Arc::new(|| {}) as ChromeWaker)).native_pointer);
    unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    assert!(platform.chrome.hide_window());
    assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
    // From the tray's own thread, while this one, which owns the window, handles no message:
    // the tray is answered at once and is never held up by a busy window.
    let from_tray = platform.clone();
    let outcome = std::thread::spawn(move || from_tray.tray_action(TrayAction::OpenMainWindow)).join().unwrap();
    assert_eq!(outcome, TrayOutcome::Done);
    assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0, "not before the window's thread gets to it");
    pump_messages();
    assert_ne!(unsafe { IsWindowVisible(hwnd) }, 0, "shown again from the tray's thread");

    // Minimized is brought back as well.
    unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
    assert_eq!(platform.tray_action(TrayAction::OpenMainWindow), TrayOutcome::Done);
    pump_messages();
    assert_eq!(unsafe { IsIconic(hwnd) }, 0);
    unsafe { DestroyWindow(hwnd) };
}

#[test]
fn request_to_show_does_not_undo_a_later_hide() {
    // The tray asks to open, and before the window gets to it the user closes it to the tray.
    let window = TestWindow::new("order");
    unsafe { ShowWindow(window.hwnd, SW_SHOWNOACTIVATE) };
    assert!(window.chrome.hide_window());
    assert!(window.chrome.show_window());
    assert!(window.chrome.hide_window());
    window.pump();
    assert_eq!(unsafe { IsWindowVisible(window.hwnd) }, 0, "the hide came last and stands");
    // The next request is good again.
    assert!(window.chrome.show_window());
    window.pump();
    assert_ne!(unsafe { IsWindowVisible(window.hwnd) }, 0);
    assert!(window.chrome.hide_window());
}

#[test]
fn show_message_from_elsewhere_does_nothing() {
    // The message is registered by name, so any program can find and post it.
    let window = TestWindow::new("foreign");
    let name = wide("astarot-app::show-main-window");
    let message = unsafe { RegisterWindowMessageW(name.as_ptr()) };
    assert_ne!(message, 0);
    unsafe { ShowWindow(window.hwnd, SW_SHOWNOACTIVATE) };
    assert!(window.chrome.hide_window());
    for hides in 0..3 {
        window.send(message, hides, 0);
    }
    assert_eq!(unsafe { IsWindowVisible(window.hwnd) }, 0, "no request of the chrome's own is pending");
    // The chrome's own request still works afterwards.
    assert!(window.chrome.show_window());
    window.pump();
    assert_ne!(unsafe { IsWindowVisible(window.hwnd) }, 0);
    assert!(window.chrome.hide_window());

    // A foreign message that arrives before the chrome's own cannot use the request up,
    // whatever it carries: the window comes back.
    assert!(window.chrome.show_window());
    window.send(message, 0, 0);
    window.pump();
    assert_ne!(unsafe { IsWindowVisible(window.hwnd) }, 0, "the chrome's request was not lost");
    // And it cannot bring back a window hidden after the request either.
    assert!(window.chrome.hide_window());
    assert!(window.chrome.show_window());
    assert!(window.chrome.hide_window());
    window.send(message, 2, 0);
    window.send(message, 3, 0);
    window.pump();
    assert_eq!(unsafe { IsWindowVisible(window.hwnd) }, 0, "the later hide stands");
}

#[test]
fn chrome_lets_go_when_the_window_is_destroyed() {
    let window = TestWindow::new("destroy");
    window.send(WM_NCMOUSEMOVE, HTCLOSE as WPARAM, 0);
    unsafe { DestroyWindow(window.hwnd) };
    assert_eq!(window.chrome.hwnd(), None);
    let input = window.sync();
    assert!(!input.native_pointer, "no window: CPUI's pointer drives the title bar again");
    assert_eq!(input.hovered, None);
    assert!(!window.chrome.hide_window());
    assert!(!window.chrome.show_window());
}

#[test]
fn chrome_without_its_window_does_nothing() {
    let chrome = Win32Chrome::for_title("astarot-window-chrome-test-no-such-window");
    let waker: ChromeWaker = Arc::new(|| {});
    assert!(!chrome.sync(METRICS, &waker).native_pointer);
}

/// The window's outer rectangle, as the chrome reads it.
fn outer(hwnd: HWND) -> WindowRect {
    let mut rect = unsafe { std::mem::zeroed() };
    assert_ne!(unsafe { GetWindowRect(hwnd, &mut rect) }, 0);
    WindowRect {
        x: rect.left,
        y: rect.top,
        width: (rect.right - rect.left) as u32,
        height: (rect.bottom - rect.top) as u32,
    }
}

fn move_to(hwnd: HWND, rect: WindowRect) {
    let moved = unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    assert_ne!(moved, 0);
}

const fn at(x: i32, y: i32, width: u32, height: u32) -> WindowRect {
    WindowRect { x, y, width, height }
}

#[test]
fn window_is_put_at_its_saved_place_when_found_and_that_is_not_a_move() {
    let title = format!("astarot-window-chrome-test-opening-{}", std::process::id());
    // Made somewhere else, as CPUI makes it where monitors differ in scale.
    let hwnd = bare_window(&title);
    let saved = at(210, 160, 760, 520);
    assert_ne!(outer(hwnd), saved);
    let chrome = Win32Chrome::for_title(&title).opening_at(saved);
    let waker: ChromeWaker = Arc::new(|| {});

    let first = chrome.sync(METRICS, &waker);
    assert!(first.native_pointer);
    assert_eq!(outer(hwnd), saved, "to the pixel");
    assert_eq!(first.moved_to, None, "opening where it was saved is nothing to save again");
    pump_messages();
    assert_eq!(chrome.sync(METRICS, &waker).moved_to, None);

    // Only the first time: a later frame does not pull the window back.
    move_to(hwnd, at(300, 220, 760, 520));
    assert_eq!(chrome.sync(METRICS, &waker).moved_to, Some(at(300, 220, 760, 520)));
    assert_eq!(outer(hwnd), at(300, 220, 760, 520));
    unsafe { DestroyWindow(hwnd) };
}

#[test]
fn each_move_or_resize_is_reported_once_and_wakes_the_app() {
    let window = TestWindow::new("moved");
    assert_eq!(window.sync().moved_to, None, "the place the window was found at is not a move");
    let wakes = window.wakes.load(Ordering::SeqCst);

    move_to(window.hwnd, at(260, 180, 820, 560));
    assert!(window.wakes.load(Ordering::SeqCst) > wakes, "the app is asked for a frame to save in");
    assert_eq!(window.sync().moved_to, Some(at(260, 180, 820, 560)));
    assert_eq!(window.sync().moved_to, None, "once");

    // Set to the place it has: nothing moved.
    move_to(window.hwnd, at(260, 180, 820, 560));
    assert_eq!(window.sync().moved_to, None);

    // Two changes between frames: the last one is where the window is.
    move_to(window.hwnd, at(270, 180, 820, 560));
    move_to(window.hwnd, at(270, 190, 900, 600));
    assert_eq!(window.sync().moved_to, Some(at(270, 190, 900, 600)));
}

#[test]
fn a_drag_is_one_move_reported_when_it_ends() {
    let window = TestWindow::new("drag");
    // What Windows sends around a drag of the title bar or an edge.
    window.send(WM_ENTERSIZEMOVE, 0, 0);
    move_to(window.hwnd, at(140, 130, 900, 600));
    move_to(window.hwnd, at(180, 150, 900, 600));
    assert_eq!(window.sync().moved_to, None, "not while the window is still being dragged");
    move_to(window.hwnd, at(220, 170, 900, 600));
    window.send(WM_EXITSIZEMOVE, 0, 0);
    assert_eq!(window.sync().moved_to, Some(at(220, 170, 900, 600)));

    // A drag that ends where it began saves nothing.
    window.send(WM_ENTERSIZEMOVE, 0, 0);
    window.send(WM_EXITSIZEMOVE, 0, 0);
    assert_eq!(window.sync().moved_to, None);
}

#[test]
fn a_minimized_window_keeps_the_place_it_had() {
    let window = TestWindow::new("minimized-place");
    move_to(window.hwnd, at(240, 200, 800, 540));
    assert_eq!(window.sync().moved_to, Some(at(240, 200, 800, 540)));

    // Windows parks a minimized window far off the screen: that is not where it is.
    unsafe { ShowWindow(window.hwnd, SW_MINIMIZE) };
    window.pump();
    assert_ne!(unsafe { IsIconic(window.hwnd) }, 0);
    assert_eq!(window.sync().moved_to, None);
    unsafe { ShowWindow(window.hwnd, SW_RESTORE) };
    window.pump();
    assert_eq!(outer(window.hwnd), at(240, 200, 800, 540));
    assert_eq!(window.sync().moved_to, None, "back where it was: nothing to save");

    // Maximized is a place like any other, as in the Tauri app.
    unsafe { ShowWindow(window.hwnd, SW_MAXIMIZE) };
    window.pump();
    assert_eq!(window.sync().moved_to, Some(outer(window.hwnd)));
    unsafe { ShowWindow(window.hwnd, SW_RESTORE) };
    window.pump();
    assert_eq!(window.sync().moved_to, Some(at(240, 200, 800, 540)));
}
