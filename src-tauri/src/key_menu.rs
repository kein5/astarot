//! Windows: a bare Alt or F10 does not put a window into menu mode (Issue #2144).
//!
//! The app's windows have no menu bar and no title bar of Windows' own, yet tao keeps the system
//! menu's style (`WS_SYSMENU`) on them. WebView2 hands a key the page does not use on to the
//! window, so a press and release of Alt reaches it as `WM_SYSKEYUP`, which the default window
//! procedure turns into `WM_SYSCOMMAND` with `SC_KEYMENU` and no character. The window then enters
//! the system menu's modal loop with nothing shown. Until the next click or key, the main window's
//! page answered nothing: UI Automation, the DevTools endpoint and the app's IPC stopped, the UI no
//! longer fed the core's watchdog, and the core stopped itself after 60 seconds. `GetGUIThreadInfo`
//! showed `GUI_INMENUMODE | GUI_SYSTEMMENUMODE` the whole time.
//!
//! Every window of the app now answers that one command itself, so the loop never starts. The
//! command is `SC_KEYMENU` without a character: a bare Alt, or F10. With a character it is left as
//! it was: Alt+Space still opens the window menu (move, size, close), which shows on the screen.
//! On other systems the plugin does nothing.

use tauri::plugin::TauriPlugin;
use tauri::Runtime;

/// The plugin that guards each window as it is made, the main window included.
pub(crate) fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("key-menu")
        .on_window_ready(|window| {
            #[cfg(windows)]
            if let Ok(handle) = window.hwnd() {
                windows::guard(handle.0);
            }
            #[cfg(not(windows))]
            let _ = window;
        })
        .build()
}

/// `WM_SYSCOMMAND`'s command for a menu chosen from the keyboard.
const SC_KEYMENU: usize = 0xF100;

/// Whether a `WM_SYSCOMMAND` would start the menu loop with nothing shown: `SC_KEYMENU` (its low
/// four bits are Windows' own) with no character, which a bare Alt or F10 sends.
fn starts_the_hidden_menu(command: usize, character: isize) -> bool {
    command & 0xFFF0 == SC_KEYMENU && character == 0
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    type Window = *mut c_void;
    type SubclassProc = unsafe extern "system" fn(Window, u32, usize, isize, usize, usize) -> isize;

    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(window: Window, proc: SubclassProc, id: usize, data: usize) -> i32;
        fn DefSubclassProc(window: Window, message: u32, wparam: usize, lparam: isize) -> isize;
    }

    pub(super) const WM_SYSCOMMAND: u32 = 0x0112;
    const SUBCLASS_ID: usize = 0x2144;

    /// Guards one window. On the thread that made it, as `SetWindowSubclass` requires: Tauri calls
    /// its plugins' `on_window_ready` on the main thread.
    pub(super) fn guard(window: Window) {
        // SAFETY: the handle is this process's own live window, and the procedure outlives it (a
        // function of the program). The hexagram's window is subclassed the same way (companion.rs).
        unsafe { SetWindowSubclass(window, guard_proc, SUBCLASS_ID, 0) };
    }

    unsafe extern "system" fn guard_proc(window: Window, message: u32, wparam: usize, lparam: isize, _id: usize, _data: usize) -> isize {
        if message == WM_SYSCOMMAND && super::starts_the_hidden_menu(wparam, lparam) {
            // Handled: an application that processes WM_SYSCOMMAND returns zero.
            return 0;
        }
        // SAFETY: the arguments are the ones this message came with.
        unsafe { DefSubclassProc(window, message, wparam, lparam) }
    }
}

#[cfg(test)]
mod tests {
    use super::{starts_the_hidden_menu, SC_KEYMENU};

    const SC_MINIMIZE: usize = 0xF020;
    const SC_CLOSE: usize = 0xF060;

    #[test]
    fn a_bare_alt_or_f10_is_the_hidden_menu() {
        assert!(starts_the_hidden_menu(SC_KEYMENU, 0));
        // The low four bits are Windows' own and say nothing about the command.
        assert!(starts_the_hidden_menu(SC_KEYMENU | 0x2, 0));
    }

