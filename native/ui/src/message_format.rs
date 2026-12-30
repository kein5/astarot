//! The editor of a message format: what is put around a message and its translations, and in
//! which order they go, before they are sent to VRChat's chatbox.
//!
//! The rules are the shipping app's (`MessageFormat.tsx`):
//!
//! - A preview shows what a message looks like with the texts as they are typed, before they
//!   are saved. The words of the preview are examples; nothing is sent.
//! - The texts are saved when the keyboard leaves the editor or on Enter, all of them at once.
//!   Escape puts the saved texts back. The order and the reset are saved at once.
//! - A line break is typed and shown as `\n`.
//! - A refusal is said under the editor, and the editor then shows the saved format again.
//!
//! The format is one value of the settings (`SEND_MESSAGE_FORMAT_PARTS`,
//! `RECEIVED_MESSAGE_FORMAT_PARTS`), written whole.

use astarot_core::config::{Config, MessageAffixes, MessageFormat, Setting, SettingValue, TranslationAffixes, keys};
use astarot_core::controller::messages::format_message;
use astarot_i18n::keys::common as common_text;
use astarot_i18n::keys::config_page::others::{self as text, message_format_common as format_text};
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::{Key, tr};
use cpui::{FontWeight, IconName, Rect, Sizing, Style, Ui};
use segal_cpui::{SegalTheme, fold, group};

use astarot_core::dispatch::{CoreCommand, MessageFormatKind};
use astarot_core::protocol::input::{FromRequest, MessageFormatInput};
use crate::core_link::CoreLink;
use crate::setting_rows::{Writes, land, said_under};
use crate::settings_frame::PageUi;

/// The words of the preview: the same in every language, as they stand for what is said.
/// i18n-exempt-start: example words and line-break symbol of the preview
const EXAMPLE_ENGLISH: &str = "Hello";
const EXAMPLE_JAPANESE: &str = "こんにちは";
const EXAMPLE_KOREAN: &str = "안녕하세요";
const EXAMPLE_FRENCH: &str = "Bonjour";
const LINE_BREAK_MARK: &str = "↵";
/// i18n-exempt-end
/// A line break as it is typed and shown.
const BREAK_SHOWN: &str = "\\n";

/// Role of one contiguous slice of a formatted preview message so the chatbox preview can style
/// original text, translations, and user-configured affixes/separators distinctly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    Original,
    Translation,
    Affix,
}

/// One typed piece of a formatted preview message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatSpan {
    pub kind: SpanKind,
    pub text: String,
}

/// Breaks a formatted message into typed spans matching [`format_message`] byte-for-byte.
pub fn format_spans(parts: &MessageFormat, translations: &[String], message: &str) -> Vec<FormatSpan> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<FormatSpan>, kind: SpanKind, text: &str| {
        if !text.is_empty() {
            out.push(FormatSpan { kind, text: text.to_owned() });
        }
    };
    let push_original = |out: &mut Vec<FormatSpan>| {
        push(out, SpanKind::Affix, &parts.message.prefix);
        push(out, SpanKind::Original, message);
        push(out, SpanKind::Affix, &parts.message.suffix);
    };
    let push_translations = |out: &mut Vec<FormatSpan>| {
        push(out, SpanKind::Affix, &parts.translation.prefix);
        for (i, translated) in translations.iter().enumerate() {
            if i > 0 {
                push(out, SpanKind::Affix, &parts.translation.separator);
            }
            push(out, SpanKind::Translation, translated);
        }
        push(out, SpanKind::Affix, &parts.translation.suffix);
    };

    if !translations.is_empty() && !message.is_empty() {
        if parts.translation_first {
            push_translations(&mut out);
            push(&mut out, SpanKind::Affix, &parts.separator);
            push_original(&mut out);
        } else {
            push_original(&mut out);
            push(&mut out, SpanKind::Affix, &parts.separator);
            push_translations(&mut out);
        }
    } else if !translations.is_empty() {
        push_translations(&mut out);
    } else {
        push_original(&mut out);
    }
    out
}

/// Splits `spans` on `\n` into display lines. Each line records its typed segments and whether a
/// configured affix/separator broke the line at the end so the preview can show a quiet `↵` mark.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewLine {
    spans: Vec<FormatSpan>,
    ended_by_break: bool,
}

