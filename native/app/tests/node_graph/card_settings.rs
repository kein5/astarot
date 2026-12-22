//! The accordion of the node cards: a node's main settings, on its card and in its detail panel,
//! over a real core.

use super::*;
use astarot_audio_routing::graph::OutputOption;
use astarot_audio_routing::manager::DeviceBackend;
use astarot_audio_routing::platform::AudioPlatform;
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::virtual_mic::CableDevices;
use astarot_i18n::keys::config_page::device as device_text;
use astarot_i18n::keys::cpui::settings::tts as tts_text;
use astarot_i18n::keys::voice as voice_text;
use astarot_ui::node_graph::canvas::Camera;
use cpui::accesskit::{Node, Toggled};
use cpui::Shortcut;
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
        let run = TestRealtime::with_options(|options| options.services.audio = Arc::new(Devices));
        run.realtime.backend().core().config().set("UI_SCALING", json!(scaling)).unwrap();
        let app = run.build_app();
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
        self.frames(12);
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
        let label = ng::DUPLICATE_PLAN.to_string();
        self.click_on(Role::Button, &label);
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
const TTS: &str = "テキスト読み上げ（TTS）";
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

    desk.open_as_it_is(MIC);
    save_offscreen_png(&desk.target, "accordion-open-fit.png");
    assert_eq!(desk.camera(), before);
    assert_eq!(Desk::center(&desk.get(Role::Button, &hide(MIC))), chevron, "a second press there closes it again");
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
    let pitch = desk.get(Role::SpinButton, &field(RVC, ng::settings::PITCH));
    let bounds = pitch.bounds().unwrap();
    desk.click((bounds.x1 as f32 + 18.0 * before.zoom, Desk::center(&pitch).1));
    desk.until("the pitch is saved", |desk| desk.config("DIRECT_VOICE_SETTINGS")["rvc_pitch"] == json!(1));

    let device = field(OUTPUT, voice_text::OUTPUT_DEVICE);
    desk.until("the outputs are listed", |desk| !desk.get(Role::ComboBox, &device).is_disabled());
    desk.click_on(Role::ComboBox, &device);
    desk.frames(20);
    let option = desk.get(Role::ListBoxOption, "Monitor").bounds().unwrap();
    assert!(option.y1 - option.y0 >= 24.0, "{option:?}");
    desk.click_on(Role::ListBoxOption, "Monitor");
    desk.until("the output is saved", |desk| desk.config("VOICE_SETTINGS")["output_device"] == json!("out-b"));
    assert_eq!(desk.camera(), before);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
    desk.done();
}

#[test]
fn only_nodes_with_main_settings_have_a_chevron() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let desk = Desk::new();
    let mut names: Vec<String> = desk.labels().into_iter().filter(|label| label.ends_with("の設定を開く")).collect();
    names.dedup();
    let expected = [MIC, TRANSLATE, TTS, RVC, OUTPUT, "スピーカー聞き取り", TRANSLATE].map(show);
    assert_eq!(names, expected);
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
    assert_eq!(desk.project().graph.coordinates()["in.mic"], [place[0] + 50, place[1] + 40]);
    let label = desk.on_card("in.mic", 30.0, 164.0);
    desk.click(label);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Node("in.mic".into()));
    desk.done();
}

#[test]
fn a_stepper_saves_one_change_that_the_panel_shows_and_the_panel_changes_the_card() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let pitch = |desk: &Desk| desk.config("DIRECT_VOICE_SETTINGS")["rvc_pitch"].clone();
    desk.open(RVC);
    let (on_card, in_panel) = (field(RVC, ng::settings::PITCH), ng::settings::PITCH.to_string());
    assert_eq!(shown(&desk, Role::SpinButton, &on_card), "0");
    let node = desk.get(Role::SpinButton, &on_card);
    let plus = (node.bounds().unwrap().x1 as f32 + 18.0, Desk::center(&node).1);
    desk.click(plus);
    desk.click(plus);
    assert_eq!(shown(&desk, Role::SpinButton, &on_card), "2");
    assert_ne!(pitch(&desk), json!(2), "steps are held for a moment, to be saved together");
    desk.until("the pitch is saved", |desk| pitch(desk) == json!(2));
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);

    let body = desk.on_card("rvc.self", 100.0, 100.0);
    desk.click(body);
    assert_eq!(shown(&desk, Role::SpinButton, &in_panel), "2", "the panel shows the value of the card");
    save_offscreen_png(&desk.target, "accordion-and-panel-pitch.png");

    // The same value from the panel, typed.
    desk.click_on(Role::SpinButton, &in_panel);
    desk.ctx.input.push_shortcut(Shortcut::command('a'));
    desk.frame();
    desk.ctx.input.shortcuts.clear();
    desk.typed("-5");
    desk.key(Key::Enter);
    desk.until("the panel's pitch is saved", |desk| pitch(desk) == json!(-5));
    assert_eq!(shown(&desk, Role::SpinButton, &on_card), "-5", "the card shows the value of the panel");
    // Nothing of the workflow changed.
    assert_eq!(desk.app.node_graph().current_plan_id(), 0);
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
        desk.ctx.input.push_shortcut(Shortcut::command('a'));
        desk.frame();
        desk.ctx.input.shortcuts.clear();
        if typed.is_empty() { desk.key(Key::Backspace) } else { desk.typed(typed) }
        assert_eq!(desk.get(Role::SpinButton, &pitch).value(), Some(typed));
        desk.key(Key::Enter);
        desk.frames(2);
        assert_eq!(desk.get(Role::SpinButton, &pitch).value(), Some(held), "{typed:?}");
    }
    desk.until("the last number is saved", |desk| desk.config("DIRECT_VOICE_SETTINGS")["rvc_pitch"] == json!(3));
    // The field still has the keyboard.
    desk.key(Key::Up);
    assert_eq!(shown(&desk, Role::SpinButton, &pitch), "4");
    desk.done();
}

