//! The tray icon on Linux: a StatusNotifierItem on the session bus, with its menu.
//!
//! The desktops that show tray icons today (KDE Plasma, GNOME with the AppIndicator extension,
//! Xfce, and the others through a StatusNotifierWatcher) take the icon from D-Bus: the app
//! serves an object of `org.kde.StatusNotifierItem` and tells the watcher its name. The menu is
//! a second object, `com.canonical.dbusmenu`, which the desktop draws itself. No GTK and no
//! libappindicator are loaded.
//!
//! The icon is sent as pictures and not named: with the mark of a workflow on it there is no icon of
//! that name in a theme, and without the desktop entry the plain one is not in a theme either.
//!
//! Whether an icon shows is asked, not assumed
//! ([`TrayService::is_available`](crate::TrayService::is_available)): a watcher must be on the bus, it must have taken the item, and a host must be drawing icons. Without all
//! three the app has no tray, and closing its window ends it.
//!
//! What the menu and the item answer ([`menu_properties`], [`action_for_menu_id`]) is plain data
//! and is built and tested on every system; the bus is Linux only.

use std::collections::HashMap;

use crate::tray::{TrayAction, TrayMenuEntry, TrayPicture};

/// The item's id, by which a desktop keeps what the user chose for the icon: the desktop entry's name.
pub const ITEM_ID: &str = "astarot";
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
    // An underscore marks the key of a line, and two of them stand for one that is drawn.
    let words = |label: &str| MenuProperty::Text(label.replace('_', "__"));
    match entry {
        TrayMenuEntry::Separator => {
            properties.insert("type", MenuProperty::Text("separator".to_owned()));
        }
        TrayMenuEntry::Heading(label) => {
            properties.insert("label", words(label));
            properties.insert("enabled", MenuProperty::Flag(false));
        }
        TrayMenuEntry::Item { action, label, enabled, checked } => {
            if *action == TrayAction::Quit {
                properties.insert("children-display", MenuProperty::Text("submenu".into()));
            }
            properties.insert("label", words(label));
            properties.insert("enabled", MenuProperty::Flag(*enabled));
            if let Some(checked) = checked {
                properties.insert("toggle-type", MenuProperty::Text("checkmark".to_owned()));
                properties.insert("toggle-state", MenuProperty::Number(i32::from(*checked)));
            }
        }
    }
    properties
}

/// A picture as the desktop takes it: width, height, and the pixels with how opaque they are first.
pub fn icon_pixmap(picture: &TrayPicture) -> (i32, i32, Vec<u8>) {
    let size = picture.size as i32;
    (size, size, picture.rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect())
}

