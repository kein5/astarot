//! The virtual microphone guide, drawn off screen from made-up answers of the core: how to get
//! a cable while none is found, what is said of a cable that is found, and what each outcome of
//! the test sound says. The guide plays nothing here: it has no core to ask.

use std::time::{Duration, Instant};

use astarot_i18n::keys::virtual_mic as text;
use astarot_platform::RecordingUrlOpener;
use astarot_ui::virtual_mic::{Cable, Check, CheckResult, GuideAction, MicStatus, VB_CABLE_URL, VirtualMic};
use cpui::accesskit::{Node, NodeId, Role};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;

struct Host {
    guide: VirtualMic,
    theme: SegalTheme,
    urls: RecordingUrlOpener,
    actions: Vec<GuideAction>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        ui.column().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            self.guide.show_entry(ui, &theme);
        });
        self.actions.extend(self.guide.show_guide(ui, &theme, None, &self.urls));
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
}

fn cable(name: &str) -> Cable {
    Cable {
        playback: format!("{name} Input"),
        recording: format!("{name} Output"),
        playback_label: format!("{name} Input"),
        recording_label: format!("{name} Output"),
    }
}

fn found(output_on_cable: bool) -> MicStatus {
    MicStatus {
        supported: true,
        cables: vec![cable("CABLE")],
        list_failed: false,
        tts_output: Some(if output_on_cable { "CABLE Input".into() } else { "Speakers".into() }),
        tts_output_is_cable: output_on_cable,
    }
}

impl Stage {
    /// The guide opened from its row.
    fn open(status: MicStatus, check: Check) -> Self {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut guide = VirtualMic::new();
        guide.set_for_test(status, check);
        let app = Host { guide, theme, urls: RecordingUrlOpener::default(), actions: Vec::new() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(720.0, 1000.0, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0 };
        stage.frames(3);
        assert!(!stage.app.guide.is_open(), "the guide never opens by itself");
        stage.click(Role::Button, &text::entry::OPEN.to_string());
        assert!(stage.app.guide.is_open());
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
}

#[test]
fn without_a_cable_the_guide_says_how_to_get_one_and_keeps_looking() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::open(MicStatus { supported: true, ..MicStatus::default() }, Check::Idle);
        for key in [text::install::GUIDE_TITLE, text::PURPOSE, text::NOT_NEEDED, text::install::ADMIN_DETAIL, text::install::THIRD_PARTY, text::install::SEARCHING] {
            assert!(stage.says(&key.to_string()), "{language}: {key:?}");
        }
        assert!(stage.says("VBCABLE_Setup_x64.exe") && stage.says("Install Driver"));
        assert!(stage.find(Role::Button, &text::test::START.to_string()).is_none(), "{language}: nothing to test yet");
        // The download page opens in the browser, through the allow-list; the app downloads nothing.
        assert_eq!(stage.focused(), Some((Role::Button, text::install::OPEN_PAGE.to_string())), "{language}");
        stage.key(Key::Enter);
        assert_eq!(stage.app.urls.opened(), [VB_CABLE_URL], "{language}");
        stage.click(Role::Button, &text::CLOSE.to_string());
        assert!(!stage.app.guide.is_open(), "{language}");
    }
}

#[test]
fn a_list_that_could_not_be_read_is_said_in_place_of_the_search() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::open(MicStatus { supported: true, list_failed: true, ..MicStatus::default() }, Check::Idle);
    assert!(stage.says(&text::install::LIST_ERROR.to_string()));
    assert!(!stage.says(&text::install::SEARCHING.to_string()));
}

#[test]
fn a_cable_found_shows_its_two_ends_and_whether_speech_plays_into_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::open(found(false), Check::Idle);
    assert!(stage.says(&text::found::ROUTE_MISMATCH.to_string()));
    assert!(stage.says(&text::found::PLAYBACK.to_string()) && stage.says("CABLE Input"));
    assert!(stage.says(&text::found::RECORDING.to_string()) && stage.says("CABLE Output"));
    assert!(stage.says("The text-to-speech output device is not \"CABLE Input\"."));
    assert!(stage.says("choose \"CABLE Output\" as the Microphone"), "the last step names the recording end");
    // The test's button has the keyboard, and nothing was played by opening.
    assert_eq!(stage.focused(), Some((Role::Button, text::test::START.to_string())));
    assert_eq!(*stage.app.guide.check(), Check::Idle);
    // No way to the text to speech settings is offered while they have no item that chooses
    // the output: the guide says what is not set, and changes nothing itself.
    assert!(stage.find(Role::Button, &text::found::OPEN_TTS.to_string()).is_none());
    // Once its host offers it, the settings are one press away.
    stage.app.guide.offer_output_setting(true);
    stage.frames(3);
    stage.click(Role::Button, &text::found::OPEN_TTS.to_string());
    assert_eq!(stage.app.actions, [GuideAction::OpenTtsSettings]);
    assert!(!stage.app.guide.is_open());

    let set = Stage::open(found(true), Check::Idle);
    assert!(set.says("The text-to-speech output device is \"CABLE Input\"."));
    assert!(set.find(Role::Button, &text::found::OPEN_TTS.to_string()).is_none());
}

#[test]
fn an_unmatched_route_focuses_settings_when_the_host_offers_it() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::open(found(false), Check::Idle);
    stage.app.guide.offer_output_setting(true);
    stage.frames(4);
    assert_eq!(stage.focused(), Some((Role::Button, text::found::OPEN_TTS.to_string())));
    stage.click(Role::Button, &text::found::OPEN_TTS.to_string());
    assert_eq!(stage.app.actions, [GuideAction::OpenTtsSettings]);
}

