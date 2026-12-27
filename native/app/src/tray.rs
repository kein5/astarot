//! The app's icon in the system tray, and its menu.
//!
//! With an icon in the tray, closing the main window hides it and the app keeps running
//! (`SettingsApp::close_requested`); the icon and its menu bring the window back
//! (`Platform::tray_action`), open the settings and quit. Where no icon can be made, the app has
//! no tray and closing the window ends it, so a window is never left with no way back.
//!
//! The menu's lines are the same on every desktop ([`astarot_platform::tray_menu`]). This module
//! puts them in the tray of the OS: Windows here, through `Shell_NotifyIconW`, and Linux through
//! a StatusNotifierItem on the session bus (`astarot_platform::tray_sni`).

use std::sync::Arc;

use astarot_platform::{AppCommand, TrayAction, TrayHandler, TrayLabels, TrayService};

pub use astarot_ui::settings::tray_labels as default_labels;

/// The command the app carries out for a tray action the platform handed back to it.
pub fn command_for(action: TrayAction) -> AppCommand {
    match action {
        TrayAction::OpenMainWindow => AppCommand::ShowMainWindow,
        TrayAction::OpenSettings => AppCommand::OpenSettings,
        TrayAction::OpenControlPanel => AppCommand::OpenControlPanel,
        TrayAction::StopTalk(id) => AppCommand::Talk(astarot_platform::TalkAction::Stop, id),
        TrayAction::StopSpeech => AppCommand::StopSpeech,
        TrayAction::ToggleMute => AppCommand::ToggleMute,
        TrayAction::TurnOnMic => AppCommand::SetMicInput(true),
        TrayAction::TurnOffMic => AppCommand::SetMicInput(false),
        // One workflow runs at a time, and turning it off stops all there is, as its switch does.
        TrayAction::TurnOffWorkflow(_) | TrayAction::StopAll => AppCommand::StopAll,
        TrayAction::PluginAction { node_id, action_id } => {
            AppCommand::TriggerPluginAction { node_id, action_id }
        }
        TrayAction::Quit => AppCommand::TrayQuitConfirmed,
    }
}

/// Why the tray icon could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayError {
    /// This build has no tray for this OS.
    Unsupported,
    /// The thread or the hidden window behind the icon could not be made. Carries the OS's
    /// number when there is one.
    Failed(Option<i32>),
}

/// Puts the app's icon in the tray. `handler` is called on the tray's own thread with what the
/// user picked. The icon goes when the returned service is dropped.
///
/// `Ok` means the tray's machinery runs, not that an icon shows:
/// [`TrayService::is_available`] says whether it does (the shell may not be up yet, in which
/// case the icon is added once it is).
pub fn install_tray(
    title: &str,
    labels: TrayLabels,
    handler: TrayHandler,
) -> Result<Arc<dyn TrayService>, TrayError> {
    #[cfg(windows)]
    {
        win32::Win32Tray::install(title, labels, handler).map(|tray| Arc::new(tray) as Arc<dyn TrayService>)
    }
    #[cfg(target_os = "linux")]
    {
        astarot_platform::tray_sni::SniTray::install(title, labels, crate::tray_picture::tray_pictures, handler)
            .map(|tray| Arc::new(tray) as Arc<dyn TrayService>)
            .ok_or(TrayError::Failed(None))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (title, labels, handler);
        Err(TrayError::Unsupported)
    }
}

/// TrackPopupMenu closes on selection. Keep the same anchor and snapshot for the
/// second popup. Closing either popup or choosing another line ends this invocation.
#[cfg(any(windows, test))]
fn pick_in_place(
    mut menu: Vec<astarot_platform::TrayMenuEntry>,
    confirmation: String,
    mut pick: impl FnMut(&[astarot_platform::TrayMenuEntry], bool) -> Option<TrayAction>,
    now: impl Fn() -> std::time::Instant,
) -> Option<TrayAction> {
    use astarot_platform::TrayMenuEntry;
    use astarot_ui::settings::{CONFIRM_GUARD, CONFIRM_WINDOW};

    match pick(&menu, false) {
        Some(TrayAction::Quit) => {}
        other => return other,
    }
    let line = menu.iter_mut().find_map(|entry| match entry {
        TrayMenuEntry::Item { action: TrayAction::Quit, label, .. } => Some(label),
        _ => None,
    })?;
    *line = confirmation;
    let start = now();
    let answer = pick(&menu, true);
    if answer == Some(TrayAction::Quit)
        && !(CONFIRM_GUARD..CONFIRM_WINDOW).contains(&now().saturating_duration_since(start))
    {
        return None;
    }
    answer
}