#[test]
fn a_device_chosen_on_the_card_is_the_saved_one_and_the_panels() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open(MIC);
    let device = field(MIC, device_text::LABEL_DEVICE);
    desk.click_on(Role::Switch, &field(MIC, device_text::LABEL_AUTO_SELECT));
    desk.until("the device can be chosen", |desk| !desk.get(Role::ComboBox, &device).is_disabled());
    assert_eq!(desk.config("AUTO_MIC_SELECT"), json!(false));
    assert_eq!(shown(&desk, Role::ComboBox, &device), "Mic A");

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
    desk.until("the device is saved", |desk| desk.config("SELECTED_MIC_DEVICE") == json!("Mic B"));
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed, "a press in the list is not one on the graph");
    desk.until("the card shows it", |desk| shown(desk, Role::ComboBox, &device) == "Mic B");

    let body = desk.on_card("in.mic", 100.0, 100.0);
    desk.click(body);
    assert_eq!(shown(&desk, Role::ComboBox, &device_text::LABEL_DEVICE.to_string()), "Mic B");
    // Back to the core's choice, from the panel.
    desk.click_on(Role::Switch, &device_text::LABEL_AUTO_SELECT.to_string());
    desk.until("the choice is the core's again", |desk| desk.config("AUTO_MIC_SELECT") == json!(true));
    desk.until("the card shows it", |desk| on(desk, &field(MIC, device_text::LABEL_AUTO_SELECT)) && desk.get(Role::ComboBox, &device).is_disabled());
    desk.done();
}

#[test]
fn an_output_chosen_on_the_card_is_the_saved_one() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open(OUTPUT);
    let device = field(OUTPUT, voice_text::OUTPUT_DEVICE);
    desk.until("the outputs are listed", |desk| !desk.get(Role::ComboBox, &device).is_disabled());
    desk.click_on(Role::ComboBox, &device);
    desk.frames(20);
    desk.click_on(Role::ListBoxOption, "Monitor");
    desk.until("the output is saved", |desk| desk.config("VOICE_SETTINGS")["output_device"] == json!("out-b"));
    assert_eq!(shown(&desk, Role::ComboBox, &device), "Monitor");
    desk.done();
}

#[test]
fn a_text_is_saved_with_enter_kept_with_its_problem_and_dropped_with_escape() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let saved = |desk: &Desk| desk.config("VOICE_SETTINGS")["japanese_voice"].as_str().unwrap_or_default().to_owned();
    desk.open(TTS);
    let voice = field(TTS, ng::settings::VOICE);
    let first = saved(&desk);
    desk.click_on(Role::TextInput, &voice);
    desk.typed("reader-1");
    desk.frames(60);
    assert_eq!(saved(&desk), first, "a text is not saved while it is typed");
    desk.key(Key::Enter);
    desk.until("the voice is saved", |desk| saved(desk) == "reader-1");

    // A name the core would refuse stays in the field, with the reason on the card.
    let long = "x".repeat(129);
    desk.typed(&long);
    desk.key(Key::Enter);
    assert_eq!(shown(&desk, Role::TextInput, &voice), format!("reader-1{long}"));
    let told = desk.get(Role::TextInput, &voice).description().map(str::to_owned);
    assert_eq!(told, Some(tts_text::VOICE_INVALID.to_string()));
    save_offscreen_png(&desk.target, "accordion-text-refused.png");
    desk.key(Key::Escape);
    desk.frames(3);
    assert_eq!(shown(&desk, Role::TextInput, &voice), "reader-1", "Escape brings the saved text back");
    assert_eq!(focused_label(&desk.ctx), voice, "and the field keeps the keyboard");

    // Left with a changed text, the field saves it; emptied, it saves none.
    desk.ctx.input.push_shortcut(Shortcut::command('a'));
    desk.frame();
    desk.ctx.input.shortcuts.clear();
    desk.key(Key::Backspace);
    let label = desk.on_card("tts.self", 30.0, 60.0);
    desk.click(label);
    desk.until("no voice is saved", |desk| saved(desk) != "reader-1");
    assert_eq!(shown(&desk, Role::TextInput, &voice), "");
    desk.done();
}

