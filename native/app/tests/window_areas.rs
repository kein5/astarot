//! F6 and Shift+F6 in the main window: from the sidebar to the settings' list of pages, to what the
//! screen shows, and round again, wherever the keyboard was in each of them. A failure that is said
//! above the control in use leaves the keyboard there, and a link takes it along to its page.

mod support;

use std::collections::BTreeSet;
use std::sync::Arc;

use astarot_core::backend::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_i18n::keys::config_page::page_link;
use astarot_i18n::keys::cpui::settings::voice_route;
use astarot_i18n::keys::first_run_setup;
use astarot_i18n::keys::node_graph::sidebar as words;
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::settings_frame::{PageGroup, PageId};
use astarot_ui::{RealtimeController, SettingsApp};
use cpui::accesskit::{Action, ActionRequest, NodeId, Rect, Role, TreeId};
use cpui::{Key, Shortcut};
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, TIMEOUT};

const WIDE: (f32, f32) = (1280., 720.);
const FIRST: (f32, f32) = (870., 654.);

/// Where the keyboard is, by where the control that has it stands in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Sidebar,
    Pages,
    Screen,
}

/// The words of a link to a page.
fn link_to(page: PageId) -> String {
    astarot_i18n::tr!(page_link::OPEN, page = page.label().to_string()).to_string()
}

struct Desk {
    _dir: tempfile::TempDir,
    realtime: Arc<RealtimeController>,
    stage: Stage<SettingsApp>,
}

