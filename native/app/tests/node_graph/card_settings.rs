//! The accordion of the node cards: a node's main settings, on its card and in its detail panel,
//! over a real core.

mod engine_voice;
mod workflow_preset;

use super::*;
use astarot_audio_routing::graph::OutputOption;
use astarot_audio_routing::manager::DeviceBackend;
use astarot_audio_routing::platform::AudioPlatform;
use astarot_core::controller::messages::plan::free_graph::GraphNode;
use astarot_core::controller::messages::plan::node_values::{NodeValue, Saved};
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::virtual_mic::CableDevices;
use astarot_i18n::keys::config_page::device as device_text;
use astarot_i18n::keys::cpui::settings::tts as tts_text;
use astarot_i18n::keys::voice as voice_text;
use astarot_ui::node_graph::canvas::Camera;
use astarot_ui::settings_frame::PageId;
use cpui::accesskit::{Node, Toggled};
use cpui::{CursorIcon, Shortcut};
use segal_cpui::node_card::{CARD_HEADER_HEIGHT, CARD_WIDTH};
use serde_json::Value;

/// Two microphones, two speakers and two outputs. None can be opened.
struct Devices;

impl AudioPlatform for Devices {
    fn backend(&self, reporter: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        support::TwoOfEach.backend(reporter)
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok([("out-a", "Headphones"), ("out-b", "Monitor")].map(|(id, label)| OutputOption { id: id.into(), label: label.into() }).into())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        None
    }
}

/// The app over a core, drawn on a clock of its own.
struct Desk {
    run: TestRealtime,
    app: SettingsApp,
    ctx: Context,
    target: Offscreen,
    now: Instant,
    /// The saved workflows, for reading the shown one.
    library: Projects,
}

impl Desk {
    fn new() -> Self {
        Self::sized(1280.0, 720.0, 100)
    }

    fn sized(width: f32, height: f32, scaling: u32) -> Self {
        Self::with_motion(width, height, scaling, false)
    }

    fn with_motion(width: f32, height: f32, scaling: u32, moves: bool) -> Self {
        Self::over(Arc::new(Devices), width, height, scaling, moves)
    }

    fn over(audio: Arc<dyn AudioPlatform>, width: f32, height: f32, scaling: u32, moves: bool) -> Self {
        let run = TestRealtime::with_options(|options| options.services.audio = audio);
        run.realtime.backend().core().config().set("UI_SCALING", json!(scaling)).unwrap();
        let app = run.build_app_with_motion(!moves);
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let library = sidebar_host(&run).projects;
        let mut desk = Self { library, run, app, ctx, target: offscreen_with_jp_fonts(width, height, 1.0), now: Instant::now() };
        desk.frames(4);
        desk
    }

    fn frame(&mut self) {
        self.now += Duration::from_millis(16);
        self.ctx.input.time = Some(self.now);
        let _ = self.ctx.frame(&mut self.target, &mut self.app);
    }

    fn frames(&mut self, count: u32) {
        (0..count).for_each(|_| self.frame());
    }

    /// Draws until `done`, for what the core answers on its own time.
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < TIMEOUT, "{what}: {:#?}", self.labels());
            self.frame();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn labels(&self) -> Vec<String> {
        self.ctx.accessibility().nodes.iter().filter_map(|(_, n)| n.label().map(str::to_owned)).collect()
    }

    fn find(&self, role: Role, label: &str) -> Option<Node> {
        self.ctx.accessibility().nodes.iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n.clone())
    }

    fn get(&self, role: Role, label: &str) -> Node {
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} {label:?} in {:#?}", self.labels()))
    }

    fn center(node: &Node) -> (f32, f32) {
        let b = node.bounds().expect("a control has bounds");
        (((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    }

    fn click(&mut self, at: (f32, f32)) {
        self.drag(at, at);
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.ctx.input.pointer = Some(from);
        self.frame();
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frame();
        self.ctx.input.pressed = false;
        if from != to {
            self.ctx.input.pointer = Some(((from.0 + to.0) * 0.5, (from.1 + to.1) * 0.5));
            self.frame();
            self.ctx.input.pointer = Some(to);
            self.frame();
        }
        (self.ctx.input.down, self.ctx.input.released) = (false, true);
        self.frame();
        self.ctx.input.released = false;
        self.frames(2);
    }

    fn expand_setup_devices(&mut self) {
        use astarot_i18n::keys::cpui::first_run as steps;
        let name = steps::STEP_DEVICE.to_string();
        let expanded = steps::STEP_COLLAPSE.to_string();
        if self.get(Role::Button, &name).description() != Some(expanded.as_str()) {
            // At 150% the device header can be below the scroll viewport.
            for _ in 0..self.ctx.accessibility().nodes.len() {
                let tree = self.ctx.accessibility();
                if tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.role() == Role::Button && n.label() == Some(name.as_str())) {
                    self.key(Key::Enter);
                    self.frames(4);
                    break;
                }
                self.key(Key::Tab);
            }
        }
        assert_eq!(self.get(Role::Button, &name).description(), Some(expanded.as_str()));
    }

    fn click_on(&mut self, role: Role, label: &str) {
        let at = Self::center(&self.get(role, label));
        self.click(at);
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.push_key(key);
        self.frame();
        self.ctx.input.keys.clear();
        self.frame();
    }

    fn typed(&mut self, text: &str) {
        self.ctx.input.text = text.to_owned();
        self.frame();
        self.ctx.input.text.clear();
        self.frame();
    }

    /// Opens the settings of the first card of this name, at the zoom the graph has.
    fn open_as_it_is(&mut self, card: &str) {
        self.click_on(Role::Button, &show(card));
        self.past_a_second_press();
    }

    /// Two presses, each begun and ended between two frames.
    fn tap_twice(&mut self, at: (f32, f32)) {
        self.ctx.input.pointer = Some(at);
        self.frame();
        for _ in 0..2 {
            (self.ctx.input.pressed, self.ctx.input.released) = (true, true);
            self.frame();
            (self.ctx.input.pressed, self.ctx.input.released) = (false, false);
            self.frame();
        }
    }

    /// Until a press where the handle was is no longer taken for a second one on it.
    fn past_a_second_press(&mut self) {
        self.frames(33);
    }

    /// Brings the control of this name into the middle of the graph at 100%.
    fn go_to(&mut self, label: &str) {
        let (x, y) = Self::center(&self.get(Role::Button, label));
        let canvas = &mut self.app.node_graph_mut().canvas;
        let view = canvas.viewport;
        canvas.camera.zoom_at(x - view.x, y - view.y, 1.0);
        canvas.camera.pan_x += view.w * 0.3 - (x - view.x);
        canvas.camera.pan_y += view.h * 0.3 - (y - view.y);
        self.frames(2);
    }

    /// Opens the settings of the first card of this name at 100%.
    fn open(&mut self, card: &str) {
        self.go_to(&show(card));
        self.open_as_it_is(card);
    }

    /// Duplicates the default workflow: the copy can be edited.
    fn edit_a_copy(&mut self) {
        self.click_on(Role::Button, &ng::bar::EDIT_COPY.to_string());
        self.frames(3);
        assert_ne!(self.app.node_graph().current_plan_id(), 0);
    }

    fn config(&self, key: &str) -> Value {
        self.run.realtime.config().get(key)
    }

    fn camera(&self) -> Camera {
        self.app.node_graph().canvas.camera
    }

    fn project(&self) -> Project {
        self.app.node_graph().current_project(&self.library)
    }

    /// The node in the workflow shown.
    fn node(&self, id: &str) -> GraphNode {
        self.project().graph.nodes.into_iter().find(|node| node.id == id).expect("the node")
    }

    /// The device a microphone node holds: its name, or `None` for the default one.
    fn microphone(&self, id: &str) -> Option<Option<String>> {
        self.node(id).capture_choice().map(|device| (!device.auto).then_some(device.name))
    }

    /// Opens a workflow from the list at the side.
    fn show_workflow(&mut self, name: &str) {
        self.until("the workflow is listed", |desk| desk.workflow(name).is_some());
        let at = Self::center(&self.workflow(name).unwrap());
        self.click(at);
        self.frames(3);
    }

    fn workflow(&self, name: &str) -> Option<Node> {
        self.ctx.accessibility().nodes.iter().find(|(_, n)| n.bounds().is_some() && n.role() == Role::Button && n.label().is_some_and(|label| label.contains(name)))
            .map(|(_, n)| n.clone())
    }

    /// The step up of a number field on a card.
    fn step_up(&mut self, field: &str) {
        // The unit and the spacing around the field vary with the font and zoom.
        // Press the actual increase button on this row, as the user does.
        let input = self.get(Role::SpinButton, field).bounds().unwrap();
        let y = (input.y0 + input.y1) * 0.5;
        let tree = self.ctx.accessibility();
        let button = tree.nodes.iter().map(|(_, node)| node)
            .filter(|node| node.role() == Role::Button && node.label() == Some("増やす"))
            .filter(|node| node.bounds().is_some_and(|b| b.x0 >= input.x1 && b.y0 <= y && y < b.y1))
            .min_by(|a, b| a.bounds().unwrap().x0.total_cmp(&b.bounds().unwrap().x0))
            .expect("increase button beside the field");
        self.click(Self::center(button));
    }

    /// Selects all in the field with the keyboard, for the next text to replace it.
    fn select_all(&mut self) {
        self.ctx.input.push_shortcut(Shortcut::command('a'));
        self.frame();
        self.ctx.input.shortcuts.clear();
    }

    /// The place of a point of the card of `node`, in card px, in the window.
    fn on_card(&self, node: &str, x: f32, y: f32) -> (f32, f32) {
        let project = self.project();
        let node = project.graph.nodes.iter().find(|n| n.id == node).expect("the node");
        let viewport = self.app.node_graph().canvas.viewport;
        let (lx, ly) = self.camera().graph_to_local(node.xy[0] as f32 + x, node.xy[1] as f32 + y);
        (viewport.x + lx, viewport.y + ly)
    }

    fn done(self) {
        drop(self.app);
        self.run.shutdown();
    }
}

fn show(card: &str) -> String {
    ng::settings::SHOW.message().arg("name", card).to_string()
}

fn hide(card: &str) -> String {
    ng::settings::HIDE.message().arg("name", card).to_string()
}

const MIC: &str = "マイク";
const RVC: &str = "ボイスチェンジャー";
const ASR: &str = "ASR（speech.cpp）";
const TTS: &str = "TTS（speech.cpp）";
const TRANSLATE: &str = "翻訳";
const OUTPUT: &str = "仮想マイク";

fn field(card: &str, label: impl std::fmt::Display) -> String {
    format!("{card}: {label}")
}

/// What a control tells assistive technology it holds.
fn shown(desk: &Desk, role: Role, label: &str) -> String {
    let node = desk.get(role, label);
    node.numeric_value().map(|n| n.to_string()).or_else(|| node.value().map(str::to_owned)).unwrap_or_default()
}

fn on(desk: &Desk, label: &str) -> bool {
    desk.get(Role::Switch, label).toggled() == Some(Toggled::True)
}

#[test]
fn a_chevron_opens_only_its_own_card_and_leaves_the_view_as_it_is() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let before = desk.camera();
    save_offscreen_png(&desk.target, "accordion-closed-fit.png");
    let chevron = Desk::center(&desk.get(Role::Button, &show(MIC)));
    let height = |desk: &Desk| {
        let project = desk.project();
        let node = project.graph.nodes.iter().find(|n| n.id == "in.mic").unwrap();
        desk.app.node_graph().canvas.card(node).h
    };
    let closed = height(&desk);

    desk.open_as_it_is(MIC);
    save_offscreen_png(&desk.target, "accordion-open-fit.png");
    assert_eq!(desk.camera(), before);
    // The handle stays in the lower right corner of the card, which has grown by its settings.
    let handle = Desk::center(&desk.get(Role::Button, &hide(MIC)));
    let grown = (height(&desk) - closed) * before.zoom;
    assert!(grown > 20.0 && (handle.0 - chevron.0).abs() < 0.1 && (handle.1 - chevron.1 - grown).abs() < 0.6, "{chevron:?} to {handle:?} by {grown}");
    assert!(on(&desk, &field(MIC, device_text::LABEL_AUTO_SELECT)));
    assert!(desk.find(Role::Button, &show("スピーカー聞き取り")).is_some(), "the other cards stay closed");
    // Opening is not an edit, does not select the node and does not open the panel.
    let graph = desk.app.node_graph();
    assert_eq!((graph.current_plan_id(), graph.selected_node_id(), &graph.drawer), (0, None, &DetailDrawer::Closed));

    // Fit makes room for what the card grew by.
    desk.click_on(Role::Button, &ng::FIT_VIEW.to_string());
    let fit = desk.camera();
    desk.click_on(Role::Button, &hide(MIC));
    assert!(desk.find(Role::Button, &show(MIC)).is_some());
    assert_eq!(desk.camera(), fit, "closing leaves the view as it is");
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
    desk.done();
}