fn preview_lines(spans: &[FormatSpan]) -> Vec<PreviewLine> {
    let mut lines: Vec<PreviewLine> = vec![PreviewLine { spans: Vec::new(), ended_by_break: false }];
    for span in spans {
        let mut parts = span.text.split('\n').peekable();
        while let Some(chunk) = parts.next() {
            if !chunk.is_empty() {
                let line = lines.last_mut().expect("at least one line");
                line.spans.push(FormatSpan { kind: span.kind, text: chunk.to_owned() });
            }
            if parts.peek().is_some() {
                if span.kind == SpanKind::Affix {
                    lines.last_mut().expect("at least one line").ended_by_break = true;
                }
                lines.push(PreviewLine { spans: Vec::new(), ended_by_break: false });
            }
        }
    }
    lines
}

/// Which of the two formats an editor sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatKind {
    /// What is sent of the user's own messages.
    Send,
    /// What is sent of the messages heard from others, when they are forwarded.
    Received,
}

impl FormatKind {
    fn setting(self) -> Setting<MessageFormat> {
        match self {
            FormatKind::Send => keys::SEND_MESSAGE_FORMAT_PARTS,
            FormatKind::Received => keys::RECEIVED_MESSAGE_FORMAT_PARTS,
        }
    }

    /// The format's name in its endpoint (`/set/data/<name>`).
    pub const fn name(self) -> &'static str {
        match self {
            FormatKind::Send => "send_message_format_parts",
            FormatKind::Received => "received_message_format_parts",
        }
    }

    /// The editor's id among the settings the search finds.
    pub const fn id(self) -> &'static str {
        match self {
            FormatKind::Send => "vrchat.send_message_format",
            FormatKind::Received => "vrchat.received_message_format",
        }
    }

    fn label(self) -> Key {
        match self {
            FormatKind::Send => text::send_message_format::LABEL,
            FormatKind::Received => text::received_message_format::LABEL,
        }
    }

    fn description(self) -> Key {
        match self {
            FormatKind::Send => text::send_message_format::DESC,
            FormatKind::Received => text::received_message_format::DESC,
        }
    }
}

/// The format a new profile has: the original, then its translations, each on a line of its own.
pub fn default_format() -> MessageFormat {
    MessageFormat {
        message: MessageAffixes { prefix: String::new(), suffix: String::new() },
        separator: "\n".to_owned(),
        translation: TranslationAffixes { prefix: String::new(), separator: "\n".to_owned(), suffix: String::new() },
        translation_first: false,
    }
}

/// A text of a format as its field shows it: a line break as `\n`.
pub fn shown(text: &str) -> String {
    text.replace('\n', BREAK_SHOWN)
}

/// What a field holds, as a text of a format: `\n` typed is a line break.
pub fn typed(field: &str) -> String {
    field.replace(BREAK_SHOWN, "\n")
}

/// One example of the preview: its name, the message as it would be sent, and its typed spans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    pub name: Key,
    pub message: String,
    pub spans: Vec<FormatSpan>,
    /// Whether it is one of the examples kept behind "More examples".
    pub more: bool,
}

/// The examples of a format, in the shipping app's order. The original is in the language
/// shown; the translations are the other example words.
pub fn examples(kind: FormatKind, format: &MessageFormat, language: &str) -> Vec<Example> {
    let (original, others) = if language == "ja" {
        (EXAMPLE_JAPANESE, [EXAMPLE_ENGLISH, EXAMPLE_KOREAN, EXAMPLE_FRENCH])
    } else {
        (EXAMPLE_ENGLISH, [EXAMPLE_JAPANESE, EXAMPLE_KOREAN, EXAMPLE_FRENCH])
    };
    let all: Vec<String> = others.iter().map(|word| (*word).to_owned()).collect();
    let one = &all[..1];
    let example = |name: Key, translations: &[String], message: &str, more: bool| Example {
        name,
        message: format_message(format, translations, message),
        spans: format_spans(format, translations, message),
        more,
    };
    use format_text::example_view as names;
    match kind {
        FormatKind::Send => vec![
            example(names::ORIGINAL_TRANSLATED, one, original, false),
            example(names::ORIGINAL_TRANSLATED_MULTI, &all, original, false),
            example(names::TRANSLATED_ONLY_MULTI, &all, "", true),
            example(names::TRANSLATED_ONLY, one, "", true),
            example(names::ORIGINAL_ONLY, &[], original, true),
        ],
        FormatKind::Received => vec![
            example(names::ORIGINAL_TRANSLATED, one, original, false),
            example(names::ORIGINAL_ONLY, &[], original, false),
            example(names::TRANSLATED_ONLY, one, "", false),
        ],
    }
}

