//! winit ignores unminimize, focus and window level on Wayland. KWin exposes
//! these through Plasma window management. Keep CPUI's normal focus path too:
//! the compositor may not expose this extension, or the window may be closed.

use std::collections::HashMap;

use astarot_platform::{ChromeInput, ChromeMetrics, ChromeWaker, WindowChrome};
use smithay_client_toolkit::reexports::calloop::{EventLoop, channel};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};
use wayland_protocols_plasma::plasma_window_management::client::{
    org_kde_plasma_window::{self as window, OrgKdePlasmaWindow as Window},
    org_kde_plasma_window_management::{self as manager, OrgKdePlasmaWindowManagement as Manager, State},
};

pub(super) struct Plasma(channel::Sender<Request>);

enum Request {
    Restore,
    Above(bool),
}

impl Request {
    fn flags(&self) -> (u32, u32) {
        let above = State::KeepAbove as u32;
        let active = State::Active as u32;
        match self {
            Self::Restore => (active | State::Minimized as u32, active),
            Self::Above(enabled) => (above, if *enabled { above } else { 0 }),
        }
    }

    fn apply(&self, window: &Window) {
        let (mask, value) = self.flags();
        window.set_state(mask, value);
    }
}

impl Plasma {
    pub(super) fn start(title: &str) -> Option<Self> {
        // Never consume a launcher's single inherited socket meant for CPUI.
        if std::env::var_os("WAYLAND_DISPLAY").is_none() || std::env::var_os("WAYLAND_SOCKET").is_some() {
            return None;
        }
        let (tx, rx) = channel::channel();
        let title = title.to_owned();
        std::thread::Builder::new()
            .name("plasma-window".into())
            .spawn(move || {
                let _ = run(title, rx);
            })
            .ok()?;
        Some(Self(tx))
    }
}

impl WindowChrome for Plasma {
    fn sync(&self, _: ChromeMetrics, _: &ChromeWaker) -> ChromeInput {
        ChromeInput::default()
    }

    fn hide_window(&self) -> bool {
        false
    }

    fn show_window(&self) -> bool {
        false
    }

    fn request_focus(&self) {
        let _ = self.0.send(Request::Restore);
    }

    fn set_always_on_top(&self, enabled: bool) {
        let _ = self.0.send(Request::Above(enabled));
    }
}

fn run(title: String, rx: channel::Channel<Request>) -> Option<()> {
    let connection = Connection::connect_to_env().ok()?;
    let (globals, queue) = registry_queue_init::<Desktop>(&connection).ok()?;
    let _manager: Manager = globals.bind(&queue.handle(), 13..=13, ()).ok()?;
    let mut events = EventLoop::<Desktop>::try_new().ok()?;
    let signal = events.get_signal();
    WaylandSource::new(connection, queue).insert(events.handle()).ok()?;
    events
        .handle()
        .insert_source(rx, move |event, _, desktop| match event {
            channel::Event::Closed => signal.stop(),
            channel::Event::Msg(request) => {
                if let Request::Above(enabled) = request {
                    desktop.above = Some(enabled);
                }
                if let Some(main) = &desktop.main {
                    request.apply(main);
                }
            }
        })
        .ok()?;
    let mut desktop = Desktop { title, ..Default::default() };
    events.run(None, &mut desktop, |_| {}).ok()
}

#[derive(Default)]
struct Desktop {
    title: String,
    pending: HashMap<Window, Identity>,
    main: Option<Window>,
    above: Option<bool>,
}

#[derive(Default)]
struct Identity {
    pid: u32,
    title_matches: bool,
}

impl Identity {
    fn is_main(&self) -> bool {
        self.pid == std::process::id() && self.title_matches
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Desktop {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<Manager, ()> for Desktop {
    fn event(
        state: &mut Self,
        manager: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        // Once mapped, we need no details of windows opening on the desktop.
        if state.main.is_some() {
            return;
        }
        if let manager::Event::WindowWithUuid { uuid, .. } = event {
            let window = manager.get_window_by_uuid(uuid, qh, ());
            state.pending.insert(window, Identity::default());
        }
    }
}

impl Dispatch<Window, ()> for Desktop {
    fn event(state: &mut Self, window: &Window, event: window::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let window::Event::Unmapped = event {
            if state.main.as_ref() == Some(window) {
                state.main = None;
            } else if state.pending.remove(window).is_none() {
                return;
            }
            window.destroy();
            return;
        }
        let Some(identity) = state.pending.get_mut(window) else {
            return;
        };
        match event {
            window::Event::PidChanged { pid } => identity.pid = pid,
            window::Event::TitleChanged { title } => identity.title_matches = title == state.title,
            window::Event::InitialState => {
                if identity.is_main() {
                    state.main = Some(window.clone());
                    // The first frame can precede mapping, including on a reopen from the tray.
                    if let Some(enabled) = state.above {
                        Request::Above(enabled).apply(window);
                    }
                } else {
                    window.destroy();
                }
                state.pending.remove(window);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_preserves_the_level_and_maximized_state() {
        let (mask, value) = Request::Restore.flags();
        assert_eq!(mask, State::Active as u32 | State::Minimized as u32);
        assert_eq!(value, State::Active as u32);
    }

    #[test]
    fn toggling_above_does_not_activate_or_restore() {
        let above = State::KeepAbove as u32;
        assert_eq!(Request::Above(true).flags(), (above, above));
        assert_eq!(Request::Above(false).flags(), (above, 0));
    }

    #[test]
    fn neither_another_instance_nor_a_secondary_window_is_the_main_window() {
        let mut identity = Identity { pid: 0, title_matches: true };
        assert!(!identity.is_main());
        identity.pid = std::process::id();
        assert!(identity.is_main());
        identity.title_matches = false;
        assert!(!identity.is_main());
    }
}
