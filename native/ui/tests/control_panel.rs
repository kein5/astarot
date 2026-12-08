//! The control panel, drawn off screen from made-up states of the voice: what Stop speech and
//! Mute show, what a press of each asks its host for, the keyboard, both languages and narrow
//! windows.
//!
//! The panel only draws and says what was pressed. The presses reaching a running core are
//! covered in `native/app/tests/control_panel.rs`.

use std::time::{Duration, Instant};

use astarot_i18n::keys::{companion, voice, voice_ui};
use astarot_ui::voice_controls::{STOPPED_FOR, VoiceAction, VoiceState};
use astarot_ui::{ControlPanel, PanelAction, PanelContext};
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;
use serde_json::json;

struct Host {
    panel: ControlPanel,
    theme: SegalTheme,
    ready: bool,
    voice: VoiceState,
    /// Everything the panel asked for, in order.
    asked: Vec<PanelAction>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let actions = self.panel.show(ui, &PanelContext { theme: &theme, ready: self.ready, voice: &self.voice });
        self.asked.extend(actions);
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
}

impl Stage {
    fn new(voice: VoiceState) -> Self {
        Self::sized(voice, 340.0, 420.0, 100)
    }

    fn sized(voice: VoiceState, width: f32, height: f32, scaling: i64) -> Self {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true).with_ui_scaling(scaling);
        let app = Host { panel: ControlPanel::new(), theme, ready: true, voice, asked: Vec::new() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(width, height, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0 };
        stage.frames(3);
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

    fn click(&mut self, role: Role, label: &str) {
        let r = self.rect(role, label);
        self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn find(&self, role: Role, label: &str) -> Option<Node> {
        self.nodes().into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
    }

    fn node(&self, role: Role, label: &str) -> Node {
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.names()))
    }

    fn rect(&self, role: Role, label: &str) -> Rect {
        let b = self.node(role, label).bounds().expect("bounds");
        Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32)
    }

    fn names(&self) -> Vec<(Role, String)> {
        self.nodes().into_iter().filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned()))).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value()].into_iter().flatten().any(|text| text.contains(words)))
    }

    /// The words of the tooltip that is open, if one is.
    fn tooltip(&self) -> Option<String> {
        self.nodes().into_iter().find(|(_, n)| n.role() == Role::Tooltip).and_then(|(_, n)| n.value().map(str::to_owned))
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    fn tab_to(&mut self, role: Role, label: &str) {
        for _ in 0..20 {
            if self.focused() == Some((role, label.to_owned())) {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never reached {role:?} {label}: {:?}", self.focused());
    }

    fn take_asked(&mut self) -> Vec<PanelAction> {
        std::mem::take(&mut self.app.asked)
    }
}

fn speaking(queued: u64) -> VoiceState {
    let mut voice = VoiceState::default();
    voice.apply_status(&json!({ "active": true, "queued": queued }));
    voice
}

fn muted(phase: &str) -> VoiceState {
    let mut voice = VoiceState::default();
    voice.apply_route(&json!({ "observation_id": "1", "requested_muted": true, "phase": phase }));
    voice
}

fn stop_name() -> String {
    voice_ui::TOPBAR_STOP.to_string()
}

fn mute_name() -> String {
    voice_ui::MUTE_ROW.to_string()
}

#[test]
fn stop_and_mute_are_one_named_group_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(VoiceState::default());
        let group = stage.node(Role::Group, &voice_ui::STOP_ACTIONS.to_string());
        assert_eq!(group.children().len(), 2, "{language}: the stop and the mute, and nothing else");
        assert!(stage.find(Role::Button, &stop_name()).is_some(), "{language}: {:?}", stage.names());
        assert!(stage.find(Role::Button, &mute_name()).is_some(), "{language}: {:?}", stage.names());
        for key in [companion::OPEN_SETTINGS, companion::CLOSE, companion::QUIT] {
            assert!(stage.find(Role::Button, &key.to_string()).is_some(), "{language}: {key:?}");
        }
    }
}

#[test]
fn stop_asks_for_nothing_while_there_is_nothing_to_stop_and_says_when_it_can_be_pressed() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(VoiceState::default());
    // It keeps its place in the Tab order, and its description says when it can be pressed.
    stage.tab_to(Role::Button, &stop_name());
    let stop = stage.node(Role::Button, &stop_name());
    assert!(!stop.is_disabled());
    assert_eq!(stage.tooltip(), Some(voice_ui::TOPBAR_STOP_IDLE.to_string()));
    // Assistive technology reads the same after the button's name.
    assert_eq!(stop.value(), Some(voice_ui::TOPBAR_STOP_IDLE.to_string().as_str()));
    stage.key(Key::Enter);
    stage.click(Role::Button, &stop_name());
    assert_eq!(stage.take_asked(), [], "a press with nothing to stop asks for nothing");
}

#[test]
fn stop_is_asked_for_once_while_speech_plays_or_waits() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(speaking(3));
    // The name carries the queue's count.
    let name = "Stop speech (3)";
    stage.click(Role::Button, name);
    assert_eq!(stage.take_asked(), [PanelAction::StopSpeech]);

    // By the keyboard too, where its tooltip says what a press stops.
    stage.tab_to(Role::Button, name);
    assert_eq!(stage.tooltip(), Some(voice::STOP.to_string()));
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::StopSpeech]);
}

