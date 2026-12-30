//! The first-run setup, drawn off screen without a core: what each step says, that the uses are
//! saved as they are chosen and nothing else is, the ways out, and what the second step leads
//! to. Opening it by itself, and what reaches a running core, are covered in
//! `native/app/tests/first_run.rs`.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment as CoreEnvironment, Platform as CorePlatform, keys};
use astarot_i18n::keys::first_run_setup as text;
use astarot_i18n::tr;
use astarot_i18n::keys::cpui::first_run as steps;
use astarot_ui::first_run::{DisplayDefault, FirstRun, Found, Outcome, Step, display_defaults, larger_desktop_look};
use astarot_ui::settings_frame::PageId;
use astarot_ui::setup_progress::{ReadinessSource, SetupMonitor, Speaker, StepStatus};
use cpui::accesskit::{Node, NodeId, Role};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;

fn open_config(dir: &Path) -> Arc<Config> {
    let env = CoreEnvironment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![CoreEnvironment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

struct Host {
    first_run: FirstRun,
    monitor: SetupMonitor,
    config: Arc<Config>,
    theme: SegalTheme,
    found: Found,
    original_captions: bool,
    outcomes: Vec<Outcome>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        ui.column().fill().bg(theme.palette.canvas).children(|ui| {
            self.first_run.return_button(ui);
            ui.button("behind the setup");
        });
        let mut progress = self.monitor.evaluate(&self.config, &self.found);
        progress.original_captions = self.original_captions;
        let outcome = self.first_run.show(ui, &theme, &self.config, None, &self.found, &progress);
        if outcome != Outcome::default() {
            self.outcomes.push(outcome);
        }
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
    _dir: tempfile::TempDir,
}

impl Stage {
    fn new(found: Found) -> Self {
        Self::with_height(found, 1400.0)
    }

    /// In a window `height` high.
    fn with_height(found: Found, height: f32) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut first_run = FirstRun::new();
        first_run.set_for_test(true, false);
        first_run.open();
        let mut monitor = SetupMonitor::new();
        monitor.set_for_test(
            ReadinessSource::Loaded(serde_json::json!({
                "translation": { "ready": false, "reason": "translation_model", "action": "translation" },
                "transcription_send": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                "transcription_receive": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                "ocr": { "ready": false, "reason": "ocr_models", "action": "ocr_models" },
                "tts": { "ready": false, "reason": "tts_source", "action": "tts" },
                "rvc": { "ready": false, "reason": "rvc_model", "action": "rvc" },
            })),
            Some("not_found"),
        );
        let app = Host { first_run, monitor, config, theme, found, original_captions: false, outcomes: Vec::new() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(900.0, height, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0, _dir: dir };
        stage.frames(4);
        stage
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.app);
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn find(&self, role: Role, label: &str) -> Option<Node> {
        self.nodes().into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    // The full checklist can extend below the viewport. Tab scrolls the action into view.
    fn activate(&mut self, name: &str) {
        for _ in 0..self.nodes().len() {
            if self.focused() == Some((Role::Button, name.to_owned())) {
                self.key(Key::Enter);
                return;
            }
            self.key(Key::Tab);
        }
        panic!("no focusable button named {name}");
    }

    fn expand(&mut self, title: astarot_i18n::Key) {
        let title = title.to_string();
        let expanded = steps::STEP_COLLAPSE.to_string();
        if self.find(Role::Button, &title).expect("step").description() != Some(&expanded) {
            self.click(Role::Button, &title);
        }
        assert_eq!(self.find(Role::Button, &title).unwrap().description(), Some(expanded.as_str()));
    }

    fn click(&mut self, role: Role, label: &str) {
        let node = self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}"));
        let b = node.bounds().expect("bounds");
        let r = Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
        self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    fn purpose(&self, id: &str) -> String {
        let purpose = astarot_ui::settings_frame::Purpose::from_id(id).expect("a use");
        format!("{} — {}", purpose.label(), purpose.description())
    }

    fn uses(&self) -> Vec<String> {
        self.app.config.read(keys::USAGE_PRESETS)
    }
}

#[test]
fn the_first_step_asks_the_language_and_the_uses_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(Found::default());
        for key in [text::TITLE, text::uses::LEAD, text::uses::ENVIRONMENT, text::uses::PURPOSES] {
            assert!(stage.says(&key.to_string()), "{language}: {key:?}");
        }
        assert!(stage.says("UI Language / 言語"), "{language}");
        assert!(stage.find(Role::RadioButton, "English").is_some() && stage.find(Role::RadioButton, "日本語").is_some(), "{language}");
        assert!(stage.find(Role::CheckBox, &text::uses::EVERYTHING.to_string()).is_some(), "{language}");
        // "Next" has the keyboard when it opens.
        assert_eq!(stage.focused(), Some((Role::Button, text::uses::NEXT.to_string())), "{language}");
    }
}

#[test]
fn in_a_low_window_tab_goes_round_every_control_of_the_step() {
    let _language = astarot_i18n::testing::use_language("en");
    // The language waits for the core, so the first usable control is the environment.
    let mut stage = Stage::with_height(Found::default(), 360.0);
    let first = astarot_ui::settings_frame::usage::Environment::ALL[0].label().to_string();
    assert_eq!(stage.focused(), Some((Role::RadioButton, first)));
    // And back with Shift+Tab, to "Next".
    stage.ctx.input.shift = true;
    stage.ctx.input.keys.push(Key::Tab);
    stage.frames(1);
    stage.ctx.input.shift = false;
    stage.frames(2);
    assert_eq!(stage.focused(), Some((Role::Button, text::uses::NEXT.to_string())));
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::RadioButton, astarot_ui::settings_frame::usage::Environment::ALL[0].label().to_string())));
}

