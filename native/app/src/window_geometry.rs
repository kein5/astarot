//! The main window's place and size from one run to the next (`MAIN_WINDOW_GEOMETRY`).
//!
//! The setting is shared with the Tauri app of 0.8.x, so it is read and written as that app did
//! (`src-tauri/src/window_placement.rs` and `src-ui/logics/common/useWindow.ts` in v0.8.0):
//!
//! - **What is saved** is the window's outer rectangle in physical pixels, each time the window
//!   has been moved or resized and is not minimized. A maximized window is saved as it is.
//! - **Where the window opens** is decided by the core's rule
//!   ([`astarot_core::config::window_placement::place`]): at the saved place, brought back onto
//!   a monitor if its own is gone, or centred the first time.
//!
//! Windows only. [`startup_opening`] finds the place before the window exists, the window is
//! asked to open there ([`open_at`]), and the window chrome puts it there to the pixel when it
//! finds the window ([`crate::window_chrome`]), which also reports each later move. Elsewhere the
//! window opens where the system puts it and nothing is saved: a Wayland window cannot place
//! itself, and X11 is not done yet.

use std::path::Path;

use astarot_core::config::bootstrap::WindowGeometry;
use astarot_core::config::window_placement::{Monitor, monitor_of, place};
use astarot_platform::WindowRect;
use cpui::Options;

/// Where the main window opens: its outer rectangle in physical pixels, and the display scale
/// of the monitor it opens on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    pub geometry: WindowGeometry,
    pub scale: f64,
}

impl Opening {
    /// The rectangle for the window chrome.
    pub fn rect(&self) -> WindowRect {
        let WindowGeometry { x, y, width, height } = self.geometry;
        WindowRect { x, y, width, height }
    }
}

/// Where a window saved at `saved` opens on `monitors`; `primary` takes a first launch and a
/// window whose monitor is gone. `None` when no monitor is known.
pub fn opening(saved: Option<WindowGeometry>, monitors: &[Monitor], primary: Option<Monitor>) -> Option<Opening> {
    let geometry = place(saved, monitors, primary)?;
    let scale = monitor_of(geometry, monitors).or(primary).map_or(1.0, |monitor| monitor.scale);
    Some(Opening { geometry, scale: if scale > 0.0 { scale } else { 1.0 } })
}

/// Where the main window opens in this run, from the settings saved in `state_dir`. Read from
/// the file, before the core opens it: the core may save again as soon as it starts.
/// `None` where the window is left to the system (see the module's text).
pub fn startup_opening(state_dir: &Path) -> Option<Opening> {
    #[cfg(windows)]
    {
        use astarot_core::config::bootstrap::{BootstrapConfig, SavedWindow};
        let saved = BootstrapConfig::load(state_dir).window_geometry(SavedWindow::Main);
        let (monitors, primary) = win32::monitors();
        opening(saved, &monitors, primary)
    }
    #[cfg(not(windows))]
    {
        let _ = state_dir;
        None
    }
}

/// `options` asking for the window at `opening`. CPUI takes logical pixels, so the rectangle is
/// divided by the scale of the monitor it is on; the window chrome corrects what a different
/// scale leaves off once the window exists.
#[must_use]
pub fn open_at(options: Options, opening: Option<Opening>) -> Options {
    let Some(Opening { geometry, scale }) = opening else {
        return options;
    };
    let logical = |value: f64| (value / scale) as f32;
    options
        .position(logical(f64::from(geometry.x)), logical(f64::from(geometry.y)))
        .size(logical(f64::from(geometry.width)), logical(f64::from(geometry.height)))
}