#[test]
fn a_setting_of_the_workflow_is_the_panels_edit_with_undo() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.open(TRANSLATE);
    let preset = field(TRANSLATE, ng::LANGUAGE_TAB);
    // The default workflow is not edited here either.
    assert!(desk.get(Role::ComboBox, &preset).is_disabled());
    assert_eq!(desk.get(Role::ComboBox, &preset).description(), Some(ng::settings::READ_ONLY.to_string().as_str()));
    desk.click_on(Role::Button, &hide(TRANSLATE));

    desk.edit_a_copy();
    assert!(desk.find(Role::ComboBox, &preset).is_none(), "each workflow has its own opened cards");
    desk.open(TRANSLATE);
    desk.click_on(Role::ComboBox, &preset);
    desk.frames(20);
    let second = format!("2 {}", desk.project().languages_of("2"));
    desk.click_on(Role::ListBoxOption, &second);
    assert_eq!(desk.project().tab, "2");
    assert_eq!(shown(&desk, Role::ComboBox, &preset), second);

    let body = desk.on_card("tx.mic", 100.0, 100.0);
    desk.click(body);
    let tab = astarot_i18n::tr!(astarot_i18n::keys::vr_panel::language::PRESET_NUMBER, n = "2").to_string();
    assert_eq!(desk.get(Role::Button, &tab).toggled(), Some(Toggled::True), "the panel shows the preset of the card");
    let tab = astarot_i18n::tr!(astarot_i18n::keys::vr_panel::language::PRESET_NUMBER, n = "3").to_string();
    desk.click_on(Role::Button, &tab);
    assert_eq!(desk.project().tab, "3");
    assert!(shown(&desk, Role::ComboBox, &preset).starts_with("3 "), "the card shows the preset of the panel");
    desk.key(Key::Undo);
    assert_eq!(desk.project().tab, "2");
    desk.key(Key::Undo);
    assert_eq!(desk.project().tab, "1", "the change of the card is one edit of the workflow");
    assert!(shown(&desk, Role::ComboBox, &preset).starts_with("1 "));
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
    desk.until("the step is saved", |desk| desk.config("DIRECT_VOICE_SETTINGS")["rvc_pitch"] == json!(1));
    desk.key(Key::Tab);
    // The blend is at its least: its step down takes no keyboard.
    desk.key(Key::Tab);
    assert_eq!(card(&desk), field(RVC, ng::settings::BLEND));
    desk.key(Key::Escape);
    desk.frame();
    assert!(card(&desk).starts_with("08 "), "Escape leads back to the card: {}", card(&desk));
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
fn a_second_press_on_a_chevron_closes_the_card_again() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let chevron = Desk::center(&desk.get(Role::Button, &show(OUTPUT)));
    desk.click(chevron);
    assert!(desk.find(Role::Button, &hide(OUTPUT)).is_some());
    desk.click(chevron);
    assert!(desk.find(Role::Button, &show(OUTPUT)).is_some());
    let graph = desk.app.node_graph();
    assert_eq!((graph.selected_node_id(), &graph.drawer), (None, &DetailDrawer::Closed));
    assert!(graph.canvas.inline_rename.is_none(), "the name of the card is not the one pressed");
    desk.done();
}

#[test]
fn a_card_opened_with_the_keyboard_comes_into_view() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for keyboard in [true, false] {
        let mut desk = Desk::new();
        desk.open(RVC);
        desk.click_on(Role::Button, &hide(RVC));
        // The card stands at the lower edge, with room for no setting under it.
        let view = desk.app.node_graph().canvas.viewport;
        let below = view.y + view.h - desk.on_card("rvc.self", 0.0, 118.0).1;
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
    desk.until("the voice is saved", |desk| desk.config("VOICE_SETTINGS")["japanese_voice"] == json!("reader-2"));
    desk.done();
}

#[test]
fn a_switch_of_the_workflow_on_the_card_is_the_one_in_the_panel() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.edit_a_copy();
    // The copy leaves the microphone's route off, as its text waits for a consent. The speaker's is on.
    let chevron = desk.on_card("tx.speaker", 11.0, 24.0);
    desk.click(chevron);
    desk.frames(12);
    let on_card = field(TRANSLATE, ng::settings::TRANSLATE);
    let first = on(&desk, &on_card);
    desk.click_on(Role::Switch, &on_card);
    assert_eq!((on(&desk, &on_card), desk.project().routes.get("speaker_caption").translate), (!first, !first));
    let body = desk.on_card("tx.speaker", 100.0, 100.0);
    desk.click(body);
    let in_panel = ng::ROUTE_TRANSLATE.to_string();
    assert_eq!(on(&desk, &in_panel), !first);
    desk.click_on(Role::Switch, &in_panel);
    assert_eq!(on(&desk, &on_card), first);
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
        let fields: Vec<_> = desk.ctx.accessibility().nodes.iter()
            .filter(|(_, node)| node.role() == Role::SpinButton).filter_map(|(_, node)| node.bounds()).collect();
        assert_eq!(fields.len(), 2, "{width} at {scaling}%");
        let (left, top) = desk.on_card("rvc.self", 0.0, 118.0);
        let viewport = desk.app.node_graph().canvas.viewport;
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
