//! Leaving a workflow with unsaved edits: for another workflow, for the settings, or by closing the
//! app. Each asks first, and nothing keeps an edit that was neither saved nor open.

mod support;

use std::sync::Arc;

use astarot_core::backend::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::messages::plan::Project;
use astarot_i18n::keys::{io_flow as flow_text, main_page::feature_settings::OPEN_PAGE, node_graph as ng};
use astarot_i18n::tr;
use astarot_overlay::OverlayError;
use astarot_platform::{AppCommand, HotkeyId, Platform, TrayService, TrayState};
use astarot_ui::bundled_asr_proposal::Phase;
use astarot_ui::settings::CommandEffect;
use astarot_ui::{PageId, RealtimeController, SettingsApp};
use cpui::accesskit::Role;
use cpui::{App, Key, Window};
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, TIMEOUT};

/// The card of the voice changer, which the tests delete.
const CHANGER: &str = "Voice changer · ";

/// An icon in the tray: closing the window keeps the app running.
struct Tray;

impl TrayService for Tray {
    fn is_available(&self) -> bool { true }
    fn set_state(&self, _: TrayState) {}
    fn set_tooltip(&self, _: &str) {}
    fn set_visible(&self, _: bool) {}
}

struct Desk {
    dir: tempfile::TempDir,
    realtime: Arc<RealtimeController>,
    platform: Platform,
    stage: Stage<SettingsApp>,
}

impl Desk {
    /// The app on its graph page, with the workflows named in `names` saved.
    fn with_saved(names: &[&str]) -> Self {
        Self::on(Platform::noop("0.10.0-test", true), names)
    }

