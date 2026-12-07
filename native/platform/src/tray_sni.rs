//! The tray icon on Linux: a StatusNotifierItem on the session bus, with its menu.
//!
//! The desktops that show tray icons today (KDE Plasma, GNOME with the AppIndicator extension,
//! Xfce, and the others through a StatusNotifierWatcher) take the icon from D-Bus: the app
//! serves an object of `org.kde.StatusNotifierItem` and tells the watcher its name. The menu is
//! a second object, `com.canonical.dbusmenu`, which the desktop draws itself. No GTK and no
//! libappindicator are loaded.
//!
//! The icon is named, not sent: `astarot`, the icon the packages install for the desktop entry.
//!
//! Whether an icon shows is asked, not assumed ([`TrayService::is_available`]): a watcher must
//! be on the bus, it must have taken the item, and a host must be drawing icons. Without all
//! three the app has no tray, and closing its window ends it.
//!
//! What the menu and the item answer ([`menu_properties`], [`action_for_menu_id`]) is plain data
//! and is built and tested on every system; the bus is Linux only.

use std::collections::HashMap;

use crate::tray::{TrayAction, TrayMenuEntry};

/// The name of the app's icon in the icon theme: the desktop entry's `Icon`.
pub const ICON_NAME: &str = "astarot";
/// Where the item and its menu are served.
pub const ITEM_PATH: &str = "/StatusNotifierItem";
pub const MENU_PATH: &str = "/MenuBar";

/// A property of a menu line, as dbusmenu names and types them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuProperty {
    Text(String),
    Flag(bool),
    Number(i32),
}

/// The dbusmenu properties of one line of the tray menu.
pub fn menu_properties(entry: &TrayMenuEntry) -> HashMap<&'static str, MenuProperty> {
    let mut properties = HashMap::new();
    match entry {
        TrayMenuEntry::Separator => {
            properties.insert("type", MenuProperty::Text("separator".to_owned()));
        }
        TrayMenuEntry::Item { label, enabled, checked, action } => {
            properties.insert("label", MenuProperty::Text(label.clone()));
            properties.insert("enabled", MenuProperty::Flag(*enabled));
            // Only the mute line is a check box: the others never carry a mark.
            if *action == TrayAction::ToggleMute {
                properties.insert("toggle-type", MenuProperty::Text("checkmark".to_owned()));
                properties.insert("toggle-state", MenuProperty::Number(i32::from(*checked)));
            }
        }
    }
    properties
}

