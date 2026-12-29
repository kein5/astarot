//! The one-time notice about usage data, drawn off screen from made-up answers of the core: what
//! it says, where the keyboard is when it opens, how it is put away, and what "See what gets
//! sent" shows. The answers reaching a running core are covered in
//! `native/app/tests/telemetry_notice.rs`.

use std::time::{Duration, Instant};

use astarot_i18n::keys::{telemetry_contents, telemetry_notice as text};
use astarot_ui::telemetry::{NoticeAnswer, NoticeState, Telemetry};
use cpui::accesskit::{Node, NodeId, Role};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;
use serde_json::json;

struct Host {
    telemetry: Telemetry,
    theme: SegalTheme,
    pressed: Vec<NoticeAnswer>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        ui.column().fill().bg(theme.palette.canvas).children(|ui| {
            ui.button("behind the notice");
        });
        self.pressed.extend(self.telemetry.show_notice(ui, &theme, None));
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
    fn new(state: NoticeState) -> Self {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut telemetry = Telemetry::new();
        let preview = json!({
            "endpoint": "https://telemetry.example/v1/events",
            "app_started": { "event": "app_started", "v": 2, "app_version": "0.8.0", "os": "windows", "hw": { "cores": 16 } },
            "sent": [],
        });
        telemetry.set_for_test(state, Some(preview));
        let app = Host { telemetry, theme, pressed: Vec::new() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0 };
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

const PENDING: NoticeState = NoticeState { pending: true, enabled: true };

#[test]
fn the_notice_compares_data_and_offers_all_choices_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(PENDING);
        for key in [
            text::TITLE, text::CHANGE,
            text::SENT, text::EVENTS, text::SOFTWARE, text::HARDWARE, text::RECEIVER,
            text::NOT_SENT, text::CONVERSATIONS, text::DEVICES, text::USERS, text::NOT_STORED,
        ] {
            assert!(stage.says(&key.to_string()), "{language}: {key:?}");
        }
        let [sent, private] = [text::SENT, text::NOT_SENT].map(|key| {
            let label = key.to_string();
            stage.nodes().into_iter().find_map(|(_, node)| {
                (node.label() == Some(&label) || node.value() == Some(&label)).then(|| node.bounds()).flatten()
            }).expect("comparison heading")
        });
        assert!(sent.x1 <= private.x0 && sent.y0 == private.y0, "{language}");
        let [later, decline, send] = [text::LATER, text::DONT_SEND, text::SEND]
            .map(|key| stage.find(Role::Button, &key.to_string()).unwrap().bounds().unwrap());
        assert!(later.x1 <= decline.x0 && decline.x1 <= send.x0 && send.x1 <= 870.0);
        assert_eq!(later.y0, send.y0);
        assert_eq!(decline.y0, send.y0);
        assert!(send.y1 <= 654.0);
        // Neither answer has the keyboard: Enter answers nothing.
        assert_eq!(stage.focused(), Some((Role::Button, text::LATER.to_string())), "{language}");
    }
}

#[test]
fn only_an_explicit_choice_answers_the_notice() {
    let _language = astarot_i18n::testing::use_language("en");
    for (label, answer) in [(text::SEND, NoticeAnswer::Send), (text::DONT_SEND, NoticeAnswer::DontSend)] {
        let mut stage = Stage::new(PENDING);
        stage.click(Role::Button, &label.to_string());
        assert_eq!(stage.app.pressed, [answer]);
    }
    let mut stage = Stage::new(PENDING);
    stage.key(Key::Enter);
    assert_eq!(stage.app.pressed, [NoticeAnswer::Later]);
    assert_eq!(stage.app.telemetry.state(), Some(PENDING));
}

#[test]
fn no_notice_is_shown_once_it_is_answered() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::new(NoticeState { pending: false, enabled: true });
    assert!(stage.find(Role::Button, &text::SEND.to_string()).is_none());
    assert!(stage.app.telemetry.is_settled());
}

#[test]
fn decide_later_puts_the_notice_away_for_this_run_without_answering() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(PENDING);
    stage.click(Role::Button, &text::LATER.to_string());
    assert_eq!(stage.app.pressed, [NoticeAnswer::Later]);
    stage.frames(5);
    assert!(stage.find(Role::Button, &text::SEND.to_string()).is_none(), "not shown again in this run");
    assert!(stage.app.telemetry.is_settled());
    assert!(!stage.app.telemetry.is_answering(), "nothing was answered");
    assert_eq!(stage.app.telemetry.state(), Some(PENDING), "the answer is still pending for the next run");
}

#[test]
fn escape_puts_the_notice_away_as_decide_later_does() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(PENDING);
    stage.key(Key::Escape);
    stage.frames(5);
    assert!(stage.find(Role::Button, &text::SEND.to_string()).is_none());
    assert!(stage.app.telemetry.is_settled());
    assert_eq!(stage.app.telemetry.state(), Some(PENDING));
}

#[test]
fn see_what_gets_sent_shows_the_event_field_by_field_and_where_it_goes() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(PENDING);
    assert!(!stage.says("App version: 0.8.0"), "folded until asked for");
    let show = telemetry_contents::SHOW.to_string();
    let fold = stage.nodes().into_iter().find(|(_, n)| n.label() == Some(show.as_str())).map(|(_, n)| n.role()).expect("the fold");
    stage.click(fold, &show);
    assert!(stage.says(&text::PURPOSE.to_string()));
    assert!(stage.says("App version: 0.8.0"), "the fold is open");
    assert!(stage.says("Kind of event: The app started"));
    assert!(stage.says("Logical cores: 16"));
    assert!(stage.says("Destination: https://telemetry.example/v1/events"));
    assert!(stage.says("\"app_version\": \"0.8.0\""), "the data itself is shown too");
}