    fn on(platform: Platform, names: &[&str]) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let seed = json!({
            "FIRST_RUN_SETUP_AUTO_OPEN": false,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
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
        for name in names {
            core.save_project(core.default_project().duplicate((*name).into())).expect("save");
        }
        let app = SettingsApp::new(realtime.config(), platform.clone(), FontConfig::default())
            .with_graph_workspace(true)
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        Self { dir, realtime, platform, stage: Stage::new(app, theme, 1280., 720.) }
    }

    fn saved(&self, name: &str) -> Project {
        let saved = self.realtime.backend().core().saved_projects();
        saved.into_iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no saved workflow {name}"))
    }

    /// Presses the first button whose name holds `label`: a row also says its state.
    fn press(&mut self, label: &str) {
        let name = self.stage.labels(Role::Button).into_iter().find(|l| l.contains(label));
        let name = name.unwrap_or_else(|| panic!("no button {label}: {:?}", self.stage.labels(Role::Button)));
        self.stage.click(Role::Button, &name);
    }

    /// Chooses `command` in the menu that a right click on the row of a workflow opens.
    fn row_command(&mut self, row: &str, command: astarot_i18n::Key) {
        let name = self.stage.labels(Role::Button).into_iter().find(|l| l.contains(row)).expect("the row");
        let at = self.stage.node(Role::Button, &name).bounds().expect("bounds");
        self.stage.ctx.input.pointer = Some((((at.x0 + at.x1) / 2.) as f32, ((at.y0 + at.y1) / 2.) as f32));
        self.stage.frames(1);
        self.stage.ctx.input.secondary = true;
        self.stage.frames(1);
        self.stage.ctx.input.pointer = None;
        self.stage.frames(20);
        self.stage.click(Role::MenuItem, &command.to_string());
        self.stage.frames(20);
    }

    fn open(&self) -> u64 {
        self.stage.app.node_graph().current_plan_id()
    }

    /// Whether the graph shows the node the tests delete.
    fn shows_changer(&self) -> bool {
        self.stage.labels(Role::Button).iter().any(|l| l.contains(CHANGER))
    }

    /// An edit of the open workflow: its voice changer node goes.
    fn edit(&mut self) {
        self.press(CHANGER);
        self.stage.key(Key::Escape);
        self.stage.key(Key::Delete);
        assert!(!self.shows_changer(), "{:?}", self.stage.labels(Role::Button));
    }

    /// Whether the question about the edits of the workflow `name` is up.
    fn asks(&self, name: &str) -> bool {
        self.stage.find(Role::Dialog, &tr!(ng::leave::TITLE, name = name).to_string()).is_some()
    }

    /// Goes back to the edits, which are as they were, with their undo step.
    fn go_back(&mut self, name: &str) {
        assert!(self.asks(name), "{:?}", self.stage.labels(Role::Dialog));
        self.press(&ng::leave::STAY.to_string());
        assert!(!self.asks(name));
        assert!(self.stage.app.is_graph_workspace() && !self.stage.quit);
        assert!(!self.shows_changer());
        self.press(&ng::UNDO.to_string());
        assert!(self.shows_changer());
        self.press(&ng::REDO.to_string());
        assert!(!self.shows_changer());
    }

    /// The language preset of the open workflow, as the field over the canvas shows it.
    fn preset(&self) -> String {
        let name = format!("{}: ", ng::workflow_preset::NAME);
        let shown = self.stage.labels(Role::Button).into_iter().find_map(|l| l.strip_prefix(&name).map(str::to_owned));
        shown.and_then(|l| l.split(' ').next().map(str::to_owned)).expect("the field of the preset")
    }

    fn open_presets(&mut self) {
        self.press(&ng::workflow_preset::NAME.to_string());
        self.stage.frames(20);
    }

    fn choose_preset(&mut self, tab: &str) {
        self.open_presets();
        let rows = self.stage.labels(Role::MenuItemCheckBox);
        let row = rows.iter().find(|l| l.starts_with(&format!("{tab} "))).unwrap_or_else(|| panic!("no preset {tab}: {rows:?}"));
        self.stage.click(Role::MenuItemCheckBox, row);
        self.stage.frames(20);
        assert_eq!(self.preset(), tab);
    }

    fn open_settings(&mut self) {
        self.stage.click(Role::Button, &ng::sidebar::SETTINGS.to_string());
    }

    fn can_undo(&self) -> bool {
        !self.stage.node(Role::Button, &ng::UNDO.to_string()).is_disabled()
    }

    /// The app reads the saved workflows again once the control panel has closed.
    fn read_files_again(&mut self) {
        self.stage.app.close_requested(astarot_ui::settings::control_panel_window());
        self.stage.frames(3);
    }

    fn in_panel(&mut self, work: impl FnOnce(&mut Stage<SettingsApp>)) {
        let panel = astarot_ui::settings::control_panel_window();
        self.stage.ctx.set_windows(panel, &[Window::MAIN, panel]);
        self.stage.frames(4);
        work(&mut self.stage);
        self.stage.ctx.set_windows(Window::MAIN, &[Window::MAIN, panel]);
        self.stage.frames(4);
    }

    fn end(self) {
        self.realtime.shutdown();
        drop(self.dir);
    }
}

// CT-44 (docs/spec/contracts.md): edits are saved or discarded before the user leaves the workflow.
#[test]
fn another_workflow_opens_once_the_edits_are_saved_or_discarded() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let (talk, stream) = (desk.saved("Talk"), desk.saved("Stream"));
    desk.press("Talk");
    desk.edit();
    desk.press("Stream");
    assert_eq!(desk.open(), talk.id);
    desk.go_back("Talk");
    assert_eq!(desk.saved("Talk"), talk);

    desk.press("Stream");
    desk.press(&ng::leave::save::SWITCH.to_string());
    assert_eq!(desk.open(), stream.id);
    assert_eq!(desk.saved("Talk").revision, talk.revision + 1);
    desk.stage.key(Key::Escape);
    desk.press("Talk");
    assert_eq!(desk.open(), talk.id, "nothing is unsaved, so nothing is asked");
    assert!(!desk.shows_changer() && !desk.can_undo());

    desk.press("Stream");
    desk.edit();
    desk.press("Talk");
    desk.press(&ng::leave::discard::SWITCH.to_string());
    assert_eq!(desk.open(), talk.id);
    desk.press("Stream");
    assert!(desk.shows_changer() && !desk.can_undo(), "no draft waited behind the other workflow");
    assert_eq!(desk.saved("Stream"), stream);
    desk.end();
}