#[test]
fn the_fields_of_a_graph_drawn_small_take_presses_and_open_their_list_at_full_size() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let before = desk.camera();
    assert!(before.zoom < LOD_DETAIL_THRESHOLD, "the default workflow opens small here: {}", before.zoom);
    desk.open_as_it_is(RVC);
    desk.open_as_it_is(OUTPUT);
    desk.step_up(&field(RVC, ng::settings::PITCH));
    desk.until("the node holds the pitch", |desk| desk.node("rvc.self").own_pitch() == Some(1));

    let device = field(OUTPUT, voice_text::OUTPUT_DEVICE);
    desk.until("the outputs are listed", |desk| !desk.get(Role::ComboBox, &device).is_disabled());
    desk.click_on(Role::ComboBox, &device);
    desk.frames(20);
    let option = desk.get(Role::ListBoxOption, "Monitor").bounds().unwrap();
    assert!(option.y1 - option.y0 >= 24.0, "{option:?}");
    desk.click_on(Role::ListBoxOption, "Monitor");
    assert_eq!(desk.node("out.audio").output_choice(), Some(("out-b", "Monitor")));
    assert_eq!(desk.camera(), before);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
    desk.done();
}

#[test]
fn the_list_of_a_field_opens_over_the_panel_and_the_view_commands() {
    let _lang = astarot_i18n::testing::use_language("ja");
    // The panel stands under the graph in a narrow window, and beside it in a wide one.
    for (width, under) in [(900.0, true), (1280.0, false)] {
        let mut desk = Desk::sized(width, 720.0, 100);
        desk.edit_a_copy();
        desk.open(OUTPUT);
        let device = field(OUTPUT, voice_text::OUTPUT_DEVICE);
        desk.until("the outputs are listed", |desk| !desk.get(Role::ComboBox, &device).is_disabled());
        let body = desk.on_card("out.audio", 142.0, 62.0);
        desk.click(body);
        desk.frames(20);
        let metrics = desk.app.node_graph().metrics;
        let cover = if under { metrics.panel_rect } else { metrics.tools_rect }.unwrap();
        // The end of the field stands right above what floats there.
        let ends = desk.get(Role::ComboBox, &device).bounds().unwrap();
        let camera = &mut desk.app.node_graph_mut().canvas.camera;
        camera.pan_x += cover.x + 4.0 - ends.x0 as f32;
        camera.pan_y += cover.y - 4.0 - ends.y1 as f32;
        desk.frames(3);
        desk.click_on(Role::ComboBox, &device);
        desk.frames(20);
        save_offscreen_png(&desk.target, &format!("accordion-list-over-{}.png", if under { "panel" } else { "view-tools" }));
        let option = desk.get(Role::ListBoxOption, "Monitor").bounds().unwrap();
        let at = (option.x0 as f32 + 12.0, ((option.y0 + option.y1) * 0.5) as f32);
        assert!(cover.contains(at.0, at.1), "{at:?} {cover:?}");
        let camera = desk.camera();
        desk.click(at);
        assert_eq!(desk.node("out.audio").output_choice(), Some(("out-b", "Monitor")), "{width}");
        assert_eq!((desk.camera(), &desk.app.node_graph().drawer), (camera, &DetailDrawer::Node("out.audio".into())), "{width}");
        desk.done();
    }
}

#[test]
fn escape_closes_a_menu_or_a_list_before_the_panel() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::sized(1280.0, 720.0, 100);
    desk.edit_a_copy();
    let body = desk.on_card("tx.send", 142.0, 62.0);
    desk.click(body);
    let panel = DetailDrawer::Node("tx.send".into());
    let entries = |desk: &Desk| {
        desk.ctx.accessibility().nodes.iter()
            .filter(|(_, node)| matches!(node.role(), Role::MenuItem | Role::MenuItemCheckBox | Role::ListBoxOption)).count()
    };
    let menus = [(Role::Button, ng::view::OPTIONS.to_string()), (Role::Button, ng::bar::MENU.to_string()), (Role::ComboBox, ng::LANGUAGE_TAB.to_string())];
    for (role, name) in menus {
        desk.click_on(role, &name);
        desk.frames(20);
        assert_ne!(entries(&desk), 0, "{name} is open");
        desk.key(Key::Escape);
        desk.frames(20);
        assert_eq!((entries(&desk), &desk.app.node_graph().drawer), (0, &panel), "{name}");
    }
    desk.key(Key::Escape);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
    desk.done();
}