#[test]
fn the_uses_are_saved_as_they_are_chosen_and_the_last_one_stays() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found::default());
    // A new profile uses the app for translation.
    assert_eq!(stage.uses(), ["translation"]);
    let translation = stage.purpose("translation");
    assert!(stage.find(Role::CheckBox, &translation).expect("translation").is_disabled(), "the last use picked stays");

    let voice = stage.purpose("voice_changer");
    stage.click(Role::CheckBox, &voice);
    assert_eq!(stage.uses(), ["translation", "voice_changer"]);
    stage.click(Role::CheckBox, &translation);
    assert_eq!(stage.uses(), ["voice_changer"]);

    // "Show everything" and the uses exclude each other; unticked, it goes back to translation.
    stage.click(Role::CheckBox, &text::uses::EVERYTHING.to_string());
    assert_eq!(stage.uses(), ["all"]);
    stage.click(Role::CheckBox, &text::uses::EVERYTHING.to_string());
    assert_eq!(stage.uses(), ["translation"]);

    stage.click(Role::RadioButton, "Desktop");
    assert_eq!(stage.app.config.read(keys::USAGE_ENVIRONMENT), "desktop");
    assert_eq!(stage.app.first_run.step(), Step::Uses, "choosing does not move on");
}

#[test]
fn later_and_escape_close_the_setup_and_write_nothing() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found::default());
    let before = (stage.uses(), stage.app.config.read(keys::USAGE_ENVIRONMENT), stage.app.config.read(keys::OVERLAY_SMALL_LOG));
    stage.click(Role::Button, &text::LATER.to_string());
    assert!(!stage.app.first_run.is_open());
    stage.frames(5);
    assert!(stage.find(Role::Button, &text::uses::NEXT.to_string()).is_none());
    assert_eq!((stage.uses(), stage.app.config.read(keys::USAGE_ENVIRONMENT), stage.app.config.read(keys::OVERLAY_SMALL_LOG)), before);
    assert!(stage.app.first_run.is_suggested(), "the suggestion stands");

    let mut stage = Stage::new(Found::default());
    stage.key(Key::Escape);
    stage.frames(5);
    assert!(!stage.app.first_run.is_open());
    assert!(stage.app.outcomes.is_empty(), "nothing to do for the host");
}

#[test]
fn the_display_settings_are_offered_behind_one_unticked_checkbox() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found { desktop_captions: Some(false), ..Found::default() });
    // Used in both places, with both captions off: both are offered, larger text is not.
    let offers = display_defaults(&stage.app.config, Some(false));
    assert_eq!(offers, [DisplayDefault::DesktopCaptions, DisplayDefault::VrCaptions]);
    let words = tr!(text::uses::DISPLAY_DEFAULTS, items = "captions on the desktop, the one-line captions in VR").to_string();
    let checkbox = stage.find(Role::CheckBox, &words).expect("the offer");
    assert!(checkbox.toggled() != Some(cpui::accesskit::Toggled::True), "unticked");
    // Next without the tick turns nothing on.
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert_eq!(stage.app.first_run.step(), Step::Prepare);
    assert!(stage.app.outcomes.iter().all(|outcome| outcome.display.is_empty()));

    // Ticked, Next hands the host what to turn on.
    let mut stage = Stage::new(Found { desktop_captions: Some(false), ..Found::default() });
    stage.click(Role::CheckBox, &words);
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert_eq!(stage.app.outcomes.last().map(|outcome| outcome.display.clone()), Some(vec![DisplayDefault::DesktopCaptions, DisplayDefault::VrCaptions]));

    // Captions and reading support, with the window below 120%: larger text too. Where the
    // desktop captions cannot show, they are not offered.
    stage.app.config.write(keys::USAGE_PRESETS, vec!["accessibility".to_owned()]).expect("uses");
    stage.app.config.write(keys::UI_SCALING, 100).expect("scaling");
    assert_eq!(display_defaults(&stage.app.config, None), [DisplayDefault::VrCaptions, DisplayDefault::LargerText]);
    stage.app.config.write(keys::USAGE_ENVIRONMENT, "desktop".to_owned()).expect("environment");
    stage.app.config.write(keys::UI_SCALING, 120).expect("scaling");
    let look = larger_desktop_look(&stage.app.config.read_json(keys::OVERLAY_DESKTOP_SETTINGS));
    stage.app.config.write_json(keys::OVERLAY_DESKTOP_SETTINGS, look).expect("the larger look");
    assert_eq!(display_defaults(&stage.app.config, Some(true)), Vec::<DisplayDefault>::new(), "nothing would change");
}