#[test]
fn stop_works_with_the_question_up_and_goes_back_to_the_edits() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let talk = desk.saved("Talk");
    let confirm_stop = flow_text::CONFIRM_STOP_ALL.to_string();
    desk.press("Talk");
    desk.edit();
    let stop = desk.stage.node(Role::Button, &flow_text::STOP_ALL.to_string()).bounds().expect("bounds");
    desk.press("Stream");
    assert!(desk.asks("Talk"));
    desk.stage.press_at(stop);
    assert_eq!(desk.stage.labels(Role::Dialog), [""; 0], "Stop all uses inline confirmation, not a modal");
    assert!(desk.stage.find(Role::Button, &confirm_stop).is_some());
    desk.stage.key(Key::Escape);
    assert_eq!(desk.stage.labels(Role::Dialog), [""; 0], "one question at a time");
    assert!(desk.stage.find(Role::Button, &confirm_stop).is_none());
    assert!(!desk.stage.app.node_graph().has_stop_receipt());

    // Closing the app stops everything too: its question takes the place of the other.
    desk.stage.press_at(stop);
    assert!(!desk.stage.app.close_requested(Window::MAIN));
    desk.stage.frames(3);
    assert!(desk.asks("Talk"));
    desk.go_back("Talk");
    assert_eq!(desk.stage.labels(Role::Dialog), [""; 0]);

    // By the hotkey as well.
    desk.press("Stream");
    assert!(desk.asks("Talk"));
    let _ = desk.stage.app.apply_command(AppCommand::Hotkey(HotkeyId("stop_all".into())));
    // Advance past the 400 ms double-click guard (30 * 16 ms = 480 ms).
    desk.stage.frames(30);
    assert_eq!(desk.stage.labels(Role::Dialog), [""; 0]);
    let confirm = desk.stage.node(Role::Button, &confirm_stop).bounds().expect("the button that confirms");
    desk.stage.press_at(confirm);
    desk.stage.frames_until("the stop", |stage| stage.app.node_graph().has_stop_receipt());
    assert_eq!(desk.stage.labels(Role::Dialog), [""; 0]);
    assert_eq!((desk.open(), desk.shows_changer()), (talk.id, false));
    assert_eq!(desk.saved("Talk"), talk);
    desk.end();
}

#[test]
fn the_settings_open_once_the_edits_are_saved_or_discarded() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    let talk = desk.saved("Talk");
    desk.press("Talk");
    desk.edit();
    desk.open_settings();
    desk.go_back("Talk");

    // A step of the host's own asks as well.
    desk.stage.app.open_common_settings();
    desk.stage.frames(3);
    desk.press(&ng::leave::discard::PAGE.to_string());
    assert!(!desk.stage.app.is_graph_workspace());
    assert_eq!(desk.saved("Talk"), talk);
    desk.press("Talk");
    assert_eq!(desk.open(), talk.id);
    assert!(desk.shows_changer() && !desk.can_undo(), "no draft waited behind the settings");

    desk.edit();
    desk.open_settings();
    desk.press(&ng::leave::save::PAGE.to_string());
    assert!(!desk.stage.app.is_graph_workspace());
    assert_eq!(desk.saved("Talk").revision, talk.revision + 1);
    desk.stage.key(Key::Escape);
    desk.press("Talk");
    assert!(!desk.shows_changer() && !desk.can_undo());
    desk.end();
}

/// The dialog of the models over the graph leads to the settings too.
#[test]
fn the_settings_of_speech_recognition_open_once_the_edits_are_decided_about() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    desk.press("Talk");
    desk.edit();
    let page = PageId::Transcription.label().to_string();
    let open_page = tr!(OPEN_PAGE, page = &page).to_string();
    let fails = |desk: &mut Desk| {
        let failed = Some(Phase::Failed { message: "refused".into() });
        desk.stage.app.downloads_mut().bundled_proposal_mut().set_state_for_test(failed, None);
        desk.stage.frames(3);
        desk.press(&open_page);
        desk.stage.frames(3);
    };
    fails(&mut desk);
    assert!(desk.stage.app.is_graph_workspace());
    desk.go_back("Talk");
    fails(&mut desk);
    desk.press(&ng::leave::discard::PAGE.to_string());
    assert!(!desk.stage.app.is_graph_workspace());
    assert_eq!(desk.stage.app.settings_frame_mut().page(), PageId::Transcription);
    desk.end();
}

