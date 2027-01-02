//! The pages over a real core, without SteamVR: each step is a turn with what a controller did.
use super::*;
use crate::node_graph::LiveAudienceSummary;
use astarot_core::config::{Environment, Platform, secrets::MemoryStore};
use astarot_core::controller::messages::plan::free_graph::{FreeGraph, WorkflowTemplate};
use astarot_i18n::keys::common;
use cpui::accesskit::{Node, Role, Toggled};
use crate::node_graph::run_line::PartState;
use crate::realtime::CaptureHold;
use io::IoState;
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
        // The link hears of it a moment later, and the switches forget what they know when it does.
        let deadline = Instant::now() + TIMEOUT;
        while !controller.link().is_ready() {
            assert!(Instant::now() < deadline, "the link never heard that the core is ready");
            std::thread::sleep(Duration::from_millis(2));
        }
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
        if let Some(hidden) = turn.captions_hidden {
            self.view.captions_hidden = hidden;
        }
        turn
    }

    /// Points at a place of a page, pulls the trigger and lets it go.
    fn click_at(&mut self, pane: Pane, (x, y): (f64, f64)) -> Turn {
        let event = |input| PaneEvent { pane, input };
        self.turn(&[event(PaneInput::Move { x, y }), event(PaneInput::Down { x, y }), event(PaneInput::Up { x, y })])
    }

    /// Presses a button of the launcher.
    fn press(&mut self, name: impl ToString) -> Turn {
        self.view.launcher = true;
        self.turn(&[]);
        let place = self.on_launcher(&name.to_string());
        self.click_at(Pane::Launcher, place)
    }

    fn press_launcher(&mut self) -> Turn {
        self.press(words::WORKFLOWS)
    }

    /// Presses a button of the launcher, waiting `gap` since the previous turn.
    fn press_after(&mut self, name: impl ToString, gap: Duration) -> Turn {
        self.view.launcher = true;
        let place = self.on_launcher(&name.to_string());
        self.now += gap;
        let event = |input| PaneEvent { pane: Pane::Launcher, input };
        let turn = self.ui.turn(self.view, &[event(PaneInput::Move { x: place.0, y: place.1 }), event(PaneInput::Down { x: place.0, y: place.1 }), event(PaneInput::Up { x: place.0, y: place.1 })], self.now);
        match turn.panel {
            Some(true) => self.view.panel = PanelView::Open { in_sight: true },
            Some(false) => self.view.panel = PanelView::Closed,
            None => {}
        }
        if let Some(hidden) = turn.captions_hidden {
            self.view.captions_hidden = hidden;
        }
        turn
    }

    fn launcher_has(&mut self, name: &str) -> bool {
        let nodes = self.ui.launcher_canvas.as_mut().expect("drawn").context().accessibility().nodes;
        nodes.into_iter().any(|(_, node)| node.role() == Role::Button && node.label() == Some(name))
    }

    /// The middle of a button of the launcher as a share of it.
    fn on_launcher(&mut self, name: &str) -> (f64, f64) {
        let nodes = self.ui.launcher_canvas.as_mut().expect("drawn").context().accessibility().nodes;
        let found = nodes.into_iter().map(|(_, node)| node).find(|node| node.role() == Role::Button && node.label() == Some(name));
        middle(&found.unwrap_or_else(|| panic!("no {name}")), launcher::SIZE)
    }

    fn io(&self, io: Io) -> &IoView {
        self.ui.launcher.shown.ios.iter().find(|view| view.io == io).expect("each has a place")
    }

    /// Says whether the captions are on, one line first.
    fn captions(&self, small: bool, large: bool) {
        let config = self.controller.config();
        config.write(keys::OVERLAY_SMALL_LOG, small).unwrap();
        config.write(keys::OVERLAY_LARGE_LOG, large).unwrap();
    }

    /// Goes on until `ok`.
    fn until(&mut self, what: &str, ok: impl Fn(&mut Self) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !ok(self) {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.ui.launcher.shown);
            std::thread::sleep(Duration::from_millis(2));
            self.turn(&[]);
        }
    }

    /// The core said what each input needs. Before that a press waits.
    fn know_the_inputs(&mut self) {
        self.view.launcher = true;
        self.until("the core answers", |stage| stage.ui.switches.is_known());
        self.turn(&[]);
    }

    /// The page the panel shows, or nothing while it is closed.
    fn page(&self) -> Option<Page> {
        self.ui.panel_canvas.as_ref().map(|_| self.ui.panel.shown.content.page())
    }

    fn notices(&self) -> Vec<NoticeRow> {
        self.ui.notices.rows()
    }

    fn open(names: &[&str]) -> Self {
        let mut stage = Self::new(names);
        stage.press_launcher();
        stage.turn(&[]);
        stage
    }

    /// Saves the captions template as another window does.
    fn save(&self, name: &str) {
        self.save_graph(name, WorkflowTemplate::CaptionOnly.build_graph("1"));
    }

    /// Saves a workflow with all of its nodes on.
    fn save_on(&self, name: &str, template: WorkflowTemplate) {
        let mut graph = template.build_graph("1");
        for node in &mut graph.nodes {
            node.settings.insert("enabled".into(), true.into());
        }
        self.save_graph(name, graph);
    }

    fn save_graph(&self, name: &str, graph: FreeGraph) {
        let core = self.controller.backend().core();
        let mut project = core.default_project().duplicate(name.into());
        project.graph = graph;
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

    /// Whether the panel says `words` somewhere.
    fn reads(&mut self, words: &str) -> bool {
        self.nodes().iter().any(|node| node.label() == Some(words) || node.value() == Some(words))
    }

    /// The middle of a control as a share of the panel.
    fn place(&mut self, role: Role, name: &str) -> (f64, f64) {
        let found = self.find(role, name).unwrap_or_else(|| panic!("no {name}"));
        middle(&found, self.ui.panel_canvas.as_ref().unwrap().size())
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

fn middle(node: &Node, (width, height): (f32, f32)) -> (f64, f64) {
    let at = node.bounds().unwrap();
    ((at.x0 + at.x1) / 2. / f64::from(width), (at.y0 + at.y1) / 2. / f64::from(height))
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
    assert_eq!((alpha(picture.width / 2, 8), alpha(8, picture.height / 2 + 40)), (0, 255), "nothing is over its card until the laser is on a button");
    assert_eq!(stage.press_launcher().panel, Some(true));
    let turn = stage.turn(&[]);
    assert!(drew(&turn, Pane::Panel) && drew(&turn, Pane::Launcher) && stage.ui.launcher.open == Some(Page::Workflows), "the launcher shows that it is open");
    // Turned away from, it comes back instead of closing unseen.
    stage.view.panel = PanelView::Open { in_sight: false };
    assert_eq!(stage.press_launcher().panel, Some(true));
    assert_eq!(stage.press_launcher().panel, Some(false));
    let turn = stage.turn(&[]);
    assert!(!drew(&turn, Pane::Panel) && drew(&turn, Pane::Launcher) && stage.ui.launcher.open.is_none());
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

    // The switch itself is a part of the row, not a second press: turning a running workflow off
    // arms the inline 5-second confirmation in place instead of opening a dialog.
    stage.click(Role::Switch, "配信用");
    assert!(stage.find(Role::Button, &flow_text::CONFIRM_STOP_ALL.to_string()).is_some());
    assert!(stage.find(Role::Dialog, &flow_text::STOP_QUESTION.to_string()).is_none());
}

#[test]
fn the_default_workflow_that_was_just_turned_on_is_no_other_version() {
    let mut stage = Stage::open(&[]);
    let name = words::DEFAULT_NAME.to_string();
    stage.press_row(&name);
    stage.settle();
    assert!(stage.is_on(&name));
    let said = stage.find(Role::Switch, &name).unwrap().description().unwrap_or_default().to_owned();
    assert!(!said.is_empty() && !said.contains(&words::DIFFERENT.to_string()), "{said}");
}

#[test]
fn a_row_shows_what_its_workflow_uses_only_while_it_is_on() {
    let mut stage = Stage::new(&["配信用"]);
    let mut project = *stage.saved("配信用");
    let kept = ["core.mic", "core.asr", "core.caption"];
    for node in &mut project.graph.nodes {
        node.settings.insert("enabled".into(), kept.contains(&node.kind.as_str()).into());
    }
    stage.controller.backend().core().save_project(project).unwrap();
    stage.press_launcher();
    stage.turn(&[]);
    // The colors under the name of a row, where the middle of its switch is `y` down the panel.
    let under = |stage: &mut Stage, name: &str| -> std::collections::BTreeSet<[u8; 3]> {
        let (_, y) = stage.place(Role::Switch, name);
        let picture = stage.ui.panel_canvas.as_mut().unwrap().again();
        let high = picture.height as f64 / f64::from(stage.ui.panel_canvas.as_ref().unwrap().size().1);
        let pixel = |x: u32, y: u32| std::array::from_fn(|at| picture.rgba[((y * picture.width + x) * 4) as usize + at]);
        let middle = y * f64::from(picture.height);
        // Under the letters of a name in the middle of its row.
        let lines = (middle + 11. * high) as u32..(middle + 20. * high) as u32;
        let (left, right) = ((60. * high) as u32, (200. * high) as u32);
        let ground = pixel(left, (middle + 22. * high) as u32);
        lines.flat_map(|y| (left..right).map(move |x| (x, y))).map(|(x, y)| pixel(x, y)).filter(|color| *color != ground).collect()
    };
    let said = |stage: &mut Stage| stage.find(Role::Switch, "配信用").unwrap().description().unwrap_or_default().to_owned();
    assert!(under(&mut stage, "配信用").is_empty());
    stage.press_row("配信用");
    stage.settle();
    // Nothing of it runs without a model, so its icons are gray.
    let idle = under(&mut stage, "配信用");
    let gray = |color: &[u8; 3]| color.iter().max().unwrap() - color.iter().min().unwrap() < 24;
    assert!(!idle.is_empty() && idle.iter().all(gray), "{idle:?}");
    let names = [Io::Mic, Io::Captions].map(Io::name).join("、");
    assert_eq!(said(&mut stage).lines().last(), Some(format!("止まっている: {names}").as_str()));
    assert!(under(&mut stage, "既定のワークフロー").is_empty(), "the other is off");
    // The microphone runs.
    let mut shown = (*stage.ui.panel.shown).clone();
    let row = shown.rows.iter_mut().find(|row| row.name == "配信用").unwrap();
    row.run.line.parts[0].state = PartState::Live;
    stage.ui.panel.shown = Arc::new(shown);
    stage.ui.panel_canvas.as_mut().unwrap().draw(&mut stage.ui.panel, stage.now);
    let live = under(&mut stage, "配信用");
    assert!(live.iter().any(|color| !gray(color)), "{live:?}");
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
    assert_eq!(size, (PANEL_WIDTH, panel_height(Page::Workflows, 4)), "the panel grew with its rows");
}

#[test]
fn the_panel_grows_with_its_rows_until_half_a_row_tells_of_more() {
    // The room a question needs, a heading with four rows and a message, and six rows and a half.
    assert_eq!([1, 3, 4, 9, 50].map(|rows| panel_height(Page::Workflows, rows)), [300., 300., 356., 432., 432.]);
    assert_eq!(panel_height(Page::Log, 1), 432., "what scrolls has the most room");
}

// CT-24 (docs/spec/contracts.md): turning a running workflow off in VR arms an inline 5-second
// confirmation with a 0.4-second double-click guard instead of opening a modal dialog.
#[test]
fn turning_a_workflow_off_asks_first_and_then_stops_everything() {
    let mut stage = Stage::open(&["配信用"]);
    let confirm = flow_text::CONFIRM_STOP_ALL.to_string();
    stage.press_row("配信用");
    stage.settle();
    stage.press_row("配信用");
    assert_eq!(stage.running().as_deref(), Some("配信用"), "nothing stops before the second press");
    assert!(stage.find(Role::Button, &confirm).is_some());
    assert!(stage.find(Role::Dialog, &flow_text::STOP_QUESTION.to_string()).is_none());

    // Double-click guard: a second press within 0.4s is ignored and leaves the row armed.
    stage.click(Role::Button, &confirm);
    assert_eq!(stage.running().as_deref(), Some("配信用"), "blocked by 0.4s guard");
    assert!(stage.find(Role::Button, &confirm).is_some());

    // Waiting out the 5-second window reverts the row back to its switch without stopping.
    stage.now += Duration::from_secs(5);
    stage.turn(&[]);
    assert!(stage.find(Role::Button, &confirm).is_none());
    assert!(stage.is_on("配信用"));
    assert_eq!(stage.running().as_deref(), Some("配信用"));

    // Arm again, pass the 0.4s guard, and confirm.
    stage.press_row("配信用");
    assert!(stage.find(Role::Button, &confirm).is_some());
    stage.now += Duration::from_millis(200);
    stage.click(Role::Button, &confirm);
    stage.settle();
    assert_eq!(stage.running(), None);
    assert!(!stage.is_on("配信用"));
    assert_eq!(stage.ui.launcher.shown.lead(), None);
}

#[test]
fn the_answer_stops_what_was_started_while_it_was_asked_too() {
    let mut stage = Stage::open(&["字幕だけ", "配信用"]);
    let confirm = flow_text::CONFIRM_STOP_ALL.to_string();
    stage.press_row("字幕だけ");
    stage.settle();
    stage.press_row("字幕だけ");
    // The desktop puts another one in its place.
    let apply = ProjectAction::Apply(stage.saved("配信用"));
    stage.on_the_desktop(ProjectAction::StopAll);
    stage.on_the_desktop(apply);
    stage.turn(&[]);
    stage.turn(&[]);
    assert!(stage.find(Role::Button, &confirm).is_some());
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    stage.click(Role::Button, &confirm);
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
    assert!(stage.find(Role::Button, &flow_text::CONFIRM_STOP_ALL.to_string()).is_some());
    assert_eq!(stage.press_launcher().panel, Some(false));
    stage.turn(&[]);
    assert_eq!(stage.press_launcher().panel, Some(true));
    stage.turn(&[]);
    assert!(stage.find(Role::Button, &flow_text::CONFIRM_STOP_ALL.to_string()).is_none());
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
    // What the core still answers may change it once more.
    stage.know_the_inputs();
    stage.until("it is drawn once", |stage| stage.turn(&[]).pictures.is_empty());
    for _ in 0..4 {
        assert!(stage.turn(&[]).pictures.is_empty(), "and drawn once");
    }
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
    let confirm = flow_text::CONFIRM_STOP_ALL.to_string();
    stage.press_row("配信用");
    stage.settle();
    stage.press_row("配信用");
    assert!(stage.find(Role::Button, &confirm).is_some());
    // While looked at, the shrinking bar schedules repaints.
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
    // 3.3s have passed (< 5s window), so looking back still shows the armed confirmation.
    stage.view.panel = PanelView::Open { in_sight: true };
    stage.turn(&[]);
    assert!(stage.find(Role::Button, &confirm).is_some());
    // Once 5s pass, it disarms cleanly.
    stage.now += Duration::from_secs(2);
    stage.turn(&[]);
    assert!(stage.find(Role::Button, &confirm).is_none());
}

#[test]
fn a_question_stays_when_the_panel_changes_its_colors_or_its_size() {
    let mut stage = Stage::open(&["字幕だけ", "配信用"]);
    let confirm = flow_text::CONFIRM_STOP_ALL.to_string();
    let paint = |stage: &mut Stage, preset: &str| {
        let theme = serde_json::json!({ "preset": preset, "custom": { "base": "#261633", "accent": "#a47af5" } });
        stage.controller.backend().core().config().set("THEME", theme).unwrap();
        let before = stage.ui.panel.theme;
        stage.turn(&[]);
        assert!(stage.ui.panel.theme != before, "{preset}");
    };
    // Inline Stop all confirmation survives theme and panel-size changes within its 5s window.
    stage.press_row("字幕だけ");
    stage.settle();
    stage.press_row("字幕だけ");
    assert!(stage.find(Role::Button, &confirm).is_some());
    paint(&mut stage, "nocturnal");
    assert!(stage.find(Role::Button, &confirm).is_some(), "inline stop: other colors");
    let size = stage.ui.panel_canvas.as_ref().unwrap().size();
    for more in ["1", "2", "3"] {
        stage.save(more);
    }
    for _ in 0..8 {
        stage.turn(&[]);
    }
    assert_ne!(stage.ui.panel_canvas.as_ref().unwrap().size(), size);
    assert!(stage.find(Role::Button, &confirm).is_some(), "inline stop: more rows");
    stage.click(Role::Button, &confirm);
    stage.settle();
    assert_eq!(stage.running(), None);
    paint(&mut stage, "dark_plum");
    assert!(stage.find(Role::Button, &confirm).is_none(), "once confirmed it does not come back");
    drop(stage);

    // Workflow-switch dialog (APPLY_PLAN) also survives theme and panel-size changes.
    let mut stage = Stage::open(&["字幕だけ", "配信用"]);
    stage.press_row("字幕だけ");
    stage.settle();
    stage.press_row("配信用");
    assert!(stage.asks(flow_text::APPLY_PLAN));
    paint(&mut stage, "nocturnal");
    assert!(stage.asks(flow_text::APPLY_PLAN), "switch: other colors");
    let size = stage.ui.panel_canvas.as_ref().unwrap().size();
    for more in ["1", "2", "3"] {
        stage.save(more);
    }
    for _ in 0..8 {
        stage.turn(&[]);
    }
    assert_ne!(stage.ui.panel_canvas.as_ref().unwrap().size(), size);
    assert!(stage.asks(flow_text::APPLY_PLAN), "switch: more rows");
    stage.click(Role::Button, &flow_text::APPLY_PLAN.to_string());
    stage.settle();
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    paint(&mut stage, "dark_plum");
    assert!(!stage.asks(flow_text::APPLY_PLAN), "once answered it does not come back");
}

#[test]
fn a_page_takes_the_place_of_the_last_one_and_its_own_button_closes_the_panel() {
    let mut stage = Stage::new(&[]);
    assert_eq!(stage.press(Page::Log.name()).panel, Some(true));
    stage.turn(&[]);
    assert_eq!((stage.page(), stage.ui.launcher.open), (Some(Page::Log), Some(Page::Log)));
    for page in [Page::Resources, Page::Settings, Page::Notices, Page::Workflows] {
        assert_eq!(stage.press(page.name()).panel, None, "{page:?}: the panel stays where it hangs");
        assert_eq!((stage.page(), stage.ui.launcher.open), (Some(page), Some(page)));
        assert!(stage.nodes().iter().any(|node| node.role() == Role::Heading && node.label() == Some(&page.name().to_string())), "{page:?} says what it is");
    }
    assert_eq!(stage.press(Page::Workflows.name()).panel, Some(false));
    stage.turn(&[]);
    assert_eq!(stage.page(), None);
    // It opens with the page that was asked for, not with the last one.
    stage.press(Page::Settings.name());
    stage.turn(&[]);
    assert_eq!(stage.page(), Some(Page::Settings));
    // The user turned away from it: another page comes before the eyes as well.
    stage.view.panel = PanelView::Open { in_sight: false };
    assert_eq!(stage.press(Page::Log.name()).panel, Some(true));
}

// CT-24 (docs/spec/contracts.md): the launcher's Stop all arms an inline 5-second confirmation
// right on the wrist button with a 0.4-second double-click guard, without opening the panel.
#[test]
fn stop_all_arms_inline_on_the_launcher_without_opening_the_panel() {
    let mut stage = Stage::open(&["配信用"]);
    let stop = flow_text::STOP_ALL.to_string();
    let confirm = flow_text::CONFIRM_STOP_ALL.to_string();
    stage.press_row("配信用");
    stage.settle();
    // Close the panel so only the wrist launcher is visible.
    stage.press_launcher();
    stage.turn(&[]);
    assert_eq!(stage.page(), None);

    // First press arms inline on the launcher without opening the panel or stopping anything.
    let armed_turn = stage.press(flow_text::STOP_ALL);
    assert_eq!(armed_turn.panel, None, "inline confirmation stays on the wrist launcher");
    assert_eq!(stage.page(), None);
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    assert!(stage.launcher_has(&confirm));
    assert!(!stage.launcher_has(&stop));
    let initial_remaining = stage.ui.launcher.armed_stop.as_ref().expect("armed").remaining;
    assert!((initial_remaining - 1.0).abs() < 0.01);

    // Double-click guard: pressing again within 0.4s is ignored and keeps the button armed.
    stage.press_after(flow_text::CONFIRM_STOP_ALL, Duration::from_millis(200));
    assert_eq!(stage.running().as_deref(), Some("配信用"), "blocked by 0.4s guard");
    assert!(stage.launcher_has(&confirm));
    let mid_remaining = stage.ui.launcher.armed_stop.as_ref().expect("still armed").remaining;
    assert!(mid_remaining < initial_remaining, "countdown bar shrinks over time");

    // Waiting out the 5-second window reverts the button to Stop all without stopping.
    stage.now += Duration::from_secs(5);
    stage.turn(&[]);
    assert!(stage.launcher_has(&stop));
    assert!(!stage.launcher_has(&confirm));
    assert_eq!(stage.running().as_deref(), Some("配信用"));

    // Arm again, pass the 0.4s guard, and press to confirm Stop all.
    assert_eq!(stage.press(flow_text::STOP_ALL).panel, None);
    assert!(stage.launcher_has(&confirm));
    assert_eq!(stage.press_after(flow_text::CONFIRM_STOP_ALL, Duration::from_millis(500)).panel, None);
    stage.settle();
    assert_eq!(stage.running(), None);
    assert!(stage.launcher_has(&stop));
    assert_eq!(stage.page(), None);
}

#[test]
fn pressing_a_page_while_stop_all_is_armed_disarms_it_and_opens_the_page() {
    let mut stage = Stage::new(&[]);
    let stop = flow_text::STOP_ALL.to_string();
    let confirm = flow_text::CONFIRM_STOP_ALL.to_string();
    assert_eq!(stage.press(flow_text::STOP_ALL).panel, None);
    assert!(stage.launcher_has(&confirm));

    assert_eq!(stage.press(Page::Log.name()).panel, Some(true));
    stage.turn(&[]);
    assert_eq!(stage.page(), Some(Page::Log));
    assert!(stage.launcher_has(&stop), "switching to a page disarms Stop all");
    assert!(!stage.launcher_has(&confirm));

    // Arming Stop all while a page is open keeps that page open.
    assert_eq!(stage.press(flow_text::STOP_ALL).panel, None);
    assert!(stage.launcher_has(&confirm));
    assert_eq!(stage.page(), Some(Page::Log));
}

#[test]
fn armed_stop_name_plate_keeps_file_notice_and_confirm_hint_separate() {
    let mut stage = Stage::new(&[]);
    stage.turn(&[]);
    let long_list = "止まるもの：文字起こし、翻訳、読み上げ、声質変換、対話AI、ダウンロード、サーバー、ファイルへの保存";
    let file_notice = astarot_i18n::keys::io_flow::STOP_FILES_END.to_string();
    let again_hint = astarot_i18n::keys::vr_pages::STOP_AGAIN_HINT.to_string();
    stage.ui.launcher.armed_stop = Some(ArmedStopView {
        remaining: 0.8,
        confirmable: true,
        next_repaint: Duration::from_millis(50),
        targets: long_list.to_owned(),
        file_notice: Some(file_notice.clone()),
        hint: again_hint.clone(),
        detail: format!("{long_list}\n{file_notice}\n{again_hint}"),
    });
    stage.ui.launcher_canvas.as_mut().expect("drawn").draw(&mut stage.ui.launcher, stage.now);
    let nodes: Vec<(String, cpui::accesskit::Rect)> = stage
        .ui
        .launcher_canvas
        .as_mut()
        .expect("drawn")
        .context()
        .accessibility()
        .nodes
        .into_iter()
        .filter_map(|(_, n)| {
            (n.role() == Role::Label)
                .then(|| Some((n.value().or(n.label())?.to_owned(), n.bounds()?)))
                .flatten()
        })
        .collect();
    for expected in [long_list, file_notice.as_str(), again_hint.as_str()] {
        let (_, bounds) = nodes
            .iter()
            .find(|(text, _)| text == expected)
            .unwrap_or_else(|| panic!("missing {expected:?} in {nodes:?}"));
        assert!(
            bounds.x0 >= 0.0 && bounds.x1 <= f64::from(launcher::SIZE.0) && bounds.y0 >= 0.0,
            "{expected:?} clipped out of launcher bounds: {bounds:?}"
        );
    }
}

#[test]
fn an_input_that_misses_something_says_what_on_the_page_of_the_notifications() {
    let mut stage = Stage::new(&[]);
    stage.know_the_inputs();
    let mic = stage.io(Io::Mic).clone();
    assert_eq!(mic.state, IoState::Blocked, "{mic:?}");
    assert_eq!(stage.press(Io::Mic.name()).panel, Some(true));
    assert!(stage.ui.notices.unread, "nobody saw it yet");
    stage.turn(&[]);
    assert_eq!(stage.page(), Some(Page::Notices));
    let [notice] = stage.notices().try_into().expect("one");
    assert!(notice.says(&mic.words), "{notice:?} {mic:?}");
    stage.turn(&[]);
    assert!(!stage.ui.panel.shown.unread, "looked at, it is read");
    assert!(!stage.controller.snapshot().mic_request_pending);
    // Said once however often it is pressed, and not again to someone who looks at it.
    stage.press(Io::Mic.name());
    stage.press(Io::Mic.name());
    assert_eq!((stage.notices().len(), stage.page()), (1, Some(Page::Notices)));
}

/// A stage where nothing is missing to turn the microphone on. What it is set to listen to is on no
/// PC, so that no test records anything.
fn ready_to_listen() -> Stage {
    let mut stage = Stage::new(&[]);
    let config = stage.controller.config().clone();
    config.update("REALTIME_ASR_SETTINGS", |saved| {
        let mut next = saved.clone();
        (next["server"], next["base_url"], next["model"]) = ("external".into(), "http://127.0.0.1:9".into(), "a-model".into());
        let nowhere = serde_json::json!({ "cookie": "1", "serial": "1", "name": "on-no-pc", "media_class": "Audio/Source" });
        (next["mic"]["endpoint"], next["mic"]["follow_default"], next["mic"]["follow_devices"]) = (nowhere, false.into(), false.into());
        next
    });
    config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("SpeechCpp".to_owned())).unwrap();
    let realtime = config.read(keys::REALTIME_ASR_SETTINGS);
    assert!(realtime.mic.endpoint.is_some() && !realtime.mic.follow_devices, "{realtime:?}");
    stage.know_the_inputs();
    stage.until("nothing is missing", |stage| stage.io(Io::Mic).state == IoState::Off);
    stage
}

#[test]
fn a_press_on_an_input_turns_it_on_through_the_core() {
    let mut stage = ready_to_listen();
    assert!(!stage.controller.snapshot().mic_request_pending);
    let turn = stage.press(Io::Mic.name());
    assert_eq!((turn.panel, stage.notices()), (None, Vec::new()), "nothing is in the way");
    let snap = stage.controller.snapshot();
    assert!(snap.mic_active || snap.mic_request_pending || snap.last_error.is_some(), "the core was asked: {snap:?}");
}

/// The inputs of a workflow that was just turned on wait to be started.
fn just_turned_on(stage: &mut Stage) {
    let epoch = stage.controller.backend().core().delivery_epoch();
    stage.ui.starts = Some(InputStarts { epoch, inputs: vec![Feature::MicInput, Feature::Listening] });
}

#[test]
fn a_workflow_turned_on_here_starts_its_microphone() {
    let mut stage = ready_to_listen();
    stage.save_on("配信用", WorkflowTemplate::CaptionOnly);
    stage.press_launcher();
    stage.turn(&[]);
    stage.press_row("配信用");
    stage.settle();
    assert_eq!(stage.running().as_deref(), Some("配信用"));
    stage.until("it started its inputs", |stage| stage.ui.starts.is_none());
    let snap = stage.controller.snapshot();
    assert!(snap.mic_active || snap.mic_request_pending || snap.last_error.is_some(), "the core was asked: {snap:?}");
    assert_eq!(stage.page(), Some(Page::Workflows));
}

#[test]
fn what_an_input_of_a_workflow_misses_is_told_once_and_the_page_stays() {
    let mut stage = Stage::open(&[]);
    just_turned_on(&mut stage);
    stage.until("the core answers", |stage| stage.ui.starts.is_none());
    let [notice] = stage.notices().try_into().expect("both miss the same");
    assert!(notice.says(&stage.io(Io::Mic).words), "{notice:?}");
    assert!(stage.ui.notices.unread, "the button of the notifications has its dot");
    assert_eq!(stage.page(), Some(Page::Workflows));
    assert!(!stage.controller.snapshot().mic_request_pending);
}

#[test]
fn a_stop_before_the_core_answered_starts_no_input() {
    let mut stage = Stage::open(&[]);
    just_turned_on(&mut stage);
    stage.controller.backend().core().revoke_delivery();
    stage.know_the_inputs();
    assert_eq!((&stage.ui.starts, stage.notices()), (&None, vec![]));
}

#[test]
fn what_holds_the_inputs_on_the_desktop_holds_them_here() {
    use astarot_i18n::keys::cpui::{LOG_FOLDER_CAPTURE_PENDING, settings::translation::APPLYING};
    let none = CaptureHold::default();
    for (hold, words) in [(CaptureHold { log_folder: true, ..none }, LOG_FOLDER_CAPTURE_PENDING), (CaptureHold { mic_model: true, ..none }, APPLYING)] {
        let mut stage = ready_to_listen();
        stage.controller.hold_capture(hold);
        assert_eq!(stage.press(Io::Mic.name()).panel, Some(true));
        assert!(stage.notices()[0].says(&words.to_string()), "{hold:?}");
        let snap = stage.controller.snapshot();
        assert!(!snap.mic_active && !snap.mic_request_pending && snap.last_error.is_none(), "{hold:?}");
    }
}

#[test]
fn the_settings_say_what_holds_the_inputs() {
    let stage = Stage::new(&[]);
    let mut settings = crate::settings::SettingsApp::new(stage.controller.config().clone(), astarot_platform::Platform::noop("test", false), FontConfig::default())
        .with_realtime(Arc::clone(&stage.controller));
    stage.controller.hold_capture(CaptureHold { log_folder: true, mic_model: true });
    settings.sync_voice();
    assert_eq!(stage.controller.capture_hold(), CaptureHold::default(), "nothing is being changed");
}

#[test]
fn a_press_that_waited_is_made_unless_everything_was_stopped_since() {
    let mut stage = Stage::new(&[]);
    stage.turn(&[]);
    let press_early = |stage: &mut Stage| {
        // The core may answer in between, so it is asked until the press is the first.
        for _ in 0..1000 {
            stage.ui.switches = FeatureSwitches::new();
            stage.ui.notices = NoticeList::default();
            stage.ui.press_switch(Feature::MicInput, stage.now, &mut Turn::default());
            if stage.ui.switches.is_queued(Feature::MicInput) {
                return;
            }
        }
        panic!("the core always answered first");
    };
    press_early(&mut stage);
    assert!(stage.turn(&[]).wait <= SWITCH_EVERY || !stage.notices().is_empty());
    stage.until("it is made", |stage| !stage.notices().is_empty());

    press_early(&mut stage);
    stage.controller.backend().core().revoke_delivery();
    stage.turn(&[]);
    assert!(!stage.ui.switches.is_queued(Feature::MicInput));
    stage.know_the_inputs();
    assert_eq!(stage.notices(), []);
}

/// Runs `turn` while a stop from another thread is under way, which began before it.
fn during_a_stop(controller: &RealtimeController, turn: impl FnOnce()) {
    let (began, begins) = std::sync::mpsc::channel();
    let ended = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _stop = controller.hold_stops();
            began.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            controller.backend().core().revoke_delivery();
            ended.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        begins.recv().unwrap();
        turn();
        assert!(ended.load(std::sync::atomic::Ordering::SeqCst), "it waits for the stop");
    });
}

