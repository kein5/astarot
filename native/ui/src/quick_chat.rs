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
//! The window is one composer. The text stands on the ground of the window, with no field drawn
//! inside it. The line under the text shows how much of the 144 characters is used, and the text
//! past them is tinted. The tray below it holds what has to be said about the message and the send
//! button, whose glyph tells the send's state: a plane, a spinner while the core works, a check
//! mark once it took the message. The window opens low and grows with the text ([`Room`]).
//!
//! The system draws no title bar around it. What is neither text nor a button is the ground, and
//! dragging the ground moves the window. The close button stands at the end of the
//! first line. On Windows the system rounds the window and gives it its shadow; elsewhere the
//! window draws its own round corners ([`OWN_CORNERS`]).
//!
//! The window is a screen and nothing else: it is drawn from what it is given and says what was
//! pressed ([`QuickChatAction`]). The app carries the presses out.

use std::time::{Duration, Instant};

use astarot_i18n::keys::cpui::quick_chat as own_text;
use astarot_i18n::keys::{quick_chat as text, studio};
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Align, Color, CursorIcon, Font, FontWeight, IconName, Key, Rect, Response, Side, Sizing, Ui, Window};
use segal_cpui::SegalTheme;

use crate::message_box::{CHATBOX_MAX_LENGTH, Undelivered, chatbox_length, is_too_long};

/// The window's size when it opens and the smallest it gets, in logical px at 100% UI scaling.
pub const SIZE: (f32, f32) = (480.0, 124.0);
pub const MIN_SIZE: (f32, f32) = (320.0, 100.0);
/// How long a send waits for the core's answer before the window says that none came.
pub const UNCONFIRMED_AFTER: Duration = Duration::from_secs(5);

/// The most lines the window grows for: 144 full-width characters fit in them at the window's
/// first width, line breaks included. A longer text scrolls.
const MAX_LINES: u32 = 8;
/// The length from which the count is in sight: the last sixth of the chatbox.
const COUNT_FROM: usize = CHATBOX_MAX_LENGTH - CHATBOX_MAX_LENGTH / 6;
/// How long a send waits before the window says it is sending. Most are answered sooner, and
/// words that come and go within a few frames would only flicker.
const SENDING_SAID_AFTER: Duration = Duration::from_millis(250);
/// How long the check mark of a sent message stays.
const SENT_STAYS: Duration = Duration::from_millis(1400);

/// Sizes in logical px at 100% UI scaling.
const LINE_HEIGHT: f32 = 2.0;
const TRAY_HEIGHT: f32 = 48.0;
const TOOL_SIDE: f32 = 36.0;
const TOOL_ICON: f32 = 18.0;
const STATUS_ICON: f32 = 16.0;
/// Below this width the words of the tray have a line of their own above its buttons.
const NARROW: f32 = 400.0;

/// Whether the window draws its round corners itself, which takes a transparent window. Windows
/// rounds a window without a title bar, and would take the shadow away from a transparent one.
pub const OWN_CORNERS: bool = cfg!(not(windows));

/// The Quick Chat window.
pub fn quick_chat_window() -> Window {
    Window::named("quick_chat")
}

/// `size`, one of [`SIZE`] and [`MIN_SIZE`], for a UI scaling: a larger text gets a larger window.
/// Below 100% the window keeps its size, so that it stays easy to hit.
pub fn size_at(size: (f32, f32), ui_scaling_percent: i64) -> (f32, f32) {
    let factor = (ui_scaling_percent as f32 / 100.0).max(1.0);
    ((size.0 * factor).round(), (size.1 * factor).round())
}

/// What was pressed in the window, for the app to carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickChatAction {
    /// Send what is typed.
    Send,
    /// Stop waiting for the receipt without sending again.
    Edit,
    /// Ask for the same Stop all confirmation as the tray.
    StopAll,
    /// Close the window. What is typed stays.
    Close,
}

/// What the window says in its tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickChatState<'a> {
    /// Nothing waits.
    Idle,
    /// The core has not finished starting: nothing can be sent yet.
    NotReady,
    /// Keep the draft editable until the log destination is known.
    WaitingForLogs,
    /// A message waits for the core's answer.
    Sending,
    /// A message has waited longer than [`UNCONFIRMED_AFTER`].
    Unconfirmed,
    Review(&'a str, bool),
    /// Why the core did not take the last message, in words.
    Refused(&'a str),
    /// The core took the last message, but an output did not get it: which and why.
    NotDelivered(&'a Undelivered),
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
        matches!(self.state, QuickChatState::Sending | QuickChatState::Unconfirmed | QuickChatState::Review(..))
    }

    fn can_send(&self) -> bool {
        !self.sending() && !matches!(self.state, QuickChatState::NotReady | QuickChatState::WaitingForLogs)
    }

    fn scale(&self) -> f32 {
        self.theme.ui_scaling_percent as f32 / 100.0
    }

    /// How Enter works and how to close the window, in one sentence.
    fn keys_hint(&self) -> String {
        if self.enter_sends { text::HINT } else { text::HINT_ENTER_NEWLINE }.to_string()
    }
}

/// What the words of the tray are about: their color and the glyph before them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    /// What the user waits for.
    Waiting,
    /// How the message went, by the user's own settings.
    Note,
    Warning,
    Failed,
}

