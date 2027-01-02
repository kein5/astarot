//! The log page: what went in and out, oldest first, in one list that can be narrowed by kind.
//!
//! A row is one entry on one line: when, of what kind, the text beside its translation, what became
//! of it and how long that took. Its height never changes, so that a result that comes later moves
//! nothing. A press opens the whole text and the times below it. The list follows new entries while
//! its end is in view, unless an entry is open or the keyboard is on a row: what the user is at
//! stays put.
use super::log_times::{chart, shared_span, strip};
use super::*;
use crate::io_flow::{Part, Trace, format_ms};
use crate::io_log::{Entry, IoLog, KEEP, Kind, Tone};
use astarot_core::local_time::{self, LocalTime};
use cpui::accesskit::Role;
use cpui::{Color, Font, Painter, Response, Sizing};
use ng::log as words;
use segal_cpui::{IconTools, section_header, sentence_prefix, setting_content_max_width};
use std::time::Duration;

/// Space at each end of a row, and between its columns.
const INSET: f32 = 8.;
const GAP: f32 = 8.;
/// Space between a text and its translation, which stand side by side as two texts.
const BESIDE: f32 = 16.;
/// Space between two buttons over the list.
const TOOL_GAP: f32 = 2.;
/// How many rows Page Up and Page Down go by.
const PAGE: usize = 10;
/// How often a line that waits for its outcome is looked at again.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// The narrowest a row's text may be beside its translation, at 100% scaling, and with the times
/// after both.
const TEXT_BESIDE: f32 = 150.;
const TEXT_BESIDE_TIMES: f32 = 200.;
/// The width of a row's small chart of its times, at 100% scaling.
const STRIP: f32 = 96.;

#[derive(Debug, Default)]
pub(super) struct LogPage {
    pub(super) log: IoLog,
    pub(super) editor: crate::conversation::Editor,
    /// Whether Talk AI is on. Off, its kind is offered only while the log has an answer of it.
    pub(super) talk_ai: bool,
    /// When true, renders the simplified chronological chat-bubble view instead of the detail list.
    pub(super) bubble_view: bool,
    /// The kinds listed. None chosen lists them all.
    kinds: Vec<Kind>,
    /// The entry whose details are open.
    open: Option<u64>,
    /// The one row that Tab reaches. Without one it is the newest.
    current: Option<u64>,
    /// A row to give the keyboard once it is drawn.
    focus: Option<u64>,
    /// The row that had the keyboard in the last frame.
    held: Option<(u64, Response)>,
    /// Whether it got there by a key.
    keyboard: bool,
    /// The list of the last frame.
    list: Option<Response>,
    /// How many frames the open entry is still brought into view: its height is known a frame
    /// after it opens.
    reveal: u8,
    at_end: bool,
    to_end: bool,
    /// The newest entry there was while the end was in view, and the newest in the last frame.
    seen: u64,
    newest: u64,
}

/// The columns of a row that have one width in all of them, from the left and from the right.
#[derive(Clone, Copy)]
struct Columns {
    scale: f32,
    height: f32,
    time: f32,
    mark: f32,
    /// Whether the time of day leaves the texts no room. It is then in the open rows only.
    cramped: bool,
    /// How long the messages took, where there is room for it, and what an open row, which has no
    /// text beside it, says of it anyway.
    took: Option<Took>,
    number: Took,
    /// The body and the smaller text.
    text: Font,
    small: Font,
}

/// The column that says how long a message took: a number and, where there is room for it, a small
/// chart on an axis that all the rows share.
#[derive(Clone, Copy)]
struct Took {
    number: f32,
    strip: Option<f32>,
    span: u64,
}

impl Took {
    fn new(ui: &mut Ui<'_>, theme: &SegalTheme, span: u64) -> Self {
        let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
        let small = Font::ui(theme.typography.description).tabular_nums();
        Self { number: ui.font_system().measure(small, &format_ms(Some(10_000))).ceil(), strip: Some((STRIP * scale).round()), span }
    }

    fn number_only(self) -> Self {
        Self { strip: None, ..self }
    }

    fn width(&self) -> f32 {
        BESIDE + self.number + GAP + self.strip.map_or(0., |strip| strip + GAP)
    }
}

impl Columns {
    fn new(ui: &mut Ui<'_>, theme: &SegalTheme, time: &str, took: Took) -> Self {
        let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
        let small = Font::ui(theme.typography.description).tabular_nums();
        // Every result has the same room, so that none moves the text when it comes.
        let widest = [
            words::mark::WARNING,
            words::mark::ERROR,
            words::mark::SENT_AND_SPOKEN,
            words::mark::SPEECH_FAILED,
            words::mark::SPEECH_STOPPED,
            words::mark::HELD,
            words::mark::SENDING_OFF,
            words::mark::NOT_SENT,
            words::mark::CAPTIONS_ONLY,
            words::mark::CUT_SHORT,
            flow_text::state::QUEUED,
        ];
        let height = ui.theme().row_height;
        let fonts = ui.font_system();
        let mark = widest.iter().map(|key| fonts.measure(small, &key.to_string())).fold(0., f32::max);
        let time = fonts.measure(small, time).ceil();
        let mut columns = Self { scale, height, time, mark: mark.ceil(), cramped: false, took: None, number: took, text: Font::ui(theme.typography.body), small };
        // Beside them are the sign, the chevron and the list's scrollbar.
        let room = ui.available_width() - columns.indent() - INSET - 2. * (columns.icon() + GAP) - 12.;
        columns.cramped = room < 5. * columns.text.size;
        let texts = room - columns.results() - BESIDE;
        columns.took = [took, took.number_only()].into_iter().find(|took| texts - took.width() >= 2. * TEXT_BESIDE_TIMES * scale);
        columns.number = took.number_only();
        columns
    }