/// The action of the menu line with the dbusmenu id `id`: the lines are numbered from 1, top to
/// bottom, and 0 is the menu itself. A separator and a line that is greyed out pick nothing.
pub fn action_for_menu_id(menu: &[TrayMenuEntry], id: i32) -> Option<TrayAction> {
    match menu.get(usize::try_from(id).ok()?.checked_sub(1)?)? {
        TrayMenuEntry::Item { action, enabled: true, .. } => Some(*action),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
pub use bus::SniTray;

#[cfg(target_os = "linux")]
mod bus {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use zbus::{OwnedVariant as OwnedValue, Structure, Variant as Value};

    use super::{ICON_NAME, ITEM_PATH, MENU_PATH, MenuProperty, action_for_menu_id, menu_properties};
    use crate::tray::{TrayAction, TrayHandler, TrayLabels, TrayMenuEntry, TrayService, TrayState, TrayVoice, tray_menu};

    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    const WATCHER_PATH: &str = "/StatusNotifierWatcher";
    /// How often the tray's thread looks whether the watcher is still the one it registered with.
    const LOOK_EVERY: Duration = Duration::from_secs(3);
    /// How finely the thread sleeps, so that dropping the tray does not wait a whole look.
    const TICK: Duration = Duration::from_millis(100);

    struct State {
        labels: TrayLabels,
        voice: Option<TrayVoice>,
        tooltip: String,
        visible: bool,
        /// Counts the changes of the menu: a host asks again when it has an older number.
        revision: u32,
        /// The revision the host last fetched.
        fetched: u32,
    }

    struct Shared {
        state: Mutex<State>,
        /// Whether a watcher has the item and a host draws icons.
        shown: AtomicBool,
        handler: TrayHandler,
    }

    impl Shared {
        fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn menu(&self) -> Vec<TrayMenuEntry> {
            let state = self.state();
            tray_menu(&state.labels, state.voice)
        }
    }

    /// The tray icon on Linux.
    pub struct SniTray {
        shared: Arc<Shared>,
        ending: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl SniTray {
        /// Starts the tray's thread, which serves the item on the session bus and registers it
        /// with the watcher, now and whenever a watcher comes (again). `None` when the thread
        /// could not be started. Whether an icon shows is told by `is_available`, a moment
        /// later at the earliest.
        pub fn install(tooltip: &str, labels: TrayLabels, handler: TrayHandler) -> Option<Self> {
            let shared = Arc::new(Shared {
                state: Mutex::new(State {
                    labels,
                    voice: None,
                    tooltip: tooltip.to_owned(),
                    visible: true,
                    revision: 1,
                    fetched: 0,
                }),
                shown: AtomicBool::new(false),
                handler,
            });
            let ending = Arc::new(AtomicBool::new(false));
            let (for_thread, stop) = (Arc::clone(&shared), Arc::clone(&ending));
            let thread = std::thread::Builder::new()
                .name("astarot-tray".to_owned())
                .spawn(move || run(for_thread, stop))
                .ok()?;
            Some(Self { shared, ending, thread: Some(thread) })
        }
    }

    impl TrayService for SniTray {
        fn is_available(&self) -> bool {
            self.shared.shown.load(Ordering::SeqCst) && self.shared.state().visible
        }

        fn set_state(&self, _state: TrayState) {}

        fn set_tooltip(&self, tooltip: &str) {
            self.shared.state().tooltip = tooltip.to_owned();
        }

        fn set_visible(&self, visible: bool) {
            // A passive item is one the host hides.
            self.shared.state().visible = visible;
        }

        fn set_voice(&self, voice: Option<TrayVoice>) {
            let mut state = self.shared.state();
            if state.voice != voice {
                state.voice = voice;
                state.revision = state.revision.wrapping_add(1);
            }
        }
    }

    impl Drop for SniTray {
        fn drop(&mut self) {
            self.ending.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// `org.kde.StatusNotifierItem`.
    struct Item {
        shared: Arc<Shared>,
    }

    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl Item {
        #[zbus(property)]
        fn category(&self) -> &str {
            "ApplicationStatus"
        }

        #[zbus(property)]
        fn id(&self) -> &str {
            ICON_NAME
        }

        #[zbus(property)]
        fn title(&self) -> String {
            self.shared.state().tooltip.clone()
        }

        #[zbus(property)]
        fn status(&self) -> &str {
            if self.shared.state().visible { "Active" } else { "Passive" }
        }

        #[zbus(property)]
        fn window_id(&self) -> u32 {
            0
        }

        #[zbus(property)]
        fn icon_name(&self) -> &str {
            ICON_NAME
        }

        /// No picture is sent: the icon is the theme's.
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            Vec::new()
        }

        /// Icon name, icon pictures, title, text.
        #[zbus(property)]
        fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
            (String::new(), Vec::new(), self.shared.state().tooltip.clone(), String::new())
        }

        /// A press of the icon shows the main window; the menu is on the other button.
        #[zbus(property)]
        fn item_is_menu(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn menu(&self) -> zbus::OwnedObjectPath {
            zbus::ObjectPath::from_static_str_unchecked(MENU_PATH).into()
        }

        fn activate(&self, _x: i32, _y: i32) {
            (self.shared.handler)(TrayAction::OpenMainWindow);
        }

        fn secondary_activate(&self, _x: i32, _y: i32) {}

        /// The host draws the menu from the dbusmenu object.
        fn context_menu(&self, _x: i32, _y: i32) {}

        fn scroll(&self, _delta: i32, _orientation: &str) {}
    }

    /// `com.canonical.dbusmenu`.
    struct Menu {
        shared: Arc<Shared>,
    }

    fn owned(value: Value<'_>) -> OwnedValue {
        // The values here are text, numbers and lists of them: none holds a file descriptor,
        // the one thing that cannot be owned.
        value.try_into_owned().unwrap_or_else(|_| OwnedValue::from(0i32))
    }

    fn properties_of(entry: &TrayMenuEntry) -> HashMap<String, OwnedValue> {
        menu_properties(entry)
            .into_iter()
            .map(|(name, property)| {
                let value = match property {
                    MenuProperty::Text(text) => owned(Value::from(text)),
                    MenuProperty::Flag(flag) => OwnedValue::from(flag),
                    MenuProperty::Number(number) => OwnedValue::from(number),
                };
                (name.to_owned(), value)
            })
            .collect()
    }

    type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl Menu {
        #[zbus(property)]
        fn version(&self) -> u32 {
            3
        }

        #[zbus(property)]
        fn text_direction(&self) -> &str {
            "ltr"
        }

        #[zbus(property)]
        fn status(&self) -> &str {
            "normal"
        }

        #[zbus(property)]
        fn icon_theme_path(&self) -> Vec<String> {
            Vec::new()
        }

        /// The menu below `parent_id`: the whole menu for 0, and a line without children else.
        fn get_layout(&self, parent_id: i32, _recursion_depth: i32, _property_names: Vec<String>) -> (u32, Layout) {
            let menu = self.shared.menu();
            let revision = {
                let mut state = self.shared.state();
                state.fetched = state.revision;
                state.revision
            };
            if parent_id != 0 {
                let properties = usize::try_from(parent_id)
                    .ok()
                    .and_then(|id| id.checked_sub(1))
                    .and_then(|index| menu.get(index))
                    .map(properties_of)
                    .unwrap_or_default();
                return (revision, (parent_id, properties, Vec::new()));
            }
            let children = menu
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let id = i32::try_from(index + 1).unwrap_or(i32::MAX);
                    let line: Layout = (id, properties_of(entry), Vec::new());
                    owned(Value::from(Structure::from(line)))
                })
                .collect();
            let mut root = HashMap::new();
            root.insert("children-display".to_owned(), owned(Value::from("submenu")));
            (revision, (0, root, children))
        }

        fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)> {
            let menu = self.shared.menu();
            menu.iter()
                .enumerate()
                .map(|(index, entry)| (i32::try_from(index + 1).unwrap_or(i32::MAX), properties_of(entry)))
                .filter(|(id, _)| ids.is_empty() || ids.contains(id))
                .collect()
        }

        fn get_property(&self, id: i32, name: &str) -> OwnedValue {
            let menu = self.shared.menu();
            usize::try_from(id)
                .ok()
                .and_then(|id| id.checked_sub(1))
                .and_then(|index| menu.get(index))
                .and_then(|entry| properties_of(entry).remove(name))
                .unwrap_or_else(|| OwnedValue::from(0i32))
        }

        /// A line was picked (`clicked`). Other events (hovered, opened, closed) ask for nothing.
        fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32) {
            if event_id != "clicked" {
                return;
            }
            if let Some(action) = action_for_menu_id(&self.shared.menu(), id) {
                (self.shared.handler)(action);
            }
        }

        /// Several events at once. Answers the ids that are not lines of the menu.
        fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
            let menu = self.shared.menu();
            let mut unknown = Vec::new();
            for (id, event_id, _, _) in events {
                let known = usize::try_from(id).is_ok_and(|id| id >= 1 && id <= menu.len());
                if !known {
                    unknown.push(id);
                } else if event_id == "clicked"
                    && let Some(action) = action_for_menu_id(&menu, id)
                {
                    (self.shared.handler)(action);
                }
            }
            unknown
        }

        /// Whether the menu changed since the host last fetched it, so that it fetches again.
        fn about_to_show(&self, _id: i32) -> bool {
            let state = self.shared.state();
            state.fetched != state.revision
        }

        /// The ids to fetch again, and the ids that are not lines of the menu.
        fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
            let changed = {
                let state = self.shared.state();
                state.fetched != state.revision
            };
            (if changed { ids } else { Vec::new() }, Vec::new())
        }
    }

    /// The owner of the watcher's name on the bus now, if a watcher runs.
    async fn watcher_owner(connection: &zbus::Connection) -> Option<String> {
        let reply = connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetNameOwner",
                &(WATCHER),
            )
            .await
            .ok()?;
        reply.body().deserialize::<String>().ok()
    }

    /// Tells the watcher about the item, and answers whether a host draws icons.
    async fn register(connection: &zbus::Connection) -> bool {
        let Some(name) = connection.unique_name().map(|name| name.to_string()) else {
            return false;
        };
        let registered = connection
            .call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierItem", &(name.as_str()))
            .await
            .is_ok();
        if !registered {
            return false;
        }
        // Without a host the watcher keeps the item and nothing draws it.
        let host = connection
            .call_method(
                Some(WATCHER),
                WATCHER_PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(WATCHER, "IsStatusNotifierHostRegistered"),
            )
            .await
            .ok()
            .and_then(|reply| reply.body().deserialize::<OwnedValue>().ok())
            .and_then(|value| bool::try_from(value).ok());
        host.unwrap_or(false)
    }

    fn run(shared: Arc<Shared>, ending: Arc<AtomicBool>) {
        let connection = zbus::block_on(async {
            zbus::connection::Builder::session()
                .serve_at(ITEM_PATH, Item { shared: Arc::clone(&shared) })
                .serve_at(MENU_PATH, Menu { shared: Arc::clone(&shared) })
                .build()
                .await
        });
        let Ok(connection) = connection else {
            // No session bus: no tray. `shown` stays false.
            return;
        };
        // The watcher the item is registered with. A watcher that comes later, or again after
        // the desktop's panel restarted, is a new owner of the name: the item is told to it.
        let mut registered_with: Option<String> = None;
        let mut since_look = LOOK_EVERY;
        while !ending.load(Ordering::SeqCst) {
            if since_look >= LOOK_EVERY {
                since_look = Duration::ZERO;
                let owner = zbus::block_on(watcher_owner(&connection));
                if owner != registered_with {
                    let shown = owner.is_some() && zbus::block_on(register(&connection));
                    let was_shown = shared.shown.swap(shown, Ordering::SeqCst);
                    if was_shown && !shown {
                        // The icon is gone (the desktop's panel ended): nothing in the tray brings
                        // a closed window back, so it is asked for now.
                        (shared.handler)(TrayAction::OpenMainWindow);
                    }
                    // A registration that failed is tried again at the next look.
                    registered_with = if shown { owner } else { None };
                }
            }
            std::thread::sleep(TICK);
            since_look += TICK;
        }
        shared.shown.store(false, Ordering::SeqCst);
        // Dropping the connection takes the item off the bus, and the watcher drops it.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::{TrayLabels, TrayVoice, tray_menu};

    fn labels() -> TrayLabels {
        TrayLabels {
            open_main: "Open ASTAROT".into(),
            open_settings: "Open settings".into(),
            stop_speech: "Stop speech".into(),
            mute: "Mute".into(),
            quit: "Quit".into(),
        }
    }

    #[test]
    fn a_menu_line_has_the_properties_a_desktop_draws_it_from() {
        let voice = TrayVoice { can_stop_speech: false, can_toggle_mute: true, muted: true };
        let menu = tray_menu(&labels(), Some(voice));

        let stop = menu_properties(&menu[0]);
        assert_eq!(stop.get("label"), Some(&MenuProperty::Text("Stop speech".into())));
        assert_eq!(stop.get("enabled"), Some(&MenuProperty::Flag(false)));
        assert!(!stop.contains_key("toggle-type"), "only the mute line is a check box");

        let mute = menu_properties(&menu[1]);
        assert_eq!(mute.get("toggle-type"), Some(&MenuProperty::Text("checkmark".into())));
        assert_eq!(mute.get("toggle-state"), Some(&MenuProperty::Number(1)));
        assert_eq!(mute.get("enabled"), Some(&MenuProperty::Flag(true)));

        let separator = menu_properties(&menu[2]);
        assert_eq!(separator.get("type"), Some(&MenuProperty::Text("separator".into())));
        assert_eq!(separator.len(), 1);
    }

    #[test]
    fn a_menu_id_picks_its_line_and_never_the_menu_a_separator_or_a_greyed_line() {
        let voice = TrayVoice { can_stop_speech: false, can_toggle_mute: true, muted: false };
        let menu = tray_menu(&labels(), Some(voice));
        assert_eq!(action_for_menu_id(&menu, 0), None, "0 is the menu itself");
        assert_eq!(action_for_menu_id(&menu, -1), None);
        assert_eq!(action_for_menu_id(&menu, 1), None, "stop speech is greyed out");
        assert_eq!(action_for_menu_id(&menu, 2), Some(TrayAction::ToggleMute));
        assert_eq!(action_for_menu_id(&menu, 3), None, "a separator");
        assert_eq!(action_for_menu_id(&menu, 4), Some(TrayAction::OpenMainWindow));
        assert_eq!(action_for_menu_id(&menu, 7), Some(TrayAction::Quit));
        assert_eq!(action_for_menu_id(&menu, 8), None, "past the end");

        let plain = tray_menu(&labels(), None);
        assert_eq!(action_for_menu_id(&plain, 1), Some(TrayAction::OpenMainWindow));
        assert_eq!(action_for_menu_id(&plain, 4), Some(TrayAction::Quit));
    }

    #[test]
    fn the_icon_is_the_desktop_entrys() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/appimage/astarot.desktop");
        let entry = std::fs::read_to_string(path).expect("the desktop entry");
        assert!(entry.lines().any(|line| line == format!("Icon={ICON_NAME}")));
    }
}