/// Words in the tray: what is written, and what assistive technology reads where that is more.
struct Said {
    tone: Tone,
    words: String,
    spoken: Option<String>,
}

impl Said {
    fn new(tone: Tone, words: impl Into<String>) -> Self {
        Self { tone, words: words.into(), spoken: None }
    }
}

/// The Quick Chat screen.
#[derive(Debug, Default)]
pub struct QuickChat {
    pub(crate) destinations: String,
    /// The field takes the keyboard in the next frame: the window has just opened, or was
    /// brought to the front.
    focus_next: bool,
    /// Whether the field had the keyboard in the last frame.
    field_focused: bool,
    composing: bool,
    /// Whether the field or a button had it.
    has_keyboard: bool,
    room: Room,
    /// The tray's height in the last frame.
    tray: f32,
    /// Where the close button stands, for its glyph to be level with the first line.
    close_top: f32,
    /// Where a press is the text's, its scrollbar's or a button's in this frame. The rest of the
    /// window is the ground that moves it.
    controls: Vec<Rect>,
    /// Since when a message has been on its way.
    sending_since: Option<Instant>,
    /// When the core took a message that every output got, until its check mark goes.
    sent_at: Option<Instant>,
}

impl QuickChat {
    pub fn new() -> Self {
        Self::default()
    }

    /// The window was opened or brought to the front: the field takes the keyboard.
    pub fn opened(&mut self) {
        self.focus_next = true;
        self.sent_at = None;
    }

    /// The window has closed: a window made anew has not grown.
    pub fn closed(&mut self) {
        self.room = Room::default();
        self.sent_at = None;
    }

    /// The core took the message, and its answer names no output that did not get it.
    pub fn sent(&mut self, now: Instant) {
        self.sent_at = Some(now);
    }

