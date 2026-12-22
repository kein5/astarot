//! The log page: what went in and out, oldest first, in one list that can be narrowed by kind.
//!
//! A row is one entry on one line: when, of what kind, the text beside its translation, and what
//! became of it. Its height never changes, so that a result that comes later moves nothing. A press
//! opens the whole text and the times below it. The list follows new entries while its end is in
//! view, unless an entry is open or the keyboard is on a row: what the user is at stays put.
use super::*;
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
/// The narrowest a row's text may be beside its translation, at 100% scaling.
const TEXT_BESIDE: f32 = 150.;

#[derive(Debug, Default)]
pub(super) struct LogPage {
    pub(super) log: IoLog,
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
    /// Whether the times leave the texts no room. They are then in the open rows only.
    cramped: bool,
    /// The body and the smaller text.
    text: Font,
    small: Font,
}

impl Columns {
    fn new(ui: &mut Ui<'_>, theme: &SegalTheme, time: &str) -> Self {
        let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
        let small = Font::ui(theme.typography.description).tabular_nums();
        // Every result has the same room, so that none moves the text when it comes.
        let widest = [
            words::mark::SENT_AND_SPOKEN,
            words::mark::SPEECH_FAILED,
            words::mark::HELD,
            words::mark::SENDING_OFF,
            words::mark::NOT_SENT,
            words::mark::CAPTIONS_ONLY,
            flow_text::state::QUEUED,
        ];
        let height = ui.theme().row_height;
        let fonts = ui.font_system();
        let mark = widest.iter().map(|key| fonts.measure(small, &key.to_string())).fold(0., f32::max);
        let time = fonts.measure(small, time).ceil();
        let mut columns = Self { scale, height, time, mark: mark.ceil(), cramped: false, text: Font::ui(theme.typography.body), small };
        // Beside them are the sign, the chevron and the list's scrollbar.
        let room = ui.available_width() - columns.indent() - INSET - 2. * (columns.icon() + GAP) - 12.;
        columns.cramped = room < 5. * columns.text.size;
        columns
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

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, blocked: bool) {
        let inset = pane_inset(theme);
        let now = Instant::now();
        if self.log.waits(now) {
            ui.request_repaint_after(LOOK_AGAIN);
        }
        ui.column().fill().p(inset).bg(theme.palette.canvas).rounded(10.).items_center().children(|ui| {
            ui.column().fill().max_w(setting_content_max_width(theme)).gap(theme.spacing.small).children(|ui| {
                self.header(ui, theme, blocked);
                let shown: Vec<usize> =
                    self.log.entries().iter().enumerate().filter(|(_, entry)| self.lists(entry)).map(|(i, _)| i).collect();
                if shown.is_empty() {
                    self.empty(ui, theme);
                } else {
                    self.list(ui, theme, &shown, now, blocked);
                }
            });
        });
    }