/// The texts of a format as the fields hold them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Fields {
    before_original: String,
    after_original: String,
    between: String,
    before_translation: String,
    after_translation: String,
    between_translations: String,
    translation_first: bool,
}

impl Fields {
    fn of(format: &MessageFormat) -> Self {
        Self {
            before_original: shown(&format.message.prefix),
            after_original: shown(&format.message.suffix),
            between: shown(&format.separator),
            before_translation: shown(&format.translation.prefix),
            after_translation: shown(&format.translation.suffix),
            between_translations: shown(&format.translation.separator),
            translation_first: format.translation_first,
        }
    }

    /// The format the fields hold, over the saved one: a field that still shows the saved text
    /// keeps that text as it is, and only a field that was edited is read as typed. A saved
    /// text that holds a backslash and an `n` is shown like a line break, and is not turned
    /// into one by a change of another field.
    fn format(&self, saved: &MessageFormat) -> MessageFormat {
        let part = |field: &str, kept: &str| if field == shown(kept) { kept.to_owned() } else { typed(field) };
        MessageFormat {
            message: MessageAffixes {
                prefix: part(&self.before_original, &saved.message.prefix),
                suffix: part(&self.after_original, &saved.message.suffix),
            },
            separator: part(&self.between, &saved.separator),
            translation: TranslationAffixes {
                prefix: part(&self.before_translation, &saved.translation.prefix),
                separator: part(&self.between_translations, &saved.translation.separator),
                suffix: part(&self.after_translation, &saved.translation.suffix),
            },
            translation_first: self.translation_first,
        }
    }
}

/// The editor of one format.
#[derive(Debug)]
pub struct FormatEditor {
    kind: FormatKind,
    /// What the fields hold.
    fields: Fields,
    /// The saved format the fields were last taken from.
    taken: Option<MessageFormat>,
    /// Whether a field had the keyboard in the last frame.
    focused: bool,
    /// Whether "More examples" is open, for this run of the app.
    more_open: bool,
    legend_open: bool,
}

impl FormatEditor {
    pub fn new(kind: FormatKind) -> Self {
        Self { kind, fields: Fields::default(), taken: None, focused: false, more_open: false, legend_open: false }
    }

    /// The format the fields hold now, saved or not, over the saved one.
    pub fn edited(&self, saved: &MessageFormat) -> MessageFormat {
        self.fields.format(saved)
    }

    /// The page is no longer shown: what was typed and not yet saved is saved now, as when the
    /// keyboard leaves the editor. The editor is not drawn any more, so it cannot notice by
    /// itself that the keyboard left.
    pub fn leave(&mut self, config: &Config, link: Option<&CoreLink>, writes: &mut Writes) {
        if std::mem::take(&mut self.focused) {
            let saved = config.read(self.kind.setting());
            self.save(link, writes, &saved);
        }
    }

    /// Takes the saved format into the fields when it changed since they were last taken, unless
    /// the user is typing: what is typed is not replaced under the keyboard.
    fn sync(&mut self, saved: &MessageFormat) {
        if self.taken.as_ref() != Some(saved) && !self.focused {
            self.fields = Fields::of(saved);
            self.taken = Some(saved.clone());
        }
    }

    /// Asks the core to save what the fields hold, when it differs from what is saved.
    fn save(&mut self, link: Option<&CoreLink>, writes: &mut Writes, saved: &MessageFormat) {
        let edited = self.edited(saved);
        self.send(link, writes, saved, &edited);
    }

    /// Asks the core to save `format`, when it differs from what is saved.
    fn send(&mut self, link: Option<&CoreLink>, writes: &mut Writes, saved: &MessageFormat, edited: &MessageFormat) {
        if edited == saved {
            return;
        }
        let kind = match self.kind {
            FormatKind::Send => MessageFormatKind::Send,
            FormatKind::Received => MessageFormatKind::Received,
        };
        let format = Option::<MessageFormatInput>::from_request(&edited.to_stored());
        if let Some(link) = link
            && writes.send_command(link, self.kind.id(), CoreCommand::SetMessageFormatParts { kind, format })
        {
            // The answer's value is taken when it is saved; a refusal puts the saved one back.
            self.taken = None;
        }
    }

