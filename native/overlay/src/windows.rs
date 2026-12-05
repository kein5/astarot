//! Win32 OS-native backend for frameless, transparent, click-through desktop overlays.
//!
//! Uses a dedicated Win32 message-pump thread (`HWND_MESSAGE` coordinator) so every overlay `HWND`
//! is created, modified, and destroyed strictly on its owning thread while exposing a `Send`
//! [`OverlayBackend`] handle.
//!
//! Overlay window styles:
//! - Frameless (`!decorations`): `WS_POPUP`
//! - Transparent (`transparent || opacity < 1.0`): `WS_EX_LAYERED` + `SetLayeredWindowAttributes`
//!   + best-effort `DwmExtendFrameIntoClientArea` (`-1` full-sheet glass margins)
//! - Click-through (`click_through`): `WS_EX_TRANSPARENT` (toggled dynamically via
//!   `SetWindowLongPtrW` + `SWP_FRAMECHANGED`)
//! - Skip taskbar (`skip_taskbar`): `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`
//! - Always on top (`always_on_top`): `WS_EX_TOPMOST` + `HWND_TOPMOST`

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    self as w32wm, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE,
    GWL_STYLE, GetMessageW, HWND_MESSAGE, HWND_NOTOPMOST, HWND_TOPMOST, IsWindow, LWA_ALPHA, MSG,
    PostMessageW, PostQuitMessage, RegisterClassExW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos,
    SetWindowTextW, TranslateMessage, UnregisterClassW, WM_APP, WM_CLOSE, WM_DESTROY, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

use crate::{
    OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec,
    validate_spec_against_capabilities,
};

const WM_APP_COMMAND: u32 = WM_APP + 1;
static NEXT_CLASS_SEQ: AtomicU64 = AtomicU64::new(1);

/// Capabilities provided by [`WindowsOverlayBackend`].
pub const WINDOWS_OVERLAY_CAPABILITIES: OverlayCapabilities = OverlayCapabilities {
    always_on_top: true,
    frameless: true,
    transparent: true,
    click_through: true,
    skip_taskbar: true,
    programmatic_placement: true,
};