#[test]
fn a_press_that_waited_is_not_made_after_a_stop_that_was_under_way() {
    let mut stage = Stage::new(&[]);
    stage.turn(&[]);
    let controller = Arc::clone(&stage.controller);
    // The core may answer in between, so it is asked until the press is one that waits.
    for _ in 0..1000 {
        stage.ui.switches = FeatureSwitches::new();
        stage.ui.press_switch(Feature::MicInput, stage.now, &mut Turn::default());
        if stage.ui.switches.is_queued(Feature::MicInput) {
            break;
        }
    }
    stage.ui.notices = NoticeList::default();
    assert!(stage.ui.switches.is_queued(Feature::MicInput));
    during_a_stop(&controller, || drop(stage.turn(&[])));
    assert_eq!((stage.ui.switches.is_queued(Feature::MicInput), stage.notices()), (false, Vec::new()));

    // The desktop's own presses that waited, when the stop is one from here.
    let mut settings = crate::settings::SettingsApp::new(controller.config().clone(), astarot_platform::Platform::noop("test", false), FontConfig::default())
        .with_realtime(Arc::clone(&controller));
    during_a_stop(&controller, || { let _ = settings.sync_voice(); });
}

#[test]
fn the_captions_go_out_of_sight_and_come_back_with_their_button() {
    let mut stage = Stage::new(&[]);
    stage.captions(true, false);
    let captions = Io::Captions.name();
    assert_eq!(stage.press(&captions).captions_hidden, Some(true));
    assert_eq!((stage.io(Io::Captions).state, stage.io(Io::Captions).words.as_str()), (IoState::Off, "一時的に隠しています"));
    assert_eq!(stage.press(&captions).captions_hidden, Some(false));
    assert_eq!((stage.io(Io::Captions).state, stage.io(Io::Captions).words.as_str()), (IoState::On, "表示中"));
    assert_eq!(stage.page(), None);
    // The overlay did not: a hand held one of them.
    stage.view.launcher = true;
    let place = stage.on_launcher(&captions);
    let event = |input| PaneEvent { pane: Pane::Launcher, input };
    let (x, y) = place;
    stage.ui.turn(stage.view, &[event(PaneInput::Down { x, y }), event(PaneInput::Up { x, y })], stage.now);
    stage.turn(&[]);
    assert_eq!(stage.io(Io::Captions).state, IoState::On);

    // With both off there is nothing to hide, and the settings turn them on.
    stage.captions(false, false);
    let turn = stage.press(&captions);
    assert_eq!((turn.captions_hidden, turn.panel), (None, Some(true)));
    stage.turn(&[]);
    assert_eq!((stage.page(), stage.io(Io::Captions).words.as_str()), (Some(Page::Settings), "字幕の表示はオフです"));
}