#[test]
fn the_second_step_says_what_was_found_and_leads_to_the_pages_of_the_uses() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found { mic: Some("USB Mic".into()), virtual_mic: Some(false), ..Found::default() });
    stage.app.config.write(keys::USAGE_PRESETS, vec!["voice_changer".to_owned()]).expect("uses");
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert!(stage.says(&astarot_i18n::keys::cpui::first_run::STEP_DEVICE.to_string()));
    stage.expand(steps::STEP_DEVICE);
    assert!(stage.says("Microphone: USB Mic"));
    assert!(stage.says(&format!("Virtual microphone: {}", text::found::VIRTUAL_MIC_MISSING)));
    // The voice changer needs neither speech recognition nor translation.
    assert!(!stage.says(&text::recognition::HEADING.to_string()));
    assert!(!stage.says(&text::translation::HEADING.to_string()));
    stage.expand(steps::STEP_MODELS);
    let rvc = "Set up on the Voice changer (RVC) page";
    assert!(stage.find(Role::Button, rvc).is_some(), "{:?}", stage.nodes().iter().filter(|(_, n)| n.role() == Role::Button).map(|(_, n)| n.label().unwrap_or_default().to_owned()).collect::<Vec<_>>());
    stage.click(Role::Button, rvc);
    assert_eq!(stage.app.outcomes.last().and_then(|outcome| outcome.open_page), Some(PageId::Rvc));
    assert!(!stage.app.first_run.is_open(), "the setup closes for the page");

    stage.frames(3);
    stage.click(Role::Button, &astarot_i18n::keys::cpui::safeguard::RETURN_SETUP.to_string());
    assert!(stage.app.first_run.is_open());
    assert_eq!(stage.app.first_run.step(), Step::Prepare);
    assert!(stage.says(&astarot_i18n::keys::cpui::first_run::STEP_MODELS.to_string()));

    // Device, VRChat, Captions, and Control panel are all directly reachable from Step 2.
    stage.expand(steps::STEP_DEVICE);
    stage.click(Role::Button, "Open the Device page");
    assert_eq!(stage.app.outcomes.last().and_then(|o| o.open_page), Some(PageId::Device));
    stage.app.config.write(keys::USAGE_PRESETS, vec!["translation".to_owned()]).expect("uses");
    stage.click(Role::Button, &astarot_i18n::keys::cpui::safeguard::RETURN_SETUP.to_string());
    stage.expand(steps::STEP_VRCHAT);
    stage.click(Role::Button, "Open the VRChat page");
    assert_eq!(stage.app.outcomes.last().and_then(|o| o.open_page), Some(PageId::Vrchat));
    stage.click(Role::Button, &astarot_i18n::keys::cpui::safeguard::RETURN_SETUP.to_string());
    stage.expand(steps::STEP_CAPTIONS);
    stage.click(Role::Button, "Open the Captions and VR page");
    assert_eq!(stage.app.outcomes.last().and_then(|o| o.open_page), Some(PageId::Vr));
    stage.click(Role::Button, &astarot_i18n::keys::cpui::safeguard::RETURN_SETUP.to_string());
    stage.expand(steps::STEP_CAPTIONS);
    stage.click(Role::Button, &astarot_i18n::keys::cpui::first_run::OPEN_CONTROL_PANEL.to_string());
    assert!(stage.app.outcomes.last().is_some_and(|o| o.open_control_panel));

    // The virtual microphone's guide, from its row.
    let mut stage = Stage::new(Found { virtual_mic: Some(false), ..Found::default() });
    stage.app.config.write(keys::USAGE_PRESETS, vec!["voice_changer".to_owned()]).expect("uses");
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert!(stage.says(&steps::MIC_ABSENT.to_string()));
    stage.expand(steps::STEP_DEVICE);
    assert!(stage.says(&text::found::MIC_MISSING.to_string()));
    stage.click(Role::Button, &text::found::VIRTUAL_MIC_OPEN.to_string());
    assert!(stage.app.outcomes.last().is_some_and(|outcome| outcome.open_virtual_mic_guide));

    // Everything: speech recognition, plus all pages. The core asks for an engine. None can be
    // chosen yet, so what is said is what brings one: a model.
    let mut stage = Stage::new(Found::default());
    stage.click(Role::CheckBox, &text::uses::EVERYTHING.to_string());
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert!(stage.says(&astarot_i18n::keys::cpui::first_run::REASON_ASR_MODELS.to_string()));
    for page in ["Open the Speech recognition (ASR) page", "Open the Translation page", "Open the Text to speech (TTS) page"] {
        assert!(stage.says(page), "{page}");
    }
    for (step, page) in [
        (steps::STEP_DEVICE, "Open the Device page"),
        (steps::STEP_VRCHAT, "Open the VRChat page"),
        (steps::STEP_CAPTIONS, "Open the Captions and VR page"),
    ] {
        stage.expand(step);
        assert!(stage.says(page), "{page}");
    }
    // Back returns to Step 1 without losing progress.
    stage.activate(&astarot_i18n::keys::cpui::first_run::BACK.to_string());
    assert_eq!(stage.app.first_run.step(), Step::Uses);
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    // Done closes it; without a core nothing is written.
    stage.activate(&text::DONE.to_string());
    assert!(!stage.app.first_run.is_open());
}