#[test]
fn only_a_node_with_nothing_to_show_has_no_chevron() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let desk = Desk::new();
    let mut names: Vec<String> = desk.labels().into_iter().filter(|label| label.ends_with("の設定を開く")).collect();
    names.dedup();
    let expected = [
        MIC, ASR, "テキスト入力", TRANSLATE, "VRChatチャット送信", TTS, RVC, OUTPUT,
        "スピーカー聞き取り", ASR, TRANSLATE, "字幕オーバーレイ",
    ].map(show);
    assert_eq!(names, expected, "chat reading has no setting of its own");
    desk.done();
}

#[test]
fn a_press_in_a_field_neither_moves_the_card_nor_opens_the_panel() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.edit_a_copy();
    desk.open(MIC);
    let place = desk.project().graph.coordinates()["in.mic"];
    let untouched = |desk: &Desk, what: &str| {
        assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed, "{what} opens no panel");
        assert_eq!(desk.project().graph.coordinates()["in.mic"], place, "{what} moves no card");
    };
    // The device is the core's to choose: its field takes no change, and no press goes through it.
    let device = desk.get(Role::ComboBox, &field(MIC, device_text::LABEL_DEVICE));
    assert!(device.is_disabled());
    let at = Desk::center(&device);
    desk.click(at);
    untouched(&desk, "a press in a field that takes no change");
    desk.drag(at, (at.0 + 80.0, at.1 + 60.0));
    untouched(&desk, "a drag from a field that takes no change");
    let auto = desk.get(Role::Switch, &field(MIC, device_text::LABEL_AUTO_SELECT));
    let between = ((auto.bounds().unwrap().y1 + device.bounds().unwrap().y0) * 0.5) as f32;
    desk.click((Desk::center(&auto).0, between));
    untouched(&desk, "a press between two fields");
    desk.click_on(Role::Switch, &field(MIC, device_text::LABEL_AUTO_SELECT));
    untouched(&desk, "a switch");

    // The rest of the card is as before: a drag moves it, a press opens the panel.
    let label = desk.on_card("in.mic", 30.0, 164.0);
    desk.drag(label, (label.0 + 50.0, label.1 + 40.0));
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
    // From (32, 32), x = 82 snaps to the grid at 80 while y = 72 stays free.
    assert_eq!(desk.project().graph.coordinates()["in.mic"], [80, 72]);
    let label = desk.on_card("in.mic", 30.0, 164.0);
    desk.click(label);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Node("in.mic".into()));
    desk.done();
}

#[test]
fn the_rvc_card_changes_only_its_own_adjustments() {
    use astarot_i18n::keys::voice;
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.edit_a_copy();
    desk.open(RVC);
    let before = desk.config("DIRECT_VOICE_SETTINGS");
    for (label, value) in [
        (voice::VC_RVC_PROTECT, "0.33"),
        (voice::VC_RVC_FILTER_RADIUS, "3"),
        (voice::VC_RVC_RMS_MIX_RATE, "0.75"),
    ] {
        desk.click_on(Role::SpinButton, &field(RVC, label));
        desk.select_all();
        desk.typed(value);
        desk.key(Key::Enter);
    }
    let node = desk.node("rvc.self");
    assert_eq!((node.own_protect(), node.own_filter_radius(), node.own_rms_mix_rate()), (Some(0.33), Some(3), Some(0.75)));
    assert_eq!(desk.config("DIRECT_VOICE_SETTINGS"), before);
    desk.done();
}

#[test]
fn a_stepper_makes_one_edit_that_the_panel_shows_and_the_panel_changes_the_card() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let pitch = |desk: &Desk| desk.node("rvc.self").own_pitch();
    desk.edit_a_copy();
    desk.open(RVC);
    let (on_card, in_panel) = (field(RVC, ng::settings::PITCH), ng::settings::PITCH.to_string());
    assert_eq!((shown(&desk, Role::SpinButton, &on_card).as_str(), pitch(&desk)), ("0", None));
    desk.step_up(&on_card);
    desk.step_up(&on_card);
    assert_eq!(shown(&desk, Role::SpinButton, &on_card), "2");
    assert_eq!(pitch(&desk), None, "steps are held for a moment, to be one edit");
    desk.until("the node holds the pitch", |desk| pitch(desk) == Some(2));
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);

    let body = desk.on_card("rvc.self", 100.0, 100.0);
    desk.click(body);
    assert_eq!(shown(&desk, Role::SpinButton, &in_panel), "2", "the panel shows the value of the card");
    save_offscreen_png(&desk.target, "accordion-and-panel-pitch.png");

    // The same value from the panel, typed.
    desk.click_on(Role::SpinButton, &in_panel);
    desk.select_all();
    desk.typed("-5");
    desk.key(Key::Enter);
    assert_eq!(pitch(&desk), Some(-5));
    assert_eq!(shown(&desk, Role::SpinButton, &on_card), "-5", "the card shows the value of the panel");
    // Nothing of the common settings changed, and each change is one step back.
    assert_eq!(desk.config("DIRECT_VOICE_SETTINGS")["rvc_pitch"], json!(0));
    desk.key(Key::Escape);
    let graph = desk.on_card("rvc.self", 30.0, 60.0);
    desk.click(graph);
    for held in [Some(2), None] {
        desk.key(Key::Undo);
        assert_eq!(pitch(&desk), held);
    }
    desk.done();
}

#[test]
fn a_change_in_the_default_workflow_goes_on_in_a_copy_with_the_card_open() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open(RVC);
    let pitch = field(RVC, ng::settings::PITCH);
    desk.click_on(Role::SpinButton, &pitch);
    desk.select_all();
    desk.typed("3");
    let before = desk.camera();
    desk.until("the copy holds the pitch", |desk| desk.app.node_graph().current_plan_id() != 0);
    let copy = desk.app.node_graph().current_plan_id();
    assert_eq!((desk.node("rvc.self").own_pitch(), desk.camera()), (Some(3), before));
    // The field keeps the keyboard, and what comes next is of the same copy.
    assert_eq!(focused_label(&desk.ctx), pitch);
    desk.key(Key::Up);
    desk.until("the next step", |desk| desk.node("rvc.self").own_pitch() == Some(4));
    assert_eq!(desk.app.node_graph().current_plan_id(), copy);
    assert_eq!(desk.config("DIRECT_VOICE_SETTINGS")["rvc_pitch"], json!(0), "the common settings stay");
    assert!(desk.run.realtime.backend().core().saved_projects().is_empty(), "nothing is saved before Save");
    desk.done();
}

#[test]
fn enter_in_a_number_field_shows_the_number_that_was_taken() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open(RVC);
    let pitch = field(RVC, ng::settings::PITCH);
    desk.click_on(Role::SpinButton, &pitch);
    // Words, nothing, and a number out of range: the field does not keep showing them.
    for (typed, held) in [("99", "24"), ("abc", "24"), ("", "24"), ("-7.6", "-8"), ("3", "3")] {
        desk.select_all();
        if typed.is_empty() { desk.key(Key::Backspace) } else { desk.typed(typed) }
        assert_eq!(desk.get(Role::SpinButton, &pitch).value(), Some(typed));
        desk.key(Key::Enter);
        desk.frames(2);
        assert_eq!(desk.get(Role::SpinButton, &pitch).value(), Some(held), "{typed:?}");
    }
    assert_eq!(desk.node("rvc.self").own_pitch(), Some(3));
    // The field still has the keyboard.
    desk.key(Key::Up);
    assert_eq!(shown(&desk, Role::SpinButton, &pitch), "4");
    desk.done();
}

