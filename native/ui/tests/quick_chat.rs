//! The Quick Chat window, drawn off screen: the keyboard lands in its field, Enter sends and
//! Shift+Enter starts a new line, Esc closes it, and what it says while it cannot send, while a
//! message is on its way and when the core did not take one. Both languages.
//!
//! The window only draws and says what was pressed. A message reaching a running core is covered
//! in `native/app/tests/core_link.rs`.

use std::time::{Duration, Instant};

use astarot_i18n::keys::cpui::quick_chat as own_text;
use astarot_i18n::keys::{quick_chat as text, studio};
use astarot_i18n::tr;
use astarot_ui::message_box::Undelivered;
use astarot_ui::quick_chat::{MIN_SIZE, QuickChat, QuickChatAction, QuickChatContext, QuickChatState, SIZE, size_at};
use cpui::accesskit::{Node, NodeId, Role};
use cpui::{App, Context, Key, Offscreen, Ui};
use segal_cpui::SegalTheme;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Review,
    Idle,
    NotReady,
    WaitingForLogs,
    Sending,
    Unconfirmed,
    Refused,
    NotDelivered,
}

struct Host {
    undelivered: Undelivered,
    screen: QuickChat,
    theme: SegalTheme,
    enter_sends: bool,
    shown: Shown,
    draft: String,
    asked: Vec<QuickChatAction>,
}

const REFUSAL: &str = "VRChat did not take the message.";
const NOT_DELIVERED: &str = "Not sent to VRChat.";

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let state = match self.shown {
            Shown::Idle => QuickChatState::Idle,
            Shown::WaitingForLogs => QuickChatState::WaitingForLogs,
            Shown::NotReady => QuickChatState::NotReady,
            Shown::Sending => QuickChatState::Sending,
            Shown::Review => QuickChatState::Review("Check destinations", true),
            Shown::Unconfirmed => QuickChatState::Unconfirmed,
            Shown::Refused => QuickChatState::Refused(REFUSAL),
            Shown::NotDelivered => QuickChatState::NotDelivered(&self.undelivered),
        };
        let theme = self.theme;
        let actions = self.screen.show(ui, &QuickChatContext { theme: &theme, enter_sends: self.enter_sends, state }, &mut self.draft);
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
    fn new(shown: Shown, enter_sends: bool) -> Self {
        Self::sized(shown, enter_sends, SIZE.0, SIZE.1, 100)
    }

    fn sized(shown: Shown, enter_sends: bool, width: f32, height: f32, scaling: i64) -> Self {
        let theme = SegalTheme::lilac().with_reduced_motion(true).with_ui_scaling(scaling);
        let mut screen = QuickChat::new();
        // The window has just opened: the field takes the keyboard.
        screen.opened();
        let undelivered = Undelivered { words: NOT_DELIVERED.into(), failed: false };
        let app = Host { undelivered, screen, theme, enter_sends, shown, draft: String::new(), asked: Vec::new() };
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

    /// Time passes with nothing pressed.
    fn wait(&mut self, ms: u64) {
        self.ms += ms;
        self.frames(2);
    }

    fn now(&self) -> Instant {
        self.start + Duration::from_millis(self.ms)
    }

    /// The button of this name, pressed with the mouse.
    fn click(&mut self, label: &str) {
        let bounds = self.button(label).bounds().expect("a button with a place");
        self.press_at(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32);
    }

    /// A press and release of the pointer at `x`, `y`.
    fn press_at(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    /// The pointer pressed at `x`, `y` and moved with the button held. Whether that moves the
    /// window.
    fn drag_from(&mut self, x: f32, y: f32) -> bool {
        self.ctx.input.pointer = Some((x, y));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        let mut moves = false;
        for step in 1..=4 {
            self.ctx.input.pointer = Some((x + 6.0 * step as f32, y));
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            moves |= self.ctx.frame(&mut self.target, &mut self.app).drag_window;
        }
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
        moves
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(1);
        self.frames(2);
    }

    fn shift_enter(&mut self) {
        self.ctx.input.shift = true;
        self.ctx.input.keys.push(Key::Enter);
        self.frames(1);
        self.ctx.input.shift = false;
        self.frames(2);
    }

    fn type_text(&mut self, text: &str) {
        self.ctx.input.text.push_str(text);
        self.frames(2);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn named(&self, label: &str) -> Option<Node> {
        self.nodes().into_iter().find(|(_, n)| n.label() == Some(label)).map(|(_, n)| n)
    }

    fn button(&self, label: &str) -> Node {
        self.nodes()
            .into_iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(label))
            .map(|(_, n)| n)
            .unwrap_or_else(|| panic!("no button {label}: {:?}", self.names()))
    }

    fn names(&self) -> Vec<(Role, String)> {
        self.nodes().into_iter().filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned()))).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    /// The name of what has the keyboard.
    fn focused(&self) -> Option<String> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        node.label().map(str::to_owned)
    }

    fn take_asked(&mut self) -> Vec<QuickChatAction> {
        std::mem::take(&mut self.app.asked)
    }
}