/// A use is prepared to the end without the parts that its menu leaves out: the voice changer has
/// neither a VRChat page nor a captions page there. Every use still starts from the control panel.
#[test]
fn the_second_step_asks_only_for_what_the_uses_have() {
    let _language = astarot_i18n::testing::use_language("en");
    let everything_ready = ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"]
        .map(|feature| (feature.to_owned(), serde_json::json!({ "ready": true })));
    let look = |(uses, vrchat): (&[&str], &str)| {
        let mut stage = Stage::new(Found {
            mic: Some("USB Mic".into()),
            speaker: Speaker::Named("Headset".into()),
            virtual_mic: Some(true),
            desktop_captions: Some(false),
            ..Found::default()
        });
        let readiness = serde_json::Value::Object(everything_ready.clone().into_iter().collect());
        stage.app.monitor.set_for_test(ReadinessSource::Loaded(readiness), Some(vrchat));
        stage.app.config.write(keys::USAGE_PRESETS, uses.iter().map(|&id| id.to_owned()).collect()).expect("uses");
        stage.app.config.write(keys::SEND_MESSAGE_TO_VRC, true).expect("VRChat is looked for only while messages go to it");
        // The uses change what the step offers, which moves "Next".
        stage.frames(1);
        stage.click(Role::Button, &text::uses::NEXT.to_string());
        let progress = (0..=4).flat_map(|total| (0..=total).map(move |done| format!("{done}/{total}")))
            .find(|counted| stage.says(&format!("Setup progress: {counted}")));
        let open_panel = astarot_i18n::keys::cpui::first_run::OPEN_CONTROL_PANEL.to_string();
        if stage.find(Role::Button, &steps::STEP_VRCHAT.to_string()).is_some() { stage.expand(steps::STEP_VRCHAT); }
        let vr = stage.find(Role::Button, "Open the VRChat page").is_some();
        let captions = stage.find(Role::Button, &steps::STEP_CAPTIONS.to_string()).is_some();
        stage.expand(if captions { steps::STEP_CAPTIONS } else { steps::STEP_START });
        let ways = [vr, stage.find(Role::Button, "Open the Captions and VR page").is_some(), stage.find(Role::Button, &open_panel).is_some()];
        (progress.expect("how far the setup is"), ways)
    };
    // No captions are on. The models and the devices are ready.
    let expected: [(&[&str], &str, &str, [bool; 3]); 8] = [
        (&["translation"], "not_found", "2/4", [true, true, true]),
        (&["translation"], "found", "3/4", [true, true, true]),
        (&["nonverbal"], "not_found", "2/4", [true, true, true]),
        (&["accessibility"], "found", "2/3", [false, true, true]),
        (&["voice_changer"], "not_found", "2/2", [false, false, true]),
        (&["accessibility", "voice_changer"], "not_found", "2/3", [false, true, true]),
        (&["translation", "voice_changer"], "not_found", "2/4", [true, true, true]),
        (&["all"], "not_found", "2/4", [true, true, true]),
    ];
    for (uses, vrchat, progress, ways) in expected {
        assert_eq!(look((uses, vrchat)), (progress.to_owned(), ways), "{uses:?}, VRChat {vrchat}: the ways to VRChat, the captions, the control panel");
    }
}

/// The boxes of the questions or the steps shown, from the top: the name of each, and the names of
/// the controls that stand in it.
fn boxes(stage: &Stage) -> Vec<(String, Vec<String>)> {
    let nodes = stage.nodes();
    let named = |roles: &[Role]| -> Vec<(String, cpui::accesskit::Rect)> {
        let of_role = nodes.iter().filter(|(_, n)| roles.contains(&n.role()));
        of_role.filter_map(|(_, n)| Some((n.label()?.to_owned(), n.bounds()?))).collect()
    };
    let inside = |outer: &cpui::accesskit::Rect, b: &cpui::accesskit::Rect| b.x0 >= outer.x0 && b.x1 <= outer.x1 && b.y0 >= outer.y0 && b.y1 <= outer.y1;
    let headings = named(&[Role::Heading]);
    let controls = named(&[Role::Button, Role::RadioButton, Role::CheckBox]);
    let mut groups = named(&[Role::Group, Role::RadioGroup]);
    groups.sort_by(|a, b| a.1.y0.total_cmp(&b.1.y0));
    for pair in groups.windows(2) {
        assert!(pair[0].1.y1 < pair[1].1.y0, "a gap between the boxes: {pair:?}");
    }
    let of_box = |(name, area): &(String, cpui::accesskit::Rect)| {
        let heads: Vec<_> = headings.iter().filter(|(_, b)| inside(area, b)).map(|(words, _)| words.clone()).collect();
        assert_eq!(heads.len(), 1, "one heading in the box of {name}: {heads:?}");
        assert!(heads[0].ends_with(name.as_str()), "{name}: {heads:?}");
        (heads[0].clone(), controls.iter().filter(|(_, b)| inside(area, b)).map(|(words, _)| words.clone()).collect())
    };
    groups.iter().map(of_box).collect()
}

/// Each question and each step stands in a box of its own, with its number at the head. The numbers
/// go up by one over the steps shown: one that the uses do not need leaves no gap.
#[test]
fn each_question_and_each_step_has_a_box_of_its_own_and_a_number() {
    use astarot_i18n::keys::cpui::first_run as own;
    use astarot_ui::settings_frame::usage::Environment;

    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let numbered = |names: &[String]| -> Vec<String> { names.iter().enumerate().map(|(i, name)| format!("{}. {name}", i + 1)).collect() };
        let stage = Stage::new(Found { desktop_captions: Some(false), ..Found::default() });
        let questions = boxes(&stage);
        let names = ["UI Language / 言語".to_owned(), text::uses::ENVIRONMENT.to_string(), text::uses::PURPOSES.to_string()];
        assert_eq!(questions.iter().map(|(head, _)| head.clone()).collect::<Vec<_>>(), numbered(&names));
        assert_eq!(questions[0].1, ["English", "日本語"]);
        assert_eq!(questions[1].1, Environment::ALL.map(|place| place.label().to_string()));
        assert_eq!(questions[2].1.len(), 5, "the four uses and everything: {:?}", questions[2].1);

        let page = |id: PageId| tr!(astarot_i18n::keys::config_page::page_link::OPEN, page = id.label().to_string()).to_string();
        let (models, device, vrchat) = (own::STEP_MODELS.to_string(), own::STEP_DEVICE.to_string(), own::STEP_VRCHAT.to_string());
        let (captions, start) = (own::STEP_CAPTIONS.to_string(), own::STEP_START.to_string());
        let panel = own::OPEN_CONTROL_PANEL.to_string();
        let expected = [
            ("translation", vec![models.clone(), device.clone(), vrchat, captions.clone()], vec![page(PageId::Vr), panel.clone()]),
            ("accessibility", vec![models.clone(), device.clone(), captions], vec![page(PageId::Vr), panel.clone()]),
            ("voice_changer", vec![models, device, start], vec![panel]),
        ];
        for (uses, names, last) in expected {
            let mut stage = Stage::new(Found { virtual_mic: Some(true), ..Found::default() });
            stage.app.config.write(keys::USAGE_PRESETS, vec![uses.to_owned()]).expect("uses");
            // The uses change what the step offers, which moves "Next".
            stage.frames(1);
            stage.click(Role::Button, &text::uses::NEXT.to_string());
            let steps = boxes(&stage);
            assert_eq!(steps.iter().map(|(head, _)| head.clone()).collect::<Vec<_>>(), numbered(&names), "{uses}");
            stage.expand(own::STEP_DEVICE);
            assert_eq!(boxes(&stage)[1].1, [own::STEP_DEVICE.to_string(), page(PageId::Device)]);
            let last_title = if uses == "voice_changer" { own::STEP_START } else { own::STEP_CAPTIONS };
            stage.expand(last_title);
            assert_eq!(boxes(&stage).last().expect("steps").1[1..], last, "{uses}");
        }
    }
}