enum Command {
    Open {
        spec: OverlayWindowSpec,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Update {
        spec: OverlayWindowSpec,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    SetClickThrough {
        kind: OverlayKind,
        enabled: bool,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Close {
        kind: OverlayKind,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    #[cfg(test)]
    InspectHwnd {
        kind: OverlayKind,
        reply: mpsc::SyncSender<Option<isize>>,
    },
    Shutdown,
}

struct WorkerShared {
    queue: Mutex<VecDeque<Command>>,
    open_kinds: Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>,
}

struct WorkerThreadState {
    windows: BTreeMap<OverlayKind, HWND>,
    hwnd_to_kind: BTreeMap<isize, OverlayKind>,
    shared: Arc<WorkerShared>,
}

thread_local! {
    static WORKER_STATE: RefCell<Option<WorkerThreadState>> = const { RefCell::new(None) };
}

/// Real Win32 desktop overlay backend supporting all three ASTAROT overlay window classes
/// (`Caption`, `CompanionHexagram`, `Avatar`).
pub struct WindowsOverlayBackend {
    coord_hwnd: isize,
    shared: Arc<WorkerShared>,
    worker: Option<JoinHandle<()>>,
}

impl WindowsOverlayBackend {
    /// Starts the dedicated Win32 overlay window thread and registers its window classes.
    pub fn new() -> Result<Self, OverlayError> {
        let shared = Arc::new(WorkerShared {
            queue: Mutex::new(VecDeque::new()),
            open_kinds: Mutex::new(BTreeMap::new()),
        });
        let worker_shared = Arc::clone(&shared);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<isize, OverlayError>>(1);
        let seq = NEXT_CLASS_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let coord_class = encode_wide(format!("AstarotOverlayCoord_{pid}_{seq}"));
        let overlay_class = encode_wide(format!("AstarotOverlayWindow_{pid}_{seq}"));

        let worker = thread::Builder::new()
            .name("astarot-overlay-win32".to_string())
            .spawn(move || {
                run_overlay_thread(coord_class, overlay_class, worker_shared, ready_tx);
            })
            .map_err(|err| OverlayError::Backend(format!("spawn win32 overlay thread: {err}")))?;

        let coord_hwnd = match ready_rx.recv() {
            Ok(Ok(hwnd)) => hwnd,
            Ok(Err(err)) => {
                let _ = worker.join();
                return Err(err);
            }
            Err(_) => {
                let _ = worker.join();
                return Err(OverlayError::Backend(
                    "win32 overlay thread exited before initialization".to_string(),
                ));
            }
        };

        Ok(Self {
            coord_hwnd,
            shared,
            worker: Some(worker),
        })
    }

    fn dispatch(&self, cmd: Command) -> Result<(), OverlayError> {
        // Hold the queue lock across `PostMessageW` so a failed post rolls back the queued
        // command atomically before the worker thread can ever observe it.
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        queue.push_back(cmd);
        let posted = unsafe { PostMessageW(self.coord_hwnd as HWND, WM_APP_COMMAND, 0, 0) };
        if posted == 0 {
            let _ = queue.pop_back();
            return Err(OverlayError::Backend(
                "PostMessageW to win32 overlay thread failed".to_string(),
            ));
        }
        Ok(())
    }

    /// Returns the stored specification for an open overlay, if any.
    pub fn spec(&self, kind: OverlayKind) -> Option<OverlayWindowSpec> {
        self.shared
            .open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&kind)
            .cloned()
    }

    #[cfg(test)]
    pub(crate) fn hwnd(&self, kind: OverlayKind) -> Option<isize> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::InspectHwnd {
            kind,
            reply: reply_tx,
        })
        .ok()?;
        reply_rx.recv().ok().flatten()
    }
}

impl Drop for WindowsOverlayBackend {
    fn drop(&mut self) {
        let mut signaled = false;
        if self.coord_hwnd != 0 {
            signaled = self.dispatch(Command::Shutdown).is_ok();
            if !signaled {
                signaled =
                    unsafe { PostMessageW(self.coord_hwnd as HWND, WM_CLOSE, 0, 0) } != 0;
            }
        }
        if signaled && let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl OverlayBackend for WindowsOverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        WINDOWS_OVERLAY_CAPABILITIES
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, WINDOWS_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::Open {
            spec: spec.clone(),
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        if !self.is_open(spec.kind) {
            return Err(OverlayError::NotOpen(spec.kind));
        }
        validate_spec_against_capabilities(spec, WINDOWS_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::Update {
            spec: spec.clone(),
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        if !self.is_open(kind) {
            return Err(OverlayError::NotOpen(kind));
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::SetClickThrough {
            kind,
            enabled,
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        if !self.is_open(kind) {
            return Ok(());
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::Close {
            kind,
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.shared
            .open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&kind)
    }
}

fn encode_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

fn opacity_to_alpha(opacity: f32) -> u8 {
    let clamped = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    (clamped * 255.0).round() as u8
}

fn compute_styles(spec: &OverlayWindowSpec) -> (u32, u32) {
    let style = if spec.decorations {
        WS_OVERLAPPEDWINDOW
    } else {
        WS_POPUP
    };
    let mut ex_style = 0_u32;
    // Top-level Win32 input click-through requires `WS_EX_LAYERED | WS_EX_TRANSPARENT`.
    if spec.transparent || opacity_to_alpha(spec.opacity) < 255 || spec.click_through {
        ex_style |= WS_EX_LAYERED;
    }
    if spec.click_through {
        ex_style |= WS_EX_TRANSPARENT;
    }
    if spec.skip_taskbar {
        ex_style |= WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    }
    if spec.always_on_top {
        ex_style |= WS_EX_TOPMOST;
    }
    (style, ex_style)
}

unsafe fn apply_window_attributes(hwnd: HWND, spec: &OverlayWindowSpec) {
    let (style, ex_style) = compute_styles(spec);
    unsafe {
        let current_style = get_window_long_ptr(hwnd, GWL_STYLE) as u32;
        let next_style = style | (current_style & WS_VISIBLE);
        set_window_long_ptr(hwnd, GWL_STYLE, next_style as isize);
        set_window_long_ptr(hwnd, GWL_EXSTYLE, ex_style as isize);
    }

    if (ex_style & WS_EX_LAYERED) != 0 {
        let alpha = opacity_to_alpha(spec.opacity);
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, 0 as COLORREF, alpha, LWA_ALPHA);
        }
    }

    if spec.transparent {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // Best-effort: DWM composition can be unavailable in headless sessions, so ignore HRESULT.
        let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
    }

    let z_after = if spec.always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let width = spec.bounds.width.max(1) as i32;
    let height = spec.bounds.height.max(1) as i32;
    unsafe {
        SetWindowPos(
            hwnd,
            z_after,
            spec.bounds.x,
            spec.bounds.y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
    }
}

fn run_overlay_thread(
    coord_class: Vec<u16>,
    overlay_class: Vec<u16>,
    shared: Arc<WorkerShared>,
    ready_tx: mpsc::SyncSender<Result<isize, OverlayError>>,
) {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());

        let coord_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(coord_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: coord_class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&coord_wc) == 0 {
            let _ = ready_tx.send(Err(OverlayError::Backend(
                "RegisterClassExW for overlay coordinator failed".to_string(),
            )));
            return;
        }

        let overlay_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(overlay_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: GetStockObject(BLACK_BRUSH),
            lpszMenuName: std::ptr::null(),
            lpszClassName: overlay_class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&overlay_wc) == 0 {
            UnregisterClassW(coord_class.as_ptr(), hinstance);
            let _ = ready_tx.send(Err(OverlayError::Backend(
                "RegisterClassExW for overlay window failed".to_string(),
            )));
            return;
        }

        let coord_hwnd = CreateWindowExW(
            0,
            coord_class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if coord_hwnd.is_null() {
            UnregisterClassW(overlay_class.as_ptr(), hinstance);
            UnregisterClassW(coord_class.as_ptr(), hinstance);
            let _ = ready_tx.send(Err(OverlayError::Backend(
                "CreateWindowExW for overlay coordinator failed".to_string(),
            )));
            return;
        }

        WORKER_STATE.with(|slot| {
            *slot.borrow_mut() = Some(WorkerThreadState {
                windows: BTreeMap::new(),
                hwnd_to_kind: BTreeMap::new(),
                shared: Arc::clone(&shared),
            });
        });

        let _ = ready_tx.send(Ok(coord_hwnd as isize));

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_APP_COMMAND {
                let mut should_exit = false;
                loop {
                    let next_cmd = {
                        let mut queue = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
                        queue.pop_front()
                    };
                    let Some(cmd) = next_cmd else {
                        break;
                    };
                    match cmd {
                        Command::Open { spec, reply } => {
                            let (style, ex_style) = compute_styles(&spec);
                            let title = encode_wide(&spec.title);
                            let hwnd = CreateWindowExW(
                                ex_style,
                                overlay_class.as_ptr(),
                                title.as_ptr(),
                                style,
                                spec.bounds.x,
                                spec.bounds.y,
                                spec.bounds.width.max(1) as i32,
                                spec.bounds.height.max(1) as i32,
                                std::ptr::null_mut(),
                                std::ptr::null_mut(),
                                hinstance,
                                std::ptr::null(),
                            );
                            if hwnd.is_null() {
                                let _ = reply.send(Err(OverlayError::Backend(format!(
                                    "CreateWindowExW failed for {}",
                                    spec.kind.label()
                                ))));
                            } else {
                                apply_window_attributes(hwnd, &spec);
                                let old_hwnd = WORKER_STATE.with(|slot| {
                                    let mut guard = slot.borrow_mut();
                                    let state = guard.as_mut().expect("worker state initialized");
                                    let prev = state.windows.insert(spec.kind, hwnd);
                                    if let Some(old) = prev {
                                        state.hwnd_to_kind.remove(&(old as isize));
                                    }
                                    state.hwnd_to_kind.insert(hwnd as isize, spec.kind);
                                    state
                                        .shared
                                        .open_kinds
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .insert(spec.kind, spec.clone());
                                    prev
                                });
                                if let Some(old) = old_hwnd {
                                    DestroyWindow(old);
                                }
                                let _ = reply.send(Ok(()));
                            }
                        }
                        Command::Update { spec, reply } => {
                            let target = WORKER_STATE.with(|slot| {
                                slot.borrow()
                                    .as_ref()
                                    .and_then(|s| s.windows.get(&spec.kind).copied())
                            });
                            if let Some(hwnd) = target
                                && IsWindow(hwnd) != 0
                            {
                                let title = encode_wide(&spec.title);
                                SetWindowTextW(hwnd, title.as_ptr());
                                apply_window_attributes(hwnd, &spec);
                                shared
                                    .open_kinds
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .insert(spec.kind, spec.clone());
                                let _ = reply.send(Ok(()));
                            } else {
                                remove_live_kind(&shared, spec.kind);
                                let _ = reply.send(Err(OverlayError::NotOpen(spec.kind)));
                            }
                        }
                        Command::SetClickThrough {
                            kind,
                            enabled,
                            reply,
                        } => {
                            let target = WORKER_STATE.with(|slot| {
                                slot.borrow()
                                    .as_ref()
                                    .and_then(|s| s.windows.get(&kind).copied())
                            });
                            if let Some(hwnd) = target
                                && IsWindow(hwnd) != 0
                            {
                                let updated_spec = {
                                    let mut open = shared
                                        .open_kinds
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner());
                                    open.get_mut(&kind).map(|s| {
                                        s.click_through = enabled;
                                        s.clone()
                                    })
                                };
                                let alpha = updated_spec
                                    .as_ref()
                                    .map_or(255, |s| opacity_to_alpha(s.opacity));
                                let current = get_window_long_ptr(hwnd, GWL_EXSTYLE) as u32;
                                let next = if enabled {
                                    current | WS_EX_LAYERED | WS_EX_TRANSPARENT
                                } else {
                                    let keep_layered = updated_spec.as_ref().is_some_and(|s| {
                                        s.transparent || opacity_to_alpha(s.opacity) < 255
                                    });
                                    let mut style = current & !WS_EX_TRANSPARENT;
                                    if !keep_layered {
                                        style &= !WS_EX_LAYERED;
                                    }
                                    style
                                };
                                set_window_long_ptr(hwnd, GWL_EXSTYLE, next as isize);
                                if (next & WS_EX_LAYERED) != 0 {
                                    let _ = SetLayeredWindowAttributes(
                                        hwnd,
                                        0 as COLORREF,
                                        alpha,
                                        LWA_ALPHA,
                                    );
                                }
                                SetWindowPos(
                                    hwnd,
                                    std::ptr::null_mut(),
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE
                                        | SWP_NOSIZE
                                        | SWP_NOZORDER
                                        | SWP_NOACTIVATE
                                        | SWP_FRAMECHANGED,
                                );
                                let _ = reply.send(Ok(()));
                            } else {
                                remove_live_kind(&shared, kind);
                                let _ = reply.send(Err(OverlayError::NotOpen(kind)));
                            }
                        }
                        Command::Close { kind, reply } => {
                            let target = remove_live_kind(&shared, kind);
                            if let Some(hwnd) = target {
                                DestroyWindow(hwnd);
                            }
                            let _ = reply.send(Ok(()));
                        }
                        #[cfg(test)]
                        Command::InspectHwnd { kind, reply } => {
                            let hwnd = WORKER_STATE.with(|slot| {
                                slot.borrow()
                                    .as_ref()
                                    .and_then(|s| s.windows.get(&kind).copied())
                                    .filter(|&h| IsWindow(h) != 0)
                                    .map(|h| h as isize)
                            });
                            let _ = reply.send(hwnd);
                        }
                        Command::Shutdown => {
                            should_exit = true;
                        }
                    }
                }
                if should_exit {
                    let remaining = take_all_live_windows(&shared);
                    for hwnd in remaining {
                        DestroyWindow(hwnd);
                    }
                    DestroyWindow(coord_hwnd);
                    PostQuitMessage(0);
                }
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let remaining = take_all_live_windows(&shared);
        for hwnd in remaining {
            DestroyWindow(hwnd);
        }
        WORKER_STATE.with(|slot| {
            *slot.borrow_mut() = None;
        });
        UnregisterClassW(overlay_class.as_ptr(), hinstance);
        UnregisterClassW(coord_class.as_ptr(), hinstance);
    }
}

fn remove_live_kind(shared: &WorkerShared, kind: OverlayKind) -> Option<HWND> {
    let hwnd = WORKER_STATE.with(|slot| {
        slot.borrow_mut().as_mut().and_then(|state| {
            let removed = state.windows.remove(&kind);
            if let Some(h) = removed {
                state.hwnd_to_kind.remove(&(h as isize));
            }
            removed
        })
    });
    shared
        .open_kinds
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&kind);
    hwnd
}

fn take_all_live_windows(shared: &WorkerShared) -> Vec<HWND> {
    let hwnds = WORKER_STATE.with(|slot| {
        slot.borrow_mut()
            .as_mut()
            .map(|state| {
                state.hwnd_to_kind.clear();
                std::mem::take(&mut state.windows).into_values().collect()
            })
            .unwrap_or_default()
    });
    shared
        .open_kinds
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    hwnds
}

unsafe extern "system" fn coord_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn overlay_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        WORKER_STATE.with(|slot| {
            if let Ok(mut guard) = slot.try_borrow_mut()
                && let Some(state) = guard.as_mut()
                && let Some(kind) = state.hwnd_to_kind.remove(&(hwnd as isize))
                && state.windows.get(&kind).copied() == Some(hwnd)
            {
                state.windows.remove(&kind);
                state
                    .shared
                    .open_kinds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&kind);
            }
        });
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(target_pointer_width = "64")]
unsafe fn set_window_long_ptr(hwnd: HWND, index: i32, value: isize) -> isize {
    unsafe { w32wm::SetWindowLongPtrW(hwnd, index, value) }
}

#[cfg(target_pointer_width = "32")]
unsafe fn set_window_long_ptr(hwnd: HWND, index: i32, value: isize) -> isize {
    unsafe { w32wm::SetWindowLongW(hwnd, index, value as i32) as isize }
}

#[cfg(target_pointer_width = "64")]
unsafe fn get_window_long_ptr(hwnd: HWND, index: i32) -> isize {
    unsafe { w32wm::GetWindowLongPtrW(hwnd, index) }
}

#[cfg(target_pointer_width = "32")]
unsafe fn get_window_long_ptr(hwnd: HWND, index: i32) -> isize {
    unsafe { w32wm::GetWindowLongW(hwnd, index) as isize }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OverlayManager, OverlayRect};
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

