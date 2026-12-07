//! How Windows treats the running app for display scaling: what the process and its window say
//! about themselves, and the size the window opens with.
//!
//! These are the facts an application manifest can change (`dpiAwareness`), so they are written
//! down here before one is added: with or without a manifest the app must answer the same.
//!
//! The test starts the real `astarot-app` with settings of its own and reads it from outside. It
//! is ignored in the usual run: the app opens a window and starts the core, which is more than a
//! unit test should. Run it by hand:
//!
//! ```text
//! cargo test -p astarot-app --test window_dpi_win32 -- --ignored --nocapture
//! ```
#![cfg(windows)]

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    GetProcessDpiAwareness, GetWindowDpiAwarenessContext, PROCESS_PER_MONITOR_DPI_AWARE,
    SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

const EXECUTABLE: &str = env!("CARGO_BIN_EXE_astarot-app");

/// The running app, stopped when the test ends however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts the app with its settings and data in `state`. The settings keep it off the network:
/// no message goes to VRChat, and nothing listens for VRChat on the LAN.
fn start(state: &Path) -> Running {
    std::fs::write(
        state.join("config.json"),
        r#"{"SEND_MESSAGE_TO_VRC": false, "OSC_IP_ADDRESS": "127.0.0.2", "CHECK_SOFTWARE_UPDATES": false}"#,
    )
    .expect("write config.json");
    let child = Command::new(EXECUTABLE)
        .env("ASTAROT_CONFIG_DIR", state)
        .env("ASTAROT_DATA_DIR", state)
        .env("ASTAROT_CPUI_MEMORY_SECRETS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start astarot-app");
    Running(child)
}

/// The app's visible main window, waited for.
fn main_window(pid: u32) -> HWND {
    struct Search {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> i32 {
        let search = unsafe { &mut *(data as *mut Search) };
        let mut owner = 0u32;
        let mut title = [0u16; 16];
        let length = unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
            GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32)
        };
        let named = String::from_utf16_lossy(&title[..length.max(0) as usize]) == "ASTAROT";
        if owner == search.pid && named && unsafe { IsWindowVisible(hwnd) } != 0 {
            search.found = hwnd;
            return 0;
        }
        1
    }
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let mut search = Search { pid, found: std::ptr::null_mut() };
        unsafe { EnumWindows(Some(each), &mut search as *mut Search as LPARAM) };
        if !search.found.is_null() {
            return search.found;
        }
        assert!(Instant::now() < deadline, "the app showed no window named ASTAROT");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
#[ignore = "starts the real app and opens its window; run by hand (see the top of this file)"]
fn the_running_app_handles_each_monitors_scale_itself() {
    // Read as a program that handles each monitor's scale: sizes come back in physical pixels.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let state = tempfile::tempdir().expect("tempdir");
    let mut app = start(state.path());
    let pid = app.0.id();
    let hwnd = main_window(pid);
    // The window chrome places the window in its first frames.
    std::thread::sleep(Duration::from_secs(2));

    // The process: aware of each monitor's scale.
    let mut awareness = -1;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        assert!(!process.is_null(), "open the app's process");
        assert!(GetProcessDpiAwareness(process, &mut awareness) >= 0);
        CloseHandle(process);
    }
    assert_eq!(awareness, PROCESS_PER_MONITOR_DPI_AWARE, "the process's DPI awareness");

    // The window: version 2 of it, in which Windows scales nothing for the app.
    let per_monitor_v2 = unsafe {
        AreDpiAwarenessContextsEqual(GetWindowDpiAwarenessContext(hwnd), DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
    } != 0;
    assert!(per_monitor_v2, "the window's DPI awareness context is per monitor, version 2");

    // The size: a first launch opens at 870x654 logical pixels of its monitor.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    assert_ne!(unsafe { GetWindowRect(hwnd, &mut rect) }, 0);
    // A first launch is as large as its monitor's work area at most (the core's rule of
    // placement), so a small or strongly scaled monitor gives a smaller window.
    let mut monitor: MONITORINFO = unsafe { std::mem::zeroed() };
    monitor.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    assert_ne!(unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor) }, 0);
    let work = (monitor.rcWork.right - monitor.rcWork.left, monitor.rcWork.bottom - monitor.rcWork.top);
    let scaled = |logical: f64, limit: i32| ((logical * f64::from(dpi) / 96.0).round() as i32).min(limit);
    println!(
        "awareness={awareness} per_monitor_v2={per_monitor_v2} dpi={dpi} window={}x{} at ({}, {}) work_area={}x{}",
        rect.right - rect.left,
        rect.bottom - rect.top,
        rect.left,
        rect.top,
        work.0,
        work.1
    );
    assert_eq!((rect.right - rect.left, rect.bottom - rect.top), (scaled(870.0, work.0), scaled(654.0, work.1)));

    // Closed as a user closes it; `Running` stops it if that does not end it.
    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.0.try_wait().expect("wait for the app").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    // Ended by itself, and as a program that ended well: a crash on the way out would end it too.
    let status = app.0.try_wait().expect("wait for the app").expect("the app ended when its window was closed");
    println!("exit={status}");
    assert!(status.success(), "the app ended with {status}");
}