    /// The room of a result and its sign.
    fn results(&self) -> f32 {
        self.mark + 4. * self.scale + self.icon() + GAP
    }

    fn icon(&self) -> f32 {
        (16. * self.scale).round()
    }

    /// Where the text of a row starts.
    fn indent(&self) -> f32 {
        INSET + self.time + GAP + self.icon() + GAP
    }
}

impl LogPage {
    /// Goes to the newest entry, as the page is opened.
    pub(super) fn opened(&mut self) {
        self.to_end = true;
    }

    /// Escape closes the open details before it leaves the page.
    pub(super) fn close_details(&mut self, ui: &mut Ui<'_>) -> bool {
        self.open.is_some() && ui.input().preedit.is_empty() && ui.take_key(Key::Escape) && {
            let closed = self.open.take();
            if self.held.is_none() {
                (self.current, self.focus) = (closed, closed);
            }
            ui.request_repaint();
            true
        }
    }

    fn lists(&self, entry: &Entry) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&entry.kind)
    }

    /// The kinds there is a button for.
    fn offered(&self) -> impl Iterator<Item = Kind> + use<> {
        let talk = self.talk_ai || self.log.entries().iter().any(|entry| entry.kind == Kind::Talk);
        Kind::ALL.into_iter().filter(move |kind| talk || *kind != Kind::Talk)
    }

    /// Returns its first control.
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, blocked: bool) -> Option<Response> {
        let inset = pane_inset(theme);
        // A kind without a button could not be left again.
        let offered: Vec<_> = self.offered().collect();
        self.kinds.retain(|kind| offered.contains(kind));
        let now = Instant::now();
        if self.log.waits(now) {
            ui.request_repaint_after(LOOK_AGAIN);
        }
        let mut first = None;
        ui.column().fill().p(inset).bg(theme.palette.canvas).rounded(theme.radii.group).items_center().children(|ui| {
            // The times stand beside what the other pages have in this width.
            let widest = setting_content_max_width(theme) + Took::new(ui, theme, 0).width();
            ui.column().fill().max_w(widest).gap(theme.spacing.small).children(|ui| {
                first = Some(self.header(ui, theme, blocked));
                let shown: Vec<usize> =
                    self.log.entries().iter().enumerate().filter(|(_, entry)| self.lists(entry)).map(|(i, _)| i).collect();
                if shown.is_empty() {
                    self.empty(ui, theme, blocked);
                } else if self.bubble_view {
                    ui.stack().fill().children(|ui| self.bubble_list(ui, theme, &shown, now, blocked));
                } else {
                    ui.stack().fill().children(|ui| self.list(ui, theme, &shown, now, blocked));
                }
            });
        });
        first
    }

    /// Returns the button that lists every kind.
    fn header(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, blocked: bool) -> Response {
        let mut controls = ui.theme();
        controls.control_height_sm = controls.control_height_sm.min(48.);
        let count_of_kinds = (self.offered().count() + 1) as f32;
        let gaps = (count_of_kinds - 1.) * TOOL_GAP;
        let buttons = (count_of_kinds + 1.) * controls.control_height_sm + gaps + GAP;
        let count = self.log.entries().iter().filter(|entry| self.lists(entry)).count();
        let count = tr!(words::COUNT, count = count).to_string();
        let mut kept = tr!(words::KEPT, count = KEEP).to_string();
        if self.talk_ai {
            kept = format!("{kept}\n{}", words::KEPT_TALK_AI);
        }
        let title = |ui: &mut Ui<'_>| {
            section_header(ui, theme, &words::TITLE.to_string(), Some(&kept));
        };
        let count = |ui: &mut Ui<'_>| {
            ui.text(&count).tabular_nums(true).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
        };
        // The icons are as large as the rows' own, as far as a button has room.
        let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
        let icon = (16. * scale).max(16.);
        let switch_font = Font::ui(ui.theme().font_size_sm);
        let switch_w = ui.font_system().measure(switch_font, &words::VIEW_DETAIL.to_string()).ceil()
            + ui.font_system().measure(switch_font, &words::VIEW_BUBBLE.to_string()).ceil()
            + 64. * scale;
        let width = ui.available_width();
        let wide = width >= buttons + switch_w + GAP + 14. * theme.typography.body;
        if !wide {
            // Smaller buttons on one row leave more of a small window to the entries.
            let side = ((width - gaps) / count_of_kinds).floor();
            controls.control_height_sm = controls.control_height_sm.min(side.max(32.));
        }
        controls.font_size_sm = icon.min((0.6 * controls.control_height_sm).round());
        // One hint is open at a time, in the text size of the other hints.
        let mut tools = IconTools::default();
        let all = ui.row().w_fill().pl(INSET).gap(GAP).items_center().children(|ui| {
            ui.row().w_fill().children(title);
            count(ui);
            if wide {
                self.view_switch(ui, theme, blocked);
            }
            ui.with_theme(controls, |ui| {
                let all = wide.then(|| self.kind_tools(ui, theme, &mut tools, blocked));
                self.latest_tool(ui, theme, &mut tools, blocked);
                all
            })
        });
        let all = all.unwrap_or_else(|| {
            ui.flow().w_fill().gap(GAP).items_center().children(|ui| {
                let first = ui.with_theme(controls, |ui| self.kind_tools(ui, theme, &mut tools, blocked));
                self.view_switch(ui, theme, blocked);
                first
            })
        });
        tools.finish(ui);
        all
    }

    fn view_switch(&mut self, ui: &mut Ui<'_>, _theme: &SegalTheme, blocked: bool) {
        let mut mode = self.bubble_view;
        let label = words::VIEW_MODE.to_string();
        let detail = words::VIEW_DETAIL.to_string();
        let bubble = words::VIEW_BUBBLE.to_string();
        let changed = ui.segmented(&mut mode).small().aria_label(&label).children(|each| {
            each.item(false, &detail);
            each.item(true, &bubble);
        });
        if changed && !blocked && mode != self.bubble_view {
            self.bubble_view = mode;
            self.open = None;
            self.to_end = true;
            ui.request_repaint();
        }
    }

    /// The kinds to list. Returns the button of all of them.
    fn kind_tools(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, tools: &mut IconTools, blocked: bool) -> Response {
        ui.flow().gap(TOOL_GAP).items_center().children(|ui| {
            let mut all = self.kinds.is_empty();
            let first = tools.toggle(ui, theme, IconName::List, &words::ALL.to_string(), &mut all);
            let mut chosen = first.changed().then(Vec::new);
            for kind in self.offered() {
                let mut on = self.kinds.contains(&kind);
                if tools.drawn_toggle(ui, theme, |p, at, color| kind.icon().paint(p, at, color), &kind.name().to_string(), &mut on).changed() {
                    let mut kinds = self.kinds.clone();
                    if on { kinds.push(kind) } else { kinds.retain(|other| *other != kind) }
                    chosen = Some(kinds);
                }
            }
            if let Some(kinds) = chosen.filter(|_| !blocked) {
                self.kinds = kinds;
                self.open = None;
                self.to_end = true;
                ui.request_repaint();
            }
            first
        })
    }

    /// The way back to the newest entry, which says when there are new ones below. It is at the end
    /// of the heading at every width.
    fn latest_tool(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, tools: &mut IconTools, blocked: bool) {
        let there = self.at_end.then(|| words::AT_LATEST.to_string());
        let new = if self.at_end { 0 } else { self.log.entries().iter().filter(|entry| entry.id > self.seen && self.lists(entry)).count() };
        let name = if new > 0 { tr!(words::LATEST_NEW, count = new).to_string() } else { words::LATEST.to_string() };
        let latest = tools.command(ui, IconName::ArrowDown, &name, there.as_deref());
        if new > 0 {
            let button = latest.rect();
            ui.overlay(cpui::Place::At(button.x + button.w - 10., button.y + 4.))
                .w(7.)
                .h(7.)
                .rounded(4.)
                .bg(theme.palette.primary_hover)
                .children(|_| {});
        }
        if latest.clicked() && !blocked && !self.at_end {
            self.open = None;
            self.to_end = true;
            ui.request_repaint();
        }
    }

    fn empty(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, blocked: bool) {
        self.at_end = true;
        self.to_end = false;
        self.seen = self.log.entries().back().map_or(0, |entry| entry.id);
        self.newest = self.seen;
        let separator = flow_text::LIST_SEPARATOR.to_string();
        let kinds: Vec<_> = Kind::ALL.into_iter().filter(|kind| self.kinds.contains(kind)).map(|kind| kind.name().to_string()).collect();
        segal_cpui::view!(ui, theme, {
            <scroll class="size-full items-center justify-center gap-sm">
                {
                    if kinds.is_empty() {
                        segal_cpui::view!(ui, theme, {
                            <text class="text-body">{words::EMPTY.to_string()}</text>
                            <text class="text-description text-secondary">{words::EMPTY_HINT.to_string()}</text>
                        });
                    } else {
                        ui.text(tr!(words::EMPTY_KINDS, kinds = kinds.join(&separator)).to_string()).text_size(theme.typography.body);
                        if ui.button(words::CLEAR_FILTER.to_string()).outline().disabled(blocked).clicked() {
                            self.kinds.clear();
                            self.to_end = true;
                            ui.request_repaint();
                        }
                    }
                }
            </scroll>
        });
    }

    fn build_columns(ui: &mut Ui<'_>, theme: &SegalTheme, entries: &std::collections::VecDeque<Entry>, shown: &[usize], today: &LocalTime) -> Columns {
        // The oldest is the first that may be of another day, which takes more room to say.
        let times = local_time::log_time(&entries[shown[0]].at, today);
        let took = Took::new(ui, theme, shared_span(shown.iter().filter_map(|&i| entries[i].trace.as_ref())));
        Columns::new(ui, theme, &times.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>(), took)
    }

    /// Shared scroll-fade, follow-tail, reveal, and row-toggle tail for both detail and bubble lists.
    #[allow(clippy::too_many_arguments)]
    fn finish_list(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        list: cpui::Response,
        last_id: u64,
        reveal_row: Option<usize>,
        pressed: Option<u64>,
        blocked: bool,
        set_focus: bool,
    ) {
        self.at_end = ui.is_scrolled_to_end(&list);
        // A virtual list has no single content rectangle. Use its scroll state at both ends.
        let above = ui.scroll_offset(&list) > 0.5;
        let below = !self.at_end;
        if above || below {
            let background = theme.palette.canvas;
            ui.canvas(cpui::Sizing::FILL, cpui::Sizing::FILL).pointer_events_none().paint(move |p| {
                let (w, h) = p.size();
                for y in 0..16 {
                    let y = y as f32;
                    let tint = background.alpha(0.85 * (1. - y / 16.));
                    if above { p.rect(cpui::Rect::new(0., y, w, 1.), tint); }
                    if below { p.rect(cpui::Rect::new(0., h - y - 1., w, 1.), tint); }
                }
            });
        }
        // Whether the end is in view is known of the last frame's rows.
        let newest = std::mem::replace(&mut self.newest, last_id);
        if self.at_end {
            self.seen = newest;
        }
        if let Some(row) = reveal_row {
            self.reveal -= 1;
            ui.scroll_to_row(&list, row);
            ui.request_repaint();
        }
        if let Some(entry) = pressed.filter(|_| !blocked) {
            self.open = (self.open != Some(entry)).then_some(entry);
            self.reveal = 2;
            if set_focus {
                self.current = Some(entry);
                self.focus = Some(entry);
            }
            ui.request_repaint();
        }
        if std::mem::take(&mut self.to_end) {
            self.current = None;
            ui.scroll_to_end(&list);
        }
        self.list = Some(list);
    }

    fn list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, shown: &[usize], now: Instant, blocked: bool) {
        let entries = self.log.entries();
        let today = local_time::now();
        let last = shown.len() - 1;
        let id = |row: usize| entries[shown[row]].id;
        let row_of = |id: u64| shown.iter().position(|&i| entries[i].id == id);
        // The oldest entries give way, also one that is open.
        self.open = self.open.filter(|&id| row_of(id).is_some());
        let columns = Self::build_columns(ui, theme, entries, shown, &today);
        // The keys are read before the rows, so that the row they move to takes the keyboard while
        // they are still there to say so: only then does CPUI show its focus ring.
        let mut pressed = None;
        if let Some((held, response)) = self.held.take()
            && let Some(row) = row_of(held)
            && ui.input().preedit.is_empty()
        {
            if [Key::Enter, Key::Space].into_iter().any(|key| ui.key_pressed_on(&response, key)) {
                pressed = Some(held);
            }
            let moved = [
                (Key::Up, row.saturating_sub(1)),
                (Key::Down, row + 1),
                (Key::PageUp, row.saturating_sub(PAGE)),
                (Key::PageDown, row + PAGE),
                (Key::Home, 0),
                (Key::End, last),
            ]
            .into_iter()
            .find_map(|(key, to)| ui.key_pressed_on(&response, key).then_some(to.min(last)));
            if let Some(to) = moved {
                self.current = Some(id(to));
                self.focus = self.current;
                if let Some(list) = &self.list {
                    ui.scroll_to_row(list, to);
                }
            }
        }
        let current = self.current.and_then(row_of).unwrap_or(last);
        let stays = self.open.is_some() || self.keyboard;
        let mut held = None;
        let mut drawn: Option<(usize, usize)> = None;
        let page = self.focus.and_then(row_of);
        let (open, focus) = (self.open, self.focus);
        let mut given = false;
        let list = ui.list(shown.len()).estimated_row_height(columns.height).fill();
        let list = if stays { list } else { list.stick_to_end() };
        // As in the app's other lists: there is more than is in view, and the bar covers no row.
        let list = list.scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter();
        let list = list.row_key(id).show(|ui, row| {
            let entry = &entries[shown[row]];
            drawn = Some(drawn.map_or((row, row), |(first, _)| (first, row)));
            let is_open = open == Some(entry.id);
            ui.column().w_fill().when(is_open, |row| row.bg(theme.palette.surface)).rounded(theme.radii.control).children(|ui| {
                let response = show_row(ui, theme, &columns, entry, &today, now, is_open, row == current, &self.editor.names);
                if focus == Some(entry.id) {
                    ui.focus(&response);
                    given = true;
                }
                if response.clicked() {
                    pressed = Some(entry.id);
                }
                if response.focused() {
                    held = Some((entry.id, response));
                }
                if is_open {
                    show_details(ui, theme, &columns, entry, now, &mut self.editor, blocked);
                }
            });
        });
        let focused = held.is_some();
        self.keyboard = held.as_ref().is_some_and(|(_, row)| row.focus_ring() > 0.);
        if let Some((id, _)) = &held {
            self.current = Some(*id);
        }
        let last_id = id(last);
        let reveal_row = self.open.filter(|_| self.reveal > 0).and_then(row_of);
        let end_entry_id = drawn.map(|(_, end)| id(end));
        self.held = held;
        if given || (focus.is_some() && page.is_none()) {
            self.focus = None;
        }
        if let Some(row) = page {
            ui.scroll_to_row(&list, row);
        }
        let has_press = pressed.is_some_and(|_| !blocked);
        self.finish_list(ui, theme, list, last_id, reveal_row, pressed, blocked, true);
        if !has_press
            && let Some((first, end)) = drawn.filter(|_| !focused && self.focus.is_none())
            && !(first..=end).contains(&current)
        {
            // Tab enters the list at a row in view.
            self.current = (!self.at_end).then_some(end_entry_id).flatten();
            ui.request_repaint();
        }
    }

    /// Simplified chronological chat-bubble view (own speech/typed on the right, incoming
    /// speech/OCR/Talk AI on the left with speaker headers, system notices centered).
    fn bubble_list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, shown: &[usize], now: Instant, blocked: bool) {
        let entries = self.log.entries();
        let today = local_time::now();
        let last = shown.len() - 1;
        let id = |row: usize| entries[shown[row]].id;
        let row_of = |id: u64| shown.iter().position(|&i| entries[i].id == id);
        self.open = self.open.filter(|&id| row_of(id).is_some());
        let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
        let columns = Self::build_columns(ui, theme, entries, shown, &today);

        let stays = self.open.is_some();
        let mut pressed = None;
        let open = self.open;
        let available = ui.available_width();
        let max_bubble = ((available - 2. * INSET) * 0.72).clamp(180. * scale, 560. * scale);

        let list = ui.list(shown.len()).estimated_row_height((68. * scale).round()).fill();
        let list = if stays { list } else { list.stick_to_end() };
        let list = list.scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter();
        let list = list.row_key(id).show(|ui, row| {
            let entry = &entries[shown[row]];
            let is_open = open == Some(entry.id);
            let clicked = show_bubble(ui, theme, entry, &today, now, max_bubble, scale, is_open, &self.editor.names);
            if clicked {
                pressed = Some(entry.id);
            }
            if is_open {
                ui.column()
                    .w_fill()
                    .px(INSET)
                    .pb(theme.spacing.small)
                    .children(|ui| {
                        ui.column()
                            .w_fill()
                            .pt(theme.spacing.xsmall)
                            .bg(theme.palette.surface)
                            .rounded(theme.radii.control)
                            .children(|ui| {
                                show_details(ui, theme, &columns, entry, now, &mut self.editor, blocked);
                            });
                    });
            }
        });
        let last_id = id(last);
        let reveal_row = self.open.filter(|_| self.reveal > 0).and_then(row_of);
        self.finish_list(ui, theme, list, last_id, reveal_row, pressed, blocked, false);
    }
}