#[test]
fn what_failed_shows_on_its_own_button_until_it_is_on() {
    let stage = Stage::new(&[]);
    let mut switches = FeatureSwitches::new();
    let mut audience = LiveAudienceSummary::default();
    let failed = |switches: &FeatureSwitches, audience: &LiveAudienceSummary| -> Vec<Io> {
        let inputs = SwitchInputs { realtime: None, muted: false };
        let reading = io::Reading {
            controller: &stage.controller, switches, inputs: &inputs, audience, writes: &Writes::new(), chat: Ok(false), captions_hidden: false, offline: false, now: stage.now,
        };
        reading.all().into_iter().filter(|view| view.state == IoState::Failed).map(|view| view.io).collect()
    };
    assert_eq!(failed(&switches, &audience), []);
    // Refused, as no voice is chosen. Later it was turned on in another way.
    let direct = |on: bool| serde_json::json!({ "observation_id": "1", "requested": on, "mode": "converted" });
    let none = serde_json::json!({});
    let (link, inputs) = (stage.controller.link(), SwitchInputs { realtime: None, muted: false });
    // They learn that the core runs, which forgets what was known before.
    switches.poll(link, stage.now, &inputs);
    switches.set_for_test(&none, &direct(false), &none);
    switches.press(Feature::Rvc, link, None, &inputs, stage.now);
    assert_eq!(failed(&switches, &audience), [Io::VoiceChanger]);
    switches.set_for_test(&none, &direct(true), &none);
    assert_eq!(failed(&switches, &audience), []);
    audience.failed = vec![(Feature::Listening, "聞き取りを開始できませんでした".into())];
    assert_eq!(failed(&switches, &audience), [Io::Speaker]);
}

