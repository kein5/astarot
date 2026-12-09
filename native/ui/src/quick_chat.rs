//! Quick Chat: a small window to type a message from inside a game, opened by its hotkey.
//!
//! The rules are the shipping app's (`src-ui/views/quick_chat/QuickChat.tsx`,
//! `src-tauri/src/quick_chat.rs`):
//!
//! - The window opens above the other windows with the keyboard in its field, wherever the
//!   keyboard was. It keeps out of the taskbar.
//! - Enter sends, and Shift+Enter starts a new line. With "Enter does not send" chosen in the
//!   settings, Enter starts a new line and only the button sends.
//! - A message is sent as the main screen sends one (`/run/send_message_box`). While it waits for
//!   the core's answer, the field cannot be edited and no other message is sent. A message the
//!   core did not take stays in the field. With "clear the box after sending" on, the field is
//!   emptied once the core has taken the message.
//! - After five seconds without an answer, the window says so, and still sends nothing else.
//! - Over 144 characters a notice says so, as on the main screen. It does not hold the send back.
//! - Esc closes the window. What is typed stays for the next time it opens.
//!
//! The window is a screen and nothing else: it is drawn from what it is given and says what was
//! pressed ([`QuickChatAction`]). The app carries the presses out.

use std::time::Duration;

use astarot_i18n::keys::cpui::quick_chat as own_text;
use astarot_i18n::keys::{quick_chat as text, studio};
use astarot_i18n::tr;
use cpui::{Key, Ui, Window};
use segal_cpui::{ReadoutTone, SegalTheme, status_readout};

use crate::message_box::{CHATBOX_MAX_LENGTH, chatbox_length, is_too_long};

/// The window's title, as the shipping app's. Not translated there either.
pub const TITLE: &str = "ASTAROT Quick Chat";
/// The window's size when it opens and the smallest it gets, in logical px.
pub const SIZE: (f32, f32) = (480.0, 160.0);
pub const MIN_SIZE: (f32, f32) = (320.0, 120.0);
/// How much the window grows, in logical px at 100% UI scaling, while the notice of a message
/// that is too long shows: the field keeps its size.
pub const NOTICE_ROOM: f32 = 56.0;
/// How long a send waits for the core's answer before the window says that none came.
pub const UNCONFIRMED_AFTER: Duration = Duration::from_secs(5);

/// The Quick Chat window.
pub fn quick_chat_window() -> Window {
    Window::named("quick_chat")
}

/// What was pressed in the window, for the app to carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickChatAction {
    /// Send what is typed.
    Send,
    /// Close the window. What is typed stays.
    Close,
}

/// What the window says on its last line, besides how to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickChatState<'a> {
    /// Nothing waits: the line says how Enter works.
    Idle,
    /// The core has not finished starting: nothing can be sent yet.
    NotReady,
    /// A message waits for the core's answer.
    Sending,
    /// A message has waited longer than [`UNCONFIRMED_AFTER`].
    Unconfirmed,
    /// Why the core did not take the last message, in words.
    Refused(&'a str),
}

/// What the window is drawn from.
#[derive(Debug, Clone, Copy)]
pub struct QuickChatContext<'a> {
    pub theme: &'a SegalTheme,
    /// Whether Enter sends (`SEND_MESSAGE_BUTTON_TYPE`).
    pub enter_sends: bool,
    pub state: QuickChatState<'a>,
}

impl QuickChatContext<'_> {
    fn sending(&self) -> bool {
        matches!(self.state, QuickChatState::Sending | QuickChatState::Unconfirmed)
    }

    fn can_send(&self) -> bool {
        !self.sending() && self.state != QuickChatState::NotReady
    }
}

/// The Quick Chat screen.
#[derive(Debug, Default)]
pub struct QuickChat {
    /// The field takes the keyboard in the next frame: the window has just opened, or was
    /// brought to the front.
    focus_next: bool,
    /// How much the window has grown for the notice, in logical px.
    grown: f32,
    /// Whether the field had the keyboard in the last frame.
    field_focused: bool,
}

impl QuickChat {
    pub fn new() -> Self {
        Self::default()
    }

    /// The window was opened or brought to the front: the field takes the keyboard.
    pub fn opened(&mut self) {
        self.focus_next = true;
    }

    /// The window has closed: a window made anew has not grown.
    pub fn closed(&mut self) {
        self.grown = 0.0;
    }