/// The keyboard starts on "Next", at the foot. A dialog higher than the window would be scrolled
/// down to it, with its top out of view.
#[test]
fn the_first_step_fits_the_window_the_app_opens_with() {
    use segal_cpui::{FontConfig, FontStrategy};

    // The font the app carries, so that the PC's fonts do not decide the height.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/NotoSansJP[wght].ttf");
    let font_set = FontConfig::default().with_strategy(FontStrategy::FontFile { path, fallback_os: true }).to_cpui_font_set();
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let height_in = |window: f32| {
            // As on a new install, with the offer of the display settings.
            let mut stage = Stage::new(Found { desktop_captions: Some(false), ..Found::default() });
            stage.target = Offscreen::with_fonts(870.0, window, 1.0, &font_set).expect("offscreen");
            stage.frames(4);
            assert_eq!(stage.focused(), Some((Role::Button, text::uses::NEXT.to_string())), "{language}");
            let dialog = stage.nodes().into_iter().find(|(_, n)| n.role() == Role::Dialog).and_then(|(_, n)| n.bounds()).expect("dialog");
            dialog.y1 - dialog.y0
        };
        assert_eq!(height_in(654.0), height_in(2000.0), "{language}: the window does not make the dialog lower");
    }
}

/// The dialog keeps its width at a larger UI size, so the names of the ways out of it can be wider
/// than their box. The button is then cut in the middle and still has the whole name.
#[test]
fn step2_stays_inside_its_dialog_at_every_ui_size() {
    use segal_cpui::FontConfig;

    let font_set = FontConfig::default().to_cpui_font_set();
    for (language, scaling) in [("ja", 100), ("en", 100), ("ja", 200), ("en", 200)] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::new(Found { virtual_mic: Some(false), ..Found::default() });
        stage.app.config.write(keys::USAGE_PRESETS, vec!["all".to_owned()]).expect("all uses");
        stage.app.theme = stage.app.theme.with_ui_scaling(scaling);
        stage.ctx = Context::new(stage.app.theme.to_cpui_theme());
        stage.ctx.set_window_focused(true);
        stage.target = Offscreen::with_fonts(680.0, 4000.0, 1.0, &font_set).expect("offscreen");
        stage.app.first_run.open_checklist();
        stage.frames(4);
        assert_eq!(stage.app.first_run.step(), Step::Prepare);

        let groups = boxes(&stage);
        assert_eq!(groups.len(), 4, "{language} at {scaling}%");
        let rvc = tr!(
            astarot_i18n::keys::config_page::page_link::DO,
            action = text::rvc::ACTION.to_string(),
            page = PageId::Rvc.label().to_string()
        )
        .to_string();
        assert!(groups[0].1.contains(&rvc), "{language} at {scaling}%: {:?}", groups[0].1);
        stage.expand(steps::STEP_DEVICE);
        let boxes = boxes(&stage);
        assert!(boxes[1].1.contains(&text::found::VIRTUAL_MIC_OPEN.to_string()), "{language} at {scaling}%: {:?}", boxes[1].1);

        let nodes = stage.nodes();
        let dialog = nodes.iter().find(|(_, n)| n.role() == Role::Dialog).and_then(|(_, n)| n.bounds()).expect("dialog");
        for (_, node) in &nodes {
            let Some(b) = node.bounds() else { continue };
            // The button behind the dialog and the window itself are not of the setup.
            if matches!(node.role(), Role::Window | Role::Dialog) || b.y0 < dialog.y0 || b.y1 > dialog.y1 {
                continue;
            }
            let words = node.label().or(node.value());
            assert!(b.x0 >= dialog.x0 && b.x1 <= dialog.x1, "{language} at {scaling}%: {:?} {words:?} leaves the dialog ({b:?} in {dialog:?})", node.role());
        }
    }
}