    /// Draws the window and returns what was pressed in this frame. `draft` is what is typed,
    /// which the field edits in place.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &QuickChatContext<'_>, draft: &mut String) -> Vec<QuickChatAction> {
        let theme = cx.theme;
        let mut actions = Vec::new();
        let now = ui.input().time.unwrap_or_else(Instant::now);
        self.sending_since = if cx.state == QuickChatState::Sending { self.sending_since.or(Some(now)) } else { None };
        // Esc closes the window, also from the field. A key that ends an IME composition is the
        // composition's.
        let preedit = !ui.input().preedit.is_empty();
        let composing = std::mem::replace(&mut self.composing, preedit) || preedit;
        let escape = ui.input().keys.contains(&Key::Escape) && !composing;
        let enter = ui.input().keys.contains(&Key::Enter) && !ui.input().shift && !composing;
        // Enter in the field starts a new line. Where Enter sends and nothing else was typed in the
        // frame, the field takes no edit in it, so that it keeps its text and its caret as they
        // were. Otherwise the field takes what was typed, and the line break the Enter put in is
        // taken out again below.
        let enter_sends = enter && cx.enter_sends;
        let held = enter_sends && self.field_focused && ui.input().text.is_empty();
        let had_keyboard = self.has_keyboard;
        let before = draft.clone();
        let typed = ui.input().text.clone();
        let (_, height) = ui.window_size();
        self.controls.clear();
        let corners = if OWN_CORNERS && !ui.window_maximized() { theme.radii.dialog } else { 0.0 };
        ui.column().fill().bg(theme.palette.surface).rounded(corners).children(|ui| {
            // Only a window the system keeps smaller than its content scrolls as a whole.
            segal_cpui::view!(ui, theme, {
                <scroll class="size-full">
                    {
                        let ((), window) = ui.column().w_fill().min_h(height).children_with_response(|ui| {
                            let field = self.field(ui, cx, draft, held);
                            // The field had the keyboard only from this frame (Tab moved it there), or text came
                            // with the Enter: the field took the text and the Enter's line break at its caret.
                            // Where that place can be told, the line break is taken out and the message sent;
                            // where it cannot, nothing is guessed: the line break stays, and nothing is sent.
                            let mut send = held;
                            // While a message waits for its answer the field takes no edit, so there is no line
                            // break to take out.
                            if enter_sends
                                && !held
                                && !cx.sending()
                                && field.focused()
                                && let Some(sent) = without_enter(&before, draft, &typed)
                            {
                                *draft = sent;
                                send = true;
                            }
                            if *draft != before {
                                // The check mark is the last message's, not this text's. The next frame measures
                                // the text.
                                self.sent_at = None;
                                ui.request_repaint();
                            }
                            length_line(ui, theme, draft, cx.scale());
                            send |= self.tray(ui, cx, draft, now, corners, &mut actions);
                            if send && !composing && cx.can_send() && !draft.trim().is_empty() {
                                actions.push(QuickChatAction::Send);
                            }
                            // After the tray, so that Tab goes from the text to the send button first.
                            if self.close_button(ui, cx) {
                                actions.push(QuickChatAction::Close);
                            }
                            if self.stop_button(ui, cx) {
                                actions.clear();
                                actions.push(QuickChatAction::StopAll);
                            }
                        });
                        self.ground(ui, &window);
                    }
                </scroll>
            });
            // The window's edge, over all of it: what is behind the window may be as dark.
            let edge = ui.row().absolute().inset(0).border(1, theme.palette.dialog_border).rounded(corners);
            edge.children(|_| {});
        });
        if had_keyboard && !self.has_keyboard {
            // A press beside the text and the buttons. There is one place to type in here, and the
            // keyboard stays with it.
            self.focus_next = true;
            ui.request_repaint();
        }
        if escape {
            actions.push(QuickChatAction::Close);
        }
        actions
    }

    /// The text, on the ground of the window. The window grows with it.
    fn field(&mut self, ui: &mut Ui<'_>, cx: &QuickChatContext<'_>, draft: &mut String, held: bool) -> Response {
        let theme = cx.theme;
        let mut style = ui.theme();
        style.font_size = theme.typography.body_large;
        if cx.sending() {
            // The text is on its way and takes no edit: it steps back, and its caret goes.
            style.foreground = theme.palette.description_text;
            style.accent = style.accent.alpha(0.0);
        }
        let lines = Lines::of(ui, style.font_size);
        let failed = matches!(cx.state, QuickChatState::Refused(_) | QuickChatState::NotDelivered(_));
        let (above, below) = if failed { (10. * cx.scale(), 4. * cx.scale()) } else { (theme.spacing.medium, theme.spacing.small) };
        let around = above + below + (LINE_HEIGHT * cx.scale()).round() + self.tray.max((TRAY_HEIGHT * cx.scale()).round());
        // The text past what the chatbox shows. Told by its color and by the words in the tray.
        let past = past_the_chatbox(draft);
        let tint = theme.palette.state_warning.alpha(0.3);
        // The lines the field has in the window as it stood before it grew.
        let resting = lines.in_height(self.room.base(ui.window_size()) - around);
        let read_only = cx.sending() || held;
        let (tool, end) = ((TOOL_SIDE * cx.scale()).round(), theme.spacing.small);
        self.close_top = above + ((lines.line - tool) / 2.0).round();
        // Leave room for Stop all and Close, including at high UI scales.
        // Keep the draggable top margin outside the scrolling text, even at the last line.
        let (field, view) = ui.row().w_fill().h_fill().pt(above).pr(2.0 * tool + 2.0 * end).children(|ui| {
            ui.scroll().w_fill().h_fill().min_h(lines.height(if failed { 3 } else { 1 })).children_with_response(|ui| {
                ui.column().w_fill().pl(theme.spacing.medium).pr(theme.spacing.small).pb(below).children(|ui| {
                    ui.with_theme(style, |ui| {
                        let input = ui.text_input(draft).multiline(resting).max_rows(u32::MAX).unframed().w_fill();
                        let input = input.placeholder(tr!(studio::MESSAGE_PLACEHOLDER));
                        let input = input.aria_label(text::MESSAGE.to_string()).aria_description(cx.keys_hint());
                        let input = if let Some(past) = past { input.highlight(past, tint) } else { input };
                        // While a message waits for its answer, what is typed is that message: it
                        // cannot be edited until the core has taken it or not.
                        if read_only { input.read_only() } else { input }.response()
                    })
                })
            })
        });
        let (view, text) = (view.rect(), field.rect());
        // The scrollbar stands beside the text while there is more than the view shows.
        let end = if text.h + below > view.h + 0.5 { view.x + view.w } else { text.x + text.w };
        let top = text.y.max(view.y);
        self.controls.push(Rect::new(text.x, top, end - text.x, (text.y + text.h).min(view.y + view.h) - top));
        if std::mem::take(&mut self.focus_next) {
            ui.focus(&field);
        }
        self.field_focused = field.focused();
        self.has_keyboard = field.focused();
        let shown = field.rect().h;
        if shown > 0.0 && self.tray > 0.0 {
            self.room.grow(ui, around + shown.min(lines.height(resting.max(MAX_LINES))));
        }
        field
    }

    /// The tray under the text: what is said about the message, its count near the end of the
    /// chatbox, and the buttons. Returns whether the send button was pressed.
    fn tray(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &QuickChatContext<'_>,
        draft: &str,
        now: Instant,
        corners: f32,
        actions: &mut Vec<QuickChatAction>,
    ) -> bool {
        let theme = cx.theme;
        let scale = cx.scale();
        if self.sent_at.is_some_and(|at| now.saturating_duration_since(at) >= SENT_STAYS) {
            self.sent_at = None;
        }
        let waited = self.sending_since.is_some_and(|since| now.saturating_duration_since(since) >= SENDING_SAID_AFTER);
        let said = Self::said(cx, draft);
        let length = chatbox_length(draft);
        let narrow = ui.window_size().0 < NARROW * scale;
        let mut send = false;
        let ((), tray) = ui
            .column()
            .w_fill()
            .min_h((TRAY_HEIGHT * scale).round())
            .pl(theme.spacing.medium)
            .pr(theme.spacing.small)
            .py(theme.spacing.xsmall)
            .justify_center()
            .bg(theme.palette.canvas)
            .rounded_b(corners)
            .children_with_response(|ui| {
                ui.key("said-above", |ui| {
                    if narrow && let Some(said) = &said {
                        status(ui, theme, said, scale);
                    }
                });
                segal_cpui::view!(ui, theme, {
                    <row class="w-full gap-sm items-center">
                        {
                            ui.key("said", |ui| {
                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full">
                                        {
                                            if !narrow && let Some(said) = &said {
                                                status(ui, theme, said, scale);
                                            }
                                        }
                                    </row>
                                });
                            });
                            ui.key("count", |ui| {
                                if length >= COUNT_FROM {
                                    let color =
                                        if length > CHATBOX_MAX_LENGTH { theme.palette.state_warning } else { theme.palette.secondary_text };
                                    ui.text(tr!(own_text::COUNT, length = length, max = CHATBOX_MAX_LENGTH)).mono()
                                        .text_size(theme.typography.readout)
                                        .tabular_nums(true)
                                        .text_color(color)
                                        .aria_label(tr!(studio::CHATBOX_LENGTH, length = length, max = CHATBOX_MAX_LENGTH));
                                }
                            });
                            segal_cpui::view!(ui, theme, {
                                <row>
                                    {
                                        ui.key("edit", |ui| {
                                            if matches!(cx.state, QuickChatState::Unconfirmed | QuickChatState::Review(_, true)) {
                                                let name = astarot_i18n::keys::cpui::safeguard::EDIT_DRAFT.to_string();
                                                let (button, anchor) = tool(ui, theme, scale, TOOL_SIDE, theme.palette.state_active, |ui, side| {
                                                    ui.button("").w(side).small().ghost().icon(IconName::Edit).aria_label(&name).response()
                                                });
                                                segal_cpui::tooltip(ui, theme, &anchor, &name).focus_trigger(&button).side(Side::Top).align(Align::End);
                                                self.has_keyboard |= button.focused();
                                                if button.clicked() {
                                                    actions.push(QuickChatAction::Edit);
                                                    self.focus_next = true;
                                                }
                                                self.controls.push(anchor.rect());
                                            }
                                        });
                                        send = self.send_button(ui, cx, draft, now, waited, said.as_ref());
                                    }
                                </row>
                            });
                        }
                    </row>
                });
            });
        self.tray = tray.rect().h;
        if send {
            // The next message is typed at once: the keyboard goes back to the text.
            self.focus_next = true;
        }
        send
    }

    /// What the tray says, if anything: what holds the send back or became of it, or else that the
    /// text is longer than the chatbox shows.
    fn said(cx: &QuickChatContext<'_>, draft: &str) -> Option<Said> {
        match cx.state {
            QuickChatState::NotReady => Some(Said::new(Tone::Waiting, own_text::NOT_READY.to_string())),
            QuickChatState::WaitingForLogs => Some(Said::new(Tone::Waiting, astarot_i18n::keys::cpui::LOG_FOLDER_PENDING.to_string())),
            QuickChatState::Review(words, _) => Some(Said::new(Tone::Warning, words)),
            QuickChatState::Unconfirmed => Some(Said::new(Tone::Warning, text::QUICK_CHAT_UNCONFIRMED.to_string())),
            QuickChatState::Refused(words) => Some(Said::new(Tone::Failed, words)),
            QuickChatState::NotDelivered(output) => {
                Some(Said::new(if output.failed { Tone::Failed } else { Tone::Note }, output.words.as_str()))
            }
            // The spinner in the send button's place says it.
            QuickChatState::Sending => None,
            QuickChatState::Idle => is_too_long(draft).then(|| Said {
                tone: Tone::Warning,
                words: own_text::TOO_LONG.to_string(),
                spoken: Some(tr!(studio::CHATBOX_TOO_LONG, max = CHATBOX_MAX_LENGTH).to_string()),
            }),
        }
    }

    /// The send button. Its glyph tells what becomes of the message: the plane leaves and a check
    /// mark takes its place once the core took it.
    fn send_button(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &QuickChatContext<'_>,
        draft: &str,
        now: Instant,
        waited: bool,
        said: Option<&Said>,
    ) -> bool {
        let theme = cx.theme;
        let scale = cx.scale();
        let can_press = cx.can_send() && !draft.trim().is_empty();
        let mut hint = cx.keys_hint();
        if !self.destinations.is_empty() {
            hint.push('\n');
            hint.push_str(&self.destinations);
        }
        let description = if can_press { &hint } else { said.map_or(&hint, |said| &said.words) };
        let sent = self.sent_at.is_some();
        if let Some(at) = self.sent_at {
            ui.request_repaint_after(SENT_STAYS.saturating_sub(now.saturating_duration_since(at)));
        }
        if let Some(since) = self.sending_since.filter(|_| !waited) {
            ui.request_repaint_after(SENDING_SAID_AFTER.saturating_sub(now.saturating_duration_since(since)));
        }
        let gone = ui.animate_with("quick-chat-sent", if sent { 1.0 } else { 0.0 }, theme.motion.normal_motion());
        let plane = if can_press { theme.palette.on_primary } else if sent { theme.palette.state_active } else { theme.palette.field_border };
        let (button, anchor) = tool(ui, theme, scale, 32., theme.palette.state_active, |ui, side| {
            ui.stack().children(|ui| {
                let button = ui
                    .button("")
                    .w(side)
                    .small()
                    .when(can_press, |button| button.primary())
                    .when(!can_press, |button| button.ghost())
                    .loading(waited)
                    .aria_label(text::SEND.to_string())
                    .aria_description(description)
                    .disabled(!can_press)
                    .focusable_when_disabled(true)
                    .response();
                let glyph = Glyph { side, icon: (TOOL_ICON * scale).round(), plane, check: theme.palette.success, gone, leaving: sent };
                let mark = ui.canvas(side, side).pointer_events_none();
                let mark = if waited {
                    mark.aria_role(Role::Status).aria_label(text::SENDING.to_string())
                } else if sent {
                    mark.aria_role(Role::Status).aria_label(own_text::SENT.to_string())
                } else {
                    mark
                };
                mark.paint(|p| {
                    if !waited {
                        glyph.paint(p);
                    }
                });
                button
            })
        });
        // Beside the button it covers only the empty tray. Words in the tray stay readable.
        let narrow = ui.window_size().0 < NARROW * scale;
        let (side, align) = if said.is_some() || narrow { (Side::Top, Align::End) } else { (Side::Left, Align::Center) };
        segal_cpui::tooltip(ui, theme, &anchor, &hint).focus_trigger(&button).side(side).align(align).children(|ui| {
            enter_keys(ui, theme, cx.enter_sends);
            if !self.destinations.is_empty() {
                ui.text(&self.destinations).w(240.0 * scale).text_size(theme.typography.description);
            }
        });
        self.controls.push(anchor.rect());
        self.has_keyboard |= button.focused();
        button.clicked()
    }

    fn stop_button(&mut self, ui: &mut Ui<'_>, cx: &QuickChatContext<'_>) -> bool {
        let theme = cx.theme;
        let name = astarot_i18n::keys::io_flow::STOP_ALL.to_string();
        let right = (TOOL_SIDE * cx.scale()).round() + 2.0 * theme.spacing.small;
        let place = ui.row().absolute().top(self.close_top).right(right);
        let (button, anchor) = place.children(|ui| {
            tool(ui, theme, cx.scale(), TOOL_SIDE, theme.palette.state_warning, |ui, side| {
                ui.button("").w(side).small().ghost().icon(IconName::Stop).aria_label(&name)
                    .disabled(cx.state == QuickChatState::NotReady).response()
            })
        });
        segal_cpui::tooltip(ui, theme, &button, &name);
        self.controls.push(anchor.rect());
        self.has_keyboard |= button.focused();
        button.clicked()
    }

    /// The close button, at the end of the first line. Returns whether it was pressed.
    fn close_button(&mut self, ui: &mut Ui<'_>, cx: &QuickChatContext<'_>) -> bool {
        let theme = cx.theme;
        let name = own_text::CLOSE.to_string();
        let place = ui.row().absolute().top(self.close_top).right(theme.spacing.small);
        let (button, anchor) = place.children(|ui| {
            tool(ui, theme, cx.scale(), TOOL_SIDE, theme.palette.description_text, |ui, side| {
                ui.button("").w(side).small().ghost().icon(IconName::Close).aria_label(&name).response()
            })
        });
        segal_cpui::tooltip(ui, theme, &anchor, &name).focus_trigger(&button).side(Side::Top).align(Align::End).children(|ui| {
            key_caps(ui, theme, &[(&["Esc"], &name)]);
        });
        self.controls.push(anchor.rect());
        self.has_keyboard |= button.focused();
        button.clicked()
    }

    /// The window outside its controls: dragging it moves the window, as a title bar would.
    fn ground(&self, ui: &mut Ui<'_>, window: &Response) {
        let Some((x, y)) = ui.input().pointer else { return };
        let on = |r: &Rect| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y);
        if !window.hovered() || self.controls.iter().any(on) {
            return;
        }
        let begins = ui.input().pressed;
        if begins {
            // The press keeps moving the window until it is let go.
            ui.drag_window();
        }
        ui.set_cursor(if begins { CursorIcon::Grabbing } else { CursorIcon::Grab });
    }
}