/// Distinct subtle accent hues for diarized speakers in bubble view, derived from the theme palette.
fn speaker_tint(theme: &SegalTheme, label: &str) -> Color {
    let p = theme.palette;
    let palette = [p.primary, p.success, p.state_warning, p.secondary_text];
    let hash = label.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    palette[hash % palette.len()]
}

#[allow(clippy::too_many_arguments)]
fn show_bubble(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    entry: &Entry,
    today: &LocalTime,
    now: Instant,
    max_bubble: f32,
    scale: f32,
    open: bool,
    names: &crate::conversation::Names,
) -> bool {
    let p = theme.palette;
    let small = theme.typography.description;
    let time = local_time::log_time(&entry.at, today);
    let mark = entry.mark(now);
    let alert_tone = mark.as_ref().map_or(entry.tone, |m| m.tone);
    let has_alert = alert_tone != Tone::Plain;
    let translation = entry.translations.join(" / ");

    if entry.kind == Kind::Notice {
        let bg = match entry.tone {
            Tone::Warning => segal_cpui::tint_over(p.warning_tint, p.surface),
            Tone::Failed => segal_cpui::tint_over(p.failed_tint, p.surface),
            Tone::Plain => p.surface_elevated,
        };
        let (_, resp) = ui.row().w_fill().px(INSET).py(theme.spacing.xsmall).justify_center().children_with_response(|ui| {
            ui.row()
                .max_w(max_bubble)
                .px(theme.spacing.medium)
                .py(theme.spacing.xsmall)
                .gap(theme.spacing.small)
                .items_center()
                .rounded(theme.radii.group)
                .bg(bg)
                .children(|ui| {
                    ui.text(&time).tabular_nums(true).text_size(small).text_color(p.secondary_text);
                    ui.text(&entry.text).text_size(small).text_color(tone_color(&p, entry.tone, p.secondary_text));
                });
        });
        return resp.clicked();
    }

    let own = entry.kind.own();
    let (primary_text, secondary_text) = if own || translation.is_empty() {
        (entry.text.as_str(), (!translation.is_empty()).then_some(translation.as_str()))
    } else {
        (translation.as_str(), Some(entry.text.as_str()))
    };

    let speaker_header = (!own).then(|| {
        if !entry.speakers.is_empty() {
            let who = entry
                .speakers
                .iter()
                .map(|s| names.display_name(&entry.namespace, s))
                .collect::<Vec<_>>()
                .join(" · ");
            (who, Some(speaker_tint(theme, &entry.speakers[0])))
        } else {
            (entry.kind.name().to_string(), None)
        }
    });

    let bubble_bg = if own {
        segal_cpui::tint_over(p.primary.alpha(0.16), p.surface)
    } else if let Some((_, Some(tint))) = &speaker_header {
        segal_cpui::tint_over(tint.alpha(0.08), p.surface)
    } else {
        p.surface
    };
    let bubble_border = if has_alert {
        tone_color(&p, alert_tone, p.border).alpha(0.6)
    } else if own {
        p.primary.alpha(0.32)
    } else if open {
        p.field_border
    } else {
        p.border
    };

    let meta = |ui: &mut Ui<'_>, align_end: bool| {
        let col = ui.column().gap(2.0);
        let col = if align_end { col.items_end() } else { col.items_start() };
        col.children(|ui| {
            if has_alert {
                let color = tone_color(&p, alert_tone, p.secondary_text);
                let icon = if alert_tone == Tone::Failed { IconName::Error } else { IconName::Alert };
                ui.row().gap(3.0).items_center().children(|ui| {
                    ui.icon(icon).size((13. * scale).round()).text_color(color);
                    if let Some(m) = &mark {
                        ui.text(&m.text).text_size(small).text_color(color);
                    }
                });
            }
            ui.text(&time).tabular_nums(true).text_size(small).text_color(p.secondary_text);
        });
    };

    let mut clicked = false;
    let row = ui.row().w_fill().px(INSET).py(theme.spacing.xsmall).gap(theme.spacing.small).items_end();
    let row = if own { row.justify_end() } else { row.justify_start() };
    row.children(|ui| {
        if own {
            meta(ui, true);
        }
        let col = ui.column().max_w(max_bubble).gap(3.0);
        let col = if own { col.items_end() } else { col.items_start() };
        col.children(|ui| {
            if let Some((who, tint)) = &speaker_header {
                let icon_sz = (13. * scale).round();
                let color = tint.unwrap_or(p.secondary_text);
                ui.row().gap(4.0).px(4.0).items_center().children(|ui| {
                    ui.canvas(icon_sz, icon_sz).paint(|painter| {
                        entry.kind.icon().paint(painter, Rect::new(0., 0., icon_sz, icon_sz), color);
                    });
                    ui.text(who).text_size(small).font_weight(cpui::FontWeight::MEDIUM).text_color(color);
                });
            }
            let (_, bubble_resp) = ui
                .column()
                .px(theme.spacing.medium - 4.0)
                .py(theme.spacing.small)
                .gap(theme.spacing.xsmall)
                .rounded(theme.radii.group)
                .bg(bubble_bg)
                .border(1.0, bubble_border)
                .children_with_response(|ui| {
                    ui.text(primary_text).text_size(theme.typography.body).text_color(p.text);
                    if let Some(sub) = secondary_text {
                        ui.text(sub).text_size(small).text_color(p.secondary_text);
                    }
                });
            clicked = bubble_resp.clicked();
        });
        if !own {
            meta(ui, false);
        }
    });
    clicked
}