/// The sidebar resumes after dismissal without another question.
#[test]
fn the_sidebar_opens_workflows_after_the_settings_close() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let (talk, stream) = (desk.saved("Talk"), desk.saved("Stream"));
    let arrives = |desk: &Desk| {
        assert!(desk.stage.app.is_graph_workspace() && desk.stage.labels(Role::Dialog).is_empty(), "{:?}", desk.stage.labels(Role::Dialog));
        desk.open()
    };
    desk.press("Talk");
    desk.open_settings();
    desk.stage.key(Key::Escape);
    desk.press("Stream");
    assert_eq!(arrives(&desk), stream.id);

    desk.open_settings();
    desk.stage.key(Key::Escape);
    desk.row_command("Talk", ng::DUPLICATE_PLAN);
    assert_eq!(arrives(&desk), u64::MAX);
    assert!(desk.stage.says("Copy of Talk"));
    // The copy is not saved: it does not wait behind the settings either.
    desk.open_settings();
    assert!(desk.stage.app.is_graph_workspace());
    desk.press(&ng::leave::discard::PAGE.to_string());
    assert!(!desk.stage.app.is_graph_workspace() && !desk.stage.says("Copy of Talk"));

    desk.stage.key(Key::Escape);
    // A new name is an edit of that workflow, to save or discard on the graph.
    desk.row_command("Stream", ng::sidebar::RENAME);
    desk.stage.click(Role::TextInput, &ng::sidebar::RENAME.to_string());
    desk.stage.type_text("ing");
    desk.stage.click(Role::Button, &ng::sidebar::RENAME.to_string());
    assert_eq!(arrives(&desk), stream.id);
    assert!(desk.can_undo() && desk.saved("Stream") == stream && desk.saved("Talk") == talk);
    desk.press("Talk");
    assert_eq!(desk.open(), stream.id);
    desk.press(&ng::leave::discard::SWITCH.to_string());
    assert_eq!(arrives(&desk), talk.id);
    desk.end();
}

/// A list with one name twice does not say which is which, and a file takes no name over 64 characters.
#[test]
fn every_copy_gets_a_name_of_its_own_that_a_file_can_hold() {
    let _language = astarot_i18n::testing::use_language("en");
    let long = "w".repeat(64);
    let mut desk = Desk::with_saved(&["Talk", &long]);
    let short = |kept: usize, number: &str| format!("Copy of {}…{number}", "w".repeat(kept));
    let copies = [
        ("Talk", "Copy of Talk".to_owned()),
        ("Talk", "Copy of Talk 2".to_owned()),
        ("Talk", "Copy of Talk 3".to_owned()),
        (&long, short(55, "")),
        (&long, short(53, " 2")),
    ];
    for (row, name) in copies {
        let before = desk.realtime.backend().core().saved_projects();
        desk.row_command(row, ng::DUPLICATE_PLAN);
        desk.press(&flow_text::SAVE_PLAN.to_string());
        desk.stage.frames(3);
        let after = desk.realtime.backend().core().saved_projects();
        let made: Vec<_> = after.iter().filter(|p| before.iter().all(|b| b.id != p.id)).map(|p| p.name.as_str()).collect();
        assert_eq!(made, [name.as_str()], "{:?}", desk.stage.labels(Role::Label));
    }
    desk.end();
}

#[test]
fn the_copies_made_for_edits_of_the_default_workflow_have_names_of_their_own() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&[]);
    for name in ["Copy of Default workflow", "Copy of Default workflow 2"] {
        desk.press(&ng::sidebar::DEFAULT_NAME.to_string());
        desk.edit();
        desk.press(&flow_text::SAVE_PLAN.to_string());
        desk.stage.frames(3);
        assert_eq!(desk.saved(name).id, desk.open());
    }
    desk.end();
}

