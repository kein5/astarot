//! The pages over a real core, without SteamVR: each step is a turn with what a controller did.
use super::*;
use astarot_core::config::{Environment, Platform, secrets::MemoryStore};
use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
use astarot_i18n::keys::{common, cpui::safeguard};
use cpui::accesskit::{Node, Role, Toggled};
use segal_cpui::FontConfig;

const TIMEOUT: Duration = Duration::from_secs(20);

struct Stage {
    ui: VrUi,
    view: PaneView,
    now: Instant,
    controller: Arc<RealtimeController>,
    dir: tempfile::TempDir,
    _language: astarot_i18n::testing::LanguageGuard,
}

impl Stage {
    /// A core with the workflows `names` saved, all off, and SteamVR connected with nobody
    /// looking at the wrist.
    fn new(names: &[&str]) -> Self {
        let language = astarot_i18n::testing::use_language("ja");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.json"), r#"{"OSC_QUERY":false,"CHECK_SOFTWARE_UPDATES":false,"SEND_MESSAGE_TO_VRC":false}"#).unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "test".into(),
            state_dir: dir.path().into(),
            app_dir: dir.path().into(),
            data_dir: dir.path().into(),
            platform: Platform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        options.services.secret_store = Arc::new(|_| MemoryStore::new());
        options.services.ops.telemetry_forced_off = Arc::new(|| true);
        options.services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
        options.services.vr.steamvr_install = None;
        options.services.gpu_memory = Arc::new(|| Ok(Vec::new()));
        options.services.machine_memory = Arc::new(Default::default);
        let controller = RealtimeController::start(options, Err(astarot_overlay::OverlayError::Unsupported("headless test")));
        assert!(controller.wait_ready(TIMEOUT));
        let fonts = FontConfig::default().to_cpui_font_set();
        let ui = VrUi::new(Arc::clone(&controller), fonts);
        let view = PaneView { connected: true, ..PaneView::default() };
        let stage = Self { ui, view, now: Instant::now(), controller, dir, _language: language };
        for name in names {
            stage.save(name);
        }
        stage
    }

    /// One turn, some time after the last. The overlay does what it is told to.
    fn turn(&mut self, events: &[PaneEvent]) -> Turn {
        self.now += Duration::from_millis(300);
        let turn = self.ui.turn(self.view, events, self.now);
        match turn.panel {
            Some(true) => self.view.panel = PanelView::Open { in_sight: true },
            Some(false) => self.view.panel = PanelView::Closed,
            None => {}
        }
        turn
    }

    /// Points at a place of a page, pulls the trigger and lets it go.
    fn click_at(&mut self, pane: Pane, (x, y): (f64, f64)) -> Turn {
        let event = |input| PaneEvent { pane, input };
        self.turn(&[event(PaneInput::Move { x, y }), event(PaneInput::Down { x, y }), event(PaneInput::Up { x, y })])
    }

    fn press_launcher(&mut self) -> Turn {
        self.view.launcher = true;
        self.turn(&[]);
        self.click_at(Pane::Launcher, (0.5, 0.5))
    }

    fn open(names: &[&str]) -> Self {
        let mut stage = Self::new(names);
        stage.press_launcher();
        stage.turn(&[]);
        stage
    }

    /// Saves a workflow as another window does.
    fn save(&self, name: &str) {
        let core = self.controller.backend().core();
        let mut project = core.default_project().duplicate(name.into());
        project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        // The core may be saving its settings, and a save waits only half a second for that.
        let deadline = Instant::now() + TIMEOUT;
        while let Err(error) = core.save_project(project.clone()) {
            assert!(error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline, "{error}");
        }
    }

    fn nodes(&mut self) -> Vec<Node> {
        let canvas = self.ui.panel_canvas.as_mut().expect("the panel is open");
        canvas.context().accessibility().nodes.into_iter().map(|(_, node)| node).collect()
    }

    fn find(&mut self, role: Role, name: &str) -> Option<Node> {
        self.nodes().into_iter().find(|node| node.role() == role && node.label() == Some(name))
    }