#[test]
fn nothing_is_known_without_the_core_and_a_refused_change_of_the_chat_shows_on_its_button() {
    let stage = Stage::new(&[]);
    let (switches, audience, mut writes) = (FeatureSwitches::new(), LiveAudienceSummary::default(), Writes::new());
    let read = |writes: &Writes, chat: Result<bool, String>, offline: bool| {
        let inputs = SwitchInputs { realtime: None, muted: false };
        io::Reading { controller: &stage.controller, switches: &switches, inputs: &inputs, audience: &audience, writes, chat, captions_hidden: false, offline, now: stage.now }.all()
    };
    let chat = |writes: &Writes, chat| read(writes, chat, false).into_iter().find(|view| view.io == Io::Chatbox).map(|view| (view.state, view.words)).unwrap();
    assert!(read(&writes, Ok(true), true).iter().all(|view| view.state == IoState::Blocked));
    assert_eq!([Ok(false), Ok(true)].map(|on| chat(&writes, on)), [(IoState::Off, "オフ".into()), (IoState::On, "オン".into())]);
    writes.hold_for_test(io::CHAT);
    assert_eq!(chat(&writes, Ok(true)).0, IoState::Moving);
    writes.answer_for_test(io::CHAT, Some("保存できませんでした"));
    assert_eq!(chat(&writes, Ok(false)), (IoState::Failed, "保存できませんでした".into()));
    assert_eq!(chat(&writes, Err("先に".into())), (IoState::Blocked, "先に".into()), "what is to be done comes first");
}