#[test]
fn a_new_workflow_takes_no_name_that_a_saved_one_has() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    assert_eq!(desk.open(), 0, "the saved one is not open");
    desk.press(&ng::stage2::NEW_WORKFLOW.to_string());
    let create = |desk: &Desk| !desk.stage.node(Role::Button, &ng::stage2::TEMPLATE_CREATE_BUTTON.to_string()).is_disabled();
    assert!(create(&desk));
    desk.stage.app.node_graph_mut().template_dialog.name = "Talk".to_owned();
    desk.stage.frames(2);
    assert!(desk.stage.says(&ng::sidebar::DUPLICATE.to_string()) && !create(&desk));
    desk.end();
}

#[test]
fn a_new_workflow_opens_with_the_name_of_its_template_and_the_first_free_number() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Captions only", "Listening"]);
    let field = ng::stage2::TEMPLATE_NAME_LABEL.to_string();
    let name = |desk: &Desk| desk.stage.node(Role::TextInput, &field).value().unwrap_or_default().to_owned();
    let choose = |desk: &mut Desk, template: astarot_i18n::Key| {
        desk.stage.click(Role::Button, &template.to_string());
        desk.stage.frames(2);
        name(desk)
    };
    desk.press(&ng::stage2::NEW_WORKFLOW.to_string());
    assert_eq!(name(&desk), "Captions only 2");
    assert!(!desk.stage.says(&ng::sidebar::DUPLICATE.to_string()));
    desk.press(&ng::stage2::TEMPLATE_CREATE_BUTTON.to_string());

    // The open one, saved nowhere yet, has its name too.
    desk.press(&ng::stage2::NEW_WORKFLOW.to_string());
    assert_eq!(name(&desk), "Captions only 3");
    assert_eq!(choose(&mut desk, ng::stage2::TEMPLATE_STREAMING_NAME), "Streaming");
    assert_eq!(choose(&mut desk, ng::stage2::TEMPLATE_LISTENING_NAME), "Listening 2");

    // A name the user wrote stays, until the field is empty again.
    desk.stage.click(Role::TextInput, &field);
    desk.stage.type_text("!");
    let written = name(&desk);
    assert!(written.contains('!'), "{written}");
    assert_eq!(choose(&mut desk, ng::stage2::TEMPLATE_STREAMING_NAME), written);
    desk.stage.click(Role::TextInput, &field);
    for _ in written.chars() {
        desk.stage.key(Key::Backspace);
    }
    assert!(name(&desk).is_empty() && desk.stage.says(&ng::sidebar::MISSING.to_string()));
    assert_eq!(choose(&mut desk, ng::stage2::TEMPLATE_CAPTION_ONLY_NAME), "Captions only 3");

    // Nor does the next one start from it.
    desk.stage.click(Role::TextInput, &field);
    desk.stage.type_text("!");
    desk.stage.key(Key::Escape);
    desk.press(&ng::stage2::NEW_WORKFLOW.to_string());
    assert_eq!(name(&desk), "Captions only 3");
    desk.end();
}

#[test]
fn rename_keeps_the_name_above_the_actions_and_cancel_discards_edits() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    desk.press("Talk");
    desk.row_command("Talk", ng::sidebar::RENAME);
    let rename = ng::sidebar::RENAME.to_string();
    let cancel = ng::sidebar::CANCEL.to_string();
    assert!(desk.stage.says(&ng::sidebar::RENAME_WORKFLOW.to_string()));
    assert_eq!(desk.stage.focused(), Some((Role::TextInput, rename.clone())));
    let input = desk.stage.node(Role::TextInput, &rename);
    assert_eq!(input.value(), Some("Talk"));
    let field = input.bounds().unwrap();
    let back = desk.stage.node(Role::Button, &cancel).bounds().unwrap();
    let apply = desk.stage.node(Role::Button, &rename).bounds().unwrap();
    assert!(field.y1 <= back.y0 && back.x1 <= apply.x0 && back.y0 == apply.y0);
    assert!((field.x1 - apply.x1).abs() < 2.);

    desk.stage.key(Key::End);
    for _ in "Talk".chars() {
        desk.stage.key(Key::Backspace);
    }
    assert!(desk.stage.says(&ng::sidebar::MISSING.to_string()));
    assert!(desk.stage.node(Role::Button, &rename).is_disabled());
    desk.stage.type_text("Stream");
    assert!(desk.stage.says(&ng::sidebar::DUPLICATE.to_string()));
    assert!(desk.stage.node(Role::Button, &rename).is_disabled());
    desk.stage.type_text("!");
    assert!(!desk.stage.node(Role::Button, &rename).is_disabled());
    desk.stage.click(Role::Button, &cancel);
    desk.row_command("Talk", ng::sidebar::RENAME);
    assert_eq!(desk.stage.node(Role::TextInput, &rename).value(), Some("Talk"));
    desk.stage.key(Key::Escape);
    assert!(!desk.stage.says(&ng::sidebar::RENAME_WORKFLOW.to_string()));
    desk.end();
}