fn field_name() -> String {
    text::MESSAGE.to_string()
}

#[test]
fn the_keyboard_is_in_the_field_as_the_window_opens_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(Shown::Idle, true);
        assert_eq!(stage.focused(), Some(field_name()), "{language}: {:?}", stage.names());
        // The field says how Enter works and how to close the window.
        assert!(stage.says(&text::HINT.to_string()), "{language}");
        // Nothing typed: nothing to send.
        assert!(stage.button(&text::SEND.to_string()).is_disabled(), "{language}");
    }
}

#[test]
fn committing_a_composition_does_not_submit_the_message() {
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("hello");
    stage.ctx.input.preedit = "へ".into();
    stage.frames(1);
    stage.ctx.input.preedit.clear();
    stage.key(Key::Enter);
    assert!(stage.take_asked().is_empty());
    assert!(stage.app.draft.starts_with("hello"));
}

#[test]
fn enter_sends_and_shift_enter_starts_a_new_line() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("一行目");
    stage.shift_enter();
    stage.type_text("二行目");
    assert_eq!(stage.app.draft, "一行目\n二行目");
    assert!(stage.take_asked().is_empty(), "Shift+Enter sends nothing");
    assert!(!stage.button(&text::SEND.to_string()).is_disabled());

    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
    // The line break Enter would have typed is not in the message.
    assert_eq!(stage.app.draft, "一行目\n二行目");
}

#[test]
fn the_message_window_buttons_have_distinct_names_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(Shown::Idle, true);
        let mut labels = std::collections::HashSet::new();
        for (_, node) in stage.nodes().iter().filter(|(_, n)| n.role() == Role::Button) {
            let label = node.label().unwrap_or_default();
            assert!(!label.trim().is_empty());
            assert!(labels.insert(label.to_owned()), "{language} {label}");
        }
        assert!(!labels.is_empty());
    }
}

#[test]
fn where_enter_does_not_send_it_starts_a_new_line_and_the_button_sends() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, false);
    assert!(stage.says(&text::HINT_ENTER_NEWLINE.to_string()));
    stage.type_text("hello");
    stage.key(Key::Enter);
    assert!(stage.take_asked().is_empty());
    assert_eq!(stage.app.draft, "hello\n");
    // The button, by the keyboard.
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some(text::SEND.to_string()));
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
}

#[test]
fn blank_text_is_not_sent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("   ");
    stage.key(Key::Enter);
    assert!(stage.take_asked().is_empty());
    assert!(stage.button(&text::SEND.to_string()).is_disabled());
}

#[test]
fn escape_closes_the_window_from_the_field_and_leaves_the_text() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("下書き");
    stage.key(Key::Escape);
    assert_eq!(stage.take_asked(), [QuickChatAction::Close]);
    assert_eq!(stage.app.draft, "下書き");
}