#[test]
fn a_device_chosen_on_the_card_is_the_nodes_and_the_panels() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open(MIC);
    let device = field(MIC, device_text::LABEL_DEVICE);
    desk.click_on(Role::Switch, &field(MIC, device_text::LABEL_AUTO_SELECT));
    desk.until("the device can be chosen", |desk| !desk.get(Role::ComboBox, &device).is_disabled());
    assert_eq!((shown(&desk, Role::ComboBox, &device).as_str(), desk.microphone("in.mic")), ("Mic A", Some(Some("Mic A".into()))));

    // Its list opens over the graph. The wheel there is the list's, not the zoom's.
    desk.click_on(Role::ComboBox, &device);
    desk.frames(20);
    let other = desk.get(Role::ListBoxOption, "Mic B");
    let camera = desk.camera();
    desk.ctx.input.pointer = Some(Desk::center(&other));
    desk.frames(2);
    desk.ctx.input.scroll = -120.0;
    desk.frame();
    desk.ctx.input.scroll = 0.0;
    desk.frames(2);
    assert_eq!(desk.camera(), camera);
    save_offscreen_png(&desk.target, "accordion-list-open.png");
    desk.click(Desk::center(&other));
    assert_eq!(desk.microphone("in.mic"), Some(Some("Mic B".into())));
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed, "a press in the list is not one on the graph");
    assert_eq!(shown(&desk, Role::ComboBox, &device), "Mic B");

    let body = desk.on_card("in.mic", 100.0, 100.0);
    desk.click(body);
    assert_eq!(shown(&desk, Role::ComboBox, &device_text::LABEL_DEVICE.to_string()), "Mic B");
    // Back to the default device, from the panel.
    desk.click_on(Role::Switch, &device_text::LABEL_AUTO_SELECT.to_string());
    assert_eq!(desk.microphone("in.mic"), Some(None));
    assert!(on(&desk, &field(MIC, device_text::LABEL_AUTO_SELECT)) && desk.get(Role::ComboBox, &device).is_disabled());
    // The common settings hold what they held.
    assert_eq!((desk.config("AUTO_MIC_SELECT"), desk.config("SELECTED_MIC_DEVICE")), (json!(true), json!("Mic A")));
    // The node follows them again.
    save_offscreen_png(&desk.target, "accordion-own-device-panel.png");
    desk.click_on(Role::Button, &ng::settings::USE_COMMON.to_string());
    assert_eq!(desk.microphone("in.mic"), None);
    assert!(desk.find(Role::Button, &ng::settings::USE_COMMON.to_string()).is_none());
    desk.done();
}

#[test]
fn a_text_is_taken_with_enter_kept_with_its_problem_and_dropped_with_escape() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let held = |desk: &Desk| desk.node("tts.self").own_voice().map(str::to_owned);
    desk.edit_a_copy();
    desk.open(TTS);
    let voice = field(TTS, ng::settings::VOICE);
    desk.click_on(Role::TextInput, &voice);
    desk.select_all();
    desk.typed("reader-1");
    desk.frames(60);
    assert_eq!(held(&desk), None, "a text is not taken while it is typed");
    desk.key(Key::Enter);
    assert_eq!(held(&desk).as_deref(), Some("reader-1"));

    // A name out of the limits stays in the field, with the reason on the card.
    let long = "x".repeat(129);
    desk.typed(&long);
    desk.key(Key::Enter);
    assert_eq!(shown(&desk, Role::TextInput, &voice), format!("reader-1{long}"));
    let told = desk.get(Role::TextInput, &voice).description().map(str::to_owned);
    assert_eq!(told, Some(tts_text::VOICE_INVALID.to_string()));
    save_offscreen_png(&desk.target, "accordion-text-refused.png");
    desk.key(Key::Escape);
    desk.frames(3);
    assert_eq!(shown(&desk, Role::TextInput, &voice), "reader-1", "Escape brings the text of the node back");
    assert_eq!(focused_label(&desk.ctx), voice, "and the field keeps the keyboard");

    // Left with a changed text, the field takes it; emptied, the node reads without a recording.
    desk.select_all();
    desk.key(Key::Backspace);
    let label = desk.on_card("tts.self", 30.0, 60.0);
    desk.click(label);
    assert_eq!((held(&desk).as_deref(), shown(&desk, Role::TextInput, &voice).as_str()), (Some("none"), ""));
    desk.done();
}

#[test]
fn two_nodes_of_a_kind_hold_values_of_their_own_through_save_and_reopening() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    let common = ["DIRECT_VOICE_SETTINGS", "SELECTED_MIC_DEVICE", "AUTO_MIC_SELECT", "VOICE_SETTINGS"].map(|key| desk.config(key));
    // A workflow with two voice changers, saved before nodes held values.
    let mut plan = core.default_project().duplicate("二つの声".into());
    let second = plan.graph.duplicate_node("rvc.self", [0, 190]).unwrap();
    plan.graph.rename_node("rvc.self", "低い声").unwrap();
    plan.graph.rename_node(&second, "高い声").unwrap();
    let plan = core.save_project(plan).unwrap();
    desk.show_workflow("二つの声");
    desk.until("the workflow is shown", |desk| desk.app.node_graph().current_plan_id() == plan.id && desk.find(Role::Button, &show("高い声")).is_some());
    let pitch = |desk: &Desk, id: &str| desk.node(id).own_pitch();
    assert_eq!((pitch(&desk, "rvc.self"), pitch(&desk, &second)), (None, None));

    desk.open("低い声");
    let low = field("低い声", ng::settings::PITCH);
    desk.click_on(Role::SpinButton, &low);
    desk.select_all();
    desk.typed("-4");
    desk.key(Key::Enter);
    desk.click_on(Role::Button, &hide("低い声"));
    desk.open("高い声");
    let high = field("高い声", ng::settings::PITCH);
    desk.click_on(Role::SpinButton, &high);
    desk.select_all();
    desk.typed("7");
    // The last number is saved with the press on Save, before it has rested.
    desk.click_on(Role::Button, &flow_text::SAVE_PLAN.to_string());
    let read = || core.saved_projects().into_iter().find(|saved| saved.id == plan.id).unwrap();
    desk.until("the workflow is saved", |_| read().revision > plan.revision);
    let saved = read();
    let of = |project: &Project, id: &str| project.graph.nodes.iter().find(|node| node.id == id).unwrap().own_pitch();
    assert_eq!((of(&saved, "rvc.self"), of(&saved, &second)), (Some(-4), Some(7)));
    assert_eq!(["DIRECT_VOICE_SETTINGS", "SELECTED_MIC_DEVICE", "AUTO_MIC_SELECT", "VOICE_SETTINGS"].map(|key| desk.config(key)), common);

    // Another window over the same files.
    desk.app = desk.run.build_app();
    desk.ctx = Context::new(desk.app.theme().to_cpui_theme());
    desk.ctx.set_window_focused(true);
    desk.frames(4);
    desk.show_workflow("二つの声");
    desk.until("the workflow is shown again", |desk| desk.app.node_graph().current_plan_id() == plan.id && desk.find(Role::Button, &show("高い声")).is_some());
    for (card, label, held) in [("低い声", &low, "-4"), ("高い声", &high, "7")] {
        desk.open(card);
        assert_eq!(shown(&desk, Role::SpinButton, label), held);
        desk.click_on(Role::Button, &hide(card));
    }
    desk.done();
}