#[test]
fn purpose_tiles_share_a_size_when_the_title_and_hint_wrap() {
    use segal_cpui::{FontConfig, FontStrategy};

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/NotoSansJP[wght].ttf");
    let fonts = FontConfig::default().with_strategy(FontStrategy::FontFile { path, fallback_os: true }).to_cpui_font_set();
    for lang in ["en", "ja"] {
        let _language = astarot_i18n::testing::use_language(lang);
        let mut stage = Stage::new(Found { desktop_captions: Some(false), ..Found::default() });
        stage.target = Offscreen::with_fonts(870., 654., 1., &fonts).unwrap();
        stage.app.config.write(keys::USAGE_PRESETS, vec!["translation".into(), "accessibility".into()]).unwrap();
        stage.frames(6);

        // Trace the fill down the empty strip between each checkbox and its tile's right border.
        let shot = stage.target.snapshot();
        let tiles = ["translation", "nonverbal", "voice_changer", "accessibility"].map(|id| {
            let b = stage.find(Role::CheckBox, &stage.purpose(id)).unwrap().bounds().unwrap();
            let x = b.x1.round() as usize + 1;
            let y = b.y0.round() as usize;
            let pixel = |row: usize| shot.pixels[row * shot.width as usize + x];
            let fill = pixel(y);
            let top = (0..y).rev().find(|&row| pixel(row) != fill).unwrap();
            let bottom = (y..shot.height as usize).find(|&row| pixel(row) != fill).unwrap();
            (x, top, bottom)
        });
        for tile in tiles {
            assert!((tile.2 - tile.1).abs_diff(tiles[0].2 - tiles[0].1) <= 1, "{lang}: {tiles:?}");
        }
        for [left, right] in [[tiles[0], tiles[1]], [tiles[2], tiles[3]]] {
            assert!(left.0 < right.0 && left.1.abs_diff(right.1) <= 1, "{lang}: {tiles:?}");
        }
        assert_eq!((tiles[0].0, tiles[1].0), (tiles[2].0, tiles[3].0));
    }
}

#[test]
fn step1_checkboxes_wrap_within_default_window_and_label_click_toggles() {
    use segal_cpui::FontConfig;

    let font_set = FontConfig::default().to_cpui_font_set();
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        for scaling in [100, 120] {
            let dir = tempfile::tempdir().expect("tempdir");
            let config = open_config(dir.path());
            let theme = SegalTheme::lilac().with_reduced_motion(true).with_ui_scaling(scaling);
            let mut first_run = FirstRun::new();
            first_run.set_for_test(true, false);
            first_run.open();
            let mut app = Host {
                first_run,
                monitor: SetupMonitor::new(),
                config,
                theme,
                found: Found { desktop_captions: Some(false), ..Found::default() },
                original_captions: false,
                outcomes: Vec::new(),
            };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::with_fonts(870.0, 654.0, 1.0, &font_set).expect("offscreen");
            let start = Instant::now();
            for i in 1..=4u64 {
                ctx.input.time = Some(start + Duration::from_millis(i * 16));
                let _ = ctx.frame(&mut target, &mut app);
            }
            let nodes = ctx.accessibility().nodes;
            let dialog = nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Dialog)
                .and_then(|(_, n)| n.bounds())
                .expect("dialog bounds");
            // Every checkbox and label inside the dialog stays within the dialog's right edge.
            for (_, node) in &nodes {
                if !matches!(node.role(), Role::CheckBox | Role::Label) {
                    continue;
                }
                let Some(b) = node.bounds() else { continue };
                if b.x0 >= dialog.x0 - 1.0 && b.y0 >= dialog.y0 - 1.0 && b.y1 <= dialog.y1 + 1.0 {
                    assert!(
                        b.x1 <= dialog.x1 + 1.0,
                        "{language} at {scaling}%: {:?} {:?} overflows dialog right edge ({b:?} vs {dialog:?})",
                        node.role(),
                        node.label().or(node.value())
                    );
                }
            }
            // Clicking the wrapped label text of a checkbox toggles it too.
            let voice = astarot_ui::settings_frame::Purpose::from_id("voice_changer").expect("purpose");
            let words = voice.label().to_string();
            let label_bounds = nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Label && n.value() == Some(words.as_str()))
                .and_then(|(_, n)| n.bounds())
                .expect("wrapped checkbox label");
            let click_at = ((label_bounds.x0 + label_bounds.x1) as f32 / 2.0, (label_bounds.y0 + label_bounds.y1) as f32 / 2.0);
            let mut ms = 80u64;
            let mut step = |ctx: &mut Context, target: &mut Offscreen, app: &mut Host| {
                ms += 16;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let _ = ctx.frame(target, app);
            };
            ctx.input.pointer = Some(click_at);
            step(&mut ctx, &mut target, &mut app);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            step(&mut ctx, &mut target, &mut app);
            (ctx.input.released, ctx.input.down) = (true, false);
            step(&mut ctx, &mut target, &mut app);
            ctx.input.pointer = None;
            for _ in 0..3 {
                step(&mut ctx, &mut target, &mut app);
            }
            let presets: Vec<String> = app.config.read(keys::USAGE_PRESETS);
            assert!(presets.contains(&"voice_changer".to_owned()), "{language} at {scaling}%: label click should toggle checkbox: {presets:?}");
        }
    }
}