#[test]
fn before_the_core_is_ready_typing_goes_on_and_nothing_is_sent() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::new(Shown::NotReady, true);
        assert!(stage.says(&own_text::NOT_READY.to_string()), "{language}: {:?}", stage.names());
        stage.type_text("あとで送る");
        assert_eq!(stage.app.draft, "あとで送る");
        assert!(stage.button(&text::SEND.to_string()).is_disabled());
        stage.key(Key::Enter);
        assert!(stage.take_asked().is_empty(), "{language}");
    }
}

#[test]
fn pending_log_changes_hold_send_but_never_send_the_draft_automatically() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::new(Shown::WaitingForLogs, true);
        assert!(stage.says(&astarot_i18n::keys::cpui::LOG_FOLDER_PENDING.to_string()));
        stage.type_text("あとで送る");
        assert!(stage.button(&text::SEND.to_string()).is_disabled());
        stage.key(Key::Enter);
        assert_eq!(stage.app.draft, "あとで送る");
        stage.app.shown = Shown::Idle;
        stage.frames(3);
        assert!(stage.take_asked().is_empty());
        stage.key(Key::Enter);
        assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
    }
}

#[test]
fn while_a_message_is_on_its_way_it_cannot_be_edited_or_sent_again() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("first");
    stage.app.shown = Shown::Sending;
    stage.frames(2);
    // Most messages are answered at once: nothing is said about the wait before it lasts.
    assert!(!stage.says(&text::SENDING.to_string()));
    stage.wait(300);
    assert!(stage.says(&text::SENDING.to_string()));
    stage.type_text("x");
    assert_eq!(stage.app.draft, "first", "the message on its way is not edited");
    stage.key(Key::Enter);
    assert!(stage.take_asked().is_empty());
    assert!(stage.button(&text::SEND.to_string()).is_disabled());

    // No answer for five seconds: said, and still nothing else is sent.
    stage.app.shown = Shown::Unconfirmed;
    stage.frames(2);
    assert!(stage.says(&text::QUICK_CHAT_UNCONFIRMED.to_string()));
    stage.key(Key::Enter);
    assert!(stage.take_asked().is_empty());
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some(astarot_i18n::keys::cpui::safeguard::EDIT_DRAFT.to_string()));
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), vec![QuickChatAction::Edit]);
    stage.app.shown = Shown::Idle;
    stage.frames(2);
    stage.type_text("x");
    assert_eq!(stage.app.draft, "firstx");
    assert!(stage.take_asked().is_empty());
}

#[test]
fn a_refused_message_stays_with_the_reason_and_can_be_sent_again() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Refused, true);
    stage.app.draft = "try again".into();
    stage.frames(2);
    assert_eq!(stage.names().iter().filter(|(role, label)| *role == Role::Status && label.contains(REFUSAL)).count(), 1);
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
}

#[test]
fn a_message_longer_than_the_chatbox_is_told_and_still_sent() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text(&"あ".repeat(145));
    let notice = tr!(studio::CHATBOX_TOO_LONG, max = 144).to_string();
    assert!(stage.says(&notice), "{:?}", stage.names());
    // The field keeps the keyboard when the notice comes.
    assert_eq!(stage.focused(), Some(field_name()));
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
}

#[test]
fn a_narrow_low_window_at_a_large_ui_size_keeps_the_field_and_the_buttons() {
    let _language = astarot_i18n::testing::use_language("ja");
    // The smallest window at 200%, and a window that was that small at 100% when the text grew.
    for (width, height) in [size_at(MIN_SIZE, 200), MIN_SIZE] {
        let stage = Stage::sized(Shown::Unconfirmed, true, width, height, 200);
        assert!(stage.named(&field_name()).is_some(), "{:?}", stage.names());
        let edit = stage.button(&astarot_i18n::keys::cpui::safeguard::EDIT_DRAFT.to_string()).bounds().unwrap();
        let send = stage.button(&text::SEND.to_string()).bounds().unwrap();
        let warning = stage.named(&text::QUICK_CHAT_UNCONFIRMED.to_string()).unwrap().bounds().unwrap();
        let width = f64::from(width);
        assert!(warning.x1 - warning.x0 > width * 0.6, "the warning wraps across the window");
        assert!(edit.x0 >= 0.0 && edit.x1 <= send.x0 && send.x1 <= width, "both buttons fit");
        assert!(warning.y1 <= edit.y0, "the warning has its own line above the buttons");
        assert!(stage.button(&text::SEND.to_string()).is_disabled());
    }
}