// CT-18 (docs/spec/contracts.md): the launcher turns sending to VRChat's chatbox on only after the
// desktop did once.
#[test]
fn the_chat_is_turned_on_here_only_after_the_desktop_did_once() {
    let mut stage = Stage::new(&[]);
    let chat = Io::Chatbox.name();
    let sends = |stage: &mut Stage| stage.controller.config().read(keys::SEND_MESSAGE_TO_VRC);
    assert_eq!(stage.press(&chat).panel, Some(true));
    stage.turn(&[]);
    assert_eq!((stage.page(), stage.io(Io::Chatbox).state), (Some(Page::Notices), IoState::Blocked));
    let words = stage.io(Io::Chatbox).words.clone();
    assert!(words.starts_with("先にデスクトップで確認してください。\n設定の「VRChat」で「VRChatにメッセージを送信する」を"), "{words}");
    assert!(stage.notices()[0].says(&words));
    assert!(!sends(&mut stage) && !stage.ui.writes.has_pending(), "the core was not asked");

    stage.controller.set_send_to_chatbox(true);
    stage.until("the desktop turned it on", |stage| stage.io(Io::Chatbox).state == IoState::On);
    for on in [false, true, false] {
        assert_eq!(stage.press(&chat).panel, None);
        stage.until("it is switched", |stage| sends(stage) == on && stage.io(Io::Chatbox).state == if on { IoState::On } else { IoState::Off });
    }
    assert_eq!(stage.notices().len(), 1, "nothing more was in the way");
}

#[test]
fn a_workflow_that_does_not_send_to_the_chat_says_what_to_do_about_it() {
    let stage = Stage::new(&[]);
    let (config, default) = (stage.controller.backend().core().config(), stage.controller.backend().core().default_project());
    let chat = |project: &Project| io::chat(config, &default, project);
    config.write(keys::SEND_MESSAGE_TO_VRC, true).unwrap();
    assert_eq!(chat(&default), Ok(true));
    let mut one_way = default.clone();
    one_way.routes.get_mut("mic_chatbox").unwrap().on = false;
    assert_eq!(chat(&one_way), Ok(true), "what is typed goes there");
    let mut neither = one_way.clone();
    neither.routes.get_mut("chat_chatbox").unwrap().on = false;
    let why = chat(&neither).unwrap_err();
    assert!(why.starts_with("先にデスクトップで確認してください。\nノードグラフで「VRChatチャット送信」を"), "{why}");
    // It was agreed to, and the node is off: that is how the workflow was made.
    for node in &mut neither.graph.nodes {
        node.confirm_consent();
    }
    let not_used = chat(&neither).unwrap_err();
    assert!(not_used.starts_with("このワークフローはVRChatへ送りません。"), "{not_used}");
    neither.graph.nodes.retain(|node| node.kind != "core.chatbox");
    assert_eq!(chat(&neither), Err(not_used));
}

#[test]
fn the_speech_and_the_voice_changer_are_switched_as_on_the_control_panel() {
    let mut stage = Stage::new(&[]);
    stage.know_the_inputs();
    // Both miss something at first, and say what.
    assert_eq!(stage.io(Io::Speech).state, IoState::Blocked);
    assert_eq!(stage.press(Io::Speech.name()).panel, Some(true));
    stage.turn(&[]);
    assert!(stage.notices()[0].says(&stage.io(Io::Speech).words), "{:?}", stage.notices());
    assert!(!stage.ui.switches.is_waiting() && stage.ui.switches.asked_of(Feature::Tts).is_none());

    let none = serde_json::json!({});
    let voice = serde_json::json!({
        "observation_id": "99999999999999999999", "requested": false, "mode": "converted",
        "settings": { "mode": "converted", "engine": "rvc", "rvc_runtime": "rvc", "rvc_model": "voice.pth" },
    });
    let mut turn = Turn::default();
    let press = |stage: &mut Stage, io, turn: &mut Turn| {
        stage.ui.switches.set_for_test(&none, &voice, &none);
        stage.ui.press_io(io, stage.now, turn);
    };
    press(&mut stage, Io::Speech, &mut turn);
    assert_eq!(stage.ui.switches.asked_of(Feature::Tts), Some(true));
    press(&mut stage, Io::VoiceChanger, &mut turn);
    assert!(stage.ui.switches.is_waiting(), "it asks which microphone to change");
    assert_eq!(turn.panel, None);
    // A stop from the desktop takes back the start that has not gone out.
    stage.controller.backend().core().revoke_delivery();
    stage.ui.read(stage.now);
    assert!(!stage.ui.switches.is_waiting());
}

#[test]
fn both_rows_of_buttons_fill_the_launcher_to_its_edges() {
    let mut stage = Stage::new(&[]);
    stage.view.launcher = true;
    stage.turn(&[]);
    let nodes = stage.ui.launcher_canvas.as_mut().expect("drawn").context().accessibility().nodes;
    let places: Vec<_> = nodes.iter().filter(|(_, node)| node.role() == Role::Button).filter_map(|(_, node)| node.bounds()).collect();
    let (width, height) = (f64::from(launcher::SIZE.0), f64::from(launcher::SIZE.1));
    let (lower, upper): (Vec<_>, Vec<_>) = places.into_iter().partition(|place| place.y1 == height - 8.);
    assert_eq!((upper.len(), lower.len()), (Page::ALL.len() + 1, Io::INPUTS.len() + Io::OUTPUTS.len()));
    for row in [upper, lower] {
        let edges = (row.iter().map(|place| place.x0).fold(f64::MAX, f64::min), row.iter().map(|place| place.x1).fold(f64::MIN, f64::max));
        assert_eq!(edges, (8., width - 8.));
    }
}

/// The launcher as it is now, with the laser where no button is.
fn launcher_picture(stage: &mut Stage) -> Picture {
    stage.view.launcher = true;
    let aside = PaneEvent { pane: Pane::Launcher, input: PaneInput::Move { x: 0.5, y: 0.02 } };
    let turns = [stage.turn(&[aside]), stage.turn(&[])];
    let pictures = turns.into_iter().flat_map(|turn| turn.pictures);
    pictures.filter(|(pane, _)| *pane == Pane::Launcher).last().expect("something on it is new").1
}