/// The send button's glyph, a plane that turns into a check mark as `gone` goes from 0 to 1.
struct Glyph {
    side: f32,
    icon: f32,
    plane: Color,
    check: Color,
    gone: f32,
    /// The plane is on its way out, not coming back.
    leaving: bool,
}

impl Glyph {
    fn paint(&self, p: &mut cpui::Painter<'_>) {
        let at = |shift: f32| {
            let corner = (self.side - self.icon) / 2.0;
            Rect::new(corner + shift, corner - shift, self.icon, self.icon)
        };
        // The plane has left by half of the way, and the check mark comes in over the rest.
        let plane = (1.0 - 2.0 * self.gone).max(0.0);
        let check = (2.0 * self.gone - 1.0).max(0.0);
        if plane > 0.0 {
            let shift = if self.leaving { self.gone * self.icon } else { 0.0 };
            p.icon(IconName::Send, at(shift), self.plane.alpha(plane));
        }
        if check > 0.0 {
            p.icon(IconName::Check, at(0.0), self.check.alpha(check));
        }
    }
}

/// An icon button of the window: no edge and no fill until the pointer or the keyboard is on it.
/// Returns the button and the square it stands in, which has the pointer also over a disabled one.
fn tool(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    scale: f32,
    side: f32,
    glyph: Color,
    button: impl FnOnce(&mut Ui<'_>, f32) -> Response,
) -> (Response, Response) {
    let side = (side * scale).round();
    let mut style = ui.theme();
    style.spacing = 0.0;
    style.control_height_sm = side;
    style.font_size_sm = (TOOL_ICON * scale).round() - 2.0;
    style.foreground = glyph;
    // The glyph's own color tells a button that cannot be pressed.
    style.disabled_opacity = 1.0;
    let fill = theme.palette.surface_elevated;
    let square = ui.row().size(side, side).rounded(theme.radii.control);
    square.focus_within(move |s| s.bg(fill)).children_with_response(|ui| ui.with_theme(style, |ui| button(ui, side)))
}

/// What Enter does, as key caps.
fn enter_keys(ui: &mut Ui<'_>, theme: &SegalTheme, enter_sends: bool) {
    let new_line = own_text::NEW_LINE.to_string();
    let send = text::SEND.to_string();
    if enter_sends {
        key_caps(ui, theme, &[(&["Enter"], &send), (&["Shift", "Enter"], &new_line)]);
    } else {
        key_caps(ui, theme, &[(&["Enter"], &new_line)]);
    }
}

/// Keys, as key caps with what each does.
fn key_caps(ui: &mut Ui<'_>, theme: &SegalTheme, keys: &[(&[&str], &str)]) {
    ui.row().flex_wrap().gap_x(theme.spacing.small + theme.spacing.xsmall).gap_y(theme.spacing.xsmall).items_center().children(|ui| {
        for (keys, does) in keys {
            segal_cpui::view!(ui, theme, {
                <row class="gap-xs items-center">
                    {
                        for key in *keys {
                            ui.kbd(key);
                        }
                        segal_cpui::view!(ui, theme, {
                            <text class="text-description">{does}</text>
                        });
                    }
                </row>
            });
        }
    });
}

/// Words in the tray, after the glyph of what they are about.
fn status(ui: &mut Ui<'_>, theme: &SegalTheme, said: &Said, scale: f32) {
    let p = theme.palette;
    let (icon, color) = match said.tone {
        Tone::Waiting => (IconName::Clock, p.secondary_text),
        Tone::Note => (IconName::Info, p.secondary_text),
        Tone::Warning => (IconName::Warning, p.state_warning),
        Tone::Failed => (IconName::Alert, p.state_failed),
    };
    if matches!(said.tone, Tone::Failed) {
        let full = &said.words;
        ui.row().w_fill().rounded(theme.radii.group).px(theme.spacing.small).py(theme.spacing.xsmall)
            .bg(segal_cpui::tint_over(p.failed_tint, p.canvas)).gap(theme.spacing.xsmall).items_center().children(|ui| {
                ui.icon(icon).size((STATUS_ICON * scale).round()).text_color(color);
                let shown = ui.text(full).w_fill().truncate().text_size(theme.typography.readout)
                    .font_weight(FontWeight::MEDIUM).text_color(color)
                    .aria_role(Role::Status).aria_label(full).response();
                segal_cpui::tooltip(ui, theme, &shown, full);
            });
        return;
    }
    segal_cpui::view!(ui, theme, {
        <row class="w-full py-xs gap-sm items-center">
            {
                ui.icon(icon).size((STATUS_ICON * scale).round()).text_color(color);
                ui.text(&said.words)
                    .w_fill()
                    .text_size(theme.typography.readout)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .aria_role(Role::Status)
                    .aria_label(said.spoken.as_ref().unwrap_or(&said.words));
            }
        </row>
    });
}

/// The line between the text and the tray: how much of the chatbox the text takes.
fn length_line(ui: &mut Ui<'_>, theme: &SegalTheme, draft: &str, scale: f32) {
    let used = (chatbox_length(draft) as f32 / CHATBOX_MAX_LENGTH as f32).min(1.0);
    let used = ui.animate("quick-chat-length", used);
    let p = theme.palette;
    let color = if is_too_long(draft) { p.state_warning } else { p.primary };
    ui.canvas(Sizing::FILL, (LINE_HEIGHT * scale).round()).paint(|painter| {
        let (width, height) = painter.size();
        painter.rect(Rect::new(0.0, 0.0, width, height), p.track);
        painter.rect(Rect::new(0.0, 0.0, width * used, height), color);
    });
}

/// The bytes of `text` past what the chatbox shows. None while it shows all of it. A character
/// that the limit falls inside of is past it.
fn past_the_chatbox(text: &str) -> Option<std::ops::Range<usize>> {
    let mut length = 0;
    for (at, c) in text.char_indices() {
        length += c.len_utf16();
        if length > CHATBOX_MAX_LENGTH {
            return Some(at..text.len());
        }
    }
    None
}

/// The lines of the field's text, as CPUI sets them.
#[derive(Debug, Clone, Copy)]
struct Lines {
    line: f32,
    advance: f32,
}

impl Lines {
    fn of(ui: &Ui<'_>, size: f32) -> Self {
        let metrics = ui.font_system().metrics(Font::ui(size));
        let line = (metrics.ascent + metrics.descent).ceil();
        Self { line, advance: (size * 1.5).max(line).round() }
    }

    fn height(self, count: u32) -> f32 {
        self.line + self.advance * count.saturating_sub(1) as f32
    }

    /// How many whole lines fit in `height`, and at least one.
    fn in_height(self, height: f32) -> u32 {
        (((height - self.line) / self.advance).floor().max(0.0) as u32).saturating_add(1)
    }
}

/// How high the window is: as high as it was before it grew, and higher while its content needs
/// it. A height the user gives it is from then on the height it goes back to.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Room {
    /// The height the window has when its content needs no more. Zero until the first frame.
    base: f32,
    /// The height asked for last.
    asked: f32,
    /// What the content needed when it was last looked at.
    needed: f32,
    /// The window's size in the last frame.
    seen: (f32, f32),
    rest: Rest,
}

