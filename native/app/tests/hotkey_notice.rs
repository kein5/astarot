//! The notice that a saved hotkey does not work because another program holds its keys, over a
//! running core. The system's hotkeys are a stand-in that refuses the keys the test names.

mod support;

use std::sync::{Arc, Mutex};

use astarot_i18n::keys::cpui::settings::hotkeys::UNSUPPORTED;
use astarot_i18n::keys::node_graph::INSPECTOR_CLOSE;
use astarot_platform::{HotkeyBinding, HotkeyError, HotkeyId, HotkeyService, Platform};
use astarot_ui::hotkeys_page::{bind_saved_hotkeys, served_actions};
use astarot_ui::{PageId, SettingsApp};
use cpui::accesskit::Role;
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Run, Stage};

const STOP: &str = "The hotkey (Ctrl + Alt + S) for \"Stop speech\" is unavailable because it is in use by another application.";
const MUTE: &str = "The hotkey (Ctrl + Alt + M) for \"Mute or unmute ASTAROT's audio output\" is unavailable because it is in use by another application.";

struct Keys {
    supported: bool,
    held_elsewhere: Mutex<Vec<&'static str>>,
}

impl HotkeyService for Keys {
    fn is_supported(&self) -> bool {
        self.supported
    }
    fn register(&self, binding: HotkeyBinding) -> Result<(), HotkeyError> {
        if !self.supported {
            return Err(HotkeyError::Unsupported);
        }
        if self.held_elsewhere.lock().unwrap().contains(&binding.accelerator.as_str()) {
            return Err(HotkeyError::AlreadyRegistered(binding.accelerator));
        }
        Ok(())
    }
    fn unregister(&self, _: &HotkeyId) -> Result<(), HotkeyError> {
        Ok(())
    }
    fn unregister_all(&self) {}
}

/// The app as it opens after [`bind_saved_hotkeys`] at launch.
fn open(run: &Run, keys: &Arc<Keys>) -> Stage<SettingsApp> {
    let config = run.link.backend().core().config();
    let failed = bind_saved_hotkeys(keys.as_ref(), &config.hotkey_bindings(), &served_actions(config));
    let platform = Platform { hotkeys: Arc::clone(keys) as _, ..Platform::noop("test", true) };
    let app = SettingsApp::new(Arc::clone(config), platform, FontConfig::default())
        .with_graph_workspace(true)
        .with_core_link(Arc::clone(&run.link))
        .with_unbound_hotkeys(failed)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let theme = app.theme().to_cpui_theme();
    Stage::new(app, theme, 1200., 800.)
}

fn run() -> Run {
    let run = Run::start_with(|settings, _| {
        settings["FIRST_RUN_SETUP_AUTO_OPEN"] = json!(false);
        settings["HOTKEYS"] = json!({ "stop_voice": ["Ctrl", "Alt", "S"], "toggle_voice_mute": ["Ctrl", "Alt", "M"] });
    });
    run.ready();
    run
}

fn open_hotkeys(stage: &mut Stage<SettingsApp>) {
    stage.app.open_common_settings();
    stage.app.settings_frame_mut().open_page(PageId::Hotkeys);
    stage.frames(6);
}

#[test]
fn a_hotkey_another_program_holds_at_launch_is_told_once_and_under_its_row() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = run();
    let keys = Arc::new(Keys { supported: true, held_elsewhere: Mutex::new(vec!["Ctrl+Alt+S"]) });
    let mut stage = open(&run, &keys);
    stage.frames_until("the notice in the main window", |stage| stage.says(STOP));
    assert!(!stage.says(MUTE));
    stage.click(Role::Button, &INSPECTOR_CLOSE.to_string());
    stage.frames_until("the notice closes", |stage| !stage.says(STOP));

    open_hotkeys(&mut stage);
    assert!(stage.says(STOP), "under its row, the first time the page is shown");

    // The page binds the keys again when it is left. What was told is not told again, and what
    // another program took meanwhile is.
    stage.app.open_graph_workspace();
    stage.frames(10);
    assert!(!stage.says(STOP), "told again on leaving the page");
    open_hotkeys(&mut stage);
    keys.held_elsewhere.lock().unwrap().push("Ctrl+Alt+M");
    stage.app.open_graph_workspace();
    stage.frames_until("the notice of the other hotkey", |stage| stage.says(MUTE));
}

#[test]
fn no_other_program_is_named_where_hotkeys_do_not_work_at_all() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = run();
    let keys = Arc::new(Keys { supported: false, held_elsewhere: Mutex::default() });
    let mut stage = open(&run, &keys);
    open_hotkeys(&mut stage);
    // Leaving the page binds the keys again, which fails for each of them.
    stage.app.settings_frame_mut().open_page(PageId::Appearance);
    stage.frames(10);
    assert!(!stage.says(STOP) && !stage.says(MUTE));
    open_hotkeys(&mut stage);
    assert!(stage.says(&UNSUPPORTED.to_string()));
    assert!(!stage.says(STOP) && !stage.says(MUTE));
}

#[test]
fn a_layout_conflict_names_the_displaced_shortcut_until_it_recovers() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = run();
    let keys = Arc::new(Keys { supported: true, held_elsewhere: Mutex::default() });
    let mut stage = open(&run, &keys);
    let layout = |conflicted| astarot_platform::AppCommand::HotkeyConflict {
        binding: HotkeyBinding { id: HotkeyId("stop_voice".into()), accelerator: "Ctrl+Alt+S".into() },
        conflicted,
    };
    let words = "The hotkey Ctrl + Alt + S for “Stop speech” is unavailable. On this keyboard layout, another ASTAROT shortcut already uses the same keys.";
    stage.app.apply_command(layout(true));
    stage.frames_until("the displaced shortcut", |stage| stage.says(words));
    stage.click(Role::Button, &INSPECTOR_CLOSE.to_string());
    stage.app.apply_command(layout(true));
    stage.frames(10);
    assert!(!stage.says(words));
    open_hotkeys(&mut stage);
    assert!(stage.says(words));
    stage.app.apply_command(layout(false));
    stage.frames_until("the row recovers", |stage| !stage.says(words));
}