#[test]
fn each_outcome_of_the_test_is_said_in_its_own_words() {
    let _language = astarot_i18n::testing::use_language("en");
    let done = |heard, stopped| Check::Done(CheckResult { heard, stopped, peak_dbfs: Some(-12.0) });
    let heard = Stage::open(found(true), done(true, false));
    assert!(heard.says("The test sound reached \"CABLE Output\". The cable works."));
    let meter = heard.nodes().into_iter().find(|(_, n)| n.role() == Role::Meter).map(|(_, n)| n).expect("the meter");
    assert_eq!(meter.label(), Some("Level of \"CABLE Output\""));
    assert_eq!(meter.numeric_value(), Some(80.0), "the loudest level of the test, in percent");

    let silent = Stage::open(found(true), done(false, false));
    assert!(silent.says("The test sound did not reach \"CABLE Output\"."));
    assert!(silent.says("are not muted or at volume 0"), "what to check is said with it");
    assert!(silent.says(&text::test::HINT_RESTART.to_string()));

    let stopped = Stage::open(found(true), done(false, true));
    assert!(stopped.says(&text::test::STOPPED.to_string()));
    assert!(!stopped.says("did not reach"), "a test that was stopped says nothing of the cable");

    let muted = Stage::open(found(true), Check::Failed("virtual_mic_voice_muted".into()));
    assert!(muted.says("The voice is muted, so no test sound is played."));
    // The mute, and the switch the guide ends with, are in the control panel.
    assert!(!muted.says("main screen"));
    let unknown = Stage::open(found(true), Check::Failed("made_up_code".into()));
    assert!(unknown.says("The test could not run. Try again."));
}

#[test]
fn the_guide_cannot_be_closed_while_the_test_runs() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::open(found(true), Check::Running);
    assert!(stage.says(&text::test::RUNNING.to_string()));
    assert!(stage.find(Role::Button, &text::DONE.to_string()).expect("done").is_disabled());
    stage.key(Key::Escape);
    stage.frames(3);
    assert!(stage.app.guide.is_open(), "Escape does not close it either");
    assert!(stage.says(&text::test::RUNNING.to_string()));
}

#[test]
fn the_meter_follows_the_level_while_the_test_runs() {
    use astarot_ui::core_link::Push;
    use serde_json::json;

    let _language = astarot_i18n::testing::use_language("en");
    let level = |seq, playback: &str, level: f64| Push { seq, endpoint: "/run/virtual_mic_level".into(), status: 200, result: json!({ "playback": playback, "level": level }) };
    let meter = |stage: &Stage| stage.nodes().into_iter().find(|(_, n)| n.role() == Role::Meter).map(|(_, n)| n.numeric_value());
    let mut stage = Stage::open(found(true), Check::Running);
    // Before the first line the bar only says that the test runs: there is no level to show.
    assert_eq!(stage.app.guide.live_level(), None);
    assert_eq!(meter(&stage), None);

    stage.app.guide.hear_for_test("CABLE Input", &[level(1, "CABLE Input", 0.25), level(2, "CABLE Input", 0.6)]);
    stage.frames(3);
    assert_eq!(meter(&stage), Some(Some(60.0)), "the newest level, in percent");
    assert!(stage.says(&text::test::RUNNING.to_string()), "the test still runs");

    // A line of another cable, a refusal and another line of the core's say nothing of this test.
    let other = Push { seq: 4, endpoint: "/run/audio_device_switched".into(), status: 200, result: json!({ "level": 1.0 }) };
    let refused = Push { status: 400, ..level(5, "CABLE Input", 1.0) };
    stage.app.guide.hear_for_test("CABLE Input", &[level(3, "CABLE-B Input", 0.9), other, refused]);
    stage.frames(3);
    assert_eq!(meter(&stage), Some(Some(60.0)));

    // The test's last line is silence; a level out of range is shown at the meter's end.
    stage.app.guide.hear_for_test("CABLE Input", &[level(6, "CABLE Input", 7.0)]);
    stage.frames(3);
    assert_eq!(meter(&stage), Some(Some(100.0)));
    stage.app.guide.hear_for_test("CABLE Input", &[level(7, "CABLE Input", 0.0)]);
    stage.frames(3);
    assert_eq!(meter(&stage), Some(Some(0.0)));
}

#[test]
fn several_cables_are_chosen_among_and_a_guide_closed_is_done() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut status = found(true);
    status.cables.push(cable("CABLE-B"));
    let mut stage = Stage::open(status, Check::Idle);
    assert!(stage.nodes().iter().any(|(_, n)| n.label() == Some(text::found::CHOOSE.to_string().as_str())), "a choice of cable");
    assert_eq!(stage.app.guide.cable().map(|cable| cable.playback.as_str()), Some("CABLE Input"), "the one speech plays into");
    stage.click(Role::Button, &text::DONE.to_string());
    assert!(!stage.app.guide.is_open());
    assert!(stage.app.actions.is_empty());
}

#[test]
fn closing_the_guide_forgets_what_the_test_found() {
    let _language = astarot_i18n::testing::use_language("en");
    let heard = Check::Done(CheckResult { heard: true, stopped: false, peak_dbfs: Some(-6.0) });
    let mut stage = Stage::open(found(true), heard);
    assert!(stage.says("The cable works."));
    stage.click(Role::Button, &text::DONE.to_string());
    assert_eq!(*stage.app.guide.check(), Check::Idle);
    // Opened again, it says nothing of a test that was not run on the cable it shows now.
    stage.click(Role::Button, &text::entry::OPEN.to_string());
    assert!(stage.app.guide.is_open());
    assert!(!stage.says("The cable works."));
}