/// The pages whose buttons are not the same in two pictures at a place of the button.
fn changed_at(stage: &mut Stage, (before, now): (&Picture, &Picture), (x, y): (f64, f64)) -> Vec<Page> {
    let nodes = stage.ui.launcher_canvas.as_mut().unwrap().context().accessibility().nodes;
    let scale = f64::from(now.width) / f64::from(launcher::SIZE.0);
    let is_changed = |page: &Page| {
        let place = nodes.iter().find(|(_, node)| node.label() == Some(&page.name().to_string())).unwrap().1.bounds().unwrap();
        let at = ((((place.y0 + y) * scale) as u32 * now.width + ((place.x0 + x) * scale) as u32) * 4) as usize;
        before.rgba[at..at + 4] != now.rgba[at..at + 4]
    };
    Page::ALL.into_iter().filter(is_changed).collect()
}

#[test]
fn the_button_of_the_open_page_alone_lies_on_another_ground() {
    let mut stage = Stage::new(&[]);
    let before = launcher_picture(&mut stage);
    stage.press(Page::Log.name());
    let now = launcher_picture(&mut stage);
    assert_eq!(changed_at(&mut stage, (&before, &now), (6., 6.)), [Page::Log]);
}

#[test]
fn an_unread_notification_puts_a_dot_on_its_button_alone() {
    let mut stage = Stage::new(&[]);
    let before = launcher_picture(&mut stage);
    stage.ui.notices.add([Notice { tone: NoticeTone::Info, text: "a".into(), key: "a".into(), sticky: false, replaces: None }]);
    let now = launcher_picture(&mut stage);
    assert_eq!(changed_at(&mut stage, (&before, &now), (31., 11.)), [Page::Notices]);
    assert_eq!(changed_at(&mut stage, (&before, &now), (6., 6.)), []);
}

#[test]
fn what_the_laser_is_on_is_named_over_the_launcher() {
    use astarot_i18n::keys::node_graph::UNREAD_NOTIFICATIONS;
    let mut stage = Stage::open(&["配信用"]);
    stage.know_the_inputs();
    let said = |stage: &mut Stage, name: &str| -> Vec<String> {
        let nodes = |stage: &mut Stage| stage.ui.launcher_canvas.as_mut().unwrap().context().accessibility().nodes;
        let on = nodes(stage).into_iter().map(|(_, node)| node).find(|node| node.label().is_some_and(|label| label.starts_with(name))).unwrap_or_else(|| panic!("no {name}"));
        let (x, y) = middle(&on, launcher::SIZE);
        stage.turn(&[PaneEvent { pane: Pane::Launcher, input: PaneInput::Move { x, y } }]);
        stage.turn(&[]);
        nodes(stage).iter().filter_map(|(_, node)| node.value().map(str::to_owned)).collect()
    };
    let page = |page: Page| page.name().to_string();
    // On a busy PC the core may have had something to tell by now.
    stage.ui.notices = NoticeList::default();
    assert_eq!(said(&mut stage, &page(Page::Notices)), [page(Page::Notices)], "there is nothing more to say: {:?}", stage.notices());
    stage.ui.notices.add([Notice { tone: NoticeTone::Info, text: "a".into(), key: "a".into(), sticky: false, replaces: None }]);
    assert_eq!(said(&mut stage, &page(Page::Notices)), [page(Page::Notices), UNREAD_NOTIFICATIONS.to_string()]);
    assert_eq!(said(&mut stage, &page(Page::Log)), [page(Page::Log)]);
    for io in [Io::Mic, Io::Chatbox, Io::Speech, Io::Captions] {
        let words = stage.io(io).words.clone();
        assert_eq!(said(&mut stage, &io.name()), [io.name(), words]);
    }
    assert_eq!([Io::Mic, Io::Speech, Io::Captions].map(|io| stage.io(io).state), [IoState::Blocked, IoState::Blocked, IoState::Off]);
    stage.press_row("配信用");
    stage.settle();
    let [name, state] = said(&mut stage, &page(Page::Workflows)).try_into().expect("a name and a state");
    assert_eq!((name, state), (page(Page::Workflows), "配信用".to_owned()), "what runs shows on the buttons");
    // Only what needs the user follows the name.
    stage.fail_a_stop();
    let unsure = format!("配信用 ・ {}", astarot_i18n::keys::node_graph::sidebar::UNKNOWN_SHORT);
    assert_eq!(said(&mut stage, &page(Page::Workflows)), [page(Page::Workflows), unsure]);
}

#[test]
fn an_icon_stands_in_the_middle_of_its_button_and_what_is_on_has_a_bar_at_its_foot() {
    let mut stage = Stage::new(&[]);
    let first = stage.turn(&[]).pictures.remove(0).1;
    stage.captions(true, false);
    stage.view.launcher = true;
    let lit = stage.turn(&[]).pictures.remove(0).1;
    let nodes = stage.ui.launcher_canvas.as_mut().unwrap().context().accessibility().nodes;
    // How far what a button shows is from its middle, and whether its bar is there.
    let looks = |picture: &Picture, name: &str| -> ((f64, f64), bool) {
        let place = nodes.iter().map(|(_, node)| node).find(|node| node.label() == Some(name)).unwrap_or_else(|| panic!("no {name}")).bounds().unwrap();
        let scale = f64::from(picture.width) / f64::from(launcher::SIZE.0);
        let pixel = |x: f64, y: f64| {
            let at = ((((place.y0 + y) * scale) as u32 * picture.width + ((place.x0 + x) * scale) as u32) * 4) as usize;
            [0, 1, 2].map(|i| i32::from(picture.rgba[at + i]))
        };
        let (side, ground) = (place.x1 - place.x0, pixel(6., 6.));
        let inked = |x: f64, y: f64| pixel(x, y).iter().zip(ground).any(|(a, b)| (a - b).abs() > 40);
        // The foot is left to the bar.
        let steps = || (3..=36).map(f64::from);
        let ink: Vec<_> = steps().flat_map(|y| steps().map(move |x| (x, y))).filter(|(x, y)| *y < side - 7. && inked(*x, *y)).collect();
        let off = |of: fn(&(f64, f64)) -> f64| (ink.iter().map(of).fold(f64::MAX, f64::min) + ink.iter().map(of).fold(f64::MIN, f64::max) + 1.) / 2. - side / 2.;
        ((off(|at| at.0), off(|at| at.1)), inked(side / 2., side - 4.5))
    };
    let captions = Io::Captions.name();
    for (picture, name, on) in [(&first, Page::Log.name().to_string(), false), (&first, Page::Resources.name().to_string(), false), (&first, captions.clone(), false), (&lit, captions, true)] {
        let ((x, y), bar) = looks(picture, &name);
        assert!(x.abs() < 2.5 && y.abs() < 3. && bar == on, "{name} {x} {y} {bar}");
    }
}

#[test]
fn the_settings_change_the_captions_and_show_what_they_changed() {
    let mut stage = Stage::new(&[]);
    stage.captions(false, true);
    stage.press(Page::Settings.name());
    stage.turn(&[]);
    let config = stage.controller.config().clone();
    let look = |stage: &Stage, part: &str| stage.controller.config().read_json(keys::OVERLAY_LARGE_LOG_SETTINGS)[part].as_f64().unwrap();
    // The one that is on is edited first.
    let size = look(&stage, "ui_scaling");
    stage.view.captions_hidden = true;
    assert!(!stage.reads("110%"));
    let turn = stage.click(Role::Button, "大きくする");
    assert_eq!(turn.captions_hidden, Some(false), "what changes is to be seen");
    stage.until("the size is saved and shown", |stage| look(stage, "ui_scaling") > size && stage.reads("110%"));
    let height = look(&stage, "y_pos");
    stage.click(Role::Button, "上げる");
    stage.until("the height is saved", |stage| look(stage, "y_pos") > height);
    // Attached to something else it starts in the middle of that.
    stage.click(Role::RadioButton, "右手");
    stage.until("it is saved", |stage| look(stage, "y_pos") == 0.0);
    assert_eq!(config.read_json(keys::OVERLAY_LARGE_LOG_SETTINGS)["tracker"], "RightHand");
    assert!(look(&stage, "ui_scaling") > size, "the size stays");
    assert_eq!(config.read_json(keys::OVERLAY_SMALL_LOG_SETTINGS), crate::caption_look::default_look(Log::Small), "the other one is as it was");

    // The other one, which is off: its look takes no change until it is on.
    stage.click(Role::RadioButton, "一行");
    stage.turn(&[]);
    assert!(stage.find(Role::Button, "大きくする").unwrap().is_disabled());
    stage.click(Role::Switch, "表示する");
    stage.until("it is on", |stage| stage.controller.config().read(keys::OVERLAY_SMALL_LOG));
    stage.turn(&[]);
    assert!(!stage.find(Role::Button, "大きくする").unwrap().is_disabled());
}

