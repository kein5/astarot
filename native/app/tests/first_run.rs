//! The first-run setup against a running core: it opens by itself once on a new profile, only
//! after the usage data notice is settled, and turns that off; it does not open over saved
//! settings; what it turns on and "Done" are saved by the core.
//!
//! The core runs in-process with stand-ins (`support`). Nothing is downloaded and no microphone
//! is opened.

mod support;

use std::sync::Arc;

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::first_run_setup as text;
use astarot_i18n::tr;
use astarot_ui::core_link::CoreLink;
use astarot_ui::first_run::{FirstRun, Found, Outcome, Step};
use cpui::accesskit::Role;
use cpui::{App, Ui};
use segal_cpui::SegalTheme;
use serde_json::json;
use support::{Run, Stage, eventually};

/// Polls as the settings window does, frame after frame, for a while.
fn poll_for_a_while(first_run: &mut FirstRun, link: &CoreLink, notice_settled: bool) {
    for _ in 0..30 {
        first_run.poll(link, notice_settled);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn on_a_new_profile_it_opens_once_after_the_notice_and_stops_opening_by_itself() {
    // A new profile: the core has not turned the opening off for settings saved before it.
    let run = Run::start_with(|settings, _| settings["FIRST_RUN_SETUP_AUTO_OPEN"] = json!(true));
    run.ready();
    assert_eq!(run.read("first_run_setup_auto_open"), json!(true));

    let mut first_run = FirstRun::new();
    // While the usage data notice waits for its answer, it does not open.
    poll_for_a_while(&mut first_run, &run.link, false);
    assert!(!first_run.is_open());
    assert_eq!(run.read("first_run_setup_auto_open"), json!(true), "nothing was written");

    eventually("it opens once the notice is settled", || {
        first_run.poll(&run.link, true);
        first_run.is_open()
    });
    assert_eq!(first_run.step(), Step::Uses);
    assert!(first_run.is_suggested());
    eventually("the core stops it opening by itself", || run.read("first_run_setup_auto_open") == json!(false));
    // Opening it does not end the suggestion.
    assert_eq!(run.read("first_run_setup"), json!(true));

    // Closed, it does not open again by itself, here or with the next window's state.
    first_run.close();
    poll_for_a_while(&mut first_run, &run.link, true);
    assert!(!first_run.is_open());
    let mut next = FirstRun::new();
    poll_for_a_while(&mut next, &run.link, true);
    assert!(!next.is_open());
    assert!(run.link.shutdown(support::TIMEOUT));
}

#[test]
fn opened_by_hand_first_it_does_not_open_by_itself_after_later() {
    let run = Run::start_with(|settings, _| settings["FIRST_RUN_SETUP_AUTO_OPEN"] = json!(true));
    run.ready();
    let mut first_run = FirstRun::new();
    // Opened from its line before the notice is settled, and closed with "Later".
    first_run.open();
    poll_for_a_while(&mut first_run, &run.link, false);
    eventually("the core stops it opening by itself", || {
        first_run.poll(&run.link, false);
        run.read("first_run_setup_auto_open") == json!(false)
    });
    first_run.close();
    // Once the notice is settled, it does not open again by itself.
    poll_for_a_while(&mut first_run, &run.link, true);
    assert!(!first_run.is_open());
    assert!(run.link.shutdown(support::TIMEOUT));
}

#[test]
fn over_saved_settings_it_never_opens_by_itself() {
    // Settings saved before the setup existed: an update never opens it.
    let run = Run::start();
    run.ready();
    assert_eq!(run.read("first_run_setup_auto_open"), json!(false));
    let mut first_run = FirstRun::new();
    poll_for_a_while(&mut first_run, &run.link, true);
    assert!(!first_run.is_open());
    assert!(run.link.shutdown(support::TIMEOUT));
}

/// Draws the setup over a running core, as the settings window does.
struct Host {
    applied_language: String,
    first_run: FirstRun,
    link: Arc<CoreLink>,
    theme: SegalTheme,
    outcomes: Vec<Outcome>,
}

impl Host {
    fn config(&self) -> &Config {
        self.link.backend().core().config()
    }
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let before = astarot_i18n::language();
        let theme = self.theme;
        let link = Arc::clone(&self.link);
        self.first_run.poll(&link, true);
        let found = Found { mic: None, virtual_mic: None, desktop_captions: None };
        let config = link.backend().core().config();
        let outcome = self.first_run.show(ui, &theme, config, Some(&link), &found);
        assert_eq!(astarot_i18n::language(), before, "a selector must not preview an unconfirmed language");
        astarot_ui::settings::apply_saved_language(ui, config, &mut self.applied_language);
        if outcome != Outcome::default() {
            self.outcomes.push(outcome);
        }
    }
}

#[test]
fn the_ticked_display_settings_and_done_are_saved_by_the_core() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["USAGE_ENVIRONMENT"] = json!("vr");
        settings["OVERLAY_SMALL_LOG"] = json!(false);
    });
    run.ready();
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let mut first_run = FirstRun::new();
    first_run.open();
    let applied_language = run.link.backend().core().config().read(keys::UI_LANGUAGE);
    let host = Host { applied_language, first_run, link: Arc::clone(&run.link), theme, outcomes: Vec::new() };
    let mut stage = Stage::new(host, theme.to_cpui_theme(), 900.0, 1400.0);
    stage.frames_until("the flags are read", |stage| stage.app.first_run.is_suggested());

    // In VR, with its captions off: those captions are offered. Ticked, "Next" turns them on.
    let words = tr!(text::uses::DISPLAY_DEFAULTS, items = text::uses::display_default::VR_CAPTIONS.to_string()).to_string();
    stage.click(Role::CheckBox, &words);
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    stage.frames_until("the core turns the captions in VR on", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG));
    assert_eq!(stage.app.first_run.step(), Step::Prepare);
    assert_eq!(run.read("first_run_setup"), json!(true), "the suggestion stands until Done");

    // "Done" ends the suggestion and turns nothing else on.
    stage.click(Role::Button, &text::DONE.to_string());
    eventually("the core ends the suggestion", || run.read("first_run_setup") == json!(false));
    assert!(!stage.app.first_run.is_open());
    assert_eq!(run.read("first_run_setup_auto_open"), json!(false));
    assert!(run.link.shutdown(support::TIMEOUT));
}

#[test]
fn choosing_a_language_in_first_run_switches_the_screen_at_once() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let mut first_run = FirstRun::new();
    first_run.open();
    let applied_language = run.link.backend().core().config().read(keys::UI_LANGUAGE);
    let host = Host { applied_language, first_run, link: Arc::clone(&run.link), theme, outcomes: Vec::new() };
    let mut stage = Stage::new(host, theme.to_cpui_theme(), 900.0, 1400.0);
    stage.frames_until("language radios are ready", |stage| {
        stage.find(Role::RadioButton, "日本語").is_some_and(|node| !node.is_disabled())
    });

    stage.click(Role::RadioButton, "日本語");
    stage.frames_until("the saved language reaches the screen", |stage| {
        stage.app.config().read(keys::UI_LANGUAGE) == "ja" && stage.app.applied_language == "ja"
    });
    assert_eq!(astarot_i18n::language(), "ja");
    let ja_next = astarot_i18n::keys::first_run_setup::uses::NEXT.to_string();
    stage.frames_until("step 1 switches to Japanese immediately", |stage| stage.find(Role::Button, &ja_next).is_some());
    assert!(!stage.says("再起動すると"), "no restart-later notice is shown");
    assert!(run.link.shutdown(support::TIMEOUT));
}