    /// Draws the editor block: header with order/reset actions, graphical VRChat chatbox preview,
    /// and structured affix fields in the active assembly order.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, writes: &mut Writes) {
        let saved = config.read(self.kind.setting());
        let pending = writes.is_pending(self.kind.id());
        // While a change waits, the fields keep what was sent; once answered they take what is
        // saved, which after a refusal is the format as it was.
        if !pending {
            self.sync(&saved);
        }
        let disabled = !link.is_some_and(CoreLink::is_ready) || pending;
        let label = self.kind.label().to_string();
        let description = self.kind.description().to_string();
        let small = theme.typography.description;
        let quiet = theme.palette.secondary_text;
        let language = astarot_i18n::language();
        let (mut swap, mut reset, mut submit, mut revert) = (false, false, false, false);
        let mut any_focused = false;
        let kind = self.kind;
        let id = kind.id();
        let preview = examples(kind, &self.edited(&saved), language);
        let mut more_open = self.more_open;
        let fields = &mut self.fields;
        let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
        let available = ui.available_width();
        let two_col = available >= 520.0 * scale;

        if kind == FormatKind::Received {
            segal_cpui::view!(ui, theme, {
                <separator />
            });
        }

        ui.column()
            .w_fill()
            .py(theme.spacing.small)
            .gap(theme.spacing.medium)
            .children(|ui| {
                // Header row: format name + info tooltip on the left, order toggle & reset on the right.
                ui.row()
                    .w_fill()
                    .flex_wrap()
                    .gap(theme.spacing.small)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        let icon_size = (theme.typography.description + 2.0).max(12.0);
                        let (_, header_resp) = ui
                            .row()
                            .gap(theme.spacing.xsmall + 2.0)
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text(&label)
                                    .text_size(theme.typography.body)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.palette.text);
                                ui.canvas(icon_size, icon_size).paint(|p| {
                                    p.icon(
                                        IconName::Info,
                                        Rect::new(0.0, 0.0, icon_size, icon_size),
                                        theme.palette.description_text,
                                    );
                                });
                            });
                        ui.tooltip(&header_resp, &description);

                        segal_cpui::view!(ui, theme, {
                            <row class="gap-sm items-center">
                                {
                                    // The order, as two words in the order in use; a press exchanges them.
                                    let (original, translated) = (format_text::settings::ORIGINAL.to_string(), format_text::settings::TRANSLATED.to_string());
                                    let (first, second) = if fields.translation_first { (&translated, &original) } else { (&original, &translated) };
                                    let order = [first.as_str(), second.as_str()].join(" → ");
                                    let said = tr!(format_text::settings::SWAP_ORDER, first = first).to_string();
                                    let button = ui.button(&order).small().ghost().disabled(disabled).aria_label(&said).aria_description(&description).response();
                                    land(ui, page, id, &button, disabled);
                                    swap = button.clicked();
                                    any_focused |= button.focused();
                                    let said = [format_text::settings::TITLE.to_string(), common_text::RESET_TO_DEFAULT.to_string()].join(": ");
                                    let button = ui.button(tr!(common_text::RESET_TO_DEFAULT)).small().ghost().disabled(disabled).aria_label(&said).aria_description(&description).response();
                                    if !disabled {
                                        page.tab_stop(&button);
                                    }
                                    reset = button.clicked();
                                    any_focused |= button.focused();
                                }
                            </row>
                        });
                    });

                // Graphical VRChat chatbox preview stage: updates live as the fields are edited.
                ui.column()
                    .w_fill()
                    .p(theme.spacing.medium)
                    .gap(theme.spacing.small)
                    .bg(theme.palette.rail)
                    .rounded(theme.radii.control)
                    .children(|ui| {
                        // Stage header: Preview title on the left, color+word legend on the right.
                        ui.row()
                            .w_fill()
                            .flex_wrap()
                            .gap(theme.spacing.small)
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.text(tr!(format_text::example_view::TITLE))
                                    .text_size(small)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(quiet);
                                let help = format_text::example_view::LEGEND.to_string();
                                let toggle = ui.toggle(&mut self.legend_open, "").small().icon(IconName::Info)
                                    .aria_label(&help).response();
                                ui.tooltip(&toggle, &help);
                                page.tab_stop(&toggle);
                            });

                        if self.legend_open {
                            preview_legend(ui, theme);
                        }
                        let primary: Vec<&Example> = preview.iter().filter(|example| !example.more).collect();
                        if two_col && primary.len() > 1 {
                            ui.row()
                                .w_fill()
                                .gap(theme.spacing.medium)
                                .items_start()
                                .children(|ui| {
                                    for shown in &primary {
                                        segal_cpui::view!(ui, theme, {
                                            <col class="w-full">
                                                {
                                                    chatbox_preview(ui, theme, shown);
                                                }
                                            </col>
                                        });
                                    }
                                });
                        } else {
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-md">
                                    {
                                        for shown in &primary {
                                            chatbox_preview(ui, theme, shown);
                                        }
                                    }
                                </col>
                            });
                        }
                    });

                let more: Vec<&Example> = preview.iter().filter(|example| example.more).collect();
                if !more.is_empty() {
                    let title = tr!(format_text::example_view::MORE, count = more.len()).to_string();
                    fold(ui, theme, &title, &mut more_open, |ui| {
                        ui.column()
                            .w_fill()
                            .p(theme.spacing.small)
                            .gap(theme.spacing.medium)
                            .bg(theme.palette.rail)
                            .rounded(theme.radii.control)
                            .children(|ui| {
                                if two_col {
                                    ui.row()
                                        .w_fill()
                                        .gap(theme.spacing.medium)
                                        .items_start()
                                        .children(|ui| {
                                            for kept in &more {
                                                segal_cpui::view!(ui, theme, {
                                                    <col class="w-full">
                                                        {
                                                            chatbox_preview(ui, theme, kept);
                                                        }
                                                    </col>
                                                });
                                            }
                                        });
                                } else {
                                    for kept in &more {
                                        chatbox_preview(ui, theme, kept);
                                    }
                                }
                            });
                    });
                }

                // Structured affix inputs arranged in the active output order.
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-sm">
                        {
                            ui.text(tr!(format_text::settings::TITLE))
                                .text_size(small)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(quiet);

                            let mut draw_field = |ui: &mut Ui<'_>, name: Key, value: &mut String| {
                                let name = name.to_string();
                                segal_cpui::view!(ui, theme, {
                                    <col class="w-full gap-xs">
                                        {
                                            ui.text(&name).text_size(small).text_color(quiet);
                                            let response = ui
                                                .text_input(value)
                                                .placeholder(tr!(placeholder_text::MESSAGE_FORMAT_NOTHING))
                                                .w_fill()
                                                .disabled(disabled)
                                                .aria_label(&name)
                                                .aria_description(&description)
                                                .response();
                                            if !disabled {
                                                page.tab_stop(&response);
                                            }
                                            any_focused |= response.focused();
                                            // CPUI takes the keyboard out of the field on Escape, in the same frame.
                                            if (response.focused() || response.lost_focus()) && ui.key_pressed(cpui::Key::Escape) {
                                                revert = true;
                                            } else if response.submitted() {
                                                submit = true;
                                            }
                                        }
                                    </col>
                                });
                            };

                            let pair = |ui: &mut Ui<'_>,
                                        draw: &mut dyn FnMut(&mut Ui<'_>, Key, &mut String),
                                        left_key: Key,
                                        left_val: &mut String,
                                        right_key: Key,
                                        right_val: &mut String| {
                                if two_col {
                                    segal_cpui::view!(ui, theme, {
                                        <row class="w-full gap-md items-start">
                                            {
                                                draw(ui, left_key, left_val);
                                                draw(ui, right_key, right_val);
                                            }
                                        </row>
                                    });
                                } else {
                                    draw(ui, left_key, left_val);
                                    draw(ui, right_key, right_val);
                                }
                            };

                            if fields.translation_first {
                                pair(ui, &mut draw_field, format_text::settings::BEFORE_TRANSLATION, &mut fields.before_translation, format_text::settings::AFTER_TRANSLATION, &mut fields.after_translation);
                                draw_field(ui, format_text::settings::BETWEEN, &mut fields.between);
                                pair(ui, &mut draw_field, format_text::settings::BEFORE_ORIGINAL, &mut fields.before_original, format_text::settings::AFTER_ORIGINAL, &mut fields.after_original);
                            } else {
                                pair(ui, &mut draw_field, format_text::settings::BEFORE_ORIGINAL, &mut fields.before_original, format_text::settings::AFTER_ORIGINAL, &mut fields.after_original);
                                draw_field(ui, format_text::settings::BETWEEN, &mut fields.between);
                                pair(ui, &mut draw_field, format_text::settings::BEFORE_TRANSLATION, &mut fields.before_translation, format_text::settings::AFTER_TRANSLATION, &mut fields.after_translation);
                            }

                            if kind == FormatKind::Send {
                                segal_cpui::view!(ui, theme, {
                                    <col class="w-full gap-xs">
                                        {
                                            ui.text(tr!(format_text::settings::FOR_MULTI_TRANSLATION))
                                                .text_size(small)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(quiet);
                                            draw_field(ui, format_text::settings::BETWEEN_TRANSLATIONS, &mut fields.between_translations);
                                        }
                                    </col>
                                });
                            }
                        }
                    </col>
                });

                said_under(ui, theme, None, writes.refusal(id));
            });
        self.more_open = more_open;

        if revert {
            // The saved texts again, and nothing is sent.
            self.fields = Fields::of(&saved);
            ui.request_repaint();
        } else if swap {
            self.fields.translation_first = !self.fields.translation_first;
            self.save(link, writes, &saved);
            ui.request_repaint();
        } else if reset {
            // The default itself is written, whatever the saved texts look like in the fields.
            self.fields = Fields::of(&default_format());
            self.send(link, writes, &saved, &default_format());
            ui.request_repaint();
        } else if submit || (self.focused && !any_focused) {
            // Enter, or the keyboard left the editor: the texts are saved together.
            self.save(link, writes, &saved);
            ui.request_repaint();
        }
        self.focused = any_focused;
    }
}

