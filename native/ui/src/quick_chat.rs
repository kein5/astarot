//! Quick Chat: a small window to type a message from inside a game, opened by its hotkey.
//!
//! The rules are those of 0.8.x (`src-ui/views/quick_chat/QuickChat.tsx` and
//! `src-tauri/src/quick_chat.rs` in v0.8.0):
//!
//! - The window opens above the other windows with the keyboard in its field, wherever the
//!   keyboard was. It keeps out of the taskbar.
//! - Enter sends, and Shift+Enter starts a new line. With "Enter does not send" chosen in the
//!   settings, Enter starts a new line and only the button sends.
//! - A message is sent as the main screen sends one (`/run/send_message_box`). While it waits for
//!   the core's answer, the field cannot be edited and no other message is sent. A message the
//!   core did not take stays in the field. With "clear the box after sending" on, the field is
//!   emptied once the core has taken the message.
//! - After five seconds without an answer, the user can resume editing without sending again.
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
    /// Stop waiting for the receipt without sending again.
    Edit,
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
    /// Keep the draft editable until the log destination is known.
    WaitingForLogs,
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
        !self.sending() && !matches!(self.state, QuickChatState::NotReady | QuickChatState::WaitingForLogs)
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
        self.make_room(ui, theme, too_long || matches!(cx.state, QuickChatState::Unconfirmed));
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
        let typed = ui.input().text.clone();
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
            // with the Enter: the field took the text and the Enter's line break at its caret.
            // Where that place can be told, the line break is taken out and the message sent;
            // where it cannot, nothing is guessed: the line break stays, and nothing is sent.
            let mut send = held;
            // While a message waits for its answer the field takes no edit, so there is no line
            // break to take out.
            if enter_sends && !held && !cx.sending() && field.focused() {
                if let Some(sent) = without_enter(&before, draft, &typed) {
                    *draft = sent;
                    send = true;
                }
            }
            let unconfirmed = matches!(cx.state, QuickChatState::Unconfirmed);
            if unconfirmed {
                status_readout(ui, theme, ReadoutTone::Warning, &text::QUICK_CHAT_UNCONFIRMED.to_string());
            }
            ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                ui.column().w_fill().children(|ui| {
                    let (tone, line) = match cx.state {
                        QuickChatState::Unconfirmed => {
                            if ui.button(astarot_i18n::keys::cpui::safeguard::EDIT_DRAFT.to_string()).small().outline().clicked() {
                                actions.push(QuickChatAction::Edit);
                                self.focus_next = true;
                            }
                            return;
                        }
                        QuickChatState::Idle => (None, if cx.enter_sends { text::HINT.to_string() } else { text::HINT_ENTER_NEWLINE.to_string() }),
                        QuickChatState::WaitingForLogs => (Some(ReadoutTone::Info), astarot_i18n::keys::cpui::LOG_FOLDER_PENDING.to_string()),
                        QuickChatState::NotReady => (Some(ReadoutTone::Info), own_text::NOT_READY.to_string()),
                        QuickChatState::Sending => (None, text::SENDING.to_string()),
                        QuickChatState::Refused(words) => (Some(ReadoutTone::Failed), words.to_owned()),
                    };
                    if let Some(tone) = tone {
                        status_readout(ui, theme, tone, &line);
                    } else {
                        ui.text(line).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                    }
                });
                let blank = draft.trim().is_empty();
                let button = ui.with_theme(crate::message_box::send_theme(ui.theme()), |ui| {
                    ui.button(text::SEND.to_string()).small().primary().disabled(!cx.can_send() || blank).response()
                });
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