/// The words of a tooltip as a desktop takes them that reads some of them as markup: what a name has
/// of it is drawn as it is written.
pub fn tooltip_words(words: &str) -> String {
    if words.contains('<') { words.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") } else { words.to_owned() }
}

// A host closes a leaf on activation. Keep the old Quit id on the parent so
// neither a cached menu nor a click on that parent can approve an exit.
const QUIT_PARENT: i32 = 5;
const CONFIRM_QUIT: i32 = 10;

/// The dbusmenu id of an action's line. An id belongs to its action for good, whatever lines
/// the menu holds: a desktop that still shows an older menu then picks the line the user saw,
/// never the one that took its place. 0 is the menu itself.
pub fn menu_id(action: &TrayAction) -> i32 {
    match action {
        // A desktop may keep the previous conversation's menu open.
        TrayAction::StopTalk(generation) => generation.menu_id(),
        TrayAction::StopSpeech => 1,
        TrayAction::ToggleMute => 2,
        TrayAction::OpenMainWindow => 3,
        TrayAction::OpenSettings => 4,
        TrayAction::Quit => QUIT_PARENT,
        TrayAction::OpenControlPanel => 6,
        TrayAction::StopAll => 7,
        // Two of them, so that a press on a line that was drawn as on never turns the microphone
        // on: it may have been turned off since.
        TrayAction::TurnOnMic => 8,
        TrayAction::TurnOffMic => 9,
        TrayAction::TurnOffWorkflow(id) => workflow_menu_id(*id),
        TrayAction::PluginAction { node_id, action_id } => plugin_action_menu_id(node_id, action_id),
    }
}

/// Stable dbusmenu id for one resident plugin action, in `0x2000_0000..0x4000_0000` (disjoint from
/// fixed items, TalkTarget ids, and workflow ids).
fn plugin_action_menu_id(node_id: &str, action_id: &str) -> i32 {
    let mut hash: u32 = 2166136261;
    for byte in node_id.as_bytes().iter().chain([&0u8]).chain(action_id.as_bytes()) {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(16777619);
    }
    ((1u32 << 29) | (hash & ((1u32 << 29) - 1))) as i32
}

/// The id of a workflow's line, over those of the conversations. Each workflow has its own, so that a
/// menu that was drawn before another one took its place turns off neither.
fn workflow_menu_id(id: u64) -> i32 {
    const BITS: u32 = 30;
    // The numbers of the workflows count up from 0.
    1 << BITS | (id % (1 << BITS)) as i32
}

/// The ids of the lines that pick nothing start here, numbered in the order they come. The two kinds
/// share no id: a desktop goes on drawing a line as what it was when it first read that id.
pub const FIRST_HEADING_ID: i32 = 50;
pub const FIRST_SEPARATOR_ID: i32 = 100;

/// The dbusmenu id of every line of `menu`, top to bottom.
pub fn menu_ids(menu: &[TrayMenuEntry]) -> Vec<i32> {
    let (mut headings, mut separators) = (FIRST_HEADING_ID.., FIRST_SEPARATOR_ID..);
    menu.iter()
        .filter_map(|entry| match entry {
            TrayMenuEntry::Item { action, .. } => Some(menu_id(action)),
            TrayMenuEntry::Heading(_) => headings.next(),
            TrayMenuEntry::Separator => separators.next(),
        })
        .collect()
}

/// The action the id `id` picks in `menu` as it is now: the action the id belongs to, when
/// the menu holds its line and the line is not greyed out. Anything else picks nothing.
pub fn action_for_menu_id(menu: &[TrayMenuEntry], id: i32) -> Option<TrayAction> {
    menu.iter().find_map(|entry| match entry {
        TrayMenuEntry::Item { action: TrayAction::Quit, enabled: true, .. } => (id == CONFIRM_QUIT).then_some(TrayAction::Quit),
        TrayMenuEntry::Item { action, enabled: true, .. } if menu_id(action) == id => Some(action.clone()),
        _ => None,
    })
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

    use super::{CONFIRM_QUIT, QUIT_PARENT, ITEM_ID, ITEM_PATH, MENU_PATH, MenuProperty, action_for_menu_id, icon_pixmap, menu_ids, menu_properties, tooltip_words};
    use crate::tray::{
        TrayAction, TrayHandler, TrayLabels, TrayMenuEntry, TrayPicture, TrayPictures, TrayRun, TrayService, TrayState, TrayVoice, tray_menu,
    };

    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    const WATCHER_PATH: &str = "/StatusNotifierWatcher";
    /// How often the tray's thread looks whether the watcher is still the one it registered with.
    const LOOK_EVERY: Duration = Duration::from_secs(3);
    /// How finely the thread sleeps, so that dropping the tray does not wait a whole look.
    const TICK: Duration = Duration::from_millis(100);
    /// How long a call to the bus may wait for its answer.
    const CALL_WAITS: Duration = Duration::from_secs(5);

    /// Width, height and pixels.
    type Pixmap = (i32, i32, Vec<u8>);

    struct State {
        labels: TrayLabels,
        voice: Option<TrayVoice>,
        run: Option<TrayRun>,
        mark: TrayState,
        /// The icon with its mark. Empty without one: the theme's icon shows then.
        pixmaps: Vec<Pixmap>,
        title: String,
        tooltip: String,
        visible: bool,
        /// Counts the changes of the menu: a host asks again when it has an older number.
        revision: u32,
        /// The revision the host last fetched.
        fetched: u32,
        /// What changed and the host has not been told yet: the tray's thread sends the signals.
        status_changed: bool,
        icon_changed: bool,
        tooltip_changed: bool,
        layout_changed: bool,
    }

    impl State {
        fn menu(&self) -> Vec<TrayMenuEntry> {
            tray_menu(&self.labels, self.voice, self.run.as_ref())
        }

        /// The host is to fetch the menu again.
        fn renew_menu(&mut self) {
            self.revision = self.revision.wrapping_add(1);
            self.layout_changed = true;
        }
    }

    struct Shared {
        state: Mutex<State>,
        pictures: TrayPictures,
        /// Whether a watcher has the item and a host draws icons.
        shown: AtomicBool,
        handler: TrayHandler,
    }

    impl Shared {
        fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn menu(&self) -> Vec<TrayMenuEntry> {
            self.state().menu()
        }

        /// Hands on the press of the line `id`. A desktop turns the check mark of a line over as it
        /// is pressed, whatever comes of it: a question may keep things as they are.
        fn press(&self, menu: &[TrayMenuEntry], id: i32) {
            let Some(action) = action_for_menu_id(menu, id) else { return };
            let is_check = |entry: &TrayMenuEntry| matches!(entry, TrayMenuEntry::Item { action: listed, checked: Some(_), .. } if *listed == action);
            if menu.iter().any(is_check) {
                self.state().renew_menu();
            }
            (self.handler)(action);
        }

        /// The menu and its revision, taken together, and noted as fetched: a change of the
        /// menu cannot come between the two.
        fn fetch_menu(&self) -> (Vec<TrayMenuEntry>, String, u32) {
            let mut state = self.state();
            state.fetched = state.revision;
            (state.menu(), state.labels.confirm_quit.clone(), state.revision)
        }
    }

    fn pixmaps(pictures: Vec<TrayPicture>) -> Vec<Pixmap> {
        pictures.iter().map(icon_pixmap).collect()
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
        pub fn install(title: &str, labels: TrayLabels, pictures: TrayPictures, handler: TrayHandler) -> Option<Self> {
            let shared = Arc::new(Shared {
                state: Mutex::new(State {
                    labels,
                    voice: None,
                    run: None,
                    mark: TrayState::Off,
                    pixmaps: pixmaps(pictures(TrayState::Off)),
                    title: title.to_owned(),
                    tooltip: String::new(),
                    visible: true,
                    revision: 1,
                    fetched: 0,
                    status_changed: false,
                    icon_changed: false,
                    tooltip_changed: false,
                    layout_changed: false,
                }),
                pictures,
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

        fn set_state(&self, mark: TrayState) {
            if self.shared.state().mark == mark {
                return;
            }
            // Drawn before the state is held: the host waits for its answers meanwhile.
            let pixmaps = pixmaps((self.shared.pictures)(mark));
            let mut state = self.shared.state();
            state.mark = mark;
            state.pixmaps = pixmaps;
            state.icon_changed = true;
        }

        fn set_tooltip(&self, tooltip: &str) {
            let mut state = self.shared.state();
            if state.tooltip != tooltip {
                state.tooltip = tooltip.to_owned();
                state.tooltip_changed = true;
            }
        }

        fn set_visible(&self, visible: bool) {
            // A passive item is one the host hides.
            let mut state = self.shared.state();
            if state.visible != visible {
                state.visible = visible;
                state.status_changed = true;
            }
        }

        fn set_labels(&self, labels: TrayLabels) {
            let mut state = self.shared.state();
            if state.labels != labels {
                state.labels = labels;
                state.renew_menu();
            }
        }

        fn set_voice(&self, voice: Option<TrayVoice>) {
            let mut state = self.shared.state();
            if state.voice != voice {
                state.voice = voice;
                state.renew_menu();
            }
        }

        fn set_run(&self, run: Option<TrayRun>) {
            let mut state = self.shared.state();
            if state.run != run {
                state.run = run;
                state.renew_menu();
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
            ITEM_ID
        }

        #[zbus(property)]
        fn title(&self) -> String {
            self.shared.state().title.clone()
        }

        #[zbus(property)]
        fn status(&self) -> &str {
            if self.shared.state().visible { "Active" } else { "Passive" }
        }

        #[zbus(property)]
        fn window_id(&self) -> u32 {
            0
        }

        /// A host takes the pictures only where there is no name.
        #[zbus(property)]
        fn icon_name(&self) -> &str {
            ""
        }

        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<Pixmap> {
            self.shared.state().pixmaps.clone()
        }

        /// Icon name, icon pictures, title, text.
        #[zbus(property)]
        fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
            let state = self.shared.state();
            (String::new(), Vec::new(), state.title.clone(), tooltip_words(&state.tooltip))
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

    fn confirmation(label: &str) -> HashMap<String, OwnedValue> {
        HashMap::from([("label".into(), owned(Value::from(label.replace('_', "__"))))])
    }

    fn layout(menu: &[TrayMenuEntry], confirm: &str, parent: i32, depth: i32) -> Layout {
        let child = |line: Layout| owned(Value::from(Structure::from(line)));
        let quit_children = |show: bool| {
            if show { vec![child((CONFIRM_QUIT, confirmation(confirm), Vec::new()))] } else { Vec::new() }
        };
        if parent == CONFIRM_QUIT {
            return (parent, confirmation(confirm), Vec::new());
        }
        let mut lines = menu.iter().zip(menu_ids(menu));
        if parent != 0 {
            let properties = lines.find(|(_, id)| *id == parent)
                .map(|(entry, _)| properties_of(entry)).unwrap_or_default();
            return (parent, properties, quit_children(parent == QUIT_PARENT && depth != 0));
        }
        let mut root = HashMap::new();
        root.insert("children-display".to_owned(), owned(Value::from("submenu")));
        let children = if depth == 0 {
            Vec::new()
        } else {
            lines.map(|(entry, id)| {
                child((id, properties_of(entry), quit_children(id == QUIT_PARENT && depth != 1)))
            }).collect()
        };
        (0, root, children)
    }

    #[test]
    fn quit_is_a_submenu_even_when_the_host_fetches_one_level_at_a_time() {
        let labels = crate::tray::tests::labels();
        let menu = tray_menu(&labels, None, None);
        let tree = |id, depth| layout(&menu, &labels.confirm_quit, id, depth);
        assert_eq!(tree(0, 1).2.len(), menu.len());
        let (_, properties, children) = tree(QUIT_PARENT, 1);
        assert!(properties.contains_key("children-display"));
        assert_eq!(children.len(), 1);
        assert!(tree(QUIT_PARENT, 0).2.is_empty());
        assert!(!tree(CONFIRM_QUIT, 0).1.contains_key("children-display"));
        assert_eq!(action_for_menu_id(&menu, QUIT_PARENT), None);
        assert_eq!(action_for_menu_id(&menu, CONFIRM_QUIT), Some(TrayAction::Quit));
        assert_eq!(action_for_menu_id(&menu, QUIT_PARENT), None);
    }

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

        /// A host can request the whole tree or fetch the submenu as it opens.
        fn get_layout(&self, parent_id: i32, recursion_depth: i32, _property_names: Vec<String>) -> (u32, Layout) {
            let (menu, confirm, revision) = self.shared.fetch_menu();
            (revision, layout(&menu, &confirm, parent_id, recursion_depth))
        }

        fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)> {
            let state = self.shared.state();
            let menu = state.menu();
            menu.iter()
                .zip(menu_ids(&menu))
                .map(|(entry, id)| (id, properties_of(entry)))
                .chain(std::iter::once((CONFIRM_QUIT, confirmation(&state.labels.confirm_quit))))
                .filter(|(id, _)| ids.is_empty() || ids.contains(id))
                .collect()
        }

        fn get_property(&self, id: i32, name: &str) -> OwnedValue {
            self.get_group_properties(vec![id], Vec::new()).into_iter().next()
                .and_then(|(_, mut properties)| properties.remove(name))
                .unwrap_or_else(|| OwnedValue::from(0i32))
        }

        /// A line was picked (`clicked`). Other events (hovered, opened, closed) ask for nothing.
        fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32) {
            if event_id != "clicked" {
                return;
            }
            self.shared.press(&self.shared.menu(), id);
        }

        /// Several events at once. Answers the ids that are not lines of the menu.
        fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
            let menu = self.shared.menu();
            let ids = menu_ids(&menu);
            let mut unknown = Vec::new();
            for (id, event_id, _, _) in events {
                let known = id == CONFIRM_QUIT || ids.contains(&id);
                if !known {
                    unknown.push(id);
                } else if event_id == "clicked" {
                    self.shared.press(&menu, id);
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

    /// Tells the watcher about the item. Answers whether it took it.
    async fn register(connection: &zbus::Connection) -> bool {
        let Some(name) = connection.unique_name().map(|name| name.to_string()) else {
            return false;
        };
        connection
            .call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierItem", &(name.as_str()))
            .await
            .is_ok()
    }

    /// Whether a host draws icons now. Without one the watcher keeps the item and nothing
    /// shows it; a host can also go while the watcher stays.
    async fn host_registered(connection: &zbus::Connection) -> bool {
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

    /// Tells the host what changed since it was last told: it reads a property again only
    /// when the item says so.
    fn tell_changes(connection: &zbus::Connection, shared: &Shared) {
        let (status, icon, tooltip, layout) = {
            let mut state = shared.state();
            let status = std::mem::take(&mut state.status_changed).then(|| if state.visible { "Active" } else { "Passive" });
            let icon = std::mem::take(&mut state.icon_changed);
            let tooltip = std::mem::take(&mut state.tooltip_changed);
            let layout = std::mem::take(&mut state.layout_changed).then_some(state.revision);
            (status, icon, tooltip, layout)
        };
        const ITEM: &str = "org.kde.StatusNotifierItem";
        zbus::block_on(async {
            if let Some(status) = status {
                let _ = connection.emit_signal(None::<&str>, ITEM_PATH, ITEM, "NewStatus", &(status)).await;
            }
            if icon {
                let _ = connection.emit_signal(None::<&str>, ITEM_PATH, ITEM, "NewIcon", &()).await;
            }
            if tooltip {
                let _ = connection.emit_signal(None::<&str>, ITEM_PATH, ITEM, "NewToolTip", &()).await;
            }
            if let Some(revision) = layout {
                let _ = connection
                    .emit_signal(None::<&str>, MENU_PATH, "com.canonical.dbusmenu", "LayoutUpdated", &(revision, 0i32))
                    .await;
            }
        });
    }

    fn run(shared: Arc<Shared>, ending: Arc<AtomicBool>) {
        let connection = zbus::block_on(async {
            zbus::connection::Builder::session()
                // A watcher that holds its connection and does not answer must not hold up the
                // tray's thread, which the end of the app waits for.
                .method_timeout(CALL_WAITS)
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
                    // A registration that failed is tried again at the next look.
                    let registered = owner.is_some() && zbus::block_on(register(&connection));
                    registered_with = if registered { owner } else { None };
                }
                // Asked at every look: the host can go, and come, while the watcher stays.
                let shown = registered_with.is_some() && zbus::block_on(host_registered(&connection));
                let was_shown = shared.shown.swap(shown, Ordering::SeqCst);
                if was_shown && !shown {
                    // The icon is gone: nothing in the tray brings a closed window back, so it
                    // is asked for now.
                    (shared.handler)(TrayAction::OpenMainWindow);
                }
            }
            tell_changes(&connection, &shared);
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
    use crate::tray::tests::{labels, run};
    use crate::tray::{TrayMic, TrayVoice, tray_menu};

    fn text(words: &str) -> Option<MenuProperty> {
        Some(MenuProperty::Text(words.into()))
    }

    #[test]
    fn a_menu_line_has_the_properties_a_desktop_draws_it_from() {
        let voice = TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: true };
        let mut named = run();
        let workflow = named.workflow.as_mut().unwrap();
        (workflow.name, workflow.mic) = ("my_captions".into(), Some(TrayMic { on: false, can_switch: true }));
        let menu = tray_menu(&labels(), Some(voice), Some(&named));
        let line = |at: usize| {
            let mut properties = menu_properties(&menu[at]);
            ["label", "enabled", "toggle-type", "toggle-state", "type"].map(|name| properties.remove(name))
        };
        let (flag, number) = (|on| Some(MenuProperty::Flag(on)), |n| Some(MenuProperty::Number(n)));
        assert_eq!(line(0), [text("Stop speech"), flag(false), None, None, None], "no check box");
        assert_eq!(line(1), [text("Mute"), flag(true), text("checkmark"), number(1), None]);
        assert_eq!(line(2), [text("Mic input"), flag(true), text("checkmark"), number(0), None]);
        assert_eq!(line(4), [None, None, None, None, text("separator")]);
        assert_eq!(line(5), [text("Workflow"), flag(false), None, None, None], "a heading is no check box");
        assert_eq!(line(6), [text("my__captions"), flag(true), text("checkmark"), number(1), None], "one underscore is drawn");
    }

    #[test]
    fn a_stale_conversation_menu_cannot_end_its_replacement() {
        let menu = |id, proxy| tray_menu(&labels(), Some(TrayVoice { talk: Some((id, proxy)), ..Default::default() }), None);
        let target = crate::TalkTarget::allocate().unwrap();
        let first = menu(target, false);
        let old = menu_ids(&first)[0];
        assert_eq!(action_for_menu_id(&first, old), Some(TrayAction::StopTalk(target)));
        for proxy in [false, true] {
            let next = menu(crate::TalkTarget::allocate().unwrap(), proxy);
            assert_eq!(action_for_menu_id(&next, old), None);
            let expected = if proxy { "End proxy conversation" } else { "End Talk AI" };
            assert!(matches!(&next[0], TrayMenuEntry::Item { label, .. } if label == expected));
        }
    }

    #[test]
    fn a_menu_that_was_drawn_before_a_change_does_not_do_the_opposite_of_what_it_shows() {
        let (drawn, mut changed) = (run(), run());
        let workflow = changed.workflow.as_mut().unwrap();
        (workflow.id, workflow.mic) = (4, Some(TrayMic { on: false, can_switch: true }));
        let [drawn, now] = [drawn, changed].map(|run| tray_menu(&labels(), None, Some(&run)));
        for (shown, what) in [
            (TrayAction::TurnOffMic, "it never turns the microphone on"),
            (TrayAction::TurnOffWorkflow(3), "it never stops the workflow that took its place"),
        ] {
            assert_eq!(action_for_menu_id(&drawn, menu_id(&shown)), Some(shown.clone()));
            assert_eq!(action_for_menu_id(&now, menu_id(&shown)), None, "{what}");
        }
    }

    #[test]
    fn plugin_actions_and_quit_confirmation_have_separate_menu_ids() {
        let mut active = run();
        active.plugin_actions.push(crate::tray::TrayPluginAction {
            node_id: "p1".into(),
            action_id: "start".into(),
            label: "Start".into(),
        });
        let menu = tray_menu(&labels(), None, Some(&active));
        let action = TrayAction::PluginAction { node_id: "p1".into(), action_id: "start".into() };
        let id = menu_id(&action);
        assert_eq!(action_for_menu_id(&menu, id), Some(action));
        assert_eq!(action_for_menu_id(&menu, QUIT_PARENT), None);
        assert_eq!(action_for_menu_id(&menu, CONFIRM_QUIT), Some(TrayAction::Quit));
        assert_eq!(action_for_menu_id(&tray_menu(&labels(), None, None), id), None);
    }

    #[test]
    fn a_menu_id_picks_its_own_action_and_never_the_menu_a_separator_or_a_greyed_line() {
        let voice = TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: false };
        let menu = tray_menu(&labels(), Some(voice), Some(&run()));
        let ids = menu_ids(&menu);
        assert_eq!((&ids[..6], &ids[7..]), (&[1, 2, 9, 7, 100, 50][..], &[101, 3, 4, 6, 102, 5][..]));
        for nothing in [-1, 0, 1, 5, 8, 11, 50, 100, 101] {
            assert_eq!(action_for_menu_id(&menu, nothing), None, "{nothing}");
        }
        for (id, entry) in ids.iter().zip(&menu) {
            if let TrayMenuEntry::Item { action, enabled: true, .. } = entry {
                let pick = if *action == TrayAction::Quit { CONFIRM_QUIT } else { *id };
                assert_eq!(action_for_menu_id(&menu, pick), Some(action.clone()));
            }
        }
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len());
        // A line that the menu no longer holds picks nothing, and the others keep their ids.
        let plain = tray_menu(&labels(), None, None);
        assert_eq!(menu_ids(&plain), [3, 4, 6, 100, 5]);
        // Nor does a line turn into another kind of line while the menu grows.
        let before = tray_menu(&labels(), Some(voice), None);
        for (id, entry) in menu_ids(&before).iter().zip(&before) {
            let same = ids.iter().zip(&menu).find(|(other, _)| *other == id).map(|(_, entry)| entry);
            assert!(same.is_none_or(|same| std::mem::discriminant(same) == std::mem::discriminant(entry)), "{id}");
        }
        assert_eq!(action_for_menu_id(&plain, menu_id(&TrayAction::ToggleMute)), None);
    }

    #[test]
    fn a_picture_is_sent_with_how_opaque_it_is_first() {
        let picture = TrayPicture { size: 1, rgba: vec![1, 2, 3, 4] };
        assert_eq!(icon_pixmap(&picture), (1, 1, vec![4, 1, 2, 3]));
    }

    #[test]
    fn a_name_that_looks_like_markup_is_drawn_as_it_is_written() {
        assert_eq!(tooltip_words("Me & you\nOff"), "Me & you\nOff");
        assert_eq!(tooltip_words("<b>Me</b> & you"), "&lt;b&gt;Me&lt;/b&gt; &amp; you");
    }

    #[test]
    fn the_item_has_the_name_of_the_desktop_entry() {
        let entry = format!("../../tools/appimage/{ITEM_ID}.desktop");
        assert!(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(entry).is_file());
    }
}