/// Color+label legend for the graphical VRChat chatbox preview so color never carries meaning alone.
fn preview_legend(ui: &mut Ui<'_>, theme: &SegalTheme) {
    let p = theme.palette;
    let items = [
        (p.text, format_text::settings::ORIGINAL),
        (p.state_active, format_text::settings::TRANSLATED),
        (p.state_warning, format_text::example_view::AFFIXES),
    ];
    ui.row().flex_wrap().gap(theme.spacing.small + 4.0).items_center().children(|ui| {
        for (color, key) in items {
            segal_cpui::view!(ui, theme, {
                <row class="gap-xs items-center">
                    {
                        ui.canvas(8.0, 8.0).paint(|painter| {
                            painter.rounded(Rect::new(0.0, 0.0, 8.0, 8.0), 4.0, color);
                        });
                        ui.text(key.to_string())
                            .text_size(theme.typography.description)
                            .text_color(p.secondary_text);
                    }
                </row>
            });
        }
    });
}

/// Draws one example inside a stylized VRChat chatbox bubble with a subtle pointer tail and avatar
/// indicator underneath, highlighting original text, translation text, and affixes/separators.
fn chatbox_preview(ui: &mut Ui<'_>, theme: &SegalTheme, example: &Example) {
    let p = theme.palette;
    let lines = preview_lines(&example.spans);
    segal_cpui::view!(ui, theme, {
        <col class="w-full items-center gap-xs">
            {
                ui.text(example.name.to_string())
                    .text_size(theme.typography.description)
                    .text_color(p.description_text);

                // VRChat chatbox bubble surface.
                group(
                    ui,
                    Style::column()
                        .w_fill()
                        .px(theme.spacing.medium)
                        .py(theme.spacing.small + 2.0)
                        .gap(2.0)
                        .items_center()
                        .bg(p.canvas)
                        .rounded(theme.radii.dialog),
                    &example.message,
                    |ui| {
                        for line in &lines {
                            segal_cpui::view!(ui, theme, {
                                <row class="items-center gap-[0.0]">
                                    {
                                        if line.spans.is_empty() && !line.ended_by_break {
                                            ui.text(" ").text_size(theme.typography.body).text_color(p.text);
                                        }
                                        for span in &line.spans {
                                            match span.kind {
                                                SpanKind::Original => {
                                                    ui.text(&span.text)
                                                        .text_size(theme.typography.body)
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.text);
                                                }
                                                SpanKind::Translation => {
                                                    ui.text(&span.text)
                                                        .text_size(theme.typography.body)
                                                        .text_color(p.state_active);
                                                }
                                                SpanKind::Affix => {
                                                    ui.text(&span.text)
                                                        .text_size(theme.typography.body)
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.state_warning);
                                                }
                                            }
                                        }
                                        if line.ended_by_break {
                                            ui.row().pl(2.0).items_center().children(|ui| {
                                                ui.text(LINE_BREAK_MARK)
                                                    .text_size(theme.typography.description)
                                                    .text_color(p.state_warning.alpha(0.75));
                                            });
                                        }
                                    }
                                </row>
                            });
                        }
                    },
                );

                // Subtle VRChat bubble tail + quiet avatar head/shoulder marker below the chatbox.
                ui.canvas(Sizing::Fixed(28.0), 18.0).paint(|painter| {
                    // Pointer notch connecting the bubble to the avatar marker.
                    painter.line((10.0, 0.0), (14.0, 5.0), 1.25, p.border);
                    painter.line((18.0, 0.0), (14.0, 5.0), 1.25, p.border);
                    // Quiet avatar silhouette (head + shoulders).
                    painter.rounded(Rect::new(11.0, 7.0, 6.0, 6.0), 3.0, p.border);
                    painter.rounded(Rect::new(7.0, 14.0, 14.0, 4.0), 2.0, p.border);
                });
            }
        </col>
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_break_is_typed_and_shown_as_backslash_n() {
        assert_eq!(shown("a\nb"), "a\\nb");
        assert_eq!(typed("a\\nb"), "a\nb");
        assert_eq!(typed(&shown("「\n」")), "「\n」");
        assert_eq!(shown(""), "");
    }

    #[test]
    fn the_fields_hold_a_format_and_give_it_back() {
        let format = MessageFormat {
            message: MessageAffixes { prefix: "[".into(), suffix: "]".into() },
            separator: "\n".into(),
            translation: TranslationAffixes { prefix: "(".into(), separator: " / ".into(), suffix: ")".into() },
            translation_first: true,
        };
        let fields = Fields::of(&format);
        assert_eq!(fields.between, "\\n", "the line break is shown as it is typed");
        assert_eq!(fields.format(&format), format);
        assert_eq!(Fields::of(&default_format()).format(&default_format()), default_format());
        // Over another saved format, a field that differs from it is read as typed.
        assert_eq!(fields.format(&default_format()), format);
    }

    #[test]
    fn a_saved_backslash_and_n_is_kept_unless_its_own_field_is_edited() {
        // Saved as the two characters, which the field shows like a line break.
        let mut saved = default_format();
        saved.message.prefix = "\\n".into();
        let mut fields = Fields::of(&saved);
        assert_eq!(fields.before_original, "\\n");
        // Another field is changed: the prefix stays the two characters.
        fields.translation_first = true;
        fields.after_original = "]".into();
        let edited = fields.format(&saved);
        assert_eq!(edited.message.prefix, "\\n", "not turned into a line break");
        assert_eq!(edited.message.suffix, "]");
        assert_eq!(edited.separator, "\n", "a saved line break stays one");
        // Its own field edited: what is typed is read, and `\n` typed is a line break.
        fields.before_original = "> \\n".into();
        assert_eq!(fields.format(&saved).message.prefix, "> \n");
    }

    #[test]
    fn the_preview_is_the_format_as_the_core_joins_it() {
        let mut format = default_format();
        format.message = MessageAffixes { prefix: "[".into(), suffix: "]".into() };
        format.translation = TranslationAffixes { prefix: "(".into(), separator: " / ".into(), suffix: ")".into() };
        let send = examples(FormatKind::Send, &format, "en");
        let messages: Vec<&str> = send.iter().map(|example| example.message.as_str()).collect();
        assert_eq!(
            messages,
            ["[Hello]\n(こんにちは)", "[Hello]\n(こんにちは / 안녕하세요 / Bonjour)", "(こんにちは / 안녕하세요 / Bonjour)", "(こんにちは)", "[Hello]"]
        );
        assert_eq!(send.iter().map(|example| example.more).collect::<Vec<_>>(), [false, false, true, true, true]);

        // The translations first, and the original in the language shown.
        format.translation_first = true;
        let received = examples(FormatKind::Received, &format, "ja");
        let messages: Vec<&str> = received.iter().map(|example| example.message.as_str()).collect();
        assert_eq!(messages, ["(Hello)\n[こんにちは]", "[こんにちは]", "(Hello)"]);
        assert!(received.iter().all(|example| !example.more), "the three of a received message are all shown");
        // Typed spans reassemble to the exact same message string as `format_message`.
        for example in send.iter().chain(&received) {
            let joined: String = example.spans.iter().map(|span| span.text.as_str()).collect();
            assert_eq!(joined, example.message);
        }
    }
}