#[cfg(windows)]
pub mod win32 {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock, mpsc};
    use std::thread::JoinHandle;

    use astarot_platform::{
        TrayAction, TrayHandler, TrayLabels, TrayMenuEntry, TrayPicture, TrayRun, TrayService, TrayState, TrayVoice,
        tray_menu,
    };
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
        NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CREATESTRUCTW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, EndMenu, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
        GetSystemMetrics, GetWindowLongPtrW, HICON, KillTimer, LR_DEFAULTCOLOR, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
        SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD, SM_CXSMICON, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
        WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_CREATE, WM_DESTROY, WM_NULL, WM_TIMER, WM_USER,
        WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
    };

    use super::TrayError;

    /// The icon's number among this window's icons.
    const ICON_ID: u32 = 1;
    /// What the shell sends the hidden window when something happens on the icon.
    pub const WM_TRAY_ICON: u32 = WM_APP + 1;
    /// Sent by this module from any thread: bring the icon in line with the state.
    const WM_TRAY_REFRESH: u32 = WM_APP + 2;
    /// The icon was activated with the mouse (`NIN_SELECT`) or the keyboard (`NIN_KEYSELECT`).
    pub const NIN_SELECT: u32 = WM_USER;
    pub const NIN_KEYSELECT: u32 = WM_USER + 1;
    /// The timer that tries again to add an icon the shell did not take.
    const RETRY_TIMER: usize = 1;
    const QUIT_TIMER: usize = 2;
    const RETRY_EVERY_MS: u32 = 2000;
    /// A tooltip holds this many UTF-16 units, the terminator included.
    const TIP_UNITS: usize = 128;

    struct State {
        labels: TrayLabels,
        voice: Option<TrayVoice>,
        run: Option<TrayRun>,
        mark: TrayState,
        title: String,
        /// What the workflow does, under the title.
        tooltip: String,
        visible: bool,
    }

    struct Shared {
        state: Mutex<State>,
        /// Whether the shell holds the icon now.
        added: AtomicBool,
        handler: TrayHandler,
    }

    impl Shared {
        /// Never held across a call into Windows that may send this window a message.
        fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        }
    }

    /// The Windows tray icon. Its hidden window and message loop live on a thread of their own,
    /// so the icon answers while the UI thread is busy.
    pub struct Win32Tray {
        shared: Arc<Shared>,
        window: isize,
        thread: Option<JoinHandle<()>>,
    }

    impl Win32Tray {
        pub(super) fn install(title: &str, labels: TrayLabels, handler: TrayHandler) -> Result<Self, TrayError> {
            let shared = Arc::new(Shared {
                state: Mutex::new(State {
                    labels,
                    voice: None,
                    run: None,
                    mark: TrayState::default(),
                    title: title.to_owned(),
                    tooltip: String::new(),
                    visible: true,
                }),
                added: AtomicBool::new(false),
                handler,
            });
            let (ready, started) = mpsc::sync_channel::<Result<isize, Option<i32>>>(1);
            let for_thread = Arc::clone(&shared);
            let thread = std::thread::Builder::new()
                .name("astarot-tray".to_owned())
                .spawn(move || run(for_thread, ready))
                .map_err(|error| TrayError::Failed(error.raw_os_error()))?;
            match started.recv() {
                Ok(Ok(window)) => Ok(Self { shared, window, thread: Some(thread) }),
                Ok(Err(code)) => {
                    let _ = thread.join();
                    Err(TrayError::Failed(code))
                }
                Err(_) => {
                    let _ = thread.join();
                    Err(TrayError::Failed(None))
                }
            }
        }

        /// The hidden window the shell reports to. For tests, which play the shell.
        #[doc(hidden)]
        pub fn window(&self) -> isize {
            self.window
        }

        fn refresh(&self) {
            // SAFETY: posting to a window of this process; a window that is gone refuses it.
            unsafe { PostMessageW(self.window as HWND, WM_TRAY_REFRESH, 0, 0) };
        }
    }

    impl TrayService for Win32Tray {
        fn is_available(&self) -> bool {
            self.shared.added.load(Ordering::SeqCst)
        }

        fn set_state(&self, state: TrayState) {
            self.shared.state().mark = state;
            self.refresh();
        }

        fn set_tooltip(&self, tooltip: &str) {
            self.shared.state().tooltip = tooltip.to_owned();
            self.refresh();
        }

        fn set_visible(&self, visible: bool) {
            self.shared.state().visible = visible;
            self.refresh();
        }

        fn set_labels(&self, labels: TrayLabels) {
            self.shared.state().labels = labels;
        }

        fn set_voice(&self, voice: Option<TrayVoice>) {
            // Read when the menu next opens.
            self.shared.state().voice = voice;
        }

        fn set_run(&self, run: Option<TrayRun>) {
            self.shared.state().run = run;
        }
    }

    impl Drop for Win32Tray {
        fn drop(&mut self) {
            // SAFETY: as in `refresh`. The window removes the icon as it is destroyed.
            unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The words of a line as a menu takes them: an ampersand marks the key of a line, and two of
    /// them stand for one that is drawn.
    pub fn menu_words(label: &str) -> String {
        label.replace('&', "&&")
    }

    /// The picture the tray draws at `wanted` pixels: the next larger one, which the shell scales
    /// down, or the largest there is.
    pub fn picture_for(mut pictures: Vec<TrayPicture>, wanted: u32) -> Option<TrayPicture> {
        let at = pictures.iter().position(|picture| picture.size >= wanted).unwrap_or(pictures.len().checked_sub(1)?);
        Some(pictures.swap_remove(at))
    }

    /// The icon with the mark of `state`, or null where it cannot be made.
    fn make_icon(state: TrayState) -> HICON {
        // SAFETY: a plain query.
        let wanted = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
        let png = picture_for(crate::tray_picture::tray_pictures(state), wanted).and_then(|picture| {
            let image = image::RgbaImage::from_raw(picture.size, picture.size, picture.rgba)?;
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).ok()?;
            Some(png.into_inner())
        });
        let Some(png) = png else { return std::ptr::null_mut() };
        // SAFETY: the bytes outlive the call. A PNG is a valid icon resource since Windows Vista.
        unsafe { CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR) }
    }

    /// The tooltip as the shell takes it: cut to what fits, at a character's boundary, and
    /// terminated.
    pub fn tip_units(tooltip: &str) -> [u16; TIP_UNITS] {
        let mut units = [0u16; TIP_UNITS];
        let mut length = 0;
        for character in tooltip.chars() {
            let mut buffer = [0u16; 2];
            let encoded = character.encode_utf16(&mut buffer);
            if length + encoded.len() > TIP_UNITS - 1 {
                break;
            }
            units[length..length + encoded.len()].copy_from_slice(encoded);
            length += encoded.len();
        }
        units
    }

    /// The action behind the number `TrackPopupMenu` answered with: the menu's lines are numbered
    /// from 1, top to bottom, and 0 means nothing was picked. A separator and a line that is
    /// greyed out pick nothing.
    pub fn action_for_command(menu: &[TrayMenuEntry], command: u32) -> Option<TrayAction> {
        match menu.get((command as usize).checked_sub(1)?)? {
            TrayMenuEntry::Item { action, enabled: true, .. } => Some(action.clone()),
            _ => None,
        }
    }

    /// What activating the icon does: the main window comes back.
    pub fn action_for_icon_event(event: u32) -> Option<TrayAction> {
        matches!(event, NIN_SELECT | NIN_KEYSELECT).then_some(TrayAction::OpenMainWindow)
    }

    struct Window {
        shared: Arc<Shared>,
        /// The icon the shell was last given, and its mark.
        icon: Cell<(TrayState, HICON)>,
        /// The message the shell broadcasts when the taskbar is made again (Explorer restarted):
        /// the icon is gone then and has to be added again.
        taskbar_created: u32,
    }

    fn icon_data(hwnd: HWND, window: &Window, tooltip: &str) -> NOTIFYICONDATAW {
        // SAFETY: the structure is plain data; all zeroes is a valid value.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = ICON_ID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_TRAY_ICON;
        data.hIcon = window.icon.get().1;
        data.szTip = tip_units(tooltip);
        data
    }

    /// Adds, changes or removes the icon so that the shell shows what the state says.
    fn sync_icon(hwnd: HWND, window: &Window) {
        let (visible, mark, tooltip) = {
            let state = window.shared.state();
            let lines = [&state.title, &state.tooltip].into_iter().filter(|line| !line.is_empty());
            (state.visible, state.mark, lines.map(String::as_str).collect::<Vec<_>>().join("\n"))
        };
        // The one before is let go once the shell has the new one.
        let (drawn, before) = window.icon.get();
        let changed = (drawn != mark).then(|| make_icon(mark)).filter(|icon| !icon.is_null());
        if let Some(icon) = changed {
            window.icon.set((mark, icon));
        }
        let added = window.shared.added.load(Ordering::SeqCst);
        let mut data = icon_data(hwnd, window, &tooltip);
        // SAFETY: `data` is a filled structure of the size it states and outlives each call.
        unsafe {
            match (visible, added) {
                (true, false) => {
                    if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
                        // Version 4: the icon's events come as NIN_SELECT and WM_CONTEXTMENU.
                        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                        Shell_NotifyIconW(NIM_SETVERSION, &data);
                        window.shared.added.store(true, Ordering::SeqCst);
                    }
                }
                (true, true) => {
                    Shell_NotifyIconW(NIM_MODIFY, &data);
                }
                (false, true) => {
                    Shell_NotifyIconW(NIM_DELETE, &data);
                    window.shared.added.store(false, Ordering::SeqCst);
                }
                (false, false) => {}
            }
            if changed.is_some() && !before.is_null() {
                DestroyIcon(before);
            }
        }
    }

    /// Whether the icon should be in the tray and the shell does not hold it.
    fn wants_icon_but_has_none(window: &Window) -> bool {
        window.shared.state().visible && !window.shared.added.load(Ordering::SeqCst)
    }

    /// Opens the menu at the pointer and answers what was picked.
    fn show_menu(hwnd: HWND, shared: &Shared) -> Option<TrayAction> {
        let (menu, confirmation) = {
            let state = shared.state();
            (tray_menu(&state.labels, state.voice, state.run.as_ref()), state.labels.confirm_quit.clone())
        };
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: point lives through both calls and the timer belongs to this tray window.
        unsafe { GetCursorPos(&mut point) };
        super::pick_in_place(menu, confirmation, |lines, confirming| {
            if confirming && unsafe { SetTimer(hwnd, QUIT_TIMER, astarot_ui::settings::CONFIRM_WINDOW.as_millis() as u32, None) } == 0 {
                return None;
            }
            let action = popup_at(hwnd, &point, lines);
            if confirming {
                unsafe { KillTimer(hwnd, QUIT_TIMER) };
            }
            action
        }, std::time::Instant::now)
    }

    fn popup_at(hwnd: HWND, point: &POINT, menu: &[TrayMenuEntry]) -> Option<TrayAction> {
        // SAFETY: the menu handle is used only here and destroyed before returning; the strings
        // outlive the calls that read them.
        unsafe {
            let popup = CreatePopupMenu();
            if popup.is_null() {
                return None;
            }
            for (index, entry) in menu.iter().enumerate() {
                match entry {
                    TrayMenuEntry::Separator => {
                        AppendMenuW(popup, MF_SEPARATOR, 0, std::ptr::null());
                    }
                    TrayMenuEntry::Heading(label) => {
                        let text = wide(&menu_words(label));
                        AppendMenuW(popup, MF_STRING | MF_GRAYED, index + 1, text.as_ptr());
                    }
                    TrayMenuEntry::Item { label, enabled, checked, .. } => {
                        let mut flags = MF_STRING;
                        if !*enabled {
                            flags |= MF_GRAYED;
                        }
                        if *checked == Some(true) {
                            flags |= MF_CHECKED;
                        }
                        let text = wide(&menu_words(label));
                        AppendMenuW(popup, flags, index + 1, text.as_ptr());
                    }
                }
            }
            // Without the foreground the menu would stay open when the user clicks elsewhere.
            SetForegroundWindow(hwnd);
            let command = TrackPopupMenu(
                popup,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            // The documented way to let the menu close for good.
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(popup);
            action_for_command(menu, command as u32)
        }
    }

    unsafe extern "system" fn tray_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_CREATE {
            // SAFETY: for WM_CREATE `lparam` points at the creation parameters.
            let created = unsafe { &*(lparam as *const CREATESTRUCTW) };
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, created.lpCreateParams as isize) };
            return 0;
        }
        // SAFETY: the pointer is the `Window` boxed in `run`, which lives until WM_DESTROY.
        let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Window;
        let Some(window) = (unsafe { pointer.as_ref() }) else {
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        };
        match message {
            WM_TRAY_ICON => {
                // Version 4 puts the event in the low word.
                let event = (lparam as u32) & 0xffff;
                // Held on its own from here: while the menu is open its loop runs this window's
                // messages, and one of them may destroy the window and free `window`.
                let shared = Arc::clone(&window.shared);
                let action = if event == WM_CONTEXTMENU { show_menu(hwnd, &shared) } else { action_for_icon_event(event) };
                if let Some(action) = action {
                    (shared.handler)(action);
                }
                0
            }
            WM_TRAY_REFRESH => {
                sync_icon(hwnd, window);
                if wants_icon_but_has_none(window) {
                    // Shown again and the shell did not take it: try again until it does.
                    unsafe { SetTimer(hwnd, RETRY_TIMER, RETRY_EVERY_MS, None) };
                }
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                if window.shared.added.swap(false, Ordering::SeqCst) {
                    let data = icon_data(hwnd, window, "");
                    // SAFETY: as in `sync_icon`.
                    unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
                }
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    // SAFETY: the box made in `run`; nothing reads the pointer after this.
                    let window = Box::from_raw(pointer);
                    let (_, icon) = window.icon.get();
                    if !icon.is_null() {
                        DestroyIcon(icon);
                    }
                    PostQuitMessage(0);
                }
                0
            }
            other if other == window.taskbar_created && other != 0 => {
                // The taskbar is new: it holds no icon of ours.
                window.shared.added.store(false, Ordering::SeqCst);
                sync_icon(hwnd, window);
                if wants_icon_but_has_none(window) {
                    // No icon, so nothing in the tray brings a hidden window back: show it now,
                    // and keep trying to add the icon.
                    (window.shared.handler)(TrayAction::OpenMainWindow);
                    unsafe { SetTimer(hwnd, RETRY_TIMER, RETRY_EVERY_MS, None) };
                }
                0
            }
            WM_TIMER if wparam == QUIT_TIMER => {
                // SAFETY: dismiss only a still-active confirmation on this menu thread.
                if unsafe { KillTimer(hwnd, QUIT_TIMER) } != 0 {
                    unsafe { EndMenu() };
                }
                0
            }
            WM_TIMER if wparam == RETRY_TIMER => {
                sync_icon(hwnd, window);
                if !wants_icon_but_has_none(window) {
                    unsafe { KillTimer(hwnd, RETRY_TIMER) };
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    /// The hidden window's class, registered once for the process and never taken back: a second
    /// tray made while the first one ends finds the class there.
    fn window_class() -> &'static [u16] {
        static CLASS: OnceLock<Vec<u16>> = OnceLock::new();
        CLASS.get_or_init(|| {
            let name = wide("io.github.kein5.astarot-tray");
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(tray_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                // SAFETY: asks for this program's own module.
                hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            // SAFETY: the class's name outlives the call, and its procedure is a function of the
            // program.
            unsafe { RegisterClassExW(&class) };
            name
        })
    }

    /// The tray's thread: makes the hidden window, adds the icon, and runs the message loop
    /// until the window is destroyed.
    fn run(shared: Arc<Shared>, ready: mpsc::SyncSender<Result<isize, Option<i32>>>) {
        let class_name = window_class();
        // SAFETY: plain Win32 calls with NUL-terminated strings that outlive them; the window's
        // data is a box this function makes and the window procedure frees.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());

            let icon = Cell::new((TrayState::Off, make_icon(TrayState::Off)));
            let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            let window = Box::into_raw(Box::new(Window { shared, icon, taskbar_created }));
            // A hidden top-level window, not a message-only one: only top-level windows hear
            // that the taskbar was made again.
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                window.cast(),
            );
            if hwnd.is_null() {
                let code = std::io::Error::last_os_error().raw_os_error();
                let window = Box::from_raw(window);
                let (_, icon) = window.icon.get();
                if !icon.is_null() {
                    DestroyIcon(icon);
                }
                let _ = ready.send(Err(code));
                return;
            }
            sync_icon(hwnd, &*window);
            if wants_icon_but_has_none(&*window) {
                // The shell is not up yet, or refused: try again until it takes the icon.
                SetTimer(hwnd, RETRY_TIMER, RETRY_EVERY_MS, None);
            }
            let _ = ready.send(Ok(hwnd as isize));

            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menus_words_are_the_locale_files_words() {
        let _language = astarot_i18n::testing::use_language("ja");
        let labels = default_labels();
        let ja = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales/ja.yml"))
            .expect("locales/ja.yml");
        for (key, word) in
            [
                ("menu_main", &labels.open_main),
                ("menu_settings", &labels.open_settings),
                ("menu_panel", &labels.open_panel),
                ("menu_quit", &labels.quit),
                ("menu_confirm_quit", &labels.confirm_quit),
            ]
        {
            assert!(ja.contains(&format!("    {key}: \"{word}\"")), "companion.{key} is not {word:?}");
        }
    }

    #[test]
    fn only_a_second_pick_in_the_same_menu_quits() {
        use astarot_platform::{TrayMenuEntry, tray_menu};
        use std::time::{Duration, Instant};
        let labels = default_labels();
        let original = tray_menu(&labels, None, None);
        let pick = |answer: Option<TrayAction>, ms| {
            let start = Instant::now();
            let elapsed = std::cell::Cell::new(Duration::ZERO);
            pick_in_place(original.clone(), labels.confirm_quit.clone(), |menu, confirming| {
                if !confirming {
                    assert_eq!(menu, original);
                    return Some(TrayAction::Quit);
                }
                assert_eq!(&menu[..menu.len() - 1], &original[..original.len()-1]);
                assert!(matches!(menu.last(), Some(TrayMenuEntry::Item { label, .. }) if label == &labels.confirm_quit));
                elapsed.set(Duration::from_millis(ms));
                answer.clone()
            }, || start + elapsed.get())
        };
        assert_eq!(pick(None, 600), None);
        assert_eq!(pick(Some(TrayAction::OpenSettings), 600), Some(TrayAction::OpenSettings));
        assert_eq!(pick(Some(TrayAction::Quit), 399), None);
        assert_eq!(pick(Some(TrayAction::Quit), 400), Some(TrayAction::Quit));
        assert_eq!(pick(Some(TrayAction::Quit), 5000), None);
    }

    #[test]
    fn every_tray_action_has_its_command() {
        assert_eq!(command_for(TrayAction::OpenMainWindow), AppCommand::ShowMainWindow);
        assert_eq!(command_for(TrayAction::OpenSettings), AppCommand::OpenSettings);
        assert_eq!(command_for(TrayAction::OpenControlPanel), AppCommand::OpenControlPanel);
        assert_eq!(command_for(TrayAction::StopSpeech), AppCommand::StopSpeech);
        assert_eq!(command_for(TrayAction::ToggleMute), AppCommand::ToggleMute);
        assert_eq!(command_for(TrayAction::TurnOnMic), AppCommand::SetMicInput(true));
        assert_eq!(command_for(TrayAction::TurnOffMic), AppCommand::SetMicInput(false));
        assert_eq!(command_for(TrayAction::TurnOffWorkflow(3)), AppCommand::StopAll);
        assert_eq!(command_for(TrayAction::StopAll), AppCommand::StopAll);
        assert_eq!(
            command_for(TrayAction::PluginAction { node_id: "p1".into(), action_id: "start".into() }),
            AppCommand::TriggerPluginAction { node_id: "p1".into(), action_id: "start".into() },
        );
        assert_eq!(command_for(TrayAction::Quit), AppCommand::TrayQuitConfirmed);
    }

    #[cfg(windows)]
    #[test]
    fn a_menu_number_picks_its_line_and_never_a_separator_or_a_greyed_line() {
        use astarot_platform::{TrayMenuEntry, TrayMic, TrayRun, TrayVoice, TrayWorkflow, tray_menu};
        use win32::action_for_command;

        let voice = TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: false };
        let mine = TrayWorkflow { id: 3, name: "Captions".into(), mic: Some(TrayMic { on: true, can_switch: false }) };
        let run = TrayRun { workflow: Some(mine), can_stop_all: true, plugin_actions: Vec::new() };
        let menu = tray_menu(&default_labels(), Some(voice), Some(&run));
        assert_eq!(action_for_command(&menu, 0), None, "0 is the menu closed without a pick");
        assert_eq!(action_for_command(&menu, menu.len() as u32 + 1), None, "past the end");
        for (entry, command) in menu.iter().zip(1..) {
            let expected = match entry {
                TrayMenuEntry::Item { action, enabled: true, .. } => Some(action.clone()),
                _ => None,
            };
            assert_eq!(action_for_command(&menu, command), expected, "{entry:?}");
        }
        assert_eq!(menu.iter().filter(|entry| matches!(entry, TrayMenuEntry::Item { enabled: false, .. })).count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn a_name_is_drawn_with_its_ampersand_and_the_icon_in_the_size_of_the_tray() {
        use win32::{menu_words, picture_for};

        assert_eq!(menu_words("Me & you"), "Me && you");
        let picked = |wanted| picture_for(crate::tray_picture::tray_pictures(astarot_platform::TrayState::Running), wanted).unwrap().size;
        assert_eq!([16, 20, 24, 32, 40, 256].map(picked), [16, 24, 24, 32, 48, 64]);
    }

    #[cfg(windows)]
    #[test]
    fn a_long_tooltip_is_cut_at_a_character_and_terminated() {
        let short = win32::tip_units("ASTAROT");
        assert_eq!(String::from_utf16_lossy(&short[..7]), "ASTAROT");
        assert_eq!(short[7], 0);

        // 100 characters outside the basic plane: two units each, 200 units in all.
        let long: String = std::iter::repeat_n('\u{1F600}', 100).collect();
        let units = win32::tip_units(&long);
        assert_eq!(units[127], 0, "always terminated");
        let used = units.iter().position(|unit| *unit == 0).unwrap();
        assert_eq!(used, 126, "63 whole characters; a half one is never written");
        assert!(String::from_utf16(&units[..used]).is_ok());
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    #[test]
    fn there_is_no_tray_on_other_systems() {
        let handler: TrayHandler = Arc::new(|_| {});
        assert_eq!(install_tray("ASTAROT", default_labels(), handler).err(), Some(TrayError::Unsupported));
    }
}