/// One entry on one line, which names the kind instead while the whole text is open below it. Only
/// the row that Tab reaches takes the keyboard.
#[allow(clippy::too_many_arguments)]
fn show_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    columns: &Columns,
    entry: &Entry,
    today: &LocalTime,
    now: Instant,
    open: bool,
    reached: bool,
    names: &crate::conversation::Names,
) -> Response {
    let time = local_time::log_time(&entry.at, today);
    let mark = entry.mark(now).or_else(|| {
        let label = match (entry.kind, entry.tone) {
            (Kind::Notice, Tone::Warning) => words::mark::WARNING,
            (Kind::Notice, Tone::Failed) => words::mark::ERROR,
            _ => return None,
        };
        Some(crate::io_log::Mark { text: label.to_string(), tone: entry.tone, out: false })
    });
    let translation = entry.translations.join(" / ");
    let original = names.prefix(&entry.namespace, &entry.speakers, &entry.text);
    let mut name = [time.as_str(), &entry.kind.name().to_string(), &original, &translation].join("  ");
    if let Some(mark) = &mark {
        name.push_str("  ");
        name.push_str(&mark.text);
    }
    let total = entry.trace.as_ref().and_then(Trace::measured);
    if let Some(total) = total {
        name.push_str("  ");
        name.push_str(&format_ms(Some(total)));
    }
    let hint = if open { words::CLOSE_DETAILS } else { words::OPEN_DETAILS }.to_string();
    let mut row = ui
        .canvas(Sizing::FILL, columns.height)
        .rounded(theme.radii.control)
        .aria_role(Role::Button)
        .aria_label(&name)
        .aria_description(&hint);
    if reached {
        row = row.focusable().keys(&[
            Key::Enter,
            Key::Space,
            Key::Up,
            Key::Down,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
        ]);
    }
    row.paint(|p| {
        let palette = &theme.palette;
        let (w, h) = p.size();
        if p.response().hovered() {
            p.rounded(Rect::new(0., 0., w, h), theme.radii.control, palette.surface_elevated);
        }
        // Of the others' lines, the user reads the translation.
        let own = entry.kind.own() || translation.is_empty();
        let (text_color, translation_color) = if own { (palette.text, palette.secondary_text) } else { (palette.secondary_text, palette.text) };
        let line = |font: Font| ((h - font.size * LINE) / 2.).round();
        let square = |side: f32| ((h - side) / 2.).round();
        let mut x = INSET;
        if !columns.cramped {
            p.text(columns.small, (x, line(columns.small)), &time, palette.secondary_text);
            x += columns.time + GAP;
        }
        let icon = columns.icon();
        entry.kind.icon().paint(p, Rect::new(x, square(icon), icon, icon), palette.secondary_text);
        x += icon + GAP;

        let chevron = columns.icon();
        let mut end = w - INSET - chevron;
        p.icon(
            if open { IconName::ChevronUp } else { IconName::ChevronDown },
            Rect::new(end, square(chevron), chevron, chevron),
            palette.secondary_text,
        );
        end -= GAP;
        // A narrow window keeps the text. What became of the line is then a sign: a check where it
        // went out, and what needs the user's eye.
        let text_needs = if open { 4. * columns.text.size } else { TEXT_BESIDE * columns.scale };
        let results = columns.results();
        let took = columns.took.or_else(|| (open && end - x - results - columns.number.width() >= text_needs).then_some(columns.number));
        let taken = took.map_or(0., |took| took.width());
        // The texts of the lines with a result start and end alike.
        let half = (end - taken - results - x - BESIDE) / 2.;
        if let (Some(took), Some(total), Some(trace)) = (took, total, &entry.trace) {
            let mut end = end;
            if let Some(width) = took.strip {
                end -= width;
                // The open row has the whole chart below.
                if !open {
                    let tall = (8. * columns.scale).round();
                    strip(p, theme, Rect::new(end, square(tall), width, tall), &trace.steps(), took.span);
                }
                end -= GAP;
            }
            let total = format_ms(Some(total));
            let width = p.measure(columns.small, &total);
            p.text(columns.small, (end - width, line(columns.small)), &total, palette.secondary_text);
        }
        // What needs the user's eye stays in its column. A line without a result has the room.
        if mark.is_some() || entry.tone != Tone::Plain || total.is_some() {
            end -= taken;
        }
        let roomy = end - x - results >= text_needs;
        let tone = mark.as_ref().map_or(entry.tone, |mark| mark.tone);
        let sign = match tone {
            Tone::Failed => Some(IconName::Error),
            Tone::Warning => Some(IconName::Alert),
            Tone::Plain if !roomy && mark.as_ref().is_some_and(|mark| mark.out) => Some(IconName::Check),
            Tone::Plain => None,
        };
        let color = tone_color(palette, tone, palette.secondary_text);
        if let Some(mark) = mark.as_ref().filter(|_| roomy) {
            let width = p.measure(columns.small, &mark.text);
            p.text(columns.small, (end - width, line(columns.small)), &mark.text, color);
            if let Some(sign) = sign {
                p.icon(sign, Rect::new(end - width - 4. * columns.scale - icon, square(icon), icon, icon), color);
            }
            end -= results;
        } else if let Some(sign) = sign {
            p.icon(sign, Rect::new(end - icon, square(icon), icon, icon), color);
            end -= icon + GAP;
        }
        let room = (end - x).max(0.);
        if open {
            // The whole text is right below.
            let name = if columns.cramped { time.clone() } else { entry.kind.name().to_string() };
            fit(p, columns.text, (x, line(columns.text)), room, &name, palette.secondary_text);
        } else if !translation.is_empty() && half >= TEXT_BESIDE * columns.scale {
            fit(p, columns.text, (x, line(columns.text)), half, &original, text_color);
            let x = x + half + BESIDE;
            fit(p, columns.text, (x, line(columns.text)), end - x, &translation, translation_color);
        } else {
            let shown = if own { original } else { names.prefix(&entry.namespace, &entry.speakers, &translation) };
            fit(p, columns.text, (x, line(columns.text)), room, &shown, palette.text);
        }
    })
}