#[test]
fn a_new_name_too_long_to_save_is_refused_while_it_is_typed() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    desk.press("Talk");
    desk.row_command("Talk", ng::sidebar::RENAME);
    desk.stage.click(Role::TextInput, &ng::sidebar::RENAME.to_string());
    desk.stage.type_text(&"w".repeat(61));
    let too_long = ng::stage2::TEMPLATE_NAME_TOO_LONG.to_string();
    let rename = |desk: &Desk| !desk.stage.node(Role::Button, &ng::sidebar::RENAME.to_string()).is_disabled();
    assert!(desk.stage.says(&too_long) && !rename(&desk));
    desk.stage.key(Key::Backspace);
    assert!(!desk.stage.says(&too_long) && rename(&desk));
    desk.stage.click(Role::Button, &ng::sidebar::RENAME.to_string());
    desk.press(&flow_text::SAVE_PLAN.to_string());
    desk.stage.frames(3);
    assert_eq!(desk.saved(&format!("Talk{}", "w".repeat(60))).revision, 2);
    desk.end();
}

/// A save waits half a second for another write in the settings folder. That one takes longer
/// while a download keeps the disk busy.
#[test]
fn a_save_kept_waiting_by_another_write_says_so_and_goes_through_afterwards() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    let talk = desk.saved("Talk");
    desk.press("Talk");
    desk.edit();
    let other = std::fs::File::create(desk.dir.path().join("config.json.lock")).expect("the lock file");
    other.lock().expect("the other write begins");
    // Whether it says to wait, and whether it sends the user to check the folder and the name.
    let says = |desk: &Desk| [flow_text::SAVE_BUSY, ng::sidebar::SAVE_FAILED].map(|words| desk.stage.says(&words.to_string()));
    desk.press(&flow_text::SAVE_PLAN.to_string());
    desk.stage.frames(3);
    assert_eq!(says(&desk), [true, false]);
    assert!(!desk.stage.app.close_requested(Window::MAIN), "the window stays");
    desk.stage.frames(3);
    desk.press(&ng::leave::save::QUIT.to_string());
    desk.stage.frames(3);
    assert!(desk.asks("Talk"));
    assert_eq!(says(&desk), [true, false]);
    assert_eq!(desk.saved("Talk"), talk);
    other.unlock().expect("the other write ends");
    drop(other);
    desk.press(&ng::leave::save::QUIT.to_string());
    assert!(desk.stage.quit);
    assert_eq!(desk.saved("Talk").revision, talk.revision + 1);
    desk.end();
}

#[test]
fn closing_the_app_asks_about_the_edits_and_ends_with_the_answer() {
    let _language = astarot_i18n::testing::use_language("en");
    for (answer, saves) in [(ng::leave::save::QUIT, true), (ng::leave::discard::QUIT, false)] {
        let mut desk = Desk::with_saved(&["Talk"]);
        let talk = desk.saved("Talk");
        desk.press("Talk");
        desk.edit();
        for _ in 0..2 {
            assert!(!desk.stage.app.close_requested(Window::MAIN), "the window stays");
            desk.stage.frames(3);
            desk.go_back("Talk");
        }
        // Closed twice in a hurry: one question.
        assert!(!desk.stage.app.close_requested(Window::MAIN));
        assert!(!desk.stage.app.close_requested(Window::MAIN));
        desk.stage.frames(3);
        assert_eq!(desk.stage.labels(Role::Dialog).len(), 1);
        desk.press(&answer.to_string());
        assert!(desk.stage.quit);
        assert!(!desk.platform.commands.restart_marked());
        assert_eq!(desk.saved("Talk").revision, talk.revision + u64::from(saves));
        desk.end();
    }
}

