//! What becomes of the edits of a workflow when the user leaves it: for another workflow, for the
//! settings, or by closing the app. And who may save a plan.

mod support;

use std::sync::Arc;

use astarot_core::backend::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::messages::plan::Project;
use astarot_i18n::keys::{io_flow as flow_text, node_graph as ng};
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::{RealtimeController, SettingsApp};
use cpui::accesskit::Role;
use cpui::{App, Key, Window};
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, TIMEOUT};

/// The card of the voice changer, which the tests delete.
const CHANGER: &str = "Voice changer · ";

struct Desk {
    dir: tempfile::TempDir,
    realtime: Arc<RealtimeController>,
    stage: Stage<SettingsApp>,
}

impl Desk {
    /// The app on its graph page, with the workflows named in `names` saved.
    fn with_saved(names: &[&str]) -> Self {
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
        options.watchdog = None;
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
        let app = SettingsApp::new(realtime.config(), Platform::noop("0.10.0-test", true), FontConfig::default())
            .with_graph_workspace(true)
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        Self { dir, realtime, stage: Stage::new(app, theme, 1280., 720.) }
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

#[test]
fn edits_stay_behind_another_workflow_and_behind_the_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let (talk, stream) = (desk.saved("Talk"), desk.saved("Stream"));
    desk.press("Talk");
    desk.edit();
    desk.press("Stream");
    assert_eq!(desk.open(), stream.id);
    assert!(desk.shows_changer());
    desk.press("Talk");
    assert_eq!(desk.open(), talk.id);
    assert!(!desk.shows_changer(), "the edit waited behind the other workflow");
    desk.press(&ng::COMMON_SETTINGS.to_string());
    assert!(!desk.stage.app.is_graph_workspace());
    desk.press(&ng::BACK_TO_GRAPH.to_string());
    assert!(!desk.shows_changer(), "the edit waited behind the settings");
    desk.press(&ng::UNDO.to_string());
    assert!(desk.shows_changer(), "and so did the undo step");
    assert_eq!(desk.saved("Talk"), talk);
    desk.end();
}

#[test]
fn closing_the_app_drops_an_edit_without_a_question() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk"]);
    let talk = desk.saved("Talk");
    desk.press("Talk");
    desk.edit();
    assert!(desk.stage.app.close_requested(Window::MAIN), "it closes at once");
    assert_eq!(desk.saved("Talk"), talk);
    desk.end();
}

#[test]
fn the_panel_saves_over_a_plan_the_graph_has_open() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::with_saved(&["Talk", "Stream"]);
    let talk = desk.saved("Talk");
    desk.press("Talk");
    let rename = |stage: &mut Stage<SettingsApp>, from: &str, to: &str| {
        if stage.find(Role::Button, from).is_none() { stage.click(Role::Button, &flow_text::OPEN.to_string()); }
        stage.tab_to(Role::Button, from);
        stage.key(Key::Space);
        stage.tab_to(Role::TextInput, &flow_text::PLAN_NAME.to_string());
        stage.key(Key::SelectAll);
        stage.type_text(to);
        stage.tab_to(Role::Button, &flow_text::SAVE_PLAN.to_string());
        stage.key(Key::Space);
    };
    // A graph without edits follows the plan the panel saved.
    desk.in_panel(|stage| rename(stage, "Talk", "Panel"));
    assert_eq!((desk.saved("Panel").id, desk.saved("Panel").revision), (talk.id, 2));
    assert!(desk.stage.labels(Role::Button).iter().any(|l| l.contains("Panel")));
    // An edit that was undone goes to a copy of its own when the plan is saved over.
    desk.edit();
    desk.press(&ng::UNDO.to_string());
    desk.in_panel(|stage| rename(stage, "Panel", "Again"));
    let recovered = astarot_i18n::tr!(flow_text::RECOVERED_DRAFT, source = "Panel").to_string();
    assert!(desk.stage.says(&recovered), "{:?}", desk.stage.labels(Role::Button));
    // An edit in progress stays, and its save is refused: the plan it began from is gone.
    desk.edit();
    desk.in_panel(|stage| rename(stage, "Again", "Third"));
    assert!(!desk.shows_changer());
    desk.press(&flow_text::SAVE_PLAN.to_string());
    assert!(desk.stage.says(&ng::sidebar::SAVE_FAILED.to_string()));
    assert_eq!(desk.saved("Third").revision, 4);
    desk.end();
}