#[test]
fn a_message_sent_with_enter_keeps_its_caret_where_it_was() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("ab");
    stage.key(Key::Left);
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
    assert_eq!(stage.app.draft, "ab", "no line break is typed");
    // Kept (the message was refused, or the box is not emptied): typing goes on at the caret.
    stage.type_text("x");
    assert_eq!(stage.app.draft, "axb");
}

#[test]
fn text_typed_in_the_frame_of_the_enter_is_sent_with_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("ab");
    stage.key(Key::Left);
    // "x" and Enter reach the window in one frame.
    stage.ctx.input.text.push('x');
    stage.ctx.input.keys.push(Key::Enter);
    stage.frames(3);
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
    assert_eq!(stage.app.draft, "axb", "the letter is kept, and no line break");
}

#[test]
fn where_the_enters_place_cannot_be_told_nothing_is_guessed_or_sent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("a");
    stage.shift_enter();
    stage.type_text("b");
    stage.key(Key::Up);
    stage.key(Key::Home);
    // "a" and Enter in one frame at the start of "a\nb": the field holds "a\na\nb", which an
    // Enter after the first line break would give too.
    stage.ctx.input.text.push('a');
    stage.ctx.input.keys.push(Key::Enter);
    stage.frames(3);
    assert!(stage.take_asked().is_empty(), "not sent on a guess");
    assert_eq!(stage.app.draft, "a\na\nb", "what the field holds is left for the user to see");
}

#[test]
fn enter_while_a_message_waits_leaves_the_text_as_it_is() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("a");
    stage.shift_enter();
    stage.type_text("b");
    stage.app.shown = Shown::Sending;
    stage.frames(2);
    // "a" and Enter in one frame while the field takes no edit.
    stage.ctx.input.text.push('a');
    stage.ctx.input.keys.push(Key::Enter);
    stage.frames(3);
    assert!(stage.take_asked().is_empty());
    assert_eq!(stage.app.draft, "a\nb", "its line break is kept");
}

#[test]
fn a_taken_message_is_told_until_the_next_one_is_typed() {
    let _language = astarot_i18n::testing::use_language("ja");
    let sent = own_text::SENT.to_string();
    let mut stage = Stage::new(Shown::Idle, true);
    assert!(!stage.says(&sent));
    let now = stage.now();
    stage.app.screen.sent(now);
    stage.frames(2);
    assert_eq!(stage.names().iter().filter(|(role, label)| *role == Role::Status && label == &sent).count(), 1);
    stage.wait(1500);
    assert!(!stage.says(&sent), "it goes by itself");

    let now = stage.now();
    stage.app.screen.sent(now);
    stage.frames(2);
    stage.type_text("次");
    assert!(!stage.says(&sent), "the text typed now has not been sent");
}

#[test]
fn a_message_an_output_did_not_get_says_so() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::NotDelivered, true);
    assert!(stage.says(NOT_DELIVERED), "{:?}", stage.names());
    assert!(!stage.says(&own_text::SENT.to_string()));
    // It holds nothing back.
    stage.type_text("next");
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
}

#[test]
fn the_length_is_shown_only_near_the_end_of_the_chatbox() {
    let _language = astarot_i18n::testing::use_language("ja");
    let length = |length: usize| tr!(studio::CHATBOX_LENGTH, length = length, max = 144).to_string();
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text(&"あ".repeat(119));
    assert!(!stage.says(&length(119)));
    stage.type_text("い");
    assert!(stage.says(&length(120)), "{:?}", stage.names());
}

#[test]
fn a_press_on_the_send_button_gives_the_keyboard_back_to_the_field() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("こんばんは");
    stage.click(&text::SEND.to_string());
    assert_eq!(stage.take_asked(), [QuickChatAction::Send]);
    assert_eq!(stage.focused(), Some(field_name()));
    // The next message is typed at once.
    stage.app.draft.clear();
    stage.type_text("次");
    assert_eq!(stage.app.draft, "次");
}