// The control panel edits nothing, so the field over the canvas is the only place to change it.
#[test]
fn a_language_preset_chosen_for_the_workflow_is_an_edit_to_save_or_discard() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let (talk, stream) = (desk.saved("Talk"), desk.saved("Stream"));
    assert_eq!(talk.tab, "1");
    desk.press("Talk");
    desk.choose_preset("2");
    desk.press("Stream");
    assert!(desk.asks("Talk"), "{:?}", desk.stage.labels(Role::Dialog));
    desk.stage.key(Key::Escape);
    assert_eq!((desk.open(), desk.preset().as_str()), (talk.id, "2"));
    desk.press("Stream");
    desk.press(&ng::leave::discard::SWITCH.to_string());
    assert_eq!((desk.open(), desk.saved("Talk")), (stream.id, talk.clone()));

    // The question also comes up over the open menu, which goes.
    desk.press("Talk");
    assert_eq!(desk.preset(), "1");
    desk.choose_preset("3");
    desk.open_presets();
    assert!(!desk.stage.app.close_requested(Window::MAIN));
    desk.stage.frames(20);
    assert!(desk.asks("Talk") && desk.stage.labels(Role::MenuItemCheckBox).is_empty());
    desk.press(&ng::leave::save::QUIT.to_string());
    assert!(desk.stage.quit);
    assert_eq!((desk.saved("Talk").tab.as_str(), desk.saved("Talk").revision), ("3", talk.revision + 1));
    desk.end();
}

#[test]
fn nothing_unsaved_lets_the_app_close_at_once() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    desk.press("Talk");
    desk.edit();
    desk.press(&ng::UNDO.to_string());
    assert!(desk.stage.app.close_requested(Window::MAIN));
    desk.end();
}

#[test]
fn a_window_closed_to_the_tray_keeps_the_edits_open_and_quitting_there_asks() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut platform = Platform::noop("0.10.0-test", true);
    platform.tray = Arc::new(Tray);
    let mut desk = Desk::on(platform, &["Talk"]);
    desk.press("Talk");
    desk.edit();
    // The app goes on, and so does the open workflow: there is nothing to decide yet.
    let _ = desk.stage.app.close_requested(Window::MAIN);
    let _ = desk.stage.app.apply_command(AppCommand::ShowMainWindow);
    desk.stage.frames(3);
    assert!(!desk.asks("Talk") && !desk.shows_changer() && desk.can_undo());

    for (command, discard) in [
        (AppCommand::Quit, ng::leave::discard::QUIT),
        (AppCommand::TrayQuitConfirmed, ng::leave::discard::QUIT),
        (AppCommand::Restart, ng::leave::discard::RESTART),
    ] {
        assert_ne!(desk.stage.app.apply_command(command.clone()), CommandEffect::Quit);
        desk.stage.frames(3);
        desk.go_back("Talk");
        assert!(!desk.platform.commands.restart_marked());
        assert_ne!(desk.stage.app.apply_command(command), CommandEffect::Quit);
        desk.stage.frames(3);
        assert!(desk.stage.find(Role::Button, &discard.to_string()).is_some());
    }
    // The last request is the one the answer is for.
    desk.press(&ng::leave::discard::RESTART.to_string());
    assert!(desk.stage.quit && desk.platform.commands.restart_marked());
    desk.end();
}