    /// The middle of a control as a share of the panel.
    fn place(&mut self, role: Role, name: &str) -> (f64, f64) {
        let found = self.find(role, name).unwrap_or_else(|| panic!("no {name}"));
        let at = found.bounds().unwrap();
        let (width, height) = self.ui.panel_canvas.as_ref().unwrap().size();
        ((at.x0 + at.x1) / 2. / f64::from(width), (at.y0 + at.y1) / 2. / f64::from(height))
    }

    fn click(&mut self, role: Role, name: &str) -> Turn {
        let place = self.place(role, name);
        self.click_at(Pane::Panel, place)
    }

    /// Presses the row of a workflow at its name, away from its switch.
    fn press_row(&mut self, name: &str) -> Turn {
        let (_, y) = self.place(Role::Switch, name);
        self.click_at(Pane::Panel, (0.3, y))
    }

    fn is_on(&mut self, name: &str) -> bool {
        self.find(Role::Switch, name).unwrap_or_else(|| panic!("no {name}")).toggled() == Some(Toggled::True)
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + TIMEOUT;
        while self.ui.panel.flow.switching() {
            assert!(Instant::now() < deadline, "the switch never ended");
            std::thread::sleep(Duration::from_millis(2));
            self.turn(&[]);
        }
        self.turn(&[]);
    }

    fn running(&self) -> Option<String> {
        self.controller.backend().core().running_workflow().map(|project| project.name)
    }