#[test]
fn step2_initial_focus_keeps_what_was_found_visible() {
    use segal_cpui::FontConfig;

    let font_set = FontConfig::default().to_cpui_font_set();
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.write(keys::USAGE_PRESETS, vec!["all".to_owned()]).expect("all uses");
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut first_run = FirstRun::new();
        first_run.set_for_test(true, false);
        first_run.open();
        let mut monitor = SetupMonitor::new();
        monitor.set_for_test(
            ReadinessSource::Loaded(serde_json::json!({
                "translation": { "ready": false, "reason": "translation_model", "action": "translation" },
                "transcription_send": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                "transcription_receive": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                "ocr": { "ready": false, "reason": "ocr_models", "action": "ocr_models" },
                "tts": { "ready": false, "reason": "tts_source", "action": "tts" },
                "rvc": { "ready": false, "reason": "rvc_model", "action": "rvc" },
            })),
            Some("not_found"),
        );
        let mut app = Host {
            first_run,
            monitor,
            config,
            theme,
            found: Found { virtual_mic: Some(false), desktop_captions: Some(false), ..Found::default() },
            original_captions: false,
            outcomes: Vec::new(),
        };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::with_fonts(870.0, 654.0, 1.0, &font_set).expect("offscreen");
        let start = Instant::now();
        let mut ms = 0u64;
        let mut frames = |ctx: &mut Context, target: &mut Offscreen, app: &mut Host, count: u32| {
            for _ in 0..count {
                ms += 16;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let _ = ctx.frame(target, app);
            }
        };
        frames(&mut ctx, &mut target, &mut app, 4);

        // Click "Next" to enter Step 2.
        let next_label = text::uses::NEXT.to_string();
        let next_bounds = ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(next_label.as_str()))
            .and_then(|(_, n)| n.bounds())
            .expect("Next button");
        ctx.input.pointer = Some(((next_bounds.x0 + next_bounds.x1) as f32 / 2.0, (next_bounds.y0 + next_bounds.y1) as f32 / 2.0));
        frames(&mut ctx, &mut target, &mut app, 1);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frames(&mut ctx, &mut target, &mut app, 1);
        (ctx.input.released, ctx.input.down) = (true, false);
        frames(&mut ctx, &mut target, &mut app, 1);
        ctx.input.pointer = None;
        frames(&mut ctx, &mut target, &mut app, 4);

        assert_eq!(app.first_run.step(), Step::Prepare);
        let tree = ctx.accessibility();
        let focused = tree.nodes.iter().find(|(id, n)| *id == tree.focus && n.role() != Role::Window).map(|(_, n)| n.label().unwrap_or_default().to_owned());
        assert_ne!(focused.as_deref(), Some(text::DONE.to_string().as_str()), "{language}: Step 2 should not focus Done at the bottom");

        let dialog = tree.nodes.iter().find(|(_, n)| n.role() == Role::Dialog).and_then(|(_, n)| n.bounds()).expect("dialog");
        let heading_text = format!("1. {}", astarot_i18n::keys::cpui::first_run::STEP_MODELS);
        let heading = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Heading && n.label() == Some(heading_text.as_str()))
            .and_then(|(_, n)| n.bounds())
            .expect("Models heading");
        assert!(
            heading.y0 >= dialog.y0 && heading.y1 <= dialog.y1,
            "{language}: Models heading {heading:?} scrolled outside dialog {dialog:?}"
        );
    }
}

#[test]
fn captions_only_waiting_screen_focuses_the_first_heading() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found::default());
    stage.app.original_captions = true;
    stage.app.monitor.set_for_test(ReadinessSource::Waiting, None);
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert_eq!(stage.focused(), Some((Role::Heading, format!("1. {}", steps::STEP_MODELS))));
}

#[test]
fn a_download_keeps_the_setup_steps_available() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found::default());
    stage.app.config.write(keys::USAGE_PRESETS, vec!["translation".to_owned()]).unwrap();
    stage.app.monitor.set_for_test(ReadinessSource::Loaded(serde_json::json!({
        "translation": {"ready": false, "reason": "translation_downloading"},
        "transcription_send": {"ready": true},
        "transcription_receive": {"ready": true},
    })), None);
    stage.app.first_run.open_checklist();
    stage.frames(4);
    assert_eq!(stage.app.monitor.evaluate(&stage.app.config, &stage.app.found).readiness_status, StepStatus::Waiting);
    assert!(!stage.says(&steps::READINESS_WAITING.to_string()));
    stage.expand(steps::STEP_DEVICE);
    stage.expand(steps::STEP_CAPTIONS);
    stage.click(Role::Button, &steps::OPEN_CONTROL_PANEL.to_string());
    assert!(stage.app.outcomes.last().is_some_and(|o| o.open_control_panel));
}

#[test]
fn step2_renders_waiting_and_failed_readiness_states_with_retry() {
    let _language = astarot_i18n::testing::use_language("en");

    // Waiting state.
    let mut stage = Stage::new(Found::default());
    stage.app.monitor.set_for_test(ReadinessSource::Waiting, None);
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert!(stage.says(&astarot_i18n::keys::cpui::first_run::READINESS_WAITING.to_string()));
    assert!(stage.says(&text::LATER.to_string()));
    assert!(stage.says(&text::DONE.to_string()));
    let waiting_progress = stage.app.monitor.evaluate(&stage.app.config, &Found::default());
    assert_eq!(waiting_progress.readiness_status, StepStatus::Waiting);

    // Failed state with retry button.
    let mut stage = Stage::new(Found::default());
    stage.app.monitor.set_for_test(ReadinessSource::Failed, Some("not_found"));
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    assert!(stage.says(&astarot_i18n::keys::cpui::first_run::READINESS_FAILED.to_string()));
    stage.click(Role::Button, &astarot_i18n::keys::cpui::first_run::RETRY.to_string());
    assert!(stage.app.outcomes.last().is_some_and(|o| o.retry_readiness));
}