// CT-44 (docs/spec/contracts.md): a newer file never replaces edits.
#[test]
fn a_workflow_saved_elsewhere_never_replaces_edits_and_leaves_no_copy() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    let talk = desk.saved("Talk");
    let core = Arc::clone(desk.realtime.backend().core());
    let save_elsewhere = |name: &str| {
        let mut other = core.saved_projects().into_iter().find(|p| p.id == talk.id).expect("saved");
        other.name = name.into();
        core.save_project(other).expect("save")
    };
    desk.press("Talk");
    // Without an edit the open workflow follows its file.
    save_elsewhere("Second");
    desk.read_files_again();
    assert!(desk.stage.says("Second") && !desk.stage.says("Talk  "));
    assert_eq!(desk.realtime.backend().core().saved_projects().len(), 1);
    assert!(!desk.stage.says(&ng::STATE_DRAFT.to_string()), "nothing was put aside: {:?}", desk.stage.labels(Role::Button));

    // Edits stay, also while they are undone, and cannot be saved over the newer file.
    desk.edit();
    save_elsewhere("Third");
    desk.read_files_again();
    assert!(!desk.shows_changer() && desk.can_undo());
    desk.stage.app.open_common_settings();
    desk.stage.frames(3);
    assert!(desk.asks("Second"));
    assert!(desk.stage.says(&ng::CHANGED_ELSEWHERE.to_string()));
    assert!(desk.stage.node(Role::Button, &ng::leave::save::PAGE.to_string()).is_disabled());
    desk.go_back("Second");
    desk.stage.app.open_common_settings();
    desk.stage.frames(3);
    desk.press(&ng::leave::discard::PAGE.to_string());
    desk.press("Third");
    assert!(desk.stage.says("Third") && desk.shows_changer());
    assert_eq!(desk.saved("Third").revision, talk.revision + 2);
    desk.end();
}

#[test]
fn the_panel_opens_the_workflow_it_shows_once_the_edits_are_saved_or_discarded() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let (talk, stream) = (desk.saved("Talk"), desk.saved("Stream"));
    // By keyboard, which scrolls to what it reaches.
    let press = |stage: &mut Stage<SettingsApp>, label: &str| {
        let button = Some((Role::Button, label.to_owned()));
        for _ in 0..200 {
            if stage.focused() == button {
                return stage.key(Key::Space);
            }
            stage.key(Key::Tab);
        }
        panic!("Tab never reached {label}");
    };
    let from_panel = |desk: &mut Desk, name: &str| desk.in_panel(|stage| {
        let open = format!("{} · {name}", flow_text::OPEN_IN_GRAPH);
        if stage.find(Role::Button, &open).is_none() {
            press(stage, &astarot_i18n::keys::companion::OTHERS.to_string());
        }
        press(stage, &open);
    });
    desk.press("Talk");
    desk.edit();
    // The one that is open already: there is nothing to leave.
    from_panel(&mut desk, "Talk");
    assert!(!desk.asks("Talk") && !desk.shows_changer() && desk.can_undo());

    from_panel(&mut desk, "Stream");
    assert_eq!(desk.open(), talk.id);
    desk.go_back("Talk");
    from_panel(&mut desk, "Stream");
    desk.press(&ng::leave::save::SWITCH.to_string());
    assert_eq!(desk.open(), stream.id);
    assert_eq!(desk.saved("Talk").revision, talk.revision + 1);

    desk.edit();
    from_panel(&mut desk, &ng::sidebar::DEFAULT_NAME.to_string());
    desk.press(&ng::leave::discard::SWITCH.to_string());
    assert_eq!((desk.open(), desk.saved("Stream")), (0, stream.clone()));

    // From the settings, where no edit can be waiting, it is there at once.
    desk.open_settings();
    assert!(!desk.stage.app.is_graph_workspace());
    from_panel(&mut desk, "Stream");
    assert!(desk.stage.app.is_graph_workspace() && !desk.asks("Stream"));
    assert_eq!(desk.open(), stream.id);
    desk.end();
}

#[test]
fn the_panel_offers_no_save_and_leaves_the_open_edits_alone() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let saved = desk.realtime.backend().core().saved_projects();
    desk.press("Talk");
    desk.edit();
    desk.in_panel(|stage| {
        stage.click(Role::Button, &astarot_i18n::keys::companion::OTHERS.to_string());
        assert!(stage.find(Role::Switch, "Stream").is_some());
        assert!(stage.find(Role::Button, &flow_text::SAVE_PLAN.to_string()).is_none(), "{:?}", stage.labels(Role::Button));
    });
    assert!(!desk.asks("Talk") && !desk.shows_changer() && desk.can_undo());
    assert_eq!(desk.realtime.backend().core().saved_projects(), saved);
    desk.end();
}
