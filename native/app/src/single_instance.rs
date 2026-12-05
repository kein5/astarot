//! Single-instance guard for `astarot-app`.
//!
//! Prevents concurrent launches from opening and overwriting the same `config.json` profile
//! (including coexistence with the shipping Tauri host `src-tauri`).
//!
//! - Enablement mirrors `src-tauri/src/single_instance.rs`: active in release builds using the
//!   default state directory, disabled in debug builds or when an explicit `ASTAROT_CONFIG_DIR` /
//!   `VRCT_CONFIG_DIR` is set so worktrees and isolated tests can run concurrently.
//! - On Windows, uses the exact same named mutex (`{id}-sim`), hidden message window
//!   (`{id}-sic` / `{id}-siw`), and `WM_COPYDATA` (`1543` / `1542`) protocol as
//!   `tauri-plugin-single-instance`, providing bidirectional interoperability with `src-tauri`:
//!   a second launch forwards its arguments to the running instance (restoring its main window)
//!   and exits cleanly before touching `config.json`.
//! - On Unix platforms, acquires a non-blocking exclusive advisory file lock inside `state_dir`.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::sync::Arc;

/// Application identifier matching `src-tauri/tauri.conf.json` (`identifier`).
pub const APP_IDENTIFIER: &str = "io.github.kein5.astarot";

/// Callback invoked on the primary instance when a secondary launch forwards its arguments.
pub type SecondInstanceCallback = Arc<dyn Fn(Vec<String>, String) + Send + Sync>;

/// Returns whether single-instance locking should be active for this launch.
///
/// Mirrors `src-tauri/src/single_instance.rs`: debug builds and runs with an explicit non-empty
/// config directory stay independent.
pub fn single_instance_enabled(debug_build: bool, config_dir: Option<&OsStr>) -> bool {
    !debug_build && config_dir.is_none_or(OsStr::is_empty)
}

/// Outcome of attempting to acquire the single-instance lock.
pub enum SingleInstance {
    /// This process owns the single-instance lock for the lifetime of the guard.
    Primary(InstanceGuard),
    /// Another instance is already running; this process must exit without opening `config.json`.
    Secondary {
        /// Whether the running primary instance acknowledged the wake/activation message.
        notified: bool,
    },
}

/// RAII guard holding the OS single-instance lock until dropped.
pub struct InstanceGuard {
    #[cfg(windows)]
    _inner: win_impl::WinGuard,
    #[cfg(not(windows))]
    _inner: unix_impl::UnixGuard,
}

impl std::fmt::Debug for InstanceGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstanceGuard").finish_non_exhaustive()
    }
}

/// Attempts to acquire the single-instance lock for `app_id` (normally [`APP_IDENTIFIER`]).
///
/// If another instance already owns the lock, sends a wake notification to it (Windows
/// `WM_COPYDATA` or Linux D-Bus `org.SingleInstance.DBus.ExecuteCallback`) and returns
/// [`SingleInstance::Secondary`].
pub fn acquire(
    app_id: &str,
    state_dir: &Path,
    on_second_instance: SecondInstanceCallback,
) -> io::Result<SingleInstance> {
    #[cfg(windows)]
    {
        let _ = state_dir;
        win_impl::acquire(app_id, on_second_instance)
    }
    #[cfg(not(windows))]
    {
        unix_impl::acquire(app_id, state_dir, on_second_instance)
    }
}

/// D-Bus well-known service name matching `tauri-plugin-single-instance` on Linux
/// (`<app_id>.SingleInstance`).
pub fn dbus_service_name(app_id: &str) -> String {
    format!("{app_id}.SingleInstance")
}

/// D-Bus object path matching `tauri-plugin-single-instance` on Linux
/// (`/<service_name with '.' -> '/' and '-' -> '_'>`).
pub fn dbus_object_path(service_name: &str) -> String {
    let mut path = service_name.replace('.', "/").replace('-', "_");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    path
}

/// Restores and brings a top-level window matching `window_title` to the foreground (Windows).
pub fn focus_window_by_title(window_title: &str) {
    #[cfg(windows)]
    win_impl::focus_window_by_title(window_title);
    #[cfg(not(windows))]
    let _ = window_title;
}