#[cfg(windows)]
pub(crate) mod win32 {
    use astarot_core::config::window_placement::{Monitor, Rect};
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
    };

    /// `MONITORINFO::dwFlags`: this is the primary monitor.
    const MONITORINFOF_PRIMARY: u32 = 1;

    fn rect(from: RECT) -> Rect {
        Rect {
            x: from.left,
            y: from.top,
            width: (from.right - from.left).max(0) as u32,
            height: (from.bottom - from.top).max(0) as u32,
        }
    }

    /// The monitors and the primary one among them, in physical pixels.
    ///
    /// Asked before the window exists, when the process has not yet said that it handles each
    /// monitor's scale itself (winit says so when it starts). Until then Windows answers in the
    /// scaled coordinates of a program that does not, so this thread says it for the length of
    /// the call and then takes it back.
    pub fn monitors() -> (Vec<Monitor>, Option<Monitor>) {
        struct Found {
            monitors: Vec<Monitor>,
            primary: Option<Monitor>,
        }
        unsafe extern "system" fn each(monitor: HMONITOR, _dc: HDC, _area: *mut RECT, data: LPARAM) -> i32 {
            let found = unsafe { &mut *(data as *mut Found) };
            let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
                return 1;
            }
            let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
            // Refused before Windows 8.1: the scale then stays 1.
            if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } < 0 || dpi_x == 0 {
                dpi_x = 96;
            }
            let this = Monitor {
                bounds: rect(info.rcMonitor),
                work_area: rect(info.rcWork),
                scale: f64::from(dpi_x) / 96.0,
            };
            if info.dwFlags & MONITORINFOF_PRIMARY != 0 {
                found.primary = Some(this);
            }
            found.monitors.push(this);
            1
        }
        let mut found = Found { monitors: Vec::new(), primary: None };
        unsafe {
            let before = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each), &mut found as *mut Found as LPARAM);
            if !before.is_null() {
                SetThreadDpiAwarenessContext(before);
            }
        }
        (found.monitors, found.primary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::config::bootstrap::BUILT_IN_GEOMETRY;
    use astarot_core::config::window_placement::Rect;

    const fn g(x: i32, y: i32, width: u32, height: u32) -> WindowGeometry {
        WindowGeometry { x, y, width, height }
    }
    const MAIN: Monitor = Monitor {
        bounds: Rect { x: 0, y: 0, width: 1920, height: 1080 },
        work_area: Rect { x: 0, y: 0, width: 1920, height: 1040 },
        scale: 1.0,
    };
    const RIGHT: Monitor = Monitor {
        bounds: Rect { x: 1920, y: 0, width: 2560, height: 1600 },
        work_area: Rect { x: 1920, y: 0, width: 2560, height: 1520 },
        scale: 1.25,
    };

    #[test]
    fn a_saved_window_opens_where_it_was_with_its_monitors_scale() {
        let at = opening(Some(g(2000, 100, 1000, 800)), &[MAIN, RIGHT], Some(MAIN)).expect("a monitor");
        assert_eq!(at, Opening { geometry: g(2000, 100, 1000, 800), scale: 1.25 });
        assert_eq!(at.rect(), WindowRect { x: 2000, y: 100, width: 1000, height: 800 });

        // CPUI is asked in logical pixels of that monitor.
        let options = open_at(Options::new("t"), Some(at));
        assert_eq!(options.position, Some((1600.0, 80.0)));
        assert_eq!(options.size, (800.0, 640.0));
    }

    #[test]
    fn a_first_launch_is_centred_on_the_primary_monitor_at_the_default_size() {
        for saved in [None, Some(BUILT_IN_GEOMETRY)] {
            let at = opening(saved, &[MAIN, RIGHT], Some(RIGHT)).expect("a monitor");
            // 870x654 logical pixels at 125%, centred in the area the taskbar leaves.
            assert_eq!(at, Opening { geometry: g(1920 + 736, 351, 1088, 818), scale: 1.25 });
            assert_eq!(open_at(Options::new("t"), Some(at)).size, (870.4, 654.4));
        }
    }

    #[test]
    fn a_window_whose_monitor_is_gone_opens_on_the_primary_one() {
        let at = opening(Some(g(2000, 100, 1000, 800)), &[MAIN], Some(MAIN)).expect("a monitor");
        assert_eq!(at, Opening { geometry: g(920, 100, 1000, 800), scale: 1.0 });
    }

    #[test]
    fn without_a_monitor_or_a_place_the_options_are_left_alone() {
        assert_eq!(opening(Some(g(1, 2, 3, 4)), &[], None), None);
        let options = open_at(Options::new("t").size(870, 654), None);
        assert_eq!((options.position, options.size), (None, (870.0, 654.0)));
    }

    #[cfg(windows)]
    #[test]
    fn windows_lists_its_monitors_with_one_primary_inside_them() {
        let (monitors, primary) = win32::monitors();
        // A session without a display (some CI runners) lists none: nothing to check then.
        if monitors.is_empty() {
            assert_eq!(primary, None);
            return;
        }
        let primary = primary.expect("one monitor is the primary one");
        assert!(monitors.contains(&primary));
        // The primary monitor's top left is the origin of the screen's coordinates.
        assert_eq!((primary.bounds.x, primary.bounds.y), (0, 0));
        for monitor in monitors {
            assert!(monitor.scale >= 1.0, "{monitor:?}");
            assert!(monitor.work_area.width <= monitor.bounds.width && monitor.work_area.height <= monitor.bounds.height);
        }
    }

    #[test]
    fn a_first_run_without_settings_still_has_a_place_on_windows() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at = startup_opening(dir.path());
        if cfg!(windows) {
            // With a display there is a place; without one the system places the window.
            if let Some(at) = at {
                assert!(at.geometry.width > 0 && at.geometry.height > 0 && at.scale >= 1.0);
            }
        } else {
            assert_eq!(at, None);
        }
    }
}