#[test]
fn a_press_beside_the_controls_leaves_the_keyboard_with_the_field() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("hello");
    // The edge of the ground the text stands on, and the empty tray.
    for (x, y) in [(4.0, 4.0), (100.0, SIZE.1 - 20.0)] {
        stage.press_at(x, y);
        assert_eq!(stage.focused(), Some(field_name()), "{x}, {y}");
    }
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some(text::SEND.to_string()));
    stage.press_at(4.0, 4.0);
    assert_eq!(stage.focused(), Some(field_name()));
}

#[test]
fn reconnecting_requires_review_and_never_submits_the_draft() {
    let mut stage = Stage::new(Shown::Idle, true);
    stage.type_text("draft");
    stage.app.shown = Shown::Review;
    stage.frames(3);
    stage.key(Key::Enter);
    assert!(stage.take_asked().is_empty());
    stage.click(&astarot_i18n::keys::cpui::safeguard::EDIT_DRAFT.to_string());
    assert_eq!(stage.take_asked(), [QuickChatAction::Edit]);
    assert_eq!(stage.app.draft, "draft");
}

#[test]
fn the_bare_ground_moves_the_window_and_the_text_and_the_buttons_do_not() {
    let _language = astarot_i18n::testing::use_language("en");
    // As it opens, drawn higher than its text needs, and with more text than it shows.
    for (height, lines) in [(SIZE.1, 1), (300.0, 1), (SIZE.1, 20)] {
        let mut stage = Stage::sized(Shown::Unconfirmed, true, SIZE.0, height, 100);
        stage.app.draft = vec!["hello"; lines].join("\n");
        stage.frames(3);
        let around = [("left of the text", 6.0, 30.0), ("above it", 200.0, 6.0), ("under the close button", SIZE.0 - 20.0, height - 56.0)];
        for (place, x, y) in around.into_iter().chain([("the tray", 100.0, height - 6.0)]) {
            assert!(stage.drag_from(x, y), "{place} at {height}, {lines} lines");
            assert_eq!(stage.focused(), Some(field_name()), "{place}: the keyboard stays with the text");
        }
        assert!(!stage.drag_from(60.0, 30.0), "the text is selected instead");
        // Beside a text longer than the window shows stands its scrollbar.
        assert_eq!(stage.drag_from(388.0, 60.0), lines == 1, "{height}, {lines} lines");
        for name in [astarot_i18n::keys::io_flow::STOP_ALL.to_string(), text::SEND.to_string(), own_text::CLOSE.to_string(), astarot_i18n::keys::cpui::safeguard::EDIT_DRAFT.to_string()] {
            let bounds = stage.button(&name).bounds().unwrap();
            assert!(!stage.drag_from(bounds.x0 as f32 + 4.0, bounds.y0 as f32 + 4.0), "{name} at {height}");
        }
    }
}

#[test]
fn the_close_button_closes_the_window_and_comes_after_the_send_button() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let close = own_text::CLOSE.to_string();
        let mut stage = Stage::new(Shown::Idle, true);
        stage.type_text("a");
        stage.key(Key::Tab);
        assert_eq!(stage.focused(), Some(text::SEND.to_string()));
        stage.key(Key::Tab);
        assert_eq!(stage.focused(), Some(close.clone()), "{language}");
        stage.click(&close);
        assert_eq!(stage.take_asked(), [QuickChatAction::Close]);
        assert_eq!(stage.app.draft, "a", "what is typed stays");
    }
}

#[test]
fn stop_all_is_reachable_during_a_send_and_never_submits_the_draft() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(Shown::Sending, true);
    stage.app.draft = "待って".into();
    stage.frames(3);
    stage.click(&astarot_i18n::keys::io_flow::STOP_ALL.to_string());
    assert_eq!(stage.take_asked(), [QuickChatAction::StopAll]);
    assert_eq!(stage.app.draft, "待って");
}