/// Why no height is asked for now, and until when at the latest.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Rest {
    #[default]
    None,
    /// The height asked for last is on its way.
    Asked(Instant),
    /// The user draws the window wider or narrower. The text may wrap to another height.
    Drawn(Instant),
    /// The user draws the window higher or lower. That height stays, also where the text would
    /// like more.
    DrawnHigh(Instant),
}

/// How long the window takes at most to get a height it was asked for, and how long its edges
/// stay where they are before it grows again.
const ROOM_SETTLES: Duration = Duration::from_millis(300);

impl Room {
    fn base(&self, window: (f32, f32)) -> f32 {
        if self.base > 0.0 { self.base } else { window.1 }
    }

    fn grow(&mut self, ui: &mut Ui<'_>, needed: f32) {
        let window = ui.window_size();
        let now = ui.input().time.unwrap_or_else(Instant::now);
        if let Some(height) = self.step(window, needed, now) {
            ui.set_window_size(window.0, height);
        }
        if let Rest::Asked(until) | Rest::Drawn(until) | Rest::DrawnHigh(until) = self.rest {
            ui.request_repaint_after(until.saturating_duration_since(now));
        }
    }

    /// One frame: the height to ask the system for, if it is to change.
    fn step(&mut self, window: (f32, f32), needed: f32, now: Instant) -> Option<f32> {
        if self.base == 0.0 {
            *self = Self { base: window.1, asked: window.1, seen: window, ..Self::default() };
        }
        if window != self.seen {
            let has_it = (window.1 - self.asked).abs() < 1.0;
            let wider = window.0 != self.seen.0;
            self.seen = window;
            let until = now + ROOM_SETTLES;
            self.rest = match self.rest {
                Rest::Asked(until) if !has_it && now < until => Rest::Asked(until),
                Rest::DrawnHigh(_) if has_it => Rest::DrawnHigh(until),
                _ if has_it && wider => Rest::Drawn(until),
                _ if has_it => Rest::None,
                _ => {
                    self.base = window.1;
                    self.asked = window.1;
                    Rest::DrawnHigh(until)
                }
            };
        }
        match self.rest {
            Rest::Asked(until) | Rest::Drawn(until) if now < until => return None,
            Rest::DrawnHigh(until) => {
                self.needed = needed;
                if now >= until {
                    self.rest = Rest::None;
                }
                return None;
            }
            _ => self.rest = Rest::None,
        }
        if (needed - self.needed).abs() < 0.5 {
            return None;
        }
        self.needed = needed;
        let height = needed.max(self.base).ceil();
        if (height - self.asked).abs() < 1.0 {
            return None;
        }
        self.asked = height;
        self.rest = Rest::Asked(now + ROOM_SETTLES);
        Some(height)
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
    let (Some(&first), Some(&last)) = (places.first(), places.last()) else {
        return None;
    };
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
    // CT-24 (docs/spec/contracts.md): these tests keep how the window of Quick Chat behaves.
    use super::*;

    #[test]
    fn only_what_the_chatbox_does_not_show_is_tinted() {
        let full = "あ".repeat(CHATBOX_MAX_LENGTH);
        assert_eq!(past_the_chatbox(&full), None);
        let over = format!("{full}い。");
        assert_eq!(past_the_chatbox(&over).map(|past| &over[past]), Some("い。"));
        // An emoji is two units: one that begins at the last of them is not shown whole.
        let split = format!("{}😀b", "a".repeat(CHATBOX_MAX_LENGTH - 1));
        assert_eq!(past_the_chatbox(&split).map(|past| &split[past]), Some("😀b"));
    }

    #[test]
    fn a_larger_text_gets_a_larger_window_and_a_smaller_one_does_not_shrink_it() {
        assert_eq!(size_at(SIZE, 100), SIZE);
        assert_eq!(size_at(SIZE, 150), (720.0, 186.0));
        assert_eq!(size_at(SIZE, 80), SIZE);
    }

    /// A window that gives the height it is asked for in the next frame.
    struct Drawn {
        room: Room,
        window: (f32, f32),
        now: Instant,
    }

    impl Drawn {
        fn new() -> Self {
            Self { room: Room::default(), window: (480.0, 124.0), now: Instant::now() }
        }

        /// Frames with this content until nothing changes any more. Returns the window's height.
        fn settle(&mut self, needed: f32) -> f32 {
            for _ in 0..60 {
                self.now += Duration::from_millis(16);
                if let Some(height) = self.room.step(self.window, needed, self.now) {
                    self.window.1 = height;
                }
            }
            self.window.1
        }
    }

    #[test]
    fn the_window_grows_with_its_content_and_goes_back() {
        let mut drawn = Drawn::new();
        assert_eq!(drawn.settle(100.0), 124.0, "less than it has: it stays");
        assert_eq!(drawn.settle(170.4), 171.0);
        assert_eq!(drawn.settle(243.0), 243.0);
        assert_eq!(drawn.settle(100.0), 124.0);
    }

    #[test]
    fn a_height_the_user_draws_stays() {
        let mut drawn = Drawn::new();
        assert_eq!(drawn.settle(243.0), 243.0);
        // Drawn lower in steps, narrower at the same time: the text wraps to more lines.
        for (step, height) in [220.0, 190.0, 160.0].into_iter().enumerate() {
            drawn.window = (460.0 - 20.0 * step as f32, height);
            assert_eq!(drawn.room.step(drawn.window, 243.0 + 24.0 * step as f32, drawn.now), None);
            drawn.now += Duration::from_millis(16);
        }
        assert_eq!(drawn.settle(300.0), 160.0, "it does not spring back");
        assert_eq!(drawn.settle(100.0), 160.0, "the height it goes back to");
        assert_eq!(drawn.settle(200.0), 200.0, "it still grows with what is typed next");
        assert_eq!(drawn.settle(100.0), 160.0);
    }

    #[test]
    fn a_narrower_window_waits_for_the_users_hand_before_it_grows() {
        let mut drawn = Drawn::new();
        drawn.settle(100.0);
        for width in [440.0, 400.0, 360.0] {
            drawn.now += Duration::from_millis(100);
            drawn.window.0 = width;
            assert_eq!(drawn.room.step(drawn.window, 150.0, drawn.now), None, "{width}");
        }
        assert_eq!(drawn.settle(150.0), 150.0);
        assert_eq!(drawn.settle(100.0), 124.0, "the width changes no height to go back to");
    }

    #[test]
    fn a_system_that_keeps_the_window_low_is_not_asked_again_and_again() {
        let mut room = Room::default();
        let window = (480.0, 124.0);
        let start = Instant::now();
        let asked = (0..200).filter_map(|frame| room.step(window, 243.0, start + Duration::from_millis(16 * frame))).count();
        assert_eq!(asked, 1);
    }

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