    #[test]
    fn win32_backend_creates_all_three_overlays_toggles_click_through_and_cleans_up() {
        let backend = WindowsOverlayBackend::new().expect("start win32 overlay backend");
        let mut mgr = OverlayManager::new(backend);

        let caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 120,
            y: 160,
            width: 480,
            height: 96,
        });
        let companion = OverlayWindowSpec::companion_hexagram_default(OverlayRect {
            x: 640,
            y: 200,
            width: 112,
            height: 112,
        });
        let avatar = OverlayWindowSpec::avatar_default(OverlayRect {
            x: 800,
            y: 220,
            width: 240,
            height: 320,
        });

        mgr.show(&caption).expect("open caption overlay");
        mgr.show(&companion).expect("open companion overlay");
        mgr.show(&avatar).expect("open avatar overlay");

        let caption_hwnd = mgr
            .backend()
            .hwnd(OverlayKind::Caption)
            .expect("caption HWND") as HWND;
        let companion_hwnd = mgr
            .backend()
            .hwnd(OverlayKind::CompanionHexagram)
            .expect("companion HWND") as HWND;
        let avatar_hwnd = mgr
            .backend()
            .hwnd(OverlayKind::Avatar)
            .expect("avatar HWND") as HWND;

        unsafe {
            assert_ne!(IsWindow(caption_hwnd), 0);
            assert_ne!(IsWindow(companion_hwnd), 0);
            assert_ne!(IsWindow(avatar_hwnd), 0);

            let style = get_window_long_ptr(caption_hwnd, GWL_STYLE) as u32;
            let ex_style = get_window_long_ptr(caption_hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(style & WS_POPUP, 0, "caption must be frameless WS_POPUP");
            assert_ne!(ex_style & WS_EX_LAYERED, 0, "caption must have WS_EX_LAYERED");
            assert_ne!(
                ex_style & WS_EX_TRANSPARENT,
                0,
                "caption must start click-through"
            );
            assert_ne!(
                ex_style & WS_EX_TOOLWINDOW,
                0,
                "caption must be hidden from taskbar"
            );
            assert_ne!(ex_style & WS_EX_TOPMOST, 0, "caption must be topmost");

            // Companion starts interactive (not click-through).
            let comp_ex = get_window_long_ptr(companion_hwnd, GWL_EXSTYLE) as u32;
            assert_eq!(comp_ex & WS_EX_TRANSPARENT, 0);
            assert_ne!(comp_ex & WS_EX_LAYERED, 0);
            assert_ne!(comp_ex & WS_EX_TOOLWINDOW, 0);

            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            assert_ne!(GetWindowRect(caption_hwnd, &mut rect), 0);
            assert_eq!(rect.right - rect.left, 480);
            assert_eq!(rect.bottom - rect.top, 96);
        }

        // Toggle click-through off then back on for repositioning mode.
        mgr.set_click_through(OverlayKind::Caption, false)
            .expect("disable click-through");
        unsafe {
            let ex_style = get_window_long_ptr(caption_hwnd, GWL_EXSTYLE) as u32;
            assert_eq!(
                ex_style & WS_EX_TRANSPARENT,
                0,
                "WS_EX_TRANSPARENT must clear when click-through is disabled"
            );
        }

        mgr.set_click_through(OverlayKind::Caption, true)
            .expect("re-enable click-through");
        unsafe {
            let ex_style = get_window_long_ptr(caption_hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(
                ex_style & WS_EX_TRANSPARENT,
                0,
                "WS_EX_TRANSPARENT must restore when click-through is re-enabled"
            );
        }

        // Update placement & opacity.
        let mut moved = caption.clone();
        moved.bounds = OverlayRect {
            x: 150,
            y: 180,
            width: 520,
            height: 110,
        };
        moved.opacity = 0.85;
        mgr.show(&moved).expect("update caption overlay");
        unsafe {
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            assert_ne!(GetWindowRect(caption_hwnd, &mut rect), 0);
            assert_eq!(rect.right - rect.left, 520);
            assert_eq!(rect.bottom - rect.top, 110);
        }

        // Hide Avatar and verify its HWND is destroyed while others remain alive.
        mgr.hide(OverlayKind::Avatar).expect("close avatar");
        assert!(!mgr.is_open(OverlayKind::Avatar));
        unsafe {
            assert_eq!(IsWindow(avatar_hwnd), 0);
            assert_ne!(IsWindow(caption_hwnd), 0);
        }

        // Dropping the manager destroys all remaining overlay HWNDs cleanly.
        drop(mgr);
        unsafe {
            assert_eq!(IsWindow(caption_hwnd), 0);
            assert_eq!(IsWindow(companion_hwnd), 0);
        }
    }

    #[test]
    fn win32_backend_handles_opaque_click_through_decorations_and_user_close() {
        let backend = WindowsOverlayBackend::new().expect("start win32 overlay backend");
        let mut mgr = OverlayManager::new(backend);

        // Opaque + click_through must still set WS_EX_LAYERED so Win32 passes clicks through.
        let mut spec = OverlayWindowSpec::avatar_default(OverlayRect {
            x: 100,
            y: 100,
            width: 240,
            height: 240,
        });
        spec.transparent = false;
        spec.opacity = 1.0;
        spec.click_through = true;
        mgr.show(&spec).expect("open opaque click-through overlay");

        let hwnd1 = mgr.backend().hwnd(OverlayKind::Avatar).expect("hwnd1") as HWND;
        unsafe {
            let ex = get_window_long_ptr(hwnd1, GWL_EXSTYLE) as u32;
            assert_ne!(ex & WS_EX_LAYERED, 0, "opaque click-through must set WS_EX_LAYERED");
            assert_ne!(ex & WS_EX_TRANSPARENT, 0);
        }

        // Updating `decorations` from false -> true must update GWL_STYLE.
        spec.decorations = true;
        spec.skip_taskbar = false;
        spec.click_through = false;
        mgr.show(&spec).expect("update decorations");
        unsafe {
            let style = get_window_long_ptr(hwnd1, GWL_STYLE) as u32;
            assert_eq!(
                style & WS_OVERLAPPEDWINDOW,
                WS_OVERLAPPEDWINDOW,
                "decorations=true must set all WS_OVERLAPPEDWINDOW bits"
            );
        }

        // Simulate user closing the decorated window via WM_CLOSE.
        unsafe {
            PostMessageW(hwnd1, WM_CLOSE, 0, 0);
        }
        for _ in 0..50 {
            if !mgr.is_open(OverlayKind::Avatar) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !mgr.is_open(OverlayKind::Avatar),
            "WM_DESTROY must clear open_kinds after user close"
        );

        // Re-showing must recreate a fresh valid HWND.
        mgr.show(&spec).expect("reopen after user close");
        let hwnd2 = mgr.backend().hwnd(OverlayKind::Avatar).expect("hwnd2") as HWND;
        assert_ne!(hwnd1, hwnd2);
        unsafe {
            assert_ne!(IsWindow(hwnd2), 0);
        }
        drop(mgr);
    }
}