impl Desk {
    fn new((width, height): (f32, f32), more: serde_json::Value) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut seed = json!({
            "FIRST_RUN_SETUP_AUTO_OPEN": false,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
        seed.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        std::fs::write(dir.path().join("config.json"), seed.to_string()).expect("seed");
        let mut options = Options::new(Environment {
            version: "0.10.0-test".to_owned(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        // The link to Device is offered only when there is no microphone.
        options.services.audio = Arc::new(support::NoAudio);
        options.logs = false;
        options.services.secret_store = Arc::new(|_| MemoryStore::new());
        options.services.ops.telemetry_forced_off = Arc::new(|| true);
        options.services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
        options.services.vr.steamvr_install = None;
        options.services.gpu_memory = Arc::new(|| Ok(Vec::new()));
        options.services.machine_memory = Arc::new(Default::default);
        let realtime = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
        assert!(realtime.wait_ready(TIMEOUT), "realtime controller ready");
        let core = realtime.backend().core();
        for name in ["Captions", "Talk"] {
            core.save_project(core.default_project().duplicate(name.into())).expect("save");
        }
        let app = SettingsApp::new(realtime.config(), Platform::noop("0.10.0-test", true), FontConfig::default())
            .with_graph_workspace(true)
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        let mut stage = Stage::new(app, theme, width, height);
        stage.frames(20);
        Self { _dir: dir, realtime, stage }
    }

    fn f6(&mut self, back: bool) {
        let key = Shortcut::new(Key::F6);
        self.stage.ctx.input.shift = back;
        self.stage.ctx.input.push_shortcut(if back { key.shift() } else { key });
        self.stage.frames(3);
        self.stage.ctx.input.shift = false;
    }

    fn tab(&mut self) {
        self.stage.ctx.input.push_key(Key::Tab);
        self.stage.frames(3);
    }

    fn focus(&mut self, control: NodeId) {
        assert!(self.stage.ctx.accessibility_action(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: control,
            data: None,
        }));
        self.stage.frames(3);
    }

    fn open(&mut self, page: PageId) {
        self.stage.app.open_common_settings();
        self.stage.app.settings_frame_mut().open_page(page);
        self.stage.frames(6);
    }

    fn button(&self, name: &str) -> Option<NodeId> {
        self.stage.ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(name)).map(|(id, _)| id)
    }

    /// Presses a button with the keyboard, which is on it.
    fn press(&mut self, name: &str) {
        let button = self.button(name).unwrap_or_else(|| panic!("no button {name}"));
        self.focus(button);
        self.stage.key(Key::Space);
        self.stage.frames(3);
    }

    /// The keyboard is on the name of the page that is open, and Tab goes into the page.
    fn arrived_at(&mut self, page: PageId) {
        assert!(!self.stage.app.is_graph_workspace());
        assert_eq!(self.stage.app.settings_frame().page(), page);
        assert_eq!(self.stage.focused(), Some((Role::Group, page.label().to_string())));
        self.tab();
        assert_eq!(self.at(), Some(At::Screen), "{page:?}: {:?}", self.control());
        assert!(self.stage.find(Role::Group, &page.label().to_string()).is_none(), "Shift+Tab stops there no more");
    }

    /// The control that has the keyboard.
    fn control(&self) -> Option<(Role, String, Rect)> {
        let tree = self.stage.ctx.accessibility();
        let node = tree.nodes.into_iter().find(|(id, n)| *id == tree.focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned(), node.bounds()?))
    }

    /// Where the control that has the keyboard stands.
    fn at(&self) -> Option<At> {
        let (_, _, place) = self.control()?;
        let side = if self.stage.labels(Role::Dialog).is_empty() { self.sidebar_end() } else { -10. };
        let (x, y) = ((place.x0 + place.x1) / 2., (place.y0 + place.y1) / 2.);
        // The handle of the width stands on the edge.
        if x < side + 7. {
            return Some(At::Sidebar);
        }
        if self.stage.app.is_graph_workspace() {
            return Some(At::Screen);
        }
        let layout = self.stage.app.settings_frame().layout();
        let inside = |r: cpui::Rect| r.w > 0. && x >= f64::from(r.x) && x <= f64::from(r.x + r.w) && y >= f64::from(r.y) && y <= f64::from(r.y + r.h);
        // In a narrow frame the button of the list stands beside the search.
        let beside = layout.narrow && y >= f64::from(layout.search.y) && y <= f64::from(layout.search.y + layout.search.h);
        Some(if beside || inside(layout.menu) || inside(layout.search) { At::Pages } else { At::Screen })
    }

    /// The right edge of the sidebar, from the button of the settings, which is in it at any size.
    fn sidebar_end(&self) -> f64 {
        let button = self.stage.node(Role::Button, &words::SETTINGS.to_string()).bounds().unwrap();
        button.x1 + 12.
    }

    /// Presses F6 until the keyboard is in the sidebar, on `button`.
    fn to_sidebar(&mut self, button: astarot_i18n::Key) {
        for _ in 0..3 {
            self.f6(false);
            if self.at() == Some(At::Sidebar) {
                assert_eq!(self.control().unwrap().1, button.to_string());
                return;
            }
        }
        panic!("F6 never came to the sidebar: {:?}", self.control());
    }

    fn end(self) {
        self.realtime.shutdown();
    }
}

/// In turn: what F6 leads to from where the keyboard is, `count` times.
fn round(desk: &mut Desk, back: bool, count: usize) -> Vec<Option<At>> {
    (0..count).map(|_| {
        desk.f6(back);
        desk.at()
    }).collect()
}

/// Every screen in a window of `size`, forwards and back.
fn goes_round(size: (f32, f32), scale: i64) {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::new(size, json!({ "UI_SCALING": scale }));
    let (side, pages, screen) = (Some(At::Sidebar), Some(At::Pages), Some(At::Screen));
    // The graph, then the other screens that the sidebar opens, by the button that has the
    // keyboard when it comes into the sidebar.
    let open = desk.stage.find(Role::Button, &words::COLLAPSE.to_string()).is_some();
    let graph = if open { words::FOLD_LIST } else { words::WORKFLOWS };
    for button in [graph, words::LOG, words::RESOURCES] {
        if button != graph {
            desk.stage.click(Role::Button, &button.to_string());
        }
        if button == words::RESOURCES {
            desk.stage.frames_until("what the workflow uses", |stage| support::resources_are_in(&stage.ctx));
            assert!(desk.stage.labels(Role::Dialog).contains(&button.to_string()));
            let focused = desk.stage.focused();
            desk.f6(false);
            assert_eq!(desk.stage.focused(), focused);
            desk.stage.key(Key::Escape);
            assert!(desk.stage.labels(Role::Dialog).is_empty());
            continue;
        }
        desk.to_sidebar(button);
        assert_eq!(round(&mut desk, false, 3), [screen, side, screen], "{button}: {:?}", desk.control());
        assert_eq!(round(&mut desk, true, 3), [side, screen, side], "{button}: {:?}", desk.control());
    }
    for page in PageGroup::ALL.into_iter().flat_map(PageGroup::pages) {
        desk.open(page);
        if desk.stage.app.settings_frame().page() != page {
            continue;
        }
        desk.to_sidebar(words::SETTINGS);
        assert_eq!(round(&mut desk, false, 3), [pages, screen, side], "{page:?}: {:?}", desk.control());
        assert_eq!(round(&mut desk, true, 3), [screen, pages, side], "{page:?}: {:?}", desk.control());
    }
    desk.end();
}

#[test]
fn f6_goes_round_every_screen_of_a_wide_window() {
    goes_round(WIDE, 100);
}

#[test]
fn f6_goes_round_every_screen_of_the_first_window() {
    goes_round(FIRST, 100);
}

#[test]
fn f6_goes_round_every_screen_with_large_text() {
    goes_round(FIRST, 200);
}

#[test]
fn f6_goes_round_every_screen_of_a_narrow_window() {
    goes_round((560., 720.), 100);
}

/// CPUI does not say in which part of the window the keyboard is, so the parts say it themselves.
/// Tab goes through every control here: from each of them F6 has to know where it is.
fn knows_where_it_is(screen: &str) {
    let _lang = astarot_i18n::testing::use_language("en");
    for (size, scale) in [(WIDE, 100), (FIRST, 100), (FIRST, 200)] {
        let mut desk = Desk::new(size, json!({ "UI_SCALING": scale }));
        match screen {
            "graph" => {}
            "settings" => desk.open(PageId::Appearance),
            // The rail opens the list on a page of its own.
            _ if desk.stage.find(Role::Button, &words::EXPAND.to_string()).is_none() => continue,
            _ => desk.stage.click(Role::Button, &words::WORKFLOWS.to_string()),
        }
        let what = format!("{size:?} at {scale}%");
        let mut seen = BTreeSet::new();
        let mut counts = [0; 3];
        for _ in 0..200 {
            desk.tab();
            let Some((role, name, place)) = desk.control() else { continue };
            if !seen.insert(format!("{role:?} {name} {:.0} {:.0}", place.x0, place.y0)) {
                break;
            }
            let at = desk.at().unwrap();
            counts[at as usize] += 1;
            let next = match at {
                At::Sidebar if desk.stage.app.is_graph_workspace() => At::Screen,
                At::Sidebar => At::Pages,
                At::Pages => At::Screen,
                At::Screen => At::Sidebar,
            };
            desk.f6(false);
            assert_eq!(desk.at(), Some(next), "{what}: from {role:?} {name} at {place:?} to {:?}", desk.control());
            // Tab goes on from the control.
            let same = |n: &cpui::accesskit::Node| n.role() == role && n.label().unwrap_or_default() == name && n.bounds() == Some(place);
            let nodes = desk.stage.ctx.accessibility().nodes;
            let (id, _) = nodes.into_iter().find(|(_, n)| same(n)).unwrap_or_else(|| panic!("{what}: {role:?} {name} moved from {place:?}"));
            desk.focus(id);
        }
        assert!(counts[0] >= 6 && counts[2] >= 4, "{what}: {counts:?} {seen:#?}");
        assert_eq!(counts[1] > 0, screen == "settings", "{what}: {counts:?}");
        desk.end();
    }
}

#[test]
fn f6_knows_where_it_is_from_every_control_of_the_graph() {
    knows_where_it_is("graph");
}

#[test]
fn f6_knows_where_it_is_from_every_control_of_the_list() {
    knows_where_it_is("list");
}

#[test]
fn f6_knows_where_it_is_from_every_control_of_the_settings() {
    knows_where_it_is("settings");
}

/// Where the keyboard was in a page or in the graph, it comes back to. Another page starts at its
/// first control.
#[test]
fn f6_comes_back_to_the_control_that_was_left() {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::new(WIDE, json!({}));
    desk.open(PageId::Appearance);
    desk.to_sidebar(words::SETTINGS);
    desk.f6(true);
    let first = desk.control();
    desk.tab();
    desk.tab();
    let left = desk.control();
    assert_ne!(first, left);
    for back in [false, true] {
        desk.to_sidebar(words::SETTINGS);
        for _ in 0..if back { 1 } else { 2 } {
            desk.f6(back);
        }
        assert_eq!(desk.control(), left, "back: {back}");
    }
    desk.to_sidebar(words::SETTINGS);
    desk.open(PageId::Hotkeys);
    desk.open(PageId::Appearance);
    desk.f6(true);
    assert_eq!(desk.control(), first);
    desk.end();
}

/// A dialog keeps the keyboard, an input method its keys, and a hotkey that is recorded F6 itself.
#[test]
fn f6_leaves_a_dialog_a_composition_and_a_recorded_hotkey_alone() {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::new(WIDE, json!({}));
    desk.stage.click(Role::Button, &astarot_i18n::keys::node_graph::stage2::NEW_WORKFLOW.to_string());
    desk.stage.frames(20);
    let inside = desk.control();
    assert_eq!(inside.as_ref().map(|(role, ..)| *role), Some(Role::TextInput), "{inside:?}");
    desk.f6(false);
    desk.f6(true);
    assert_eq!(desk.control(), inside);
    desk.stage.key(Key::Escape);
    desk.stage.frames(20);
    assert_eq!(desk.at(), Some(At::Sidebar), "nothing waited for the dialog to close: {:?}", desk.control());

    desk.open(PageId::Appearance);
    desk.to_sidebar(words::SETTINGS);
    desk.f6(false);
    let page = desk.control();
    desk.stage.ctx.input.preedit = "か".into();
    desk.f6(false);
    assert_eq!(desk.control(), page);
    desk.stage.ctx.input.preedit.clear();

    desk.open(PageId::Hotkeys);
    desk.to_sidebar(words::SETTINGS);
    desk.f6(true);
    let (_, field, _) = desk.control().unwrap();
    assert!(!field.contains("F6"), "{field}");
    desk.stage.key(Key::Enter);
    desk.f6(false);
    let (_, recorded, _) = desk.control().unwrap();
    assert!(desk.at() == Some(At::Screen) && recorded.ends_with(": F6"), "{recorded}");
    desk.f6(false);
    assert_eq!(desk.at(), Some(At::Sidebar), "{:?}", desk.control());
    desk.end();
}

/// A link goes away with the screen it stands on. The keyboard comes along to the name of the page
/// it opens, and the next Tab goes into that page, not to the top of the window.
#[test]
fn a_link_takes_the_keyboard_to_the_page_it_opens() {
    let _lang = astarot_i18n::testing::use_language("en");
    for size in [WIDE, FIRST, (600., 480.)] {
        let mut desk = Desk::new(size, json!({}));
        desk.open(PageId::Transcription);
        desk.press(&link_to(PageId::Device));
        desk.arrived_at(PageId::Device);
        // From another screen, also where the page is the one that was open before.
        for _ in 0..2 {
            desk.stage.app.open_graph_workspace();
            desk.stage.frames(3);
            desk.press(&words::RESOURCES.to_string());
            desk.press(&words::RESOURCE_SETTINGS.to_string());
            desk.arrived_at(PageId::Resources);
        }
        desk.end();
    }
}

/// The name keeps the keyboard while the window is resized, also where the page and the list of
/// pages go into one scroll area.
#[test]
fn the_name_of_the_page_keeps_the_keyboard_when_the_window_is_resized() {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::new(WIDE, json!({}));
    desk.open(PageId::Transcription);
    desk.press(&link_to(PageId::Device));
    for (width, height) in [FIRST, (600., 480.), (600., 260.), (1280., 260.), WIDE] {
        desk.stage.target = cpui::Offscreen::new(width, height, 1.0).expect("offscreen");
        desk.stage.frames(3);
        assert_eq!(desk.stage.focused(), Some((Role::Group, PageId::Device.label().to_string())), "{width}x{height}");
    }
    desk.arrived_at(PageId::Device);
    desk.end();
}

/// The first-run setup is left for the page where something is still to be done, also when it was
/// opened with a button that is still there.
#[test]
fn the_setup_takes_the_keyboard_to_the_page_it_opens() {
    let _lang = astarot_i18n::testing::use_language("en");
    for opens_itself in [true, false] {
        let mut desk = Desk::new(WIDE, json!({ "FIRST_RUN_SETUP_AUTO_OPEN": opens_itself }));
        if !opens_itself {
            desk.open(PageId::Appearance);
            desk.press(&first_run_setup::TITLE.to_string());
        }
        let link = link_to(PageId::Transcription);
        while desk.button(&link).is_none() {
            desk.press(&first_run_setup::uses::NEXT.to_string());
        }
        desk.press(&link);
        desk.arrived_at(PageId::Transcription);
        desk.end();
    }
}

/// The button of the settings stays beside them, and so does the keyboard.
#[test]
fn closing_the_settings_returns_the_keyboard_to_its_button() {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::new(WIDE, json!({}));
    desk.press(&words::SETTINGS.to_string());
    assert!(!desk.stage.app.is_graph_workspace());
    assert!(desk.stage.labels(Role::Dialog).contains(&words::SETTINGS.to_string()));
    assert_ne!(desk.stage.focused(), Some((Role::Button, words::SETTINGS.to_string())));
    desk.stage.key(Key::Escape);
    assert_eq!(desk.stage.focused(), Some((Role::Button, words::SETTINGS.to_string())));
    desk.end();
}

/// Why a switch did not come on is said above it. The keyboard stays on the switch, and does not
/// start over from the top of the window.
#[test]
fn a_failure_said_above_the_switch_that_was_pressed_leaves_the_keyboard_on_it() {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::new(WIDE, json!({}));
    desk.open(PageId::Transcription);
    let switch = (Role::Switch, voice_route::TRANSLATION.to_string());
    let tree = desk.stage.ctx.accessibility();
    let (id, _) = tree.nodes.iter().find(|(_, n)| n.role() == switch.0 && n.label() == Some(&switch.1)).expect("the switch");
    desk.focus(*id);
    assert_eq!(desk.stage.focused(), Some(switch.clone()));
    desk.stage.key(Key::Space);
    let failure = astarot_i18n::tr!(voice_route::ERROR, error = "").to_string();
    desk.stage.frames_until("no model translates on this PC", |stage| stage.says(&failure));
    desk.stage.frames(3);
    assert_eq!(desk.stage.focused(), Some(switch));
    desk.end();
}