#[test]
fn changes_made_faster_than_the_core_answers_are_all_kept() {
    let mut stage = Stage::new(&[]);
    stage.captions(true, false);
    stage.press(Page::Settings.name());
    stage.turn(&[]);
    let look = |stage: &Stage, part: &str| stage.controller.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS)[part].as_f64().unwrap();
    let parts = ["ui_scaling", "y_pos", "z_pos"];
    let before = parts.map(|part| look(&stage, part));
    let place = |stage: &mut Stage, role, name| {
        let (x, y) = stage.place(role, name);
        [PaneInput::Move { x, y }, PaneInput::Down { x, y }, PaneInput::Up { x, y }].map(|input| PaneEvent { pane: Pane::Panel, input })
    };
    // Within one turn no answer is taken. The caption is off at the end and on again.
    let pressed: Vec<_> = [
        (Role::Button, "大きくする"), (Role::Button, "上げる"), (Role::Button, "大きくする"), (Role::Button, "遠ざける"),
        (Role::Switch, "表示する"), (Role::Switch, "表示する"), (Role::Button, "大きくする"),
    ].into_iter().flat_map(|(role, name)| place(&mut stage, role, name)).collect();
    stage.turn(&pressed);
    assert!(stage.ui.writes.has_pending());
    assert!(stage.reads("130%") && stage.is_on("表示する"), "what was pressed shows before it is saved");
    // Nobody looks at the page any more. The answers are taken all the same.
    stage.view.panel = PanelView::Open { in_sight: false };
    stage.view.launcher = false;
    stage.until("the core took them", |stage| !stage.ui.writes.has_pending());
    assert_eq!(stage.turn(&[]).wait, REST);
    let changed: Vec<_> = std::iter::zip(parts, before).map(|(part, before)| ((look(&stage, part) - before) * 1000.).round()).collect();
    assert_eq!(changed[0], 300., "three steps of the size");
    assert!(changed[1] > 0. && changed[2] != 0., "and one of the height and of the distance: {changed:?}");
    assert!(stage.controller.config().read(keys::OVERLAY_SMALL_LOG));
}

#[test]
fn a_page_with_nothing_on_it_says_so() {
    use astarot_i18n::keys::node_graph::{NO_NOTIFICATIONS, log::EMPTY};
    let mut stage = Stage::new(&[]);
    for (page, words) in [(Page::Log, EMPTY), (Page::Notices, NO_NOTIFICATIONS)] {
        stage.press(page.name());
        stage.turn(&[]);
        assert!(stage.reads(&words.to_string()), "{page:?}");
    }
}

#[test]
fn a_caption_goes_back_to_its_place_only_when_it_was_moved() {
    use astarot_i18n::keys::vr_pages::settings::RESET;
    let mut stage = Stage::new(&[]);
    stage.captions(true, false);
    stage.press(Page::Settings.name());
    stage.turn(&[]);
    let reset = RESET.to_string();
    let height = |stage: &Stage| stage.controller.config().read_json(keys::OVERLAY_SMALL_LOG_SETTINGS)["y_pos"].as_f64().unwrap();
    let can_reset = |stage: &mut Stage| !stage.find(Role::Button, &reset).expect("it is there").is_disabled();
    assert!(!can_reset(&mut stage), "it is in its place");
    stage.click(Role::Button, "上げる");
    stage.until("it was moved", |stage| height(stage) != 0.0 && can_reset(stage));
    stage.click(Role::Button, &reset);
    stage.until("it is back", |stage| height(stage) == 0.0 && !can_reset(stage));
    stage.click(Role::Button, "上げる");
    stage.until("it was moved again", |stage| height(stage) != 0.0 && can_reset(stage));
    // Turned off, there is nothing to see of it: it is not brought back into sight.
    stage.view.captions_hidden = true;
    assert_eq!(stage.click(Role::Switch, "表示する").captions_hidden, None);
    stage.until("it is off", |stage| !stage.controller.config().read(keys::OVERLAY_SMALL_LOG) && !can_reset(stage));
}

#[test]
fn the_captions_that_are_on_are_edited_first() {
    let stage = Stage::new(&[]);
    for (small, large, first) in [(true, true, Log::Small), (true, false, Log::Small), (false, true, Log::Large), (false, false, Log::Small)] {
        stage.captions(small, large);
        assert_eq!(tune::first_log(&stage.controller.config()), first, "{small} {large}");
    }
}

#[test]
fn a_saved_workflow_says_that_it_keeps_its_language_preset_while_it_is_on() {
    use astarot_i18n::keys::vr_pages::settings::{PRESET_FIXED, PRESET_FIXED_BADGE};
    let mut stage = Stage::open(&["配信用"]);
    let words = astarot_i18n::tr!(PRESET_FIXED, name = "配信用").to_string();
    stage.press(Page::Settings.name());
    stage.turn(&[]);
    assert!(!stage.reads(&words), "nothing is on");
    let default = stage.controller.backend().core().default_project();
    stage.on_the_desktop(ProjectAction::Apply(Box::new(default)));
    stage.turn(&[]);
    assert!(!stage.reads(&words), "the default workflow has the one chosen");
    stage.on_the_desktop(ProjectAction::StopAll);
    let saved = stage.saved("配信用");
    stage.on_the_desktop(ProjectAction::Apply(saved));
    stage.until("the page says so", |stage| stage.reads(&words) && stage.reads(&PRESET_FIXED_BADGE.to_string()));
}

#[test]
fn the_volume_and_the_language_preset_are_the_desktops() {
    let mut stage = Stage::open(&["配信用"]);
    stage.press(Page::Settings.name());
    stage.turn(&[]);
    stage.click(Role::RadioButton, "50%");
    stage.until("it is saved", |stage| stage.controller.config().read(keys::TTS_OUTPUT_VOLUME) == 50);

    let preset = |stage: &mut Stage, tab: &str| {
        // The rows are below what shows at first.
        let event = |input| PaneEvent { pane: Pane::Panel, input };
        stage.turn(&[event(PaneInput::Move { x: 0.3, y: 0.5 }), event(PaneInput::Scroll { x: 0.3, y: 0.5, by: 5. })]);
        for _ in 0..4 {
            stage.turn(&[]);
        }
        let core = stage.controller.backend().core();
        let words = format!("{tab} {}", crate::language_names::preset(&core.active_project().unwrap_or_else(|| core.default_project()).languages_of(tab)));
        let rows = stage.nodes();
        let row = rows.iter().find(|node| node.value().or(node.label()) == Some(&words)).unwrap_or_else(|| panic!("no {words}"));
        let place = middle(row, stage.ui.panel_canvas.as_ref().unwrap().size());
        stage.click_at(Pane::Panel, place);
    };
    let chosen = |stage: &mut Stage| stage.controller.backend().core().default_project().tab;
    assert_eq!(chosen(&mut stage), "1");
    preset(&mut stage, "2");
    stage.until("it is chosen", |stage| chosen(stage) == "2");

    // A saved workflow runs with the preset it was saved with, which only its graph changes.
    stage.press(Page::Workflows.name());
    stage.press_row("配信用");
    stage.settle();
    stage.press(Page::Settings.name());
    preset(&mut stage, "3");
    for _ in 0..4 {
        stage.turn(&[]);
    }
    assert_eq!(chosen(&mut stage), "2");
}

#[test]
fn a_notification_is_unread_until_its_page_is_looked_at() {
    let mut stage = Stage::new(&[]);
    stage.view.launcher = true;
    stage.turn(&[]);
    assert!(!stage.ui.launcher.shown.unread);
    let notice = |key: &str| Notice { tone: NoticeTone::Info, text: key.into(), key: key.into(), sticky: false, replaces: None };
    stage.ui.notices.add([notice("a")]);
    stage.turn(&[]);
    assert!(stage.ui.launcher.shown.unread);
    // Its page is open behind the back.
    stage.press(Page::Notices.name());
    stage.turn(&[]);
    assert!(!stage.ui.launcher.shown.unread);
    stage.view.panel = PanelView::Open { in_sight: false };
    stage.ui.notices.add([notice("b")]);
    stage.turn(&[]);
    assert!(stage.ui.launcher.shown.unread);
}

#[test]
fn what_the_core_says_while_nobody_looks_is_on_the_pages_afterwards() {
    let mut stage = Stage::new(&[]);
    let core = stage.controller.backend().core();
    core.run(200, "/run/realtime_caption", serde_json::json!({ "source": "mic", "namespace": "a", "item_id": "1", "state": "final", "text": "こんにちは", "translations": [] }));
    core.run(400, "/run/error_device", serde_json::json!({ "error_code": "DEVICE_NO_MIC", "message": "no mic" }));
    assert!(!stage.view.launcher && stage.page().is_none());
    stage.until("both were heard", |stage| !stage.ui.log.entries().is_empty() && !stage.notices().is_empty());
    assert!(stage.ui.notices.unread);
    stage.view.launcher = true;
    stage.turn(&[]);
    stage.press(Page::Log.name());
    stage.turn(&[]);
    stage.until("the line is on the page", |stage| stage.reads("こんにちは"));
}