#[test]
fn stop_says_what_its_press_is_doing_and_takes_no_other_press_meanwhile() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut voice = speaking(0);
    let now = Instant::now();
    assert!(voice.press_stop(now));
    let mut stage = Stage::new(voice.clone());
    // Its words say what the press is doing (`VoiceState::stop_words`); its name stays, so
    // assistive technology still finds it as Stop speech.
    assert_eq!(voice.stop_words(), "Stopping…");
    assert!(!stage.says(&voice_ui::TOPBAR_STOPPED_ANNOUNCE.to_string()));
    stage.click(Role::Button, &stop_name());
    assert_eq!(stage.take_asked(), [], "no second press while the first waits for its answer");

    voice.stop_answered(&json!({ "active": false, "queued": 0 }), now);
    stage.app.voice = voice;
    stage.frames(3);
    // The stop is announced once, as a live notice, while the keyboard stays where it is.
    let announce = voice_ui::TOPBAR_STOPPED_ANNOUNCE.to_string();
    let notices = |stage: &Stage| stage.nodes().into_iter().filter(|(_, n)| n.role() == Role::Status && n.label() == Some(announce.as_str())).count();
    assert_eq!(notices(&stage), 1, "{:?}", stage.names());
    assert!(stage.node(Role::Status, &announce).live().is_some());
    stage.frames(10);
    assert_eq!(notices(&stage), 1, "announced once, not once a frame");

    // A second stop answered before any frame showed the first one over is said too. The first
    // notice is closed first, so the one counted is the second stop's.
    stage.click(Role::Button, "Close");
    stage.frames(3);
    assert_eq!(notices(&stage), 0, "{:?}", stage.names());
    let mut voice = stage.app.voice.clone();
    let later = now + STOPPED_FOR;
    voice.tick(later);
    voice.apply_status(&json!({ "active": true, "queued": 0 }));
    assert!(voice.press_stop(later));
    voice.stop_answered(&json!({ "active": false, "queued": 0 }), later);
    stage.app.voice = voice;
    stage.frames(3);
    assert_eq!(notices(&stage), 1, "{:?}", stage.names());
}

#[test]
fn mute_shows_the_reported_mute_and_asks_for_the_toggle() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(VoiceState::default());
    let mute = stage.node(Role::Button, &mute_name());
    assert_eq!(mute.toggled(), Some(Toggled::False));
    stage.click(Role::Button, &mute_name());
    assert_eq!(stage.take_asked(), [PanelAction::ToggleMute]);
    // The press changes nothing by itself: the panel shows the core's mute, which has not come.
    assert_eq!(stage.node(Role::Button, &mute_name()).toggled(), Some(Toggled::False));

    stage.app.voice = muted("muted");
    stage.frames(3);
    assert_eq!(stage.node(Role::Button, &mute_name()).toggled(), Some(Toggled::True));
    stage.tab_to(Role::Button, &mute_name());
    // With the keyboard on it, its tooltip says what it silences and that recognition goes on.
    assert_eq!(stage.tooltip(), Some(voice::MUTE_SCOPE_EXTERNAL.to_string()));
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::ToggleMute], "pressed again it asks to unmute");
}

#[test]
fn unmuting_cannot_be_pressed_until_the_route_has_confirmed_the_mute() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(muted("confirming"));
    assert!(stage.node(Role::Button, &mute_name()).is_disabled());
    stage.click(Role::Button, &mute_name());
    assert_eq!(stage.take_asked(), []);
    // Stop speech is untouched by the mute.
    assert!(!stage.node(Role::Button, &stop_name()).is_disabled());
}

#[test]
fn before_the_core_is_ready_only_the_foot_can_be_pressed() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(speaking(1));
    stage.app.ready = false;
    stage.frames(3);
    assert!(stage.says(&companion::STATE_STARTING.to_string()));
    assert!(stage.node(Role::Button, &mute_name()).is_disabled());
    stage.click(Role::Button, "Stop speech (1)");
    assert_eq!(stage.take_asked(), [], "nothing is sent to a core that is not ready");

    stage.click(Role::Button, &companion::OPEN_SETTINGS.to_string());
    stage.click(Role::Button, &companion::QUIT.to_string());
    stage.click(Role::Button, &companion::CLOSE.to_string());
    assert_eq!(stage.take_asked(), [PanelAction::OpenSettings, PanelAction::Quit, PanelAction::Close]);
}

#[test]
fn escape_closes_the_panel() {
    let mut stage = Stage::new(VoiceState::default());
    stage.key(Key::Escape);
    assert_eq!(stage.take_asked(), [PanelAction::Close]);
}

#[test]
fn a_refusal_is_said_on_the_panel() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut voice = speaking(0);
    voice.press_stop(Instant::now());
    voice.stop_refused(Some("voice_request_unconfirmed"));
    let refusal = voice.refusal().expect("refused").clone();
    assert_eq!(refusal.action, VoiceAction::Stop);
    let stage = Stage::new(voice);
    assert!(stage.says(&refusal.words()), "{:?}", stage.names());
}

#[test]
fn both_controls_stay_inside_narrow_and_scaled_panels_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        for (width, height, scaling) in [(280.0, 240.0, 100), (340.0, 420.0, 100), (340.0, 420.0, 150), (280.0, 300.0, 200)] {
            let mut voice = speaking(12);
            voice.apply_route(&json!({ "observation_id": "1", "requested_muted": true, "phase": "muted" }));
            let stage = Stage::sized(voice, width, height, scaling);
            let stop = stage.rect(Role::Button, &voice_ui::TOPBAR_STOP_COUNT.message().arg("count", 12).to_string());
            let mute = stage.rect(Role::Button, &mute_name());
            let at = format!("{language} {width}x{height} at {scaling}%: stop {stop:?}, mute {mute:?}");
            for rect in [stop, mute] {
                assert!(rect.w > 0.0 && rect.h > 0.0, "{at}");
                assert!(rect.x >= 0.0 && rect.x + rect.w <= width + 0.5, "{at}");
            }
            assert!(stop.x + stop.w <= mute.x + 0.5, "the two do not overlap; {at}");
        }
    }
}