/// The text as it would be had the Enter not put its line break in. The field took `typed` and
/// the Enter's line break at its caret, in place of what was selected, if anything: `after` is a
/// start of `before`, then `typed` and a line break, then an end of `before`. None when more than
/// one place fits and the places give different texts (the caret cannot be read), or when `after`
/// is not such a text.
///
/// The text a place gives is `after` without the Enter's line break, which stands right after
/// `typed`: two places give the same text exactly when every byte from one line break to the
/// other is a line break. So the places are found with one search, and compared by where their
/// line breaks are, in time that grows with the lengths of the texts.
pub fn without_enter(before: &str, after: &str, typed: &str) -> Option<String> {
    let put = format!("{typed}\n");
    let rest = after.len().checked_sub(put.len())?;
    if rest > before.len() {
        return None;
    }
    // How far `after` starts as `before` does, and ends as it does, in bytes.
    let prefix: usize = before.chars().zip(after.chars()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    let suffix: usize = before.chars().rev().zip(after.chars().rev()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    // A place `at`: what comes before it is a start of `before` (at <= prefix), and what comes
    // after the line break an end of it (rest - at <= suffix).
    let low = rest.saturating_sub(suffix);
    let high = prefix.min(rest);
    if low > high {
        return None;
    }
    let places = occurrences(&after.as_bytes()[low..high + put.len()], put.as_bytes());
    let (Some(&first), Some(&last)) = (places.first(), places.last()) else { return None };
    // The line breaks the places would take out, and every byte between them.
    let (from, to) = (low + first + typed.len(), low + last + typed.len());
    if !after.as_bytes()[from..=to].iter().all(|byte| *byte == b'\n') {
        return None;
    }
    let at = low + first;
    Some(format!("{}{typed}{}", &after[..at], &after[at + put.len()..]))
}

/// Where `needle` stands in `haystack`, overlapping places included, by the Knuth–Morris–Pratt
/// search: in time that grows with the lengths of the two.
fn occurrences(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    let mut border = vec![0usize; needle.len()];
    let mut k = 0;
    for i in 1..needle.len() {
        while k > 0 && needle[i] != needle[k] {
            k = border[k - 1];
        }
        if needle[i] == needle[k] {
            k += 1;
        }
        border[i] = k;
    }
    let mut found = Vec::new();
    k = 0;
    for (i, byte) in haystack.iter().enumerate() {
        while k > 0 && *byte != needle[k] {
            k = border[k - 1];
        }
        if *byte == needle[k] {
            k += 1;
        }
        if k == needle.len() {
            found.push(i + 1 - needle.len());
            k = border[k - 1];
        }
    }
    found
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_enters_line_break_is_taken_out_only_where_its_place_can_be_told() {
        assert_eq!(without_enter("こんにちは", "こんにちは\n", "").as_deref(), Some("こんにちは"));
        assert_eq!(without_enter("", "\n", "").as_deref(), Some(""));
        // In the middle, where the caret was.
        assert_eq!(without_enter("ab", "a\nb", "").as_deref(), Some("ab"));
        // Typed with the Enter in the same frame: the text stays where it was typed.
        assert_eq!(without_enter("ab", "axy\nb", "xy").as_deref(), Some("axyb"));
        // A line break typed before, with Shift+Enter, stays.
        assert_eq!(without_enter("一行目\n二行目", "一行目\n二行目\n", "").as_deref(), Some("一行目\n二行目"));
        // Next to a line break that was there: either place gives the same text.
        assert_eq!(without_enter("a\nb", "a\n\nb", "").as_deref(), Some("a\nb"));
        // "a" and Enter at the start of "a\nb", or after its line break: two texts, so none.
        assert_eq!(without_enter("a\nb", "a\na\nb", "a"), None);
        // Not what the field would make: nothing.
        assert_eq!(without_enter("ab", "ab", ""), None);
        // Places that overlap are looked at too: "a\na" and Enter at the end of "a\n", or at its
        // start, give two texts.
        assert_eq!(without_enter("a\n", "a\na\na\n", "a\na"), None);
        // What was selected is replaced by what was typed: "old" selected, "new" and Enter.
        assert_eq!(without_enter("old", "new\n", "new").as_deref(), Some("new"));
        assert_eq!(without_enter("say old here", "say new\n here", "new").as_deref(), Some("say new here"));
    }

    #[test]
    fn a_long_text_with_many_line_breaks_is_looked_at_in_time_that_grows_with_its_length() {
        let before = format!("{}x", "\n".repeat(200_000));
        let after = format!("\n{before}");
        let started = std::time::Instant::now();
        assert_eq!(without_enter(&before, &after, "").as_deref(), Some(before.as_str()));
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "{:?}", started.elapsed());
        // Many line breaks typed in the frame of the Enter too.
        let typed = "\n".repeat(100_000);
        let before = format!("{}x", "\n".repeat(100_000));
        let after = format!("{typed}\n{before}");
        let started = std::time::Instant::now();
        assert_eq!(without_enter(&before, &after, &typed), Some(format!("{typed}{before}")));
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "{:?}", started.elapsed());
    }
}