#[test]
fn an_applied_workflow_runs_with_its_nodes_values_and_the_common_settings_say_so() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    desk.open(MIC);
    desk.click_on(Role::Switch, &field(MIC, device_text::LABEL_AUTO_SELECT));
    let device = field(MIC, device_text::LABEL_DEVICE);
    desk.until("the device can be chosen", |desk| !desk.get(Role::ComboBox, &device).is_disabled());
    desk.click_on(Role::ComboBox, &device);
    desk.frames(20);
    desk.click_on(Role::ListBoxOption, "Mic B");
    let microphone = |core: &astarot_core::controller::Core| core.audio_devices().saved(astarot_core::controller::audio_devices::Source::Mic).name;
    assert_eq!(microphone(&core), "Mic A", "a draft changes nothing that runs");
    desk.click_on(Role::Button, &flow_text::SAVE_PLAN.to_string());
    desk.until("the workflow is saved", |desk| desk.find(Role::Button, &ng::APPLY_ROUTE.to_string()).is_some_and(|apply| !apply.is_disabled()));
    assert_eq!(microphone(&core), "Mic A", "nor does saving");
    desk.click_on(Role::Button, &ng::APPLY_ROUTE.to_string());
    desk.until("the workflow is applied", |_| core.active_project().is_some());
    desk.until("its microphone counts", |_| microphone(&core) == "Mic B");

    let name = core.active_project().unwrap().name;
    let notice = |items: &str| astarot_i18n::tr!(ng::settings::PAGE_NOTICE, name = name.as_str(), items = items).to_string();
    let microphone = notice(&device_text::SECTION_LABEL_MIC.to_string());
    desk.click_on(Role::Button, &ng::sidebar::SETTINGS.to_string());
    desk.until("the settings dialog opens", |desk| sidebar_dialog_open(&desk.ctx, ng::sidebar::SETTINGS));
    let mut page = |page, told: &str| {
        desk.app.settings_frame_mut().open_page(page);
        desk.frames(3);
        desk.labels().iter().any(|words| words == told)
    };
    assert!(page(PageId::Transcription, &microphone) && page(PageId::Device, &microphone));
    let engine = notice(&astarot_i18n::keys::voice_ui::engine::LABEL.to_string());
    assert!(!page(PageId::Tts, &engine), "its node reads with the engine of this page");
    // The node keeps its engine when the page gets another.
    core.config().update("VOICE_SETTINGS", |saved| {
        let mut saved = saved.clone();
        saved["japanese_engine"] = "voicevox".into();
        saved
    });
    assert!(page(PageId::Tts, &engine));
    save_offscreen_png(&desk.target, "accordion-page-notice.png");
    let any = astarot_i18n::tr!(ng::settings::PAGE_NOTICE, name = name.as_str(), items = "").to_string();
    let start = any.split('：').next().unwrap().to_owned();
    desk.app.settings_frame_mut().open_page(PageId::Rvc);
    desk.frames(3);
    assert!(!desk.labels().iter().any(|words| words.starts_with(&start)), "the voice changer's values are the common ones");

    desk.app.settings_frame_mut().open_page(PageId::Device);
    desk.frames(4);
    let open = astarot_i18n::tr!(ng::settings::OPEN_NODE, name = MIC).to_string();
    desk.click_on(Role::Button, &open);
    desk.frames(20);
    assert!(desk.app.is_graph_workspace());
    assert!(!sidebar_dialog_open(&desk.ctx, ng::sidebar::SETTINGS));
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Node("in.mic".into()));
    let device = desk.get(Role::ComboBox, &device_text::LABEL_DEVICE.to_string());
    assert!(device.description().unwrap_or_default().starts_with(&ng::settings::SOURCE_NODE.to_string()));
    desk.done();
}

#[test]
fn each_translation_holds_a_language_preset_that_the_card_the_panel_and_the_file_share() {
    use astarot_core::controller::messages::plan::node_values::TextSource;
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    let own = |desk: &Desk| ["tx.send", "tx.receive"].map(|id| desk.node(id).own_languages());
    let option = |desk: &Desk, tab: &str| format!("{tab} {}", astarot_ui::language_names::preset(&desk.project().languages_of(tab)));
    // Listening translates into your language.
    let heard = |desk: &Desk, tab: &str| format!("{tab} {}", astarot_ui::language_names::preset(&desk.project().languages_at(&desk.node("tx.receive"), tab)));
    let on_card = field(TRANSLATE, ng::LANGUAGE_TAB);
    let in_panel = ng::LANGUAGE_TAB.to_string();
    let choose = |desk: &mut Desk, field: &str, option: &str| {
        desk.click_on(Role::ComboBox, field);
        desk.frames(20);
        desk.click_on(Role::ListBoxOption, option);
        assert_eq!(shown(desk, Role::ComboBox, field), option);
    };
    desk.open(TRANSLATE);
    let two = option(&desk, "2");
    choose(&mut desk, &on_card, &two);
    assert_ne!(desk.app.node_graph().current_plan_id(), 0);
    assert_eq!((own(&desk), desk.project().tab.as_str()), ([Some("2"), None], "1"));
    save_offscreen_png(&desk.target, "accordion-preset-own.png");

    let body = desk.on_card("tx.send", 100.0, 100.0);
    desk.click(body);
    assert_eq!(shown(&desk, Role::ComboBox, &in_panel), option(&desk, "2"), "the panel shows the preset of the card");
    let custom = |desk: &Desk| desk.ctx.accessibility().nodes.iter()
        .filter(|(_, n)| n.role() == Role::Label && n.value() == Some(&ng::settings::SOURCE_CUSTOM.to_string())).count();
    assert_eq!(custom(&desk), 1, "only the preset has its own value");
    save_offscreen_png(&desk.target, "translation-custom-preset.png");
    let three = option(&desk, "3");
    choose(&mut desk, &in_panel, &three);
    assert_eq!(shown(&desk, Role::ComboBox, &on_card), three, "the card shows the preset of the panel");
    desk.click_on(Role::Button, &ng::settings::USE_WORKFLOW.to_string());
    assert_eq!((own(&desk)[0], shown(&desk, Role::ComboBox, &on_card)), (None, option(&desk, "1")));
    assert_eq!(custom(&desk), 0, "the preset follows the workflow again");
    desk.key(Key::Undo);
    desk.key(Key::Undo);
    assert_eq!((own(&desk)[0], shown(&desk, Role::ComboBox, &on_card)), (Some("2"), option(&desk, "2")), "each change is one edit of the workflow");

    // Another translation keeps its own beside it.
    desk.app.node_graph_mut().canvas.camera.pan_y -= 300.0;
    desk.frames(2);
    let body = desk.on_card("tx.receive", 142.0, 61.0);
    desk.click(body);
    assert_eq!(shown(&desk, Role::ComboBox, &in_panel), heard(&desk, "1"));
    assert_ne!(heard(&desk, "1"), option(&desk, "1"));
    let three = heard(&desk, "3");
    choose(&mut desk, &in_panel, &three);
    assert_eq!(own(&desk), [Some("2"), Some("3")]);

    // Saved, applied, and opened again over the same files.
    let name = desk.project().name;
    desk.click_on(Role::Button, &flow_text::SAVE_PLAN.to_string());
    desk.until("the workflow is saved", |desk| desk.find(Role::Button, &ng::APPLY_ROUTE.to_string()).is_some_and(|apply| !apply.is_disabled()));
    let saved = core.saved_projects().into_iter().find(|saved| saved.name == name).unwrap();
    assert_eq!(TextSource::ALL.map(|source| saved.preset_of(source)), ["2", "2", "3", "3"]);
    desk.click_on(Role::Button, &ng::APPLY_ROUTE.to_string());
    desk.until("the workflow is applied", |_| core.active_project().as_ref() == Some(&saved));
    assert_eq!(desk.config("SELECTED_TAB_NO"), json!("1"), "the common settings keep their preset");
    desk.app = desk.run.build_app();
    desk.ctx = Context::new(desk.app.theme().to_cpui_theme());
    desk.ctx.set_window_focused(true);
    desk.frames(4);
    desk.show_workflow(&name);
    desk.until("the workflow is shown again", |desk| desk.app.node_graph().current_plan_id() == saved.id && desk.find(Role::Button, &show(TRANSLATE)).is_some());
    desk.open(TRANSLATE);
    assert_eq!(shown(&desk, Role::ComboBox, &on_card), option(&desk, "2"));
    desk.done();
}

#[test]
fn undo_in_a_field_leaves_the_workflow_alone() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.edit_a_copy();
    desk.open(RVC);
    let place = desk.project().graph.coordinates()["rvc.self"];
    let label = desk.on_card("rvc.self", 30.0, 100.0);
    desk.drag(label, (label.0 + 40.0, label.1 + 30.0));
    let moved = desk.project().graph.coordinates()["rvc.self"];
    assert_ne!(moved, place);
    desk.click_on(Role::SpinButton, &field(RVC, ng::settings::PITCH));
    desk.key(Key::Undo);
    assert_eq!(desk.project().graph.coordinates()["rvc.self"], moved, "Undo is the field's while it has the keyboard");
    desk.key(Key::Escape);
    desk.key(Key::Undo);
    assert_eq!(desk.project().graph.coordinates()["rvc.self"], place, "and the graph's once it is left");
    desk.done();
}

#[test]
fn the_keyboard_opens_a_card_reaches_its_fields_and_comes_back() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let card = |desk: &Desk| focused_label(&desk.ctx);
    desk.app.node_graph_mut().canvas.request_focus_node("rvc.self".into());
    desk.frames(2);
    assert!(card(&desk).contains(RVC), "{}", card(&desk));
    desk.key(Key::Tab);
    assert_eq!(card(&desk), show(RVC));
    desk.key(Key::Enter);
    desk.frames(12);
    assert_eq!(card(&desk), hide(RVC));
    // The step down, the value, the step up.
    desk.key(Key::Tab);
    desk.key(Key::Tab);
    assert_eq!(card(&desk), field(RVC, ng::settings::PITCH));
    // The arrows are the field's: they step the value and move to no other card.
    desk.key(Key::Up);
    assert_eq!(shown(&desk, Role::SpinButton, &field(RVC, ng::settings::PITCH)), "1");
    desk.until("the node holds the step", |desk| desk.node("rvc.self").own_pitch() == Some(1));
    desk.key(Key::Tab);
    // The blend is at its least: its step down takes no keyboard.
    desk.key(Key::Tab);
    assert_eq!(card(&desk), field(RVC, ng::settings::BLEND));
    desk.key(Key::Escape);
    desk.frame();
    assert!(card(&desk).starts_with("07 "), "Escape leads back to the card: {}", card(&desk));
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
    desk.done();
}