#[cfg(windows)]
mod win_impl {
    use super::{InstanceGuard, SecondInstanceCallback, SingleInstance};
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::mpsc;
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        self as w32wm, AllowSetForegroundWindow, CREATESTRUCTW, CreateWindowExW, DefWindowProcW,
        DestroyWindow, DispatchMessageW, EnumWindows, FindWindowW, GWLP_USERDATA, GetMessageW,
        GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, SMTO_NORMAL, SW_RESTORE, SW_SHOW,
        SendMessageTimeoutW, SetForegroundWindow, ShowWindow, TranslateMessage, UnregisterClassW,
        WM_CLOSE, WM_COPYDATA, WM_CREATE, WM_DESTROY, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_OVERLAPPED,
    };

    const WMCOPYDATA_SINGLE_INSTANCE_DATA: usize = 1542;
    const WMCOPYDATA_SINGLE_INSTANCE_DATA_NUL: usize = 1543;
    const FORWARD_TIMEOUT_MS: u32 = 10_000;

    pub(super) struct WinGuard {
        mutex: isize,
        window: isize,
        pump_thread: Option<JoinHandle<()>>,
    }

    impl Drop for WinGuard {
        fn drop(&mut self) {
            if self.window != 0 {
                unsafe {
                    PostMessageW(self.window as HWND, WM_CLOSE, 0, 0);
                }
            }
            if let Some(handle) = self.pump_thread.take() {
                let _ = handle.join();
            }
            if self.mutex != 0 {
                unsafe {
                    ReleaseMutex(self.mutex as _);
                    CloseHandle(self.mutex as _);
                }
            }
        }
    }

    struct UserData {
        callback: SecondInstanceCallback,
    }

    fn encode_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
    }

    pub(super) fn acquire(
        app_id: &str,
        on_second_instance: SecondInstanceCallback,
    ) -> io::Result<SingleInstance> {
        let class_name = encode_wide(format!("{app_id}-sic"));
        let window_name = encode_wide(format!("{app_id}-siw"));
        let mutex_name = encode_wide(format!("{app_id}-sim"));

        let hmutex = unsafe { CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr()) };
        if hmutex.is_null() {
            return Err(io::Error::last_os_error());
        }

        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(hmutex);
            }
            let notified = notify_existing(&class_name, &window_name);
            return Ok(SingleInstance::Secondary { notified });
        }

        let (tx, rx) = mpsc::sync_channel::<isize>(1);
        let pump_thread = match thread::Builder::new()
            .name("astarot-single-instance".to_string())
            .spawn(move || {
                run_message_loop(class_name, window_name, on_second_instance, tx);
            }) {
            Ok(handle) => handle,
            Err(err) => {
                unsafe {
                    ReleaseMutex(hmutex);
                    CloseHandle(hmutex);
                }
                return Err(err);
            }
        };

        let window = rx.recv().unwrap_or(0);
        Ok(SingleInstance::Primary(InstanceGuard {
            _inner: WinGuard {
                mutex: hmutex as isize,
                window,
                pump_thread: Some(pump_thread),
            },
        }))
    }

    fn notify_existing(class_name: &[u16], window_name: &[u16]) -> bool {
        unsafe {
            let mut hwnd = std::ptr::null_mut();
            for _ in 0..40 {
                hwnd = FindWindowW(class_name.as_ptr(), window_name.as_ptr());
                if !hwnd.is_null() {
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
            if hwnd.is_null() {
                return false;
            }

            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 {
                AllowSetForegroundWindow(pid);
            }

            // Both `astarot-app` and `src-tauri` discard forwarded arguments/cwd and only restore
            // the running window, so send a minimal empty wake payload rather than exposing
            // command-line arguments or working directory over Windows messaging.
            let cds = COPYDATASTRUCT {
                dwData: WMCOPYDATA_SINGLE_INSTANCE_DATA_NUL,
                cbData: 0,
                lpData: std::ptr::null_mut(),
            };

            let sent = SendMessageTimeoutW(
                hwnd,
                WM_COPYDATA,
                0,
                &cds as *const _ as LPARAM,
                SMTO_NORMAL,
                FORWARD_TIMEOUT_MS,
                std::ptr::null_mut(),
            );
            sent != 0
        }
    }

    fn run_message_loop(
        class_name: Vec<u16>,
        window_name: Vec<u16>,
        callback: SecondInstanceCallback,
        ready_tx: mpsc::SyncSender<isize>,
    ) {
        unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&class);

            let userdata = Box::into_raw(Box::new(UserData { callback }));
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                userdata.cast(),
            );
            if hwnd.is_null() {
                drop(Box::from_raw(userdata));
                let _ = ready_tx.send(0);
                UnregisterClassW(class_name.as_ptr(), hinstance);
                return;
            }
            let _ = ready_tx.send(hwnd as isize);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            UnregisterClassW(class_name.as_ptr(), hinstance);
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CREATE => {
                let cs = unsafe { &*(lparam as *const CREATESTRUCTW) };
                unsafe { set_window_long_ptr(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
                0
            }
            WM_COPYDATA => {
                let cds = unsafe { &*(lparam as *const COPYDATASTRUCT) };
                let separator = match cds.dwData {
                    WMCOPYDATA_SINGLE_INSTANCE_DATA_NUL => '\0',
                    WMCOPYDATA_SINGLE_INSTANCE_DATA => '|',
                    _ => return 1,
                };
                let bytes = if cds.lpData.is_null() || cds.cbData == 0 {
                    &[][..]
                } else {
                    unsafe {
                        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize)
                    }
                };
                let bytes = if separator == '|' {
                    bytes.split(|b| *b == 0).next().unwrap_or_default()
                } else {
                    bytes
                };
                let text = String::from_utf8_lossy(bytes);
                let mut parts = text.split(separator);
                let cwd = parts.next().unwrap_or_default().to_string();
                let args: Vec<String> = parts.map(ToString::to_string).collect();

                let ptr = unsafe { get_window_long_ptr(hwnd, GWLP_USERDATA) as *const UserData };
                if !ptr.is_null() {
                    let userdata = unsafe { &*ptr };
                    (userdata.callback)(args, cwd);
                }
                1
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                let ptr = unsafe { get_window_long_ptr(hwnd, GWLP_USERDATA) as *mut UserData };
                if !ptr.is_null() {
                    unsafe {
                        set_window_long_ptr(hwnd, GWLP_USERDATA, 0);
                        drop(Box::from_raw(ptr));
                    }
                }
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    struct WindowSearch {
        pid: u32,
        target_title: Vec<u16>,
        found: HWND,
    }

    unsafe extern "system" fn match_own_process_window(hwnd: HWND, lparam: LPARAM) -> i32 {
        let ctx = unsafe { &mut *(lparam as *mut WindowSearch) };
        let mut win_pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut win_pid) };
        if win_pid != ctx.pid {
            return 1;
        }
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if copied > 0 && buf[..copied as usize] == ctx.target_title[..] {
            ctx.found = hwnd;
            return 0;
        }
        1
    }

    pub(super) fn focus_window_by_title(window_title: &str) {
        let mut search = WindowSearch {
            pid: std::process::id(),
            target_title: window_title.encode_utf16().collect(),
            found: std::ptr::null_mut(),
        };
        unsafe {
            EnumWindows(
                Some(match_own_process_window),
                &mut search as *mut WindowSearch as LPARAM,
            );
            let hwnd = search.found;
            if hwnd.is_null() {
                return;
            }
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }
            SetForegroundWindow(hwnd);
        }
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
}