fn tone_color(palette: &segal_cpui::SegalPalette, tone: Tone, plain: Color) -> Color {
    match tone {
        Tone::Plain => plain,
        Tone::Warning => palette.state_warning,
        Tone::Failed => palette.state_failed,
    }
}

/// The height of a line of text for its size.
const LINE: f32 = 1.4;

/// More letters than a row has room for in any window. The rest of a long text is not measured.
const FIT_CHARS: usize = 1_000;

/// As much of `text` as fits on one line.
fn fit(p: &mut Painter<'_>, font: Font, at: (f32, f32), room: f32, text: &str, color: Color) {
    let line: String = text.chars().take(FIT_CHARS).map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c }).collect();
    let shown = sentence_prefix(&line, room, |part| p.measure(font, part));
    p.text(font, at, shown, color);
}

/// All there is of an entry: the whole text and its translations, why it went no further, and the
/// times of its way to the outputs.
fn show_details(ui: &mut Ui<'_>, theme: &SegalTheme, columns: &Columns, entry: &Entry, now: Instant, editor: &mut crate::conversation::Editor, blocked: bool) {
    let palette = &theme.palette;
    let small = theme.typography.description;
    let indent = if ui.available_width() >= columns.indent() * 4. { columns.indent() } else { INSET };
    let own = entry.kind.own() || entry.translations.is_empty();
    let (text_color, translation_color) = if own { (palette.text, palette.secondary_text) } else { (palette.secondary_text, palette.text) };
    ui.column().w_fill().pl(indent).pr(INSET + GAP).pb(theme.spacing.small).gap(theme.spacing.small).children(|ui| {
        ui.text(&entry.text).w_fill().selectable().text_color(text_color);
        for translation in &entry.translations {
            ui.text(translation).w_fill().selectable().text_color(translation_color);
        }
        let why = entry.explanation(now);
        if let Some(why) = &why {
            let tone = entry.mark(now).map_or(Tone::Plain, |mark| mark.tone);
            ui.text(why).w_fill().text_size(small).text_color(tone_color(palette, tone, palette.text));
        }
        editor.show(ui, theme, entry, blocked);
        let mut facts: Vec<(String, String)> = Vec::new();
        let mut steps = entry.trace.as_ref().map(Trace::steps).unwrap_or_default();
        if why.is_some() {
            // The sentence above says one of them already.
            let said = if entry.explains_speech() { Part::Speech } else { Part::Chatbox };
            steps.retain(|step| step.timing.end().is_some() || step.part != said);
        }
        let timed = steps.iter().any(|step| step.timing.end().is_some());
        if !timed {
            facts.extend(steps.iter().map(|step| (step.part.label(), step.value())));
        }
        if !facts.is_empty() {
            ui.flow().w_fill().gap(theme.spacing.medium).gap_y(theme.spacing.xsmall).items_center().children(|ui| {
                for (label, value) in &facts {
                    segal_cpui::view!(ui, theme, {
                        <row class="gap-[6] items-center">
                            {
                                ui.text(label).text_size(small).text_color(palette.secondary_text);
                                ui.text(value).text_size(small).tabular_nums(true);
                            }
                        </row>
                    });
                }
            });
        }
        if timed {
            chart(ui, theme, &steps, entry.trace.as_ref());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::Push;
    use crate::notices::{Notice, NoticeTone};
    use serde_json::json;

    #[test]
    fn bubble_view_renders_chronological_bubbles_and_preserves_detail_view() {
        let _language = astarot_i18n::testing::use_language("ja");
        let theme = SegalTheme::default().with_reduced_motion(true);
        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let mut target = cpui::Offscreen::with_fonts(980.0, 680.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = cpui::Context::new(theme.to_cpui_theme());

        let mut page = LogPage::default();
        let at = local_time::now();
        let push_line = |log: &mut IoLog, seq: u64, source: &str, item: &str, text: &str, trans: &str, speakers: &[&str], outcome: &str| {
            log.take(
                &Push {
                    seq,
                    endpoint: "/run/realtime_caption".into(),
                    status: 200,
                    result: json!({
                        "source": source,
                        "namespace": "ns1",
                        "item_id": item,
                        "state": "translated",
                        "original": { "message": text },
                        "translation": { "message": trans },
                        "speakers": speakers,
                    }),
                },
                &at,
            );
            log.take(
                &Push {
                    seq: seq + 100,
                    endpoint: "/run/realtime_caption".into(),
                    status: 200,
                    result: json!({
                        "source": source,
                        "namespace": "ns1",
                        "item_id": item,
                        "state": "outcome",
                        "outcome": outcome,
                    }),
                },
                &at,
            );
        };
        push_line(&mut page.log, 1, "mic", "m1", "こんにちは、今日はいい天気ですね！", "Hello, it's lovely weather today!", &[], "delivered");
        push_line(&mut page.log, 2, "speaker", "s1", "Hey! Welcome to the world, glad you made it.", "やあ！ワールドへようこそ、来てくれて嬉しいよ。", &["A"], "delivered");
        push_line(&mut page.log, 3, "speaker", "s2", "Let's explore the rooftop garden together.", "屋上庭園を一緒に見て回ろう。", &["B"], "delivered");
        page.log.note(
            &Notice {
                key: String::new(),
                tone: NoticeTone::Warning,
                text: "VRChatとのOSC接続を確認してください".into(),
                sticky: false,
                replaces: None,
            },
            at.clone(),
        );
        push_line(&mut page.log, 4, "mic", "m2", "いいですね、行きましょう！", "Sounds great, let's go!", &[], "failed");
        assert_eq!(page.log.entries().len(), 5, "expected all 5 entries in log");

        struct Harness {
            page: LogPage,
            theme: SegalTheme,
        }
        impl cpui::App for Harness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.page.show(ui, &self.theme, false);
            }
        }

        let mut app = Harness { page, theme };
        assert!(!app.page.bubble_view, "defaults to detail view");
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);
        let detail_labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .into_iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert!(detail_labels.iter().any(|l| l == "詳細"), "detail toggle present: {detail_labels:?}");
        assert!(detail_labels.iter().any(|l| l == "バブル"), "bubble toggle present: {detail_labels:?}");

        app.page.bubble_view = true;
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);
    }
}