#[test]
fn tab_goes_through_one_opened_card_at_a_time() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open_as_it_is(MIC);
    desk.open_as_it_is(RVC);
    let mut stops = Vec::new();
    for _ in 0..80 {
        desk.key(Key::Tab);
        stops.push(focused_label(&desk.ctx));
    }
    assert!(stops.contains(&field(RVC, ng::settings::PITCH)), "{stops:#?}");
    let mic = [hide(MIC), field(MIC, device_text::LABEL_AUTO_SELECT)];
    assert!(!stops.iter().any(|stop| mic.contains(stop)), "{stops:#?}");
    desk.done();
}

#[test]
fn the_pointer_is_a_hand_only_where_a_card_is_taken_hold_of() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let hand = |desk: &mut Desk, (x, y): (f32, f32)| {
        desk.ctx.input.pointer = Some(desk.on_card("rvc.self", x, y));
        desk.frame();
        desk.now += Duration::from_millis(16);
        desk.ctx.input.time = Some(desk.now);
        let shape = desk.ctx.frame(&mut desk.target, &mut desk.app).cursor;
        matches!(shape, CursorIcon::Grab | CursorIcon::Grabbing)
    };
    desk.go_to(&show(RVC));
    let (switch, right) = (CARD_WIDTH - 33., CARD_WIDTH - 12.);
    for (at, holds) in [
        ((3., 2.), true), ((100., 20.), true), ((100., 38.), true), ((200., 3.), true), ((right, 3.), true),
        ((switch, 20.), false), ((100., 44.), false), ((100., 90.), false), ((CARD_WIDTH - 4., 3.), false), ((-20., 20.), false), ((100., -6.), false),
    ] {
        assert_eq!(hand(&mut desk, at), holds, "{at:?}");
    }
    // While it is moved the hand is closed, and nothing else has it.
    let name = desk.on_card("rvc.self", 100., 20.);
    desk.ctx.input.pointer = Some(name);
    (desk.ctx.input.pressed, desk.ctx.input.down) = (true, true);
    desk.frame();
    desk.ctx.input.pressed = false;
    desk.ctx.input.pointer = Some((name.0 + 40., name.1 + 40.));
    desk.frame();
    assert_eq!(desk.ctx.frame(&mut desk.target, &mut desk.app).cursor, CursorIcon::Grabbing);
    desk.done();
}

#[test]
fn an_opened_card_shows_what_can_only_be_read_there() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let rows = |desk: &Desk| {
        let words: Vec<_> = desk.ctx.accessibility().nodes.iter().filter(|(_, n)| n.role() == Role::Label).filter_map(|(_, n)| Some((n.label().or(n.value())?.to_owned(), n.bounds()?))).collect();
        [("モデル", "モデル未選択"), ("処理デバイス", "GPU/Auto")].map(|row| [row.0, row.1].map(|text| words.iter().find(|(word, _)| word == text).map(|(_, place)| *place)))
    };
    // The profile of the tests has a server of its own. Here the app runs the model.
    let config = Arc::clone(desk.run.realtime.backend().core().config());
    config.update("REALTIME_ASR_SETTINGS", |saved| {
        let mut saved = saved.clone();
        saved["server"] = "bundled".into();
        saved
    });
    desk.go_to(&show(ASR));
    assert_eq!(rows(&desk), [[None; 2]; 2], "a closed card keeps them to itself");
    desk.open_as_it_is(ASR);
    desk.until("the card has read it", |desk| rows(desk)[1][1].is_some());
    let rows = rows(&desk).map(|row| row.map(|place| place.expect("each has its name and its value")));
    let (left, top) = desk.on_card("asr.mic", 0., CARD_HEADER_HEIGHT);
    for [name, value] in rows {
        // The name starts every row and the value ends it, on one line inside the card.
        assert!((name.x0 as f32 - left - 14.).abs() < 1. && (left + CARD_WIDTH - 14. - value.x1 as f32).abs() < 1., "{name:?} {value:?}");
        assert!(name.x1 < value.x0 && name.y0 < value.y1 && value.y0 < name.y1 && name.y0 as f32 > top, "{name:?} {value:?}");
    }
    assert!(rows[0][0].y1 <= rows[1][0].y0, "{rows:?}");
    desk.done();
}

#[test]
fn two_presses_in_a_row_on_the_handle_change_nothing_under_it() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.edit_a_copy();
    desk.go_to(&show(RVC));
    let untouched = |desk: &Desk, what: &str| {
        let graph = desk.app.node_graph();
        assert_eq!((graph.selected_node_id(), &graph.drawer), (None, &DetailDrawer::Closed), "{what}");
        assert!(!graph.add_dialog.is_open() && graph.canvas.inline_rename.is_none(), "{what}");
        assert_eq!(desk.node("rvc.self").own_pitch(), None, "{what}");
    };
    // The step up of the pitch comes to stand where the handle was.
    let handle = Desk::center(&desk.get(Role::Button, &show(RVC)));
    desk.click(handle);
    desk.click(handle);
    desk.past_a_second_press();
    assert!(desk.find(Role::Button, &hide(RVC)).is_some(), "one press of the two opened it");
    untouched(&desk, "the second press while it opened");
    desk.click(handle);
    desk.until("a later press there is one on the setting", |desk| desk.node("rvc.self").own_pitch() == Some(1));
    desk.click_on(Role::Button, &ng::UNDO.to_string());
    // Under a closed card is the canvas, where two presses add a node.
    let handle = Desk::center(&desk.get(Role::Button, &hide(RVC)));
    desk.tap_twice(handle);
    desk.past_a_second_press();
    assert!(desk.find(Role::Button, &show(RVC)).is_some());
    untouched(&desk, "the second press while it closed");
    desk.tap_twice(handle);
    assert!(desk.app.node_graph().add_dialog.is_open(), "later presses there are what they always were");
    desk.done();
}

#[test]
fn the_settings_slide_open_and_take_nothing_more_once_they_are_closing() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for moves in [true, false] {
        let mut desk = Desk::with_motion(1280.0, 720.0, 100, moves);
        desk.go_to(&show(MIC));
        let auto = field(MIC, device_text::LABEL_AUTO_SELECT);
        let closing = |desk: &Desk| desk.find(Role::Switch, &auto).map(|node| node.is_disabled());
        // The press ends two frames before these are read, and the slide takes twelve.
        desk.click_on(Role::Button, &show(MIC));
        assert_eq!(closing(&desk), Some(false), "an opening card takes presses at once");
        desk.frames(14);
        let before = on(&desk, &auto);
        let at = Desk::center(&desk.get(Role::Switch, &auto));
        desk.click_on(Role::Button, &hide(MIC));
        assert_eq!(closing(&desk), moves.then_some(true), "without motion the settings are gone at once");
        if moves {
            desk.click(at);
        }
        desk.frames(14);
        assert_eq!(closing(&desk), None);
        desk.open_as_it_is(MIC);
        assert_eq!(on(&desk, &auto), before, "a press on a closing setting changed it");
        desk.done();
    }
}

#[test]
fn all_settings_under_a_card_opens_the_details_of_its_node() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for keyboard in [false, true] {
        let mut desk = Desk::new();
        desk.open(OUTPUT);
        let all = field(OUTPUT, ng::settings::ALL);
        assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
        if keyboard {
            for _ in 0..80 {
                if focused_label(&desk.ctx) == all {
                    break;
                }
                desk.key(Key::Tab);
            }
            assert_eq!(focused_label(&desk.ctx), all);
            desk.key(Key::Enter);
        } else {
            desk.click_on(Role::Button, &all);
        }
        desk.frames(3);
        let graph = desk.app.node_graph();
        assert_eq!((graph.selected_node_id(), &graph.drawer), (Some("out.audio"), &DetailDrawer::Node("out.audio".into())));
        assert!(desk.find(Role::Button, &hide(OUTPUT)).is_some(), "the card stays open");
        desk.done();
    }
}