    #[test]
    fn alt_space_and_the_other_commands_are_left_to_windows() {
        assert!(!starts_the_hidden_menu(SC_KEYMENU, ' ' as isize));
        assert!(!starts_the_hidden_menu(SC_KEYMENU, 'f' as isize));
        assert!(!starts_the_hidden_menu(SC_MINIMIZE, 0));
        assert!(!starts_the_hidden_menu(SC_CLOSE, 0));
    }

    /// The guard on a real window: the command a bare Alt sends never reaches the window's own
    /// procedure (the one that would start the menu loop), and Alt+Space still does.
    #[cfg(windows)]
    mod window {
        use super::super::windows::{guard, WM_SYSCOMMAND};
        use super::super::SC_KEYMENU;
        use std::cell::Cell;
        use std::ffi::c_void;

        type Window = *mut c_void;
        type WindowProc = unsafe extern "system" fn(Window, u32, usize, isize) -> isize;

        #[repr(C)]
        struct WindowClass {
            size: u32,
            style: u32,
            proc: WindowProc,
            class_extra: i32,
            window_extra: i32,
            instance: *mut c_void,
            icon: *mut c_void,
            cursor: *mut c_void,
            background: *mut c_void,
            menu_name: *const u16,
            class_name: *const u16,
            small_icon: *mut c_void,
        }

        #[link(name = "user32")]
        unsafe extern "system" {
            fn RegisterClassExW(class: *const WindowClass) -> u16;
            fn CreateWindowExW(ex_style: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: Window, menu: *mut c_void, instance: *mut c_void, param: *mut c_void) -> Window;
            fn DestroyWindow(window: Window) -> i32;
            fn SendMessageW(window: Window, message: u32, wparam: usize, lparam: isize) -> isize;
            fn DefWindowProcW(window: Window, message: u32, wparam: usize, lparam: isize) -> isize;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        }

        /// The window style tao gives the app's windows, the system menu's included.
        const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;

        thread_local! {
            /// The `SC_KEYMENU` characters that reached the window's own procedure.
            static REACHED: Cell<Vec<isize>> = const { Cell::new(Vec::new()) };
        }

        /// Notes each `SC_KEYMENU` and handles it without the default procedure, so no menu loop
        /// starts in the test whatever the guard does.
        unsafe extern "system" fn recording_proc(window: Window, message: u32, wparam: usize, lparam: isize) -> isize {
            if message == WM_SYSCOMMAND && wparam & 0xFFF0 == SC_KEYMENU {
                REACHED.with(|reached| {
                    let mut seen = reached.take();
                    seen.push(lparam);
                    reached.set(seen);
                });
                return 0;
            }
            // SAFETY: the arguments are the ones this message came with.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }

        fn wide(text: &str) -> Vec<u16> {
            text.encode_utf16().chain([0]).collect()
        }

        #[test]
        fn a_guarded_window_never_gets_the_bare_alt_menu() {
            let class_name = wide("astarot-key-menu-test");
            let title = wide("key menu test");
            // SAFETY: the class and window are this test's own, made and destroyed on this thread;
            // the strings outlive the calls; the window is never shown.
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let class = WindowClass {
                    size: size_of::<WindowClass>() as u32,
                    style: 0,
                    proc: recording_proc,
                    class_extra: 0,
                    window_extra: 0,
                    instance,
                    icon: std::ptr::null_mut(),
                    cursor: std::ptr::null_mut(),
                    background: std::ptr::null_mut(),
                    menu_name: std::ptr::null(),
                    class_name: class_name.as_ptr(),
                    small_icon: std::ptr::null_mut(),
                };
                assert_ne!(RegisterClassExW(&class), 0, "the test's window class registers");
                let window = CreateWindowExW(0, class_name.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW, 0, 0, 200, 100, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null_mut());
                assert!(!window.is_null(), "the test's window is made");

                // Unguarded, the bare Alt's command reaches the window.
                SendMessageW(window, WM_SYSCOMMAND, SC_KEYMENU, 0);
                guard(window);
                assert_eq!(SendMessageW(window, WM_SYSCOMMAND, SC_KEYMENU, 0), 0);
                SendMessageW(window, WM_SYSCOMMAND, SC_KEYMENU, ' ' as isize);
                DestroyWindow(window);
            }
            assert_eq!(REACHED.with(Cell::take), vec![0, ' ' as isize]);
        }
    }
}
