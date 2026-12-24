//! The Windows hotkeys against the real `RegisterHotKey`: the test plays Windows reporting a
//! press.
#![cfg(windows)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astarot_app::hotkeys::win32::Win32Hotkeys;
use astarot_platform::{HotkeyBinding, HotkeyError, HotkeyHandler, HotkeyId, HotkeyService};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_HOTKEY};

/// Chords nothing else is likely to hold.
const FIRST: &str = "Ctrl+Alt+Shift+Super+F23";
const SECOND: &str = "Ctrl+Alt+Shift+Super+F24";

fn binding(id: &str, accelerator: &str) -> HotkeyBinding {
    HotkeyBinding { id: HotkeyId(id.to_owned()), accelerator: accelerator.to_owned() }
}

fn recording() -> (HotkeyHandler, mpsc::Receiver<String>) {
    let (sender, received) = mpsc::channel();
    let sender = Mutex::new(sender);
    let handler: HotkeyHandler = Arc::new(move |id| {
        let _ = sender.lock().unwrap().send(id.0.clone());
    });
    (handler, received)
}

/// Tells the backend's thread that Windows saw the hotkey with `number` pressed.
fn press(hotkeys: &Win32Hotkeys, number: usize) {
    // SAFETY: posting a message to a thread of this process.
    assert_ne!(unsafe { PostThreadMessageW(hotkeys.thread_id(), WM_HOTKEY, number, 0) }, 0);
}

// CT-13, CT-24 (docs/spec/contracts.md): each hotkey runs its own action, until it is unregistered, as it is
// while hotkeys are suspended.
#[test]
fn a_registered_hotkey_reports_its_action_until_it_is_unregistered() {
    let (handler, received) = recording();
    let hotkeys = Win32Hotkeys::start(handler).expect("the hotkey thread");
    assert!(hotkeys.is_supported());

    assert_eq!(hotkeys.register(binding("toggle_translation", FIRST)), Ok(()));
    // The same chord again, and the same action again, are refused: also by Windows itself.
    assert_eq!(
        hotkeys.register(binding("toggle_tts", FIRST)),
        Err(HotkeyError::AlreadyRegistered(FIRST.to_owned()))
    );
    assert_eq!(
        hotkeys.register(binding("toggle_translation", SECOND)),
        Err(HotkeyError::AlreadyRegistered(SECOND.to_owned()))
    );
    assert!(matches!(hotkeys.register(binding("toggle_tts", "Ctrl+Shift")), Err(HotkeyError::InvalidAccelerator(_))));
    assert_eq!(hotkeys.register(binding("toggle_tts", SECOND)), Ok(()));

    // The backend numbers the hotkeys it registered: 1 and 2.
    press(&hotkeys, 1);
    assert_eq!(received.recv_timeout(Duration::from_secs(5)).as_deref(), Ok("toggle_translation"));
    press(&hotkeys, 2);
    assert_eq!(received.recv_timeout(Duration::from_secs(5)).as_deref(), Ok("toggle_tts"));
    // A number nothing holds reports nothing.
    press(&hotkeys, 99);
    assert!(received.recv_timeout(Duration::from_millis(200)).is_err());

    assert_eq!(hotkeys.unregister(&HotkeyId("toggle_translation".to_owned())), Ok(()));
    assert!(hotkeys.unregister(&HotkeyId("toggle_translation".to_owned())).is_err(), "already gone");
    press(&hotkeys, 1);
    assert!(received.recv_timeout(Duration::from_millis(200)).is_err());

    // The chord is free again, here and for every other program.
    assert_eq!(hotkeys.register(binding("toggle_vrct_visibility", FIRST)), Ok(()));
    hotkeys.unregister_all();
    assert_eq!(hotkeys.register(binding("toggle_translation", SECOND)), Ok(()));
    drop(hotkeys);

    // Dropping the service gave every chord back.
    let (handler, _received) = recording();
    let again = Win32Hotkeys::start(handler).expect("the hotkey thread");
    assert_eq!(again.register(binding("toggle_translation", SECOND)), Ok(()));
}