#[test]
fn a_card_opened_with_the_keyboard_comes_into_view() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for keyboard in [true, false] {
        let mut desk = Desk::new();
        desk.open(RVC);
        desk.click_on(Role::Button, &hide(RVC));
        // The card stands at the lower edge, with room for no setting.
        let view = desk.app.node_graph().canvas.viewport;
        let below = view.y + view.h - desk.on_card("rvc.self", 0.0, 106.0).1;
        desk.app.node_graph_mut().canvas.camera.pan_y += below - 2.0;
        desk.frames(2);
        let before = desk.camera();
        if keyboard {
            desk.app.node_graph_mut().canvas.request_focus_node("rvc.self".into());
            desk.frames(2);
            desk.key(Key::Tab);
            desk.key(Key::Enter);
        } else {
            desk.click_on(Role::Button, &show(RVC));
        }
        desk.frames(12);
        let bottom = desk.get(Role::SpinButton, &field(RVC, ng::settings::BLEND)).bounds().unwrap().y1 as f32;
        assert_eq!((bottom <= view.y + view.h, desk.camera() == before), (keyboard, !keyboard), "{bottom}");
        desk.done();
    }
}

#[test]
fn what_was_typed_stays_in_the_field_while_the_graph_zooms() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open(TTS);
    let voice = field(TTS, ng::settings::VOICE);
    desk.click_on(Role::TextInput, &voice);
    desk.typed("reader-2");
    desk.app.node_graph_mut().canvas.camera.zoom = LOD_DETAIL_THRESHOLD - 0.05;
    desk.frames(3);
    assert_eq!(shown(&desk, Role::TextInput, &voice), "reader-2");
    desk.key(Key::Enter);
    assert_eq!(desk.node("tts.self").own_voice(), Some("reader-2"));
    desk.done();
}

#[test]
fn a_switch_of_the_route_on_the_card_is_the_one_in_the_panel() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    // A saved legacy 4-translate workflow carries a dedicated `tx.speaker` node whose card and
    // detail panel share the route's translate switch.
    let mut legacy = core.default_project().duplicate("旧4翻訳".into());
    for node in &mut legacy.graph.nodes {
        if node.id == "tx.receive" {
            node.id = "tx.speaker".into();
            node.settings.insert("route".into(), json!("speaker_caption"));
        }
    }
    for edge in &mut legacy.graph.edges {
        if edge.from[0] == "tx.receive" { edge.from[0] = "tx.speaker".into(); }
        if edge.to[0] == "tx.receive" { edge.to[0] = "tx.speaker".into(); }
    }
    legacy.graph.edges.retain(|e| !(e.from[0] == "in.ocr" && e.to[0] == "tx.speaker"));
    core.save_project(legacy).unwrap();
    desk.app = desk.run.build_app();
    desk.ctx = Context::new(desk.app.theme().to_cpui_theme());
    desk.ctx.set_window_focused(true);
    desk.frames(4);
    desk.show_workflow("旧4翻訳");
    let chevron = desk.on_card("tx.speaker", 262.0, 90.0);
    desk.click(chevron);
    desk.past_a_second_press();
    let on_card = field(TRANSLATE, ng::settings::TRANSLATE);
    let first = on(&desk, &on_card);
    desk.click_on(Role::Switch, &on_card);
    assert_eq!((on(&desk, &on_card), desk.project().routes.get("speaker_caption").translate), (!first, !first));
    let body = desk.on_card("tx.speaker", 142.0, 61.0);
    desk.click(body);
    let in_panel = ng::ROUTE_TRANSLATE.to_string();
    assert_eq!(on(&desk, &in_panel), !first);
    desk.click_on(Role::Switch, &in_panel);
    assert_eq!(on(&desk, &on_card), first);
    desk.done();
}

#[test]
fn the_foot_of_the_details_starts_a_wire_from_the_node_without_a_drag() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.edit_a_copy();
    let body = desk.on_card("in.mic", 142.0, 62.0);
    desk.click(body);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Node("in.mic".into()));
    // The details hold more than the window shows: the button comes into view with the keyboard.
    let connect = ng::stage2::KEYBOARD_WIRE_BUTTON.to_string();
    for _ in 0..80 {
        if focused_label(&desk.ctx) == connect { break; }
        desk.key(Key::Tab);
    }
    assert_eq!(focused_label(&desk.ctx), connect);
    desk.key(Key::Enter);
    desk.frames(3);
    let graph = desk.app.node_graph();
    assert_eq!(graph.drawer, DetailDrawer::Closed, "the graph with the ports is in view");
    assert!(graph.canvas.keyboard_wire.is_some());
    desk.key(Key::Escape);
    assert!(desk.app.node_graph().canvas.keyboard_wire.is_none());
    desk.done();
}

#[test]
fn large_text_and_a_narrow_window_keep_every_field_in_its_card() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for (width, height, scaling) in [(1280.0, 720.0, 200), (900.0, 640.0, 100), (700.0, 640.0, 150)] {
        let mut desk = Desk::sized(width, height, scaling);
        // Names are shorter where the text is large: the same card in another word.
        let name = desk.labels().into_iter().find(|label| [RVC, "声質変換"].map(show).contains(label)).expect("the voice changer");
        desk.go_to(&name);
        desk.click_on(Role::Button, &name);
        desk.frames(12);
        let fields = |desk: &Desk| desk.ctx.accessibility().nodes.iter()
            .filter(|(_, node)| node.role() == Role::SpinButton).filter_map(|(_, node)| node.bounds()).collect::<Vec<_>>();
        let viewport = desk.app.node_graph().canvas.viewport;
        let bottom = f64::from(viewport.y + viewport.h);
        let initial = fields(&desk);
        assert_eq!(initial.len(), 5, "{width} at {scaling}%");
        // Pointer expansion leaves the camera in place. The original pitch and index
        // fields must still fit there. Keyboard expansion brings the taller card into view.
        let (left, top) = desk.on_card("rvc.self", 0.0, 74.0);
        let mut above = f64::from(top);
        for bounds in &initial[..2] {
            assert!(bounds.y0 >= above && bounds.x0 >= f64::from(left) && bounds.x1 <= f64::from(left + 284.0));
            assert!(bounds.y1 <= bottom && bounds.y1 - bounds.y0 >= 24.0);
            above = bounds.y1;
        }
        desk.done();
        let mut desk = Desk::sized(width, height, scaling);
        desk.go_to(&name);
        desk.app.node_graph_mut().canvas.request_focus_node("rvc.self".into());
        desk.frames(2);
        desk.key(Key::Tab);
        desk.key(Key::Enter);
        desk.frames(12);
        let fields = fields(&desk);
        assert_eq!(fields.len(), 5);
        assert!(fields[0].y0 >= f64::from(viewport.y), "{viewport:?} {fields:?}");
        let (left, top) = desk.on_card("rvc.self", 0.0, 74.0);
        let mut above = f64::from(top);
        for bounds in fields {
            let what = format!("{width} at {scaling}%: {bounds:?} in {left}, {top}");
            assert!(bounds.y0 >= above && bounds.x0 >= f64::from(left) && bounds.x1 <= f64::from(left + 284.0), "{what}");
            assert!(bounds.y1 <= f64::from(viewport.y + viewport.h) && bounds.y1 - bounds.y0 >= 24.0, "{what}");
            above = bounds.y1;
        }
        desk.done();
    }
}

/// Applies a workflow whose nodes, renamed, hold `devices` (node, name, device), while another
/// workflow is on the screen.
fn apply_with_devices(desk: &mut Desk, devices: Vec<(&str, &str, Saved)>) -> Project {
    let core = Arc::clone(desk.run.realtime.backend().core());
    let mut plan = core.default_project().duplicate("ヘッドセット".into());
    for (id, name, device) in devices {
        plan.graph.rename_node(id, name).unwrap();
        assert!(plan.graph.nodes.iter_mut().find(|node| node.id == id).unwrap().set_own(&NodeValue::Capture(device)));
    }
    let plan = core.save_project(plan).unwrap();
    assert!(core.select_project(plan.clone(), core.delivery_epoch()));
    desk.until("the workflow is listed", |desk| desk.workflow("ヘッドセット").is_some());
    assert_eq!(desk.app.node_graph().current_plan_id(), 0);
    plan
}

/// The Speech recognition page over an applied workflow whose microphone node holds `device`.
fn recognition_page_over(desk: &mut Desk, device: Saved) -> Project {
    let plan = apply_with_devices(desk, vec![("in.mic", "会議のマイク", device)]);
    desk.app.open_common_settings();
    desk.app.settings_frame_mut().open_page(PageId::Transcription);
    desk.frames(4);
    plan
}

fn open_device_page() -> String {
    astarot_i18n::tr!(astarot_i18n::keys::config_page::page_link::OPEN, page = PageId::Device.label().to_string()).to_string()
}