    /// Starts a workflow or stops all of them as the desktop does, whose windows have a flow of
    /// their own.
    fn on_the_desktop(&mut self, action: ProjectAction) {
        let mut flow = IoFlow::new();
        flow.switch(&self.controller, action);
        let deadline = Instant::now() + TIMEOUT;
        while flow.finish_switch(&self.controller) {
            assert!(Instant::now() < deadline, "the desktop's switch never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A stop on the desktop that nothing confirmed in time.
    fn fail_a_stop(&self) {
        let epoch = self.controller.backend().core().revoke_delivery();
        let stops = self.controller.last_stop();
        stops.began(epoch);
        assert!(stops.ended(epoch, false));
    }

    fn asks(&mut self, question: Key) -> bool {
        self.nodes().iter().any(|node| node.role() == Role::Dialog && node.label() == Some(&question.to_string()))
    }

    fn saved(&self, name: &str) -> Box<Project> {
        Box::new(self.controller.backend().core().saved_projects().into_iter().find(|p| p.name == name).unwrap())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.controller.shutdown();
    }
}

fn drew(turn: &Turn, pane: Pane) -> bool {
    turn.pictures.iter().any(|(drawn, _)| *drawn == pane)
}

#[test]
fn the_launcher_opens_the_panel_closes_it_and_calls_it_back() {
    let mut stage = Stage::new(&[]);
    let first = stage.turn(&[]).pictures;
    let [(Pane::Launcher, picture)] = first.as_slice() else { panic!("it has a picture before it is looked at: {first:?}") };
    let alpha = |x: u32, y: u32| picture.rgba[((y * picture.width + x) * 4 + 3) as usize];
    assert_eq!((alpha(0, 0), alpha(2, picture.height / 2)), (0, 255), "its ends are half circles");
    assert_eq!(stage.press_launcher().panel, Some(true));
    let turn = stage.turn(&[]);
    assert!(drew(&turn, Pane::Panel) && drew(&turn, Pane::Launcher) && stage.ui.launcher.open, "the launcher shows that it is open");
    // Turned away from, it comes back instead of closing unseen.
    stage.view.panel = PanelView::Open { in_sight: false };
    assert_eq!(stage.press_launcher().panel, Some(true));
    assert_eq!(stage.press_launcher().panel, Some(false));
    let turn = stage.turn(&[]);
    assert!(!drew(&turn, Pane::Panel) && drew(&turn, Pane::Launcher) && !stage.ui.launcher.open);
    assert!(stage.ui.panel_canvas.is_none(), "a closed panel takes no memory");
}

// CT-24 (docs/spec/contracts.md): a press on the panel inside VR turns a workflow on.
#[test]
fn a_press_anywhere_on_a_row_starts_the_workflow_and_the_core_agrees() {
    let mut stage = Stage::open(&["字幕だけ", "配信用"]);
    assert_eq!(stage.running(), None);
    assert!(!stage.is_on("配信用"));
    stage.press_row("配信用");
    stage.settle();
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    assert!(stage.is_on("配信用") && !stage.is_on("字幕だけ"));
    assert_eq!(stage.ui.launcher.shown.lead().map(|row| row.name.as_str()), Some("配信用"), "the launcher names it");

    // The switch itself is a part of the row, not a second press.
    stage.click(Role::Switch, "配信用");
    assert!(stage.find(Role::Dialog, &flow_text::STOP_QUESTION.to_string()).is_some());
}

#[test]
fn a_start_that_ended_shows_in_the_same_turn() {
    let mut stage = Stage::open(&["配信用"]);
    let turn = stage.press_row("配信用");
    assert!(stage.ui.panel.shown.busy, "nothing else can be pressed meanwhile");
    assert_eq!(stage.ui.panel.shown.notices, [flow_text::STOPPING]);
    assert!(turn.wait <= SWITCH_EVERY);
    let deadline = Instant::now() + TIMEOUT;
    while stage.ui.panel.flow.switching() {
        assert!(Instant::now() < deadline, "the switch never ended");
        std::thread::sleep(Duration::from_millis(2));
        // No time passes for the pages, so only the end of the start makes them look.
        stage.ui.turn(stage.view, &[], stage.now);
    }
    assert!(stage.is_on("配信用") && !stage.ui.panel.shown.busy);
}

#[test]
fn the_stick_scrolls_a_long_list_by_its_share_of_the_panel() {
    let mut stage = Stage::open(&["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
    let (x, before) = stage.place(Role::Switch, "2");
    let event = |input| PaneEvent { pane: Pane::Panel, input };
    stage.turn(&[event(PaneInput::Move { x, y: 0.5 }), event(PaneInput::Scroll { x, y: 0.5, by: 0.1 })]);
    for _ in 0..4 {
        stage.turn(&[]);
    }
    let (_, after) = stage.place(Role::Switch, "2");
    assert!((before - after - 0.1).abs() < 0.01, "{before} {after}");
}

#[test]
fn a_laser_that_rests_on_a_page_costs_no_picture() {
    let mut stage = Stage::open(&["配信用"]);
    let (_, y) = stage.place(Role::Switch, "配信用");
    let on = |x| PaneEvent { pane: Pane::Panel, input: PaneInput::Move { x, y } };
    stage.turn(&[on(0.3)]);
    for _ in 0..4 {
        stage.turn(&[on(0.3)]);
    }
    assert!(!drew(&stage.turn(&[on(0.301)]), Pane::Panel));
}

#[test]
fn a_look_brings_the_list_up_to_date_and_the_files_are_read_now_and_then() {
    let mut stage = Stage::open(&["字幕だけ"]);
    stage.view = PaneView { launcher: false, panel: PanelView::Open { in_sight: false }, ..stage.view };
    stage.turn(&[]);
    stage.save("配信用");
    stage.view.panel = PanelView::Open { in_sight: true };
    stage.turn(&[]);
    assert!(stage.find(Role::Switch, "配信用").is_some(), "at once");
    stage.save("録画用");
    stage.turn(&[]);
    assert!(stage.find(Role::Switch, "録画用").is_none(), "not on every turn");
    for _ in 0..4 {
        stage.turn(&[]);
    }
    assert!(stage.find(Role::Switch, "録画用").is_some());
    let size = stage.ui.panel_canvas.as_ref().unwrap().size();
    assert_eq!(size, (PANEL_WIDTH, panel_height(4)), "the panel grew with its rows");
}

#[test]
fn the_panel_grows_with_its_rows_until_half_a_row_tells_of_more() {
    // The room a question needs, a heading with four rows and a message, and six rows and a half.
    assert_eq!([1, 3, 4, 9, 50].map(panel_height), [300., 300., 356., 432., 432.]);
}

#[test]
fn a_feature_that_is_on_starts_until_it_runs_and_is_held_only_while_off() {
    let [first, second, third, ..] = Feature::ALL;
    let active = [true, true, false, false, false, false];
    let running = [true, false, false, false, false, false];
    assert_eq!(not_running(active, running, &[first, third]), (vec![second], vec![third]));
}

// CT-24 (docs/spec/contracts.md): the panel inside VR asks before it stops everything.
#[test]
fn turning_a_workflow_off_asks_first_and_then_stops_everything() {
    let mut stage = Stage::open(&["配信用"]);
    stage.press_row("配信用");
    stage.settle();
    stage.press_row("配信用");
    assert_eq!(stage.running().as_deref(), Some("配信用"), "nothing stops before the answer");
    stage.click(Role::Button, &safeguard::BACK.to_string());
    stage.turn(&[]);
    assert!(stage.find(Role::Dialog, &flow_text::STOP_QUESTION.to_string()).is_none());
    assert_eq!(stage.running().as_deref(), Some("配信用"));

    stage.press_row("配信用");
    stage.click(Role::Button, &flow_text::STOP_ALL.to_string());
    stage.settle();
    assert_eq!(stage.running(), None);
    assert!(!stage.is_on("配信用"));
    assert_eq!(stage.ui.launcher.shown.lead(), None);
}

#[test]
fn the_answer_stops_what_was_started_while_it_was_asked_too() {
    let mut stage = Stage::open(&["字幕だけ", "配信用"]);
    stage.press_row("字幕だけ");
    stage.settle();
    stage.press_row("字幕だけ");
    // The desktop puts another one in its place.
    let apply = ProjectAction::Apply(stage.saved("配信用"));
    stage.on_the_desktop(ProjectAction::StopAll);
    stage.on_the_desktop(apply);
    stage.turn(&[]);
    assert!(stage.asks(flow_text::STOP_QUESTION));
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    stage.click(Role::Button, &flow_text::STOP_ALL.to_string());
    stage.settle();
    assert_eq!(stage.running(), None);
}

#[test]
fn another_workflow_that_runs_is_named_before_it_is_stopped() {
    let mut stage = Stage::open(&["字幕だけ", "配信用"]);
    stage.press_row("字幕だけ");
    stage.settle();
    stage.press_row("配信用");
    assert_eq!(stage.running().as_deref(), Some("字幕だけ"));
    let asked = stage.nodes().iter().filter_map(|node| node.value().or(node.label()).map(str::to_owned)).any(|text| text.contains("字幕だけ") && text.contains("配信用"));
    assert!(asked, "both are named");
    stage.click(Role::Button, &flow_text::APPLY_PLAN.to_string());
    assert!(stage.ui.panel.shown.busy, "the answer shows at once");
    stage.settle();
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    assert!(stage.is_on("配信用") && !stage.is_on("字幕だけ"));
}

#[test]
fn what_the_desktop_starts_and_stops_shows_on_the_open_panel() {
    let mut stage = Stage::open(&["配信用"]);
    let apply = ProjectAction::Apply(stage.saved("配信用"));
    stage.on_the_desktop(apply);
    let turn = stage.turn(&[]);
    assert!(drew(&turn, Pane::Panel) && drew(&turn, Pane::Launcher));
    assert!(stage.is_on("配信用"));
    stage.on_the_desktop(ProjectAction::StopAll);
    stage.turn(&[]);
    assert!(!stage.is_on("配信用"));
}

#[test]
fn a_stop_the_desktop_could_not_confirm_is_unsure_here_too() {
    let mut stage = Stage::open(&["配信用"]);
    let failed = [flow_text::STOP_FAILED];
    stage.fail_a_stop();
    stage.turn(&[]);
    let lead = stage.ui.launcher.shown.lead().cloned().expect("the applied one stands for all");
    assert_eq!((lead.id, lead.run.on, lead.run.mark), (0, false, ItemMark::Failed));
    assert_eq!(stage.ui.panel.shown.notices, failed);
    // The desktop tries again, and it is over here as well.
    stage.on_the_desktop(ProjectAction::StopAll);
    stage.turn(&[]);
    assert_eq!(stage.ui.launcher.shown.lead(), None);
    assert!(stage.ui.panel.shown.notices.is_empty());

    stage.fail_a_stop();
    stage.turn(&[]);
    assert_eq!(stage.ui.panel.shown.notices, failed);
    // A start from here settles it, on the desktop as well.
    stage.press_row("配信用");
    stage.settle();
    assert_eq!(stage.controller.last_stop().get(), None);
    assert!(stage.ui.panel.shown.notices.is_empty());

    // Whether it still runs is as unsure when the core has it as running and none of it is seen to.
    stage.fail_a_stop();
    stage.turn(&[]);
    let lead = stage.ui.launcher.shown.lead().cloned().expect("it is on");
    assert_eq!((lead.name.as_str(), lead.run.on, lead.run.mark), ("配信用", true, ItemMark::Failed));
}

#[test]
fn a_refused_start_is_told_until_the_next_press() {
    let mut stage = Stage::open(&["配信用"]);
    // Its file changed after the panel read it.
    let core = stage.controller.backend().core().clone();
    let mut newer = *stage.saved("配信用");
    newer.name = "配信用2".into();
    core.save_project(newer).unwrap();
    stage.ui.files_read_at = Some(stage.now + TIMEOUT);
    stage.press_row("配信用");
    assert_eq!(stage.running(), None);
    assert_eq!(stage.ui.panel.shown.notices, [flow_text::INVALID_PROJECT]);
    stage.settle();
    // It does not hide a stop that nothing confirmed.
    stage.fail_a_stop();
    stage.turn(&[]);
    assert_eq!(stage.ui.panel.shown.notices, [flow_text::INVALID_PROJECT, flow_text::STOP_FAILED]);
    stage.press_row("配信用2");
    stage.settle();
    assert_eq!(stage.running().as_deref(), Some("配信用2"));
    assert!(stage.ui.panel.shown.notices.is_empty());
}

#[test]
fn no_stop_comes_between_a_check_of_the_epoch_and_the_start_that_relies_on_it() {
    let stage = Stage::new(&[]);
    let controller = Arc::clone(&stage.controller);
    let epoch = || controller.backend().core().delivery_epoch();
    let checked = epoch();
    let held = controller.hold_stops();
    std::thread::scope(|scope| {
        let stop = scope.spawn(|| controller.stop_project(None).is_some());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(epoch(), checked, "the stop waits");
        drop(held);
        assert!(stop.join().unwrap(), "and is not lost");
    });
    assert!(epoch() > checked);
}

#[test]
fn a_workflow_this_version_cannot_change_stays_as_it_is() {
    let mut stage = Stage::new(&["配信用"]);
    // A later version saved a node that this one does not know.
    let file = stage.dir.path().join(format!("{}.astarot-graph.json", stage.saved("配信用").id));
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    saved["nodes"][0]["kind"] = "future.node".into();
    std::fs::write(&file, saved.to_string()).unwrap();
    assert!(!stage.saved("配信用").unresolved.is_empty(), "{saved}");
    stage.press_launcher();
    stage.turn(&[]);
    assert!(stage.find(Role::Switch, "配信用").unwrap().is_disabled());
    stage.press_row("配信用");
    stage.settle();
    assert_eq!(stage.running(), None);
}

#[test]
fn the_panel_closes_with_its_question_and_opens_without_it() {
    let mut stage = Stage::open(&["配信用"]);
    stage.press_row("配信用");
    stage.settle();
    stage.press_row("配信用");
    assert_eq!(stage.press_launcher().panel, Some(false));
    stage.turn(&[]);
    assert_eq!(stage.press_launcher().panel, Some(true));
    stage.turn(&[]);
    assert!(stage.find(Role::Dialog, &flow_text::STOP_QUESTION.to_string()).is_none());
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    assert_eq!(stage.click(Role::Button, &common::CLOSE_BUTTON_LABEL.to_string()).panel, Some(false));
}

#[test]
fn a_press_the_laser_carries_off_the_page_is_none() {
    let mut stage = Stage::open(&["配信用"]);
    let (_, y) = stage.place(Role::Switch, "配信用");
    let event = |input| PaneEvent { pane: Pane::Panel, input };
    stage.turn(&[event(PaneInput::Down { x: 0.3, y }), event(PaneInput::Leave), event(PaneInput::Move { x: 0.3, y })]);
    stage.settle();
    assert_eq!(stage.running(), None);
}

#[test]
fn nothing_is_drawn_while_nobody_looks() {
    let mut stage = Stage::new(&["配信用"]);
    stage.turn(&[]);
    let apply = ProjectAction::Apply(stage.saved("配信用"));
    stage.on_the_desktop(apply);
    let turn = stage.turn(&[]);
    assert!(turn.pictures.is_empty());
    assert_eq!(turn.wait, REST);
    stage.view.launcher = true;
    assert!(drew(&stage.turn(&[]), Pane::Launcher), "it is up to date once it is looked at");
    assert!(stage.turn(&[]).pictures.is_empty(), "and drawn once");
}

#[test]
fn the_launcher_catches_up_with_what_changed_while_only_the_panel_was_looked_at() {
    let mut stage = Stage::open(&["配信用"]);
    stage.view.launcher = false;
    let apply = ProjectAction::Apply(stage.saved("配信用"));
    stage.on_the_desktop(apply);
    let turn = stage.turn(&[]);
    assert!(drew(&turn, Pane::Panel) && !drew(&turn, Pane::Launcher));
    stage.view.launcher = true;
    assert!(drew(&stage.turn(&[]), Pane::Launcher));
}

#[test]
fn a_question_nobody_looks_at_costs_nothing_and_is_still_there_after() {
    let mut stage = Stage::open(&["配信用"]);
    stage.press_row("配信用");
    stage.settle();
    stage.press_row("配信用");
    assert!(stage.asks(flow_text::STOP_QUESTION));
    // It would be drawn anew now and then to say what stops.
    assert!(stage.ui.panel_canvas.as_ref().unwrap().wake().is_some());
    stage.view = PaneView { launcher: false, panel: PanelView::Open { in_sight: false }, ..stage.view };
    for _ in 0..5 {
        let turn = stage.turn(&[]);
        assert_eq!((turn.wait, turn.pictures.len()), (REST, 0));
    }
    stage.view.launcher = true;
    for _ in 0..5 {
        assert_eq!(stage.turn(&[]).wait, LOOK_EVERY, "the launcher alone");
    }
    stage.view.panel = PanelView::Open { in_sight: true };
    stage.turn(&[]);
    assert!(stage.asks(flow_text::STOP_QUESTION));
}

#[test]
fn a_question_stays_when_the_panel_changes_its_colors_or_its_size() {
    let back = safeguard::BACK;
    for (row, question, answer, runs) in [("字幕だけ", flow_text::STOP_QUESTION, back, "字幕だけ"), ("配信用", flow_text::APPLY_PLAN, flow_text::APPLY_PLAN, "配信用")] {
        let mut stage = Stage::open(&["字幕だけ", "配信用"]);
        let paint = |stage: &mut Stage, preset: &str| {
            let theme = serde_json::json!({ "preset": preset, "custom": { "base": "#261633", "accent": "#a47af5" } });
            stage.controller.backend().core().config().set("THEME", theme).unwrap();
            let before = stage.ui.panel.theme;
            stage.turn(&[]);
            assert!(stage.ui.panel.theme != before, "{preset}");
        };
        stage.press_row("字幕だけ");
        stage.settle();
        stage.press_row(row);
        assert!(stage.asks(question));
        paint(&mut stage, "midnight");
        assert!(stage.asks(question), "{row}: other colors");
        let size = stage.ui.panel_canvas.as_ref().unwrap().size();
        for more in ["1", "2", "3"] {
            stage.save(more);
        }
        for _ in 0..8 {
            stage.turn(&[]);
        }
        assert_ne!(stage.ui.panel_canvas.as_ref().unwrap().size(), size);
        assert!(stage.asks(question), "{row}: more rows");
        stage.click(Role::Button, &answer.to_string());
        stage.settle();
        assert_eq!(stage.running().as_deref(), Some(runs));
        paint(&mut stage, "dark_plum");
        assert!(!stage.asks(question), "{row}: once answered it does not come back");
    }
}