#[test]
fn the_log_puts_what_the_user_reads_first_above_the_other_text() {
    let mut stage = Stage::new(&[]);
    let core = Arc::clone(stage.controller.backend().core());
    for (source, text, translations) in [("mic", "おはよう", vec!["Good morning"]), ("speaker", "See you", vec!["またね"]), ("speaker", "Thanks", vec![])] {
        core.run(200, "/run/realtime_caption", serde_json::json!({ "source": source, "namespace": source, "item_id": text, "state": "final", "text": text, "translations": translations }));
    }
    stage.press(Page::Log.name());
    stage.turn(&[]);
    stage.until("the last line is on the page", |stage| stage.reads("Thanks"));
    let mut lines: Vec<_> = stage.nodes().iter().filter_map(|node| Some((node.bounds()?.y0, node.value()?.to_owned()))).collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let said: Vec<_> = lines.iter().map(|(_, words)| words.as_str()).filter(|words| ["おはよう", "Good morning", "See you", "またね", "Thanks"].contains(words)).collect();
    assert_eq!(said, ["おはよう", "Good morning", "またね", "See you", "Thanks"]);
}

#[test]
fn the_memory_is_drawn_when_its_reading_comes_after_the_page() {
    let mut stage = Stage::new(&[]);
    stage.view.launcher = true;
    stage.turn(&[]);
    stage.press(Page::Resources.name());
    stage.turn(&[]);
    let title = astarot_i18n::keys::cpui::resources::SECTION_RAM.to_string();
    assert!(!stage.reads(&title), "nothing was read yet");
    stage.until("the main memory is on the page", |stage| stage.reads(&title));
    // Come back to, it does not show what was so before.
    stage.press(Page::Log.name());
    stage.press(Page::Resources.name());
    assert!(!stage.reads(&title), "the old reading is gone");
    stage.until("it is read again", |stage| stage.reads(&title));
}

#[test]
fn vr_overlay_exposes_only_vr_menu_plugin_actions_and_routes_notices_and_faults() {
    let mut stage = Stage::new(&[]);
    let core = Arc::clone(stage.controller.backend().core());

    // Build a cross-platform resident protocol v3 plugin declaring one vr_menu=true action and
    // one vr_menu=false desktop-only action.
    let build_dir = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let rs = build_dir.path().join("vr_act.rs");
    let prog_name = if cfg!(windows) { "vr_act.exe" } else { "vr_act" };
    let built_path = build_dir.path().join(prog_name);
    let prog_path = src.path().join(prog_name);
    std::fs::write(
        &rs,
        r##"
use std::io::{self, BufRead, Write};
fn main() {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.contains("\"type\":\"init\"") {
            let _ = writeln!(stdout, r#"{{"type":"ready"}}"#);
            let _ = stdout.flush();
        } else if line.contains("\"type\":\"action\"") {
            let id = line
                .split("\"id\":")
                .nth(1)
                .map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
                .unwrap_or_else(|| "0".into());
            let _ = writeln!(stdout, r#"{{"type":"action_result","id":{id},"ok":true,"notice":"Synced preset from VR"}}"#);
            let _ = stdout.flush();
        } else if line.contains("\"type\":\"shutdown\"") {
            break;
        }
    }
}
"##,
    )
    .unwrap();
    let status = std::process::Command::new("rustc")
        .arg("-O")
        .arg("-C")
        .arg("debuginfo=0")
        .arg(&rs)
        .arg("-o")
        .arg(&built_path)
        .status()
        .expect("rustc available");
    assert!(status.success(), "compile vr_act plugin");
    std::fs::copy(&built_path, &prog_path).unwrap();

    let manifest = serde_json::json!({
        "id": "org.example.vraction",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": prog_name,
        "protocol": 3,
        "kind": "text.input",
        "capabilities": ["resident", "input", "actions"],
        "actions": [
            { "id": "vr_sync", "label": "VR Sync Action", "description": "Safe VR trigger", "vr_menu": true },
            { "id": "desk_only", "label": "Desktop Only Action", "vr_menu": false }
        ],
        "nodes": [
            { "id": "in1", "name": "Feed", "category": "input", "kind": "text.input" }
        ]
    });
    std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();

    let candidate = astarot_core::plugin::Candidate::read(src.path()).unwrap();
    let caps = candidate.manifest.required_capabilities();
    let entry = core.install_plugin_with_consent(&candidate, None, &caps).unwrap().entry;

    // Without an applied workflow using the resident plugin, the VR PluginActions launcher icon is hidden.
    stage.view.launcher = true;
    stage.turn(&[]);
    assert!(!stage.launcher_has(&Page::PluginActions.name().to_string()));

    // Apply a workflow with the resident plugin enabled.
    let mut project = core.default_project().duplicate("VR Plugin Flow".into());
    project.graph = WorkflowTemplate::Empty.build_graph("1");
    let p_id = project.graph.add_node("core.plugin", [0, 0]).unwrap();
    let cap_id = project.graph.add_node("core.caption", [300, 0]).unwrap();
    entry.bind_node(&mut project, &p_id, Some("in1")).unwrap();
    project.graph.connect_ports(&p_id, "text", &cap_id, "text").unwrap();
    project.graph.set_node_enabled(&cap_id, true).unwrap();
    core.enable_plugin(&mut project, &p_id).unwrap();
    project.sync_runtime_from_graph();
    let saved = core.save_project(project).unwrap();
    let saved_id = saved.id;
    stage.on_the_desktop(ProjectAction::Apply(Box::new(saved)));
    assert_eq!(
        core.plugin_fault(saved_id, &p_id),
        None,
        "resident plugin faulted on apply; notices={:?}, actions={:?}, summary={:?}",
        stage.notices(),
        core.active_plugin_actions(),
        core.active_project().map(|p| (p.id, p.plugin_resource_summary()))
    );
    assert!(!core.active_plugin_actions().is_empty(), "expected active plugin actions; summary={:?}, fault={:?}", core.active_project().map(|p| (p.id, p.plugin_resource_summary())), core.plugin_fault(saved_id, &p_id));

    // Wait for the launcher to pick up the vr_menu=true action and open Page::PluginActions.
    stage.until("VR launcher shows PluginActions button", |s| {
        s.view.launcher = true;
        s.launcher_has(&Page::PluginActions.name().to_string())
    });
    stage.press(Page::PluginActions.name());
    stage.turn(&[]);
    assert_eq!(stage.page(), Some(Page::PluginActions));

    let labels: Vec<String> = stage
        .nodes()
        .into_iter()
        .filter_map(|n| n.label().or_else(|| n.value()).map(str::to_owned))
        .collect();
    assert!(labels.iter().any(|l| l == "VR Sync Action"), "vr_menu=true action must show: {labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Desktop Only Action")), "vr_menu=false action must stay hidden in VR: {labels:?}");
    // Decision 11 / ADR-027: no plugin registration, consent, update, or removal controls in VR.
    assert!(!labels.iter().any(|l| l.contains("Register") || l.contains("登録") || l.contains("削除")));

    // Click the VR action button and wait for its sanitized notice to arrive in VR Notices.
    let btn = stage
        .nodes()
        .into_iter()
        .find(|n| n.role() == Role::Button && n.label() == Some("VR Sync Action"))
        .expect("VR Sync Action button");
    let panel_size = (PANEL_WIDTH, panel_height(Page::PluginActions, stage.ui.panel.shown.rows.len()));
    let pos = middle(&btn, panel_size);
    stage.click_at(Pane::Panel, pos);
    stage.until("VR action notice arrives", |s| {
        s.notices().iter().any(|row| row.says("Synced preset from VR"))
    });

    // Bypass the menu filter to check that the VR worker still uses restricted dispatch.
    let desktop = core.active_plugin_actions().into_iter()
        .find(|action| action.action_id == "desk_only")
        .unwrap();
    let failed = tr!(companion::PLUGIN_ACTION_FAILED, label = desktop.label.as_str()).to_string();
    stage.ui.pressed(Press::PluginAction(desktop), stage.now, &mut Turn::default());
    stage.until("desktop-only press refused in VR", |s| {
        s.notices().iter().any(|row| row.says(&failed))
    });

    // Core plugin fault push also surfaces in VR Notices with unread flag.
    core.run(
        200,
        "/run/plugin_fault",
        serde_json::json!({ "plan": saved_id, "node": p_id, "plugin_id": "org.example.vraction", "reason": "Exit" }),
    );
    stage.until("plugin fault arrives in VR notices", |s| {
        s.notices().iter().any(|row| row.contains("org.example.vraction"))
    });
    assert!(stage.ui.notices.unread);
}