#[test]
fn a_microphone_missing_from_a_node_leads_to_that_node_and_not_to_the_device_page() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let plan = recognition_page_over(&mut desk, Saved { host: support::AUDIO_SYSTEM.into(), name: "Mic C".into(), id: "endpoint-Mic C".into(), auto: false });
    save_offscreen_png(&desk.target, "node-mic-missing.png");
    assert!(desk.labels().contains(&astarot_i18n::tr!(ng::settings::MIC_MISSING, name = "ヘッドセット").to_string()), "{:#?}", desk.labels());
    assert!(!desk.labels().contains(&device_text::mic_host_device::DISCONNECTED.to_string()));
    assert!(desk.find(Role::Button, &open_device_page()).is_none(), "nothing there changes the node");

    desk.click_on(Role::Button, &astarot_i18n::tr!(ng::settings::OPEN_NODE, name = "会議のマイク").to_string());
    desk.frames(20);
    save_offscreen_png(&desk.target, "node-mic-opened.png");
    assert!(desk.app.is_graph_workspace());
    let graph = desk.app.node_graph();
    assert_eq!((graph.current_plan_id(), graph.selected_node_id(), &graph.drawer), (plan.id, Some("in.mic"), &DetailDrawer::Node("in.mic".into())));
    desk.done();
}

#[test]
fn a_microphone_node_that_follows_the_default_did_not_choose_the_missing_one() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::over(Arc::new(support::NoAudio), 1280.0, 720.0, 100, false);
    recognition_page_over(&mut desk, Saved { auto: true, ..Saved::default() });
    assert!(desk.labels().contains(&astarot_i18n::keys::cpui::first_run::BRIDGE_MIC_MISSING.to_string()), "{:#?}", desk.labels());
    assert!(desk.find(Role::Button, &open_device_page()).is_some());
    desk.done();
}

#[test]
fn the_setup_leads_from_a_missing_device_to_the_node_that_chose_it() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let device = |name: &str, id: &str| Saved { host: support::AUDIO_SYSTEM.into(), name: name.into(), id: id.into(), auto: false };
    let node_button = |name: &str| astarot_i18n::tr!(ng::settings::OPEN_NODE, name = name).to_string();
    let mic_missing = astarot_i18n::tr!(ng::settings::MIC_MISSING, name = "ヘッドセット").to_string();
    let speaker_missing = astarot_i18n::tr!(ng::settings::SPEAKER_MISSING, name = "ヘッドセット").to_string();
    let (mic, speaker) = (device("Mic B", "mic:Windows WASAPI:endpoint-Mic B"), device("Speaker B", "speaker:0:endpoint-Speaker B"));
    for (gone, mic, speaker, words, found) in [
        ("in.mic", device("Mic C", "mic:Windows WASAPI:gone"), speaker, mic_missing, "スピーカー: Speaker B"),
        ("in.speaker", mic, device("Headset", "pipewire:gone"), speaker_missing, "マイク: Mic B"),
    ] {
        let mut desk = Desk::over(Arc::new(Devices), 1280.0, 1500.0, 100, false);
        let plan = apply_with_devices(&mut desk, vec![("in.mic", "会議のマイク", mic), ("in.speaker", "ゲームの音", speaker)]);
        let (name, other) = if gone == "in.mic" { ("会議のマイク", "ゲームの音") } else { ("ゲームの音", "会議のマイク") };
        desk.app.first_run_mut().open_checklist();
        // From the workflow on the screen, and then from the settings, by the way back to the setup.
        for from in ["workflow", "settings"] {
            if from == "settings" {
                desk.app.open_common_settings();
                desk.frames(4);
                desk.click_on(Role::Button, &astarot_i18n::keys::cpui::safeguard::RETURN_SETUP.to_string());
            }
            desk.frames(4);
            desk.expand_setup_devices();
            save_offscreen_png(&desk.target, &format!("setup-{gone}-{from}.png"));
            assert!(desk.labels().iter().any(|label| label.ends_with(&words)), "{:#?}", desk.labels());
            assert!(desk.labels().contains(&found.to_owned()), "{:#?}", desk.labels());
            assert!(desk.find(Role::Button, &node_button(other)).is_none(), "its device is connected");

            desk.click_on(Role::Button, &node_button(name));
            desk.frames(20);
            save_offscreen_png(&desk.target, &format!("setup-{gone}-{from}-opened.png"));
            assert!(!desk.app.first_run_mut().is_open());
            assert!(desk.app.is_graph_workspace());
            let graph = desk.app.node_graph();
            assert_eq!((graph.current_plan_id(), graph.selected_node_id(), &graph.drawer), (plan.id, Some(gone), &DetailDrawer::Node(gone.into())));
        }
        desk.done();
    }
}

#[test]
fn a_long_node_name_stays_inside_the_setup_and_is_read_whole() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::over(Arc::new(Devices), 870.0, 720.0, 150, false);
    desk.click_on(Role::Button, &ng::sidebar::EXPAND.to_string());
    let name = "会議のときにヘッドセットと一緒に使っているほうのマイク（二本目）";
    apply_with_devices(&mut desk, vec![("in.mic", name, Saved { name: "Mic C".into(), id: "mic:Windows WASAPI:gone".into(), ..Saved::default() })]);
    desk.app.first_run_mut().open_checklist();
    desk.frames(6);
    desk.expand_setup_devices();
    save_offscreen_png(&desk.target, "setup-long-name.png");
    let button = desk.get(Role::Button, &astarot_i18n::tr!(ng::settings::OPEN_NODE, name = name).to_string()).bounds().unwrap();
    let setup = desk.get(Role::Dialog, &astarot_i18n::keys::first_run_setup::TITLE.to_string()).bounds().unwrap();
    assert!(setup.x0 < button.x0 && button.x1 < setup.x1, "{button:?} in {setup:?}");
    desk.done();
}

fn chat_with_speech(desk: &mut Desk) -> String {
    let core = desk.run.realtime.backend().core().clone();
    let mut p = core.default_project().duplicate("空のワークフロー".into());
    p.graph = Default::default();
    let input = p.graph.add_node("core.chat", [30, 140]).unwrap();
    let output = p.graph.add_node("core.tts.speechcpp", [560, 310]).unwrap();
    p.graph.connect_ports(&input, "text", &output, "text").unwrap();
    p.sync_runtime_from_graph();
    let p = core.save_project(p).unwrap();
    desk.show_workflow(&p.name);
    desk.until("the workflow opens", |desk| desk.app.node_graph().current_plan_id() == p.id);
    desk.frames(5);
    desk.app.node_graph_mut().canvas.camera = Camera { zoom: 1., pan_x: 60., pan_y: 40. };
    desk.frames(4);
    output
}

#[test]
fn newly_wired_chatbox_switch_asks_before_enabling() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::sized(1480., 1010., 100);
    let speech = chat_with_speech(&mut desk);
    let slot = desk.on_card(&speech, 0., -220.);
    desk.app.node_graph_mut().canvas.placing_kind = Some("core.chatbox".into());
    desk.ctx.input.pointer = Some(slot);
    desk.frames(3);
    desk.click(slot);
    let id = desk.app.node_graph().selected_node_id().unwrap().to_owned();
    let p = desk.project();
    let input = p.graph.nodes.iter().find(|n| n.kind == "core.chat").unwrap();
    let from = port_screen_pos(&desk.app, &p, &input.id, PortDirection::Out, "text");
    let to = port_screen_pos(&desk.app, &p, &id, PortDirection::In, "text");
    desk.drag(from, to);
    assert!(desk.project().graph.edges.iter().any(|e| e.to[0] == id));
    for quick in [false, true] {
        let at = desk.on_card(&id, CARD_WIDTH - 30., CARD_HEADER_HEIGHT * 0.5);
        if quick {
            desk.ctx.input.pointer = Some(at);
            desk.frame();
            (desk.ctx.input.pressed, desk.ctx.input.released) = (true, true);
            desk.frame();
            (desk.ctx.input.pressed, desk.ctx.input.released) = (false, false);
        } else {
            desk.click(at);
        }
        desk.frames(3);
        save_offscreen_png(&desk.target, &format!("chat-{quick}.png"));
        assert!(!desk.node(&id).consent_confirmed());
        assert_eq!(desk.app.node_graph().pending_consent.as_ref().map(|c| &c.node_id), Some(&id), "quick {quick}");
        desk.key(Key::Escape);
        assert!(desk.app.node_graph().pending_consent.is_none());
        assert!(!desk.project().graph.node_is_enabled(&id, &desk.project().routes));
    }
    desk.done();
}