    fn header(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, blocked: bool) {
        let mut controls = ui.theme();
        controls.control_height_sm = controls.control_height_sm.min(48.);
        let count_of_buttons = (Kind::ALL.len() + 2) as f32;
        let gaps = (count_of_buttons - 1.) * TOOL_GAP + GAP;
        let buttons = count_of_buttons * controls.control_height_sm + gaps;
        let count = self.log.entries().iter().filter(|entry| self.lists(entry)).count();
        let count = tr!(words::COUNT, count = count).to_string();
        let title = |ui: &mut Ui<'_>| {
            section_header(ui, theme, &words::TITLE.to_string(), Some(&tr!(words::KEPT, count = KEEP).to_string()));
        };
        let count = |ui: &mut Ui<'_>| {
            ui.text(&count).tabular_nums(true).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
        };
        // The icons are as large as the rows' own, as far as a button has room.
        let icon = (16. * theme.ui_scaling_percent as f32 / 100.).max(16.);
        let width = ui.available_width();
        if width >= buttons + 14. * theme.typography.body {
            ui.row().w_fill().pl(INSET).gap(GAP).items_center().children(|ui| {
                ui.row().w_fill().children(title);
                count(ui);
                controls.font_size_sm = icon.min((0.6 * controls.control_height_sm).round());
                let tools = ui.with_theme(controls, |ui| self.tools(ui, theme, blocked));
                tools.finish(ui);
            });
        } else {
            ui.row().w_fill().px(INSET).gap(GAP).items_center().children(|ui| {
                ui.row().w_fill().children(title);
                count(ui);
            });
            // Smaller buttons on one row leave more of a small window to the entries.
            let side = ((width - gaps) / count_of_buttons).floor();
            controls.control_height_sm = controls.control_height_sm.min(side.max(32.));
            controls.font_size_sm = icon.min((0.6 * controls.control_height_sm).round());
            let tools = ui.with_theme(controls, |ui| self.tools(ui, theme, blocked));
            tools.finish(ui);
        }
    }

    /// The kinds to list, and the way back to the newest entry, which says when there are new ones
    /// below. The caller opens their hint, in the text size of the other hints.
    #[must_use]
    fn tools(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, blocked: bool) -> IconTools {
        let mut tools = IconTools::default();
        ui.flow().gap(TOOL_GAP).items_center().children(|ui| {
            let mut all = self.kinds.is_empty();
            let mut chosen = tools.toggle(ui, theme, IconName::List, &words::ALL.to_string(), &mut all).changed().then(Vec::new);
            for kind in Kind::ALL {
                let mut on = self.kinds.contains(&kind);
                if tools.toggle(ui, theme, kind.icon(), &kind.name().to_string(), &mut on).changed() {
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
            let there = self.at_end.then(|| words::AT_LATEST.to_string());
            let new = if self.at_end { 0 } else { self.log.entries().iter().filter(|entry| entry.id > self.seen && self.lists(entry)).count() };
            let name = if new > 0 { tr!(words::LATEST_NEW, count = new).to_string() } else { words::LATEST.to_string() };
            let latest = ui.row().pl(GAP).children(|ui| tools.command(ui, IconName::ArrowDown, &name, there.as_deref()));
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
        });
        tools
    }

    fn empty(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        self.at_end = true;
        self.to_end = false;
        self.seen = self.log.entries().back().map_or(0, |entry| entry.id);
        self.newest = self.seen;
        let separator = flow_text::LIST_SEPARATOR.to_string();
        let kinds: Vec<_> = Kind::ALL.into_iter().filter(|kind| self.kinds.contains(kind)).map(|kind| kind.name().to_string()).collect();
        ui.scroll().fill().items_center().justify_center().gap(theme.spacing.small).children(|ui| {
            if kinds.is_empty() {
                ui.text(words::EMPTY.to_string()).text_size(theme.typography.body);
                ui.text(words::EMPTY_HINT.to_string()).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
            } else {
                ui.text(tr!(words::EMPTY_KINDS, kinds = kinds.join(&separator)).to_string()).text_size(theme.typography.body);
            }
        });
    }

    fn list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, shown: &[usize], now: Instant, blocked: bool) {
        let entries = self.log.entries();
        let today = local_time::now();
        let last = shown.len() - 1;
        let id = |row: usize| entries[shown[row]].id;
        let row_of = |id: u64| shown.iter().position(|&i| entries[i].id == id);
        // The oldest entries give way, also one that is open.
        self.open = self.open.filter(|&id| row_of(id).is_some());
        // The oldest is the first that may be of another day, which takes more room to say.
        let times = local_time::log_time(&entries[shown[0]].at, &today);
        let columns = Columns::new(ui, theme, &times.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>());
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
                let response = show_row(ui, theme, &columns, entry, &today, now, is_open, row == current);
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
                    show_details(ui, theme, &columns, entry, now);
                }
            });
        });
        let focused = held.is_some();
        self.keyboard = held.as_ref().is_some_and(|(_, row)| row.focus_ring() > 0.);
        if let Some((id, _)) = &held {
            self.current = Some(*id);
        }
        self.held = held;
        self.at_end = ui.is_scrolled_to_end(&list);
        // Whether the end is in view is known of the last frame's rows.
        let newest = std::mem::replace(&mut self.newest, id(last));
        if self.at_end {
            self.seen = newest;
        }
        if given {
            self.focus = None;
        } else if focus.is_some() && page.is_none() {
            // The filter took the row away.
            self.focus = None;
        }
        if let Some(row) = page {
            ui.scroll_to_row(&list, row);
        }
        if let Some(row) = self.open.filter(|_| self.reveal > 0).and_then(row_of) {
            self.reveal -= 1;
            ui.scroll_to_row(&list, row);
            ui.request_repaint();
        }
        if let Some(entry) = pressed.filter(|_| !blocked) {
            self.open = (self.open != Some(entry)).then_some(entry);
            self.reveal = 2;
            self.current = Some(entry);
            self.focus = Some(entry);
            ui.request_repaint();
        } else if let Some((first, end)) = drawn.filter(|_| !focused && self.focus.is_none())
            && !(first..=end).contains(&current)
        {
            // Tab enters the list at a row in view.
            self.current = (!self.at_end).then(|| id(end));
            ui.request_repaint();
        }
        if std::mem::take(&mut self.to_end) {
            self.current = None;
            ui.scroll_to_end(&list);
        }
        self.list = Some(list);
    }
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
) -> Response {
    let time = local_time::log_time(&entry.at, today);
    let mark = entry.mark(now);
    let translation = entry.translations.join(" / ");
    let mut name = [time.as_str(), &entry.kind.name().to_string(), &entry.text, &translation].join("  ");
    if let Some(mark) = &mark {
        name.push_str("  ");
        name.push_str(&mark.text);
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
        p.icon(entry.kind.icon(), Rect::new(x, square(icon), icon, icon), palette.secondary_text);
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
        let results = columns.mark + 4. * columns.scale + icon + GAP;
        let roomy = end - x - results >= text_needs;
        let tone = mark.as_ref().map_or(entry.tone, |mark| mark.tone);
        let sign = match tone {
            Tone::Failed => Some(IconName::Error),
            Tone::Warning => Some(IconName::Alert),
            Tone::Plain if !roomy && mark.as_ref().is_some_and(|mark| mark.out) => Some(IconName::Check),
            Tone::Plain => None,
        };
        let color = tone_color(palette, tone, palette.secondary_text);
        // The texts of the lines with a result start and end alike.
        let half = (end - results - x - BESIDE) / 2.;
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
            fit(p, columns.text, (x, line(columns.text)), half, &entry.text, text_color);
            let x = x + half + BESIDE;
            fit(p, columns.text, (x, line(columns.text)), end - x, &translation, translation_color);
        } else {
            fit(p, columns.text, (x, line(columns.text)), room, if own { &entry.text } else { &translation }, palette.text);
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

/// As much of `text` as fits on one line.
fn fit(p: &mut Painter<'_>, font: Font, at: (f32, f32), room: f32, text: &str, color: Color) {
    let line = text.replace(['\r', '\n'], " ");
    let shown = sentence_prefix(&line, room, |part| p.measure(font, part));
    p.text(font, at, shown, color);
}

/// All there is of an entry: the whole text and its translations, why it went no further, and when
/// it reached each output. What took that time is in the hint of the mark after it.
fn show_details(ui: &mut Ui<'_>, theme: &SegalTheme, columns: &Columns, entry: &Entry, now: Instant) {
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
        let mut facts: Vec<(String, String)> = entry.speaker_words().map(|speakers| (words::VOICE.to_string(), speakers)).into_iter().collect();
        let mut hint = Vec::new();
        if let Some(trace) = &entry.trace {
            let arrivals = trace.arrivals();
            if !arrivals.is_empty() {
                hint.extend(trace.origin_words());
                hint.extend(trace.parts().into_iter().map(|row| format!("{} {}", row.label, row.value)));
            }
            // The sentence above says it already.
            let not_reached = if why.is_none() { trace.not_reached() } else { Vec::new() };
            facts.extend(arrivals.into_iter().chain(not_reached).map(|row| (row.label, row.value)));
        }
        if facts.is_empty() {
            return;
        }
        ui.flow().w_fill().gap(theme.spacing.medium).gap_y(theme.spacing.xsmall).items_center().children(|ui| {
            for (label, value) in &facts {
                ui.row().gap(6.).items_center().children(|ui| {
                    ui.text(label).text_size(small).text_color(palette.secondary_text);
                    ui.text(value).text_size(small).tabular_nums(true);
                });
            }
            if !hint.is_empty() {
                time_hint(ui, theme, columns.icon(), &hint.join("\n"));
            }
        });
    });
}

/// An info mark as a heading has: its hint opens under the pointer and with the keyboard on it.
fn time_hint(ui: &mut Ui<'_>, theme: &SegalTheme, side: f32, hint: &str) {
    let color = theme.palette.description_text;
    let mark = ui
        .canvas(side, side)
        .rounded(side / 2.)
        .focusable()
        .aria_role(Role::Button)
        .aria_label(words::TIME_HINT.to_string())
        .aria_description(hint)
        .paint(|p| {
            let lit = p.response().focused() || p.response().hovered();
            let color = if lit { p.theme().foreground } else { color };
            p.icon(IconName::Info, Rect::new(0., 0., side, side), color);
        });
    ui.tooltip(&mark, hint);
}