#[test]
fn the_mic_guide_distinguishes_saved_models_input_and_chat_delivery() {
    use astarot_i18n::keys::cpui::mic_guide as guide;
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found { mic_level: Some(0.42), mic_chatbox: Some(false), ..Found::default() });
    stage.app.config.write(keys::USAGE_PRESETS, vec!["all".to_owned()]).unwrap();
    stage.app.first_run.open_checklist();
    stage.frames(4);
    assert!(stage.says(&guide::ACQUIRE.to_string()));
    stage.expand(steps::STEP_DEVICE);
    assert!(stage.says("Mic level: 42%"));
    assert!(stage.says(&guide::ROUTE_OFF.to_string()));
    stage.expand(steps::STEP_CAPTIONS);
    assert!(stage.says(&guide::VERIFY.to_string()));
    stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = "recognizer.gguf".into();
        next["profiles"]["asr"]["vad_model"] = "vad.gguf".into();
        next
    });
    stage.app.config.save_now();
    stage.app.config.close();
    stage.app.config = open_config(stage._dir.path());
    let saved = stage.app.config.get("SPEECH_SERVER_SETTINGS");
    assert_eq!(saved["profiles"]["asr"]["model"], "recognizer.gguf");
    assert_eq!(saved["profiles"]["asr"]["vad_model"], "vad.gguf");
    stage.app.found.mic_chatbox = Some(true);
    stage.frames(4);
    stage.expand(steps::STEP_DEVICE);
    assert!(stage.says(&guide::ROUTE_ON.to_string()));
    stage.expand(steps::STEP_MODELS);
    assert!(stage.says(&guide::REUSE.to_string()));
    assert!(!stage.says(&guide::ACQUIRE.to_string()));
}

#[test]
fn a_heading_and_its_chevron_toggle_only_the_details() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found::default());
    stage.app.first_run.open_checklist();
    stage.frames(4);
    let title = steps::STEP_DEVICE.to_string();
    let page = "Open the Device page";
    assert!(stage.find(Role::Button, page).is_none());
    stage.click(Role::Heading, &format!("2. {title}"));
    assert!(stage.find(Role::Button, page).is_some());
    assert!(stage.find(Role::Button, "Open the Speech recognition (ASR) page").is_none());
    stage.click(Role::Button, &title);
    assert!(stage.find(Role::Button, page).is_none());
    stage.activate(&title);
    assert!(stage.find(Role::Button, page).is_some());
    assert!(stage.app.outcomes.is_empty());
}

#[test]
fn the_model_count_survives_folding_and_ready_features_still_open_their_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Found::default());
    stage.app.config.write(keys::USAGE_PRESETS, vec!["translation".to_owned()]).unwrap();
    stage.app.monitor.set_for_test(ReadinessSource::Loaded(serde_json::json!({
        "translation": {"ready": true},
        "transcription_send": {"ready": false, "reason": "asr_models", "action": "transcription"},
        "transcription_receive": {"ready": true}
    })), Some("not_found"));
    stage.app.first_run.open_checklist();
    stage.frames(4);
    let pill = format!("{} · 1/2", steps::STEP_CURRENT);
    assert!(stage.says(&pill));
    stage.click(Role::Button, &steps::STEP_MODELS.to_string());
    assert!(stage.says(&pill));
    assert!(stage.find(Role::Button, "Open the Translation page").is_none());
    stage.expand(steps::STEP_MODELS);
    stage.activate("Open the Translation page");
    assert_eq!(stage.app.outcomes.last().unwrap().open_page, Some(PageId::Translation));
}

#[test]
fn both_first_run_actions_stay_visible_while_scrolling_small_windows() {
    use segal_cpui::{FontConfig, FontStrategy};

    // Match the shipping font. Host font metrics can let the entire list fit at 640x480.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/NotoSansJP[wght].ttf");
    let fonts = FontConfig::default().with_strategy(FontStrategy::FontFile { path, fallback_os: true }).to_cpui_font_set();
    for language in ["en", "ja"] {
        let _language = astarot_i18n::testing::use_language(language);
        for (width, height, scale) in [(400., 200., 200), (640., 480., 100), (400., 200., 100), (400., 480., 200)] {
            let mut stage = Stage::with_height(Found { desktop_captions: Some(false), ..Found::default() }, height);
            stage.app.theme = stage.app.theme.with_ui_scaling(scale);
            stage.ctx = Context::new(stage.app.theme.to_cpui_theme());
            stage.ctx.set_window_focused(true);
            stage.target = Offscreen::with_fonts(width, height, 1., &fonts).unwrap();
            stage.app.first_run.open();
            stage.frames(6);
            let dialog = stage.nodes().into_iter().find(|(_, n)| n.role() == Role::Dialog).unwrap().1.bounds().unwrap();
            let buttons = |s: &Stage| [text::LATER, text::uses::NEXT].map(|label| {
                let b = s.find(Role::Button, &label.to_string()).unwrap().bounds().unwrap();
                assert!(b.x0 >= dialog.x0 && b.x1 <= dialog.x1.min(width as f64)
                    && b.y0 >= dialog.y0 && b.y1 <= dialog.y1.min(height as f64)
                    && b.y1 > b.y0 && b.x1 > b.x0,
                    "{language} {width}x{height} at {scale}%: {label} {b:?} outside {dialog:?}");
                b
            });
            let initial = buttons(&stage);
            assert_eq!(initial[0].y0, initial[1].y0, "actions wrapped at {width}x{height} {scale}%");
            assert!(initial[0].x1 <= initial[1].x0, "actions overlap at {width}x{height} {scale}%");
            let last_y = |s: &Stage| s.find(Role::CheckBox, &text::uses::EVERYTHING.to_string()).unwrap().bounds().unwrap().y0;
            let before = last_y(&stage);
            stage.ctx.input.pointer = Some((width / 2., height / 2.));
            stage.ctx.input.scroll = 2000.;
            stage.frames(6);
            assert!(last_y(&stage) < before, "{language}: choices did not scroll at {width}x{height} {scale}%");
            assert_eq!(buttons(&stage), initial);
            stage.click(Role::Button, &text::uses::NEXT.to_string());
            assert_eq!(stage.app.first_run.step(), Step::Prepare);
        }
    }
}