    /// Draws the window and returns what was pressed in this frame. `draft` is what is typed,
    /// which the field edits in place.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &QuickChatContext<'_>, draft: &mut String) -> Vec<QuickChatAction> {
        let theme = cx.theme;
        let mut actions = Vec::new();
        let too_long = is_too_long(draft);
        self.make_room(ui, theme, too_long);
        // Esc closes the window, also from the field. A key that ends an IME composition is the
        // composition's.
        let composing = !ui.input().preedit.is_empty();
        let escape = ui.input().keys.contains(&Key::Escape) && !composing;
        let enter = ui.input().keys.contains(&Key::Enter) && !ui.input().shift && !composing;
        // Enter in the field starts a new line. Where Enter sends and nothing else was typed in the
        // frame, the field takes no edit in it, so that it keeps its text and its caret as they
        // were. Otherwise the field takes what was typed, and the line break the Enter put in is
        // taken out again below.
        let enter_sends = enter && cx.enter_sends;
        let held = enter_sends && self.field_focused && ui.input().text.is_empty();
        let before = draft.clone();
        ui.scroll().fill().p(theme.spacing.small).gap(theme.spacing.small).bg(theme.palette.canvas).children(|ui| {
            // In a scope of its own: the field keeps its identity, and with it the keyboard,
            // when the notice comes or goes above it.
            ui.key("quick-chat-notice", |ui| {
                if too_long {
                    status_readout(ui, theme, ReadoutTone::Warning, &tr!(studio::CHATBOX_TOO_LONG, max = CHATBOX_MAX_LENGTH).to_string());
                    ui.text(tr!(studio::CHATBOX_LENGTH, length = chatbox_length(draft), max = CHATBOX_MAX_LENGTH))
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                }
            });
            let mut field = ui
                .text_input(draft)
                .multiline(3)
                .placeholder(tr!(studio::MESSAGE_PLACEHOLDER))
                .w_fill()
                .aria_label(text::MESSAGE.to_string());
            // While a message waits for its answer, what is typed is that message: it cannot
            // be edited until the core has taken it or not.
            if cx.sending() || held {
                field = field.read_only();
            }
            let field = field.response();
            if std::mem::take(&mut self.focus_next) {
                ui.focus(&field);
            }
            self.field_focused = field.focused();
            // The field had the keyboard only from this frame (Tab moved it there), or text came
            // with the Enter: the line break is taken out, and what was typed stays.
            if enter_sends && !held && field.focused() {
                drop_typed_line_breaks(&before, draft);
            }
            let mut send = held || (enter_sends && field.focused());
            ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                let (tone, line) = match cx.state {
                    QuickChatState::Idle => (None, if cx.enter_sends { text::HINT.to_string() } else { text::HINT_ENTER_NEWLINE.to_string() }),
                    QuickChatState::NotReady => (Some(ReadoutTone::Info), own_text::NOT_READY.to_string()),
                    QuickChatState::Sending => (None, text::SENDING.to_string()),
                    QuickChatState::Unconfirmed => (Some(ReadoutTone::Warning), text::QUICK_CHAT_UNCONFIRMED.to_string()),
                    QuickChatState::Refused(words) => (Some(ReadoutTone::Failed), words.to_owned()),
                };
                ui.column().w_fill().children(|ui| match tone {
                    Some(tone) => status_readout(ui, theme, tone, &line),
                    None => {
                        ui.text(line).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                    }
                });
                let blank = draft.trim().is_empty();
                let button = ui.button(text::SEND.to_string()).small().primary().disabled(!cx.can_send() || blank).response();
                send |= button.clicked();
            });
            if send && cx.can_send() && !draft.trim().is_empty() {
                actions.push(QuickChatAction::Send);
            }
        });
        if escape {
            actions.push(QuickChatAction::Close);
        }
        actions
    }

    /// Grows the window while the notice shows and gives the room back when it goes, so that the
    /// field keeps its size.
    fn make_room(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, notice: bool) {
        let wanted = if notice { NOTICE_ROOM * theme.ui_scaling_percent as f32 / 100.0 } else { 0.0 };
        let delta = wanted - self.grown;
        if delta.abs() < f32::EPSILON {
            return;
        }
        let (width, height) = ui.window_size();
        ui.set_window_size(width, (height + delta).max(MIN_SIZE.1));
        self.grown = wanted;
    }
}

/// Takes out of `after` the line breaks that came into it since `before`: the text typed in the
/// same frame stays, where it was typed.
pub fn drop_typed_line_breaks(before: &str, after: &mut String) {
    let prefix = before.chars().zip(after.chars()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum::<usize>();
    let room = before.len().min(after.len()) - prefix;
    let suffix = before[prefix..]
        .chars()
        .rev()
        .zip(after[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .scan(0usize, |taken, len| {
            *taken += len;
            (*taken <= room).then_some(len)
        })
        .sum::<usize>();
    let typed: String = after[prefix..after.len() - suffix].chars().filter(|c| *c != '\n').collect();
    after.replace_range(prefix..after.len() - suffix, &typed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dropped(before: &str, after: &str) -> String {
        let mut after = after.to_owned();
        drop_typed_line_breaks(before, &mut after);
        after
    }

    #[test]
    fn only_the_line_breaks_typed_in_the_frame_are_taken_out() {
        assert_eq!(dropped("こんにちは", "こんにちは\n"), "こんにちは");
        assert_eq!(dropped("", "\n"), "");
        // In the middle, where the caret was.
        assert_eq!(dropped("ab", "a\nb"), "ab");
        // Typed with the Enter in the same frame: the text stays.
        assert_eq!(dropped("ab", "axy\nb"), "axyb");
        // A line break typed before, with Shift+Enter, stays.
        assert_eq!(dropped("一行目\n二行目", "一行目\n二行目\n"), "一行目\n二行目");
        // A repeated character at the joint is not counted twice.
        assert_eq!(dropped("aa", "a\na"), "aa");
        assert_eq!(dropped("aaa", "aa\na"), "aaa");
        // Nothing typed: nothing changes.
        assert_eq!(dropped("😀x", "😀x"), "😀x");
    }
}