#[cfg(not(windows))]
mod unix_impl {
    use super::{InstanceGuard, SecondInstanceCallback, SingleInstance};
    use std::fs::{self, File, OpenOptions, TryLockError};
    use std::io;
    use std::path::Path;

    #[cfg(target_os = "linux")]
    const DBUS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

    #[cfg(target_os = "linux")]
    struct DbusGuard {
        connection: Option<zbus::Connection>,
        service_name: String,
    }

    #[cfg(target_os = "linux")]
    impl Drop for DbusGuard {
        fn drop(&mut self) {
            if let Some(connection) = self.connection.take() {
                let service_name = self.service_name.clone();
                let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);
                let _ = std::thread::Builder::new()
                    .name("astarot-dbus-release".to_string())
                    .spawn(move || {
                        let _ = zbus::block_on(connection.release_name(service_name.as_str()));
                        drop(connection);
                        let _ = done_tx.send(());
                    });
                let _ = done_rx.recv_timeout(std::time::Duration::from_millis(500));
            }
        }
    }

    #[cfg(target_os = "linux")]
    struct SingleInstanceDbus {
        callback: SecondInstanceCallback,
    }

    #[cfg(target_os = "linux")]
    #[zbus::interface(name = "org.SingleInstance.DBus")]
    impl SingleInstanceDbus {
        fn execute_callback(&self, argv: Vec<String>, cwd: String) {
            (self.callback)(argv, cwd);
        }
    }

    #[cfg(target_os = "linux")]
    struct LateDbusSlot {
        guard: Option<DbusGuard>,
        closed: bool,
    }

    #[cfg(target_os = "linux")]
    struct DbusHandle {
        immediate: Option<DbusGuard>,
        late: Option<std::sync::Arc<std::sync::Mutex<LateDbusSlot>>>,
    }

    #[cfg(target_os = "linux")]
    impl Drop for DbusHandle {
        fn drop(&mut self) {
            drop(self.immediate.take());
            if let Some(late) = self.late.take() {
                let pending = {
                    let mut slot = late.lock().unwrap_or_else(|e| e.into_inner());
                    slot.closed = true;
                    slot.guard.take()
                };
                drop(pending);
            }
        }
    }

    #[cfg(target_os = "linux")]
    enum DbusAttempt {
        Primary(DbusHandle),
        Secondary { notified: bool },
        /// Acquisition did not complete within the startup deadline; carry the late slot so that
        /// if the background D-Bus request still acquires the well-known name later, it stays
        /// owned for the lifetime of this process instead of being dropped.
        Unavailable(Option<std::sync::Arc<std::sync::Mutex<LateDbusSlot>>>),
    }

    #[cfg(target_os = "linux")]
    fn try_acquire_dbus(app_id: &str, on_second_instance: SecondInstanceCallback) -> DbusAttempt {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex, mpsc};

        let service_name = super::dbus_service_name(app_id);
        let object_path = super::dbus_object_path(&service_name);
        let name_taken = Arc::new(AtomicBool::new(false));
        let name_taken_worker = Arc::clone(&name_taken);
        let late_slot = Arc::new(Mutex::new(LateDbusSlot {
            guard: None,
            closed: false,
        }));
        let late_slot_worker = Arc::clone(&late_slot);
        let (tx, rx) = mpsc::sync_channel::<DbusAttempt>(1);

        let spawn_result = std::thread::Builder::new()
            .name("astarot-dbus-single-instance".to_string())
            .spawn(move || {
                let attempt = zbus::block_on(async {
                    let iface = SingleInstanceDbus {
                        callback: on_second_instance,
                    };
                    let result = zbus::connection::Builder::session()
                        .name(service_name.as_str())
                        .replace_existing_names(false)
                        .allow_name_replacements(false)
                        .serve_at(object_path.as_str(), iface)
                        .build()
                        .await;

                    match result {
                        Ok(connection) => DbusAttempt::Primary(DbusHandle {
                            immediate: Some(DbusGuard {
                                connection: Some(connection),
                                service_name,
                            }),
                            late: None,
                        }),
                        Err(zbus::Error::NameTaken) => {
                            name_taken_worker.store(true, Ordering::Release);
                            // Another instance (`src-tauri` or `astarot-app`) owns the well-known
                            // name. Send a minimal empty wake payload to `ExecuteCallback` so the
                            // running primary restores its window without exposing argv or cwd.
                            let notified = match zbus::Connection::session().await {
                                Ok(conn) => conn
                                    .call_method(
                                        Some(service_name.as_str()),
                                        object_path.as_str(),
                                        Some("org.SingleInstance.DBus"),
                                        "ExecuteCallback",
                                        &(Vec::<String>::new(), ""),
                                    )
                                    .await
                                    .is_ok(),
                                Err(_) => false,
                            };
                            DbusAttempt::Secondary { notified }
                        }
                        Err(_) => DbusAttempt::Unavailable(None),
                    }
                });
                if let Err(mpsc::SendError(DbusAttempt::Primary(mut handle))) = tx.send(attempt)
                    && let Some(guard) = handle.immediate.take()
                {
                    let mut slot = late_slot_worker.lock().unwrap_or_else(|e| e.into_inner());
                    if !slot.closed {
                        slot.guard = Some(guard);
                    }
                }
            });

        if spawn_result.is_err() {
            return DbusAttempt::Unavailable(None);
        }

        match rx.recv_timeout(DBUS_TIMEOUT) {
            Ok(attempt) => attempt,
            Err(_) => {
                if name_taken.load(Ordering::Acquire) {
                    DbusAttempt::Secondary { notified: false }
                } else {
                    DbusAttempt::Unavailable(Some(late_slot))
                }
            }
        }
    }

    pub(super) struct UnixGuard {
        #[cfg(target_os = "linux")]
        _dbus: Option<DbusHandle>,
        _file: File,
    }

    pub(super) fn acquire(
        app_id: &str,
        state_dir: &Path,
        on_second_instance: SecondInstanceCallback,
    ) -> io::Result<SingleInstance> {
        #[cfg(target_os = "linux")]
        let dbus_guard = match try_acquire_dbus(app_id, on_second_instance) {
            DbusAttempt::Primary(handle) => Some(handle),
            DbusAttempt::Secondary { notified } => {
                return Ok(SingleInstance::Secondary { notified });
            }
            DbusAttempt::Unavailable(late) => late.map(|slot| DbusHandle {
                immediate: None,
                late: Some(slot),
            }),
        };
        #[cfg(not(target_os = "linux"))]
        let _ = on_second_instance;

        fs::create_dir_all(state_dir)?;
        let sanitized: String = app_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let lock_path = state_dir.join(format!(".{sanitized}.instance.lock"));
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        match file.try_lock() {
            Ok(()) => Ok(SingleInstance::Primary(InstanceGuard {
                _inner: UnixGuard {
                    #[cfg(target_os = "linux")]
                    _dbus: dbus_guard,
                    _file: file,
                },
            })),
            Err(TryLockError::WouldBlock) => {
                // Dropping `dbus_guard` here releases the D-Bus name before returning Secondary.
                Ok(SingleInstance::Secondary { notified: false })
            }
            Err(TryLockError::Error(err)) => Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn enablement_matches_tauri_single_instance_policy() {
        assert!(single_instance_enabled(false, None));
        assert!(single_instance_enabled(false, Some(OsStr::new(""))));
        assert!(!single_instance_enabled(true, None));
        assert!(!single_instance_enabled(true, Some(OsStr::new("isolated"))));
        assert!(!single_instance_enabled(false, Some(OsStr::new("isolated"))));
    }

    #[test]
    fn dbus_service_name_and_object_path_match_tauri_single_instance() {
        let name = dbus_service_name(APP_IDENTIFIER);
        assert_eq!(name, "io.github.kein5.astarot.SingleInstance");
        assert_eq!(
            dbus_object_path(&name),
            "/io/github/kein5/astarot/SingleInstance"
        );
        assert_eq!(
            dbus_object_path("com.vrct-vox.app.SingleInstance"),
            "/com/vrct_vox/app/SingleInstance"
        );
    }

    #[test]
    fn primary_lock_blocks_second_instance_and_releases_on_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Prefix with 'p' so the bus name element does not start with a digit (D-Bus spec).
        let unique_id = format!("io.github.kein5.astarot.test.p{}", std::process::id());
        let received = Arc::new(Mutex::new(Vec::<(Vec<String>, String)>::new()));
        let sink = Arc::clone(&received);

        let first = acquire(
            &unique_id,
            dir.path(),
            Arc::new(move |args, cwd| {
                sink.lock().unwrap().push((args, cwd));
            }),
        )
        .expect("acquire primary");

        let guard = match first {
            SingleInstance::Primary(g) => g,
            SingleInstance::Secondary { .. } => panic!("expected primary instance"),
        };

        let second = acquire(&unique_id, dir.path(), Arc::new(|_, _| {}))
            .expect("second acquire must not error");
        match second {
            SingleInstance::Primary(_) => panic!("second launch must be rejected"),
            SingleInstance::Secondary { notified } => {
                #[cfg(windows)]
                {
                    assert!(notified, "Windows secondary must notify primary via WM_COPYDATA");
                    let events = received.lock().unwrap();
                    assert_eq!(events.len(), 1);
                    assert!(
                        events[0].0.is_empty() && events[0].1.is_empty(),
                        "wake payload must not expose args/cwd"
                    );
                }
                #[cfg(not(windows))]
                let _ = notified;
            }
        }

        drop(guard);

        let after_release = acquire(&unique_id, dir.path(), Arc::new(|_, _| {}))
            .expect("acquire after drop");
        assert!(matches!(after_release, SingleInstance::Primary(_)));
    }
}
