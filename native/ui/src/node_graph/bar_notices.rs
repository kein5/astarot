//! What the bottom bar says: one thing at a time on one line, the most pressing first. What was said before stays under the bell.
use super::sidebar::{report_items, report_text, state_label};
use super::*;
use crate::io_flow::is_failure;
use crate::io_switch::{ChatBlock, Io, block_words, chat_words};
use crate::notices::{Notice, NoticeTone};
use crate::way_out::open_page;
use astarot_core::controller::messages::plan::workflow::{StopReport, StopState};
use astarot_i18n::keys::companion;
use cpui::{Color, Font, accesskit::Role};
use ng::sidebar as words;
use std::time::Duration;

/// How long something new is said, unless it lasts until it is put away.
const SAID_FOR: Duration = Duration::from_secs(9);
/// How many of them wait behind the newest one, and how many the bell keeps.
const WAITING: usize = 8;
const KEPT: usize = 32;
/// The least room in the bar for something new. With less it stands over the bar.
const LEAST_ROOM: f32 = 200.;
/// The most letters of a state for which the icons of what is live give up their room in the bar.
const SHORT: usize = 18;
/// The name of the answer to the last command among what is said.
const ANSWER: &str = "graph_answer";
/// The name of the end of a stop.
const STOPPED: &str = "stopped";

#[derive(Debug)]
struct Item {
    seq: u64,
    /// Since when it is said.
    since: Option<Instant>,
    notice: Notice,
}

/// What the bell keeps.
#[derive(Debug)]
pub(super) struct Kept {
    at: Instant,
    notice: Notice,
    /// The result of a stop, shown line by line as the last one is.
    report: Option<StopReport>,
}

/// What is new, the newest first.
#[derive(Debug, Default)]
pub(super) struct Said {
    items: Vec<Item>,
    count: u64,
    toast: (u64, Option<Instant>),
    answer: Option<astarot_i18n::Key>,
    /// Where it stands over the graph, in a window without room for it in the bar.
    pub(super) rect: Option<Rect>,
}

impl Said {
    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    fn drop(&mut self, key: &str) {
        self.items.retain(|item| item.notice.key != key);
    }

    fn say(&mut self, notice: Notice) {
        self.drop(&notice.key);
        if let Some(replaced) = &notice.replaces {
            self.drop(replaced);
        }
        let seq = self.next();
        // What else ends together with a stop waits until that has been said.
        let at = usize::from(self.items.first().is_some_and(|item| item.notice.key == STOPPED));
        self.items.insert(at, Item { seq, since: None, notice });
        self.items.truncate(WAITING);
    }

    /// Whether the last edit is newer than everything else that is said.
    fn edit_first(&self) -> bool {
        self.items.first().is_none_or(|item| self.toast.0 > item.seq)
    }

    /// Lets go of what has been said for long enough. What waits behind the newest has its time
    /// from when it is first said. Answers how long until the next one goes.
    fn age(&mut self, now: Instant, toast: &mut Option<GraphToast>) -> Option<Duration> {
        let mut wait: Option<Duration> = None;
        loop {
            if toast.is_some() && self.edit_first() {
                self.toast.1.get_or_insert(now);
            } else if let Some(item) = self.items.first_mut() {
                item.since.get_or_insert(now);
            }
            let mut stays = |since: Option<Instant>| {
                let left = since.map(|since| SAID_FOR.saturating_sub(now.saturating_duration_since(since)));
                wait = [wait, left.filter(|left| !left.is_zero())].into_iter().flatten().min();
                left.is_none_or(|left| !left.is_zero())
            };
            let before = self.items.len() + usize::from(toast.is_some());
            self.items.retain(|item| item.notice.sticky || stays(item.since));
            if toast.as_ref().is_some_and(|toast| !toast.stays()) && !stays(self.toast.1) {
                *toast = None;
            }
            // Another one is said now.
            if self.items.len() + usize::from(toast.is_some()) == before {
                return wait;
            }
        }
    }
}

impl GraphToast {
    fn stays(&self) -> bool {
        matches!(self.tone, ReadoutTone::Failed)
    }
}

/// What a press on the line does.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Undo,
    CloseToast,
    Close(u64),
    OpenSettingsPage(PageId),
    OpenInGraph(u64),
    CloseTold,
}

/// One line of the bar.
#[derive(Debug)]
pub(super) struct Line {
    icon: IconName,
    color: Color,
    text: String,
    /// The words for a reader and the hint, where `text` is short for them.
    full: Option<String>,
    /// More for a reader alone.
    more: Option<String>,
    alert: bool,
    /// Without a ground of its own: nothing happened, it only is so.
    quiet: bool,
    act: Option<(String, Act)>,
    close: Option<Act>,
}

impl Line {
    fn new((icon, color): (IconName, Color), text: String) -> Self {
        Self { icon, color, text, full: None, more: None, alert: false, quiet: false, act: None, close: None }
    }
}

/// The icon and the color of a tone. Every tone has an icon of its own.
fn tone_mark(theme: &SegalTheme, tone: NoticeTone) -> (IconName, Color) {
    let p = theme.palette;
    match tone {
        NoticeTone::Info => (IconName::Info, p.secondary_text),
        NoticeTone::Success => (IconName::Success, segal_cpui::node_card::STATUS_ACTIVE_GREEN),
        NoticeTone::Warning => (IconName::Warning, p.state_warning),
        NoticeTone::Failed => (IconName::Error, p.state_failed),
    }
}

fn of_readout(tone: ReadoutTone) -> NoticeTone {
    match tone {
        ReadoutTone::Info | ReadoutTone::Active => NoticeTone::Info,
        ReadoutTone::Warning => NoticeTone::Warning,
        ReadoutTone::Failed => NoticeTone::Failed,
    }
}

fn line_theme(ui: &Ui<'_>) -> cpui::Theme {
    let bar = ui.theme();
    cpui::Theme { control_height_sm: (bar.control_height - 6.).max(24.), spacing: 4., ..bar }
}

impl NodeGraphViewState {
    /// Tells what became of an edit of the graph.
    pub(super) fn tell(&mut self, toast: GraphToast) {
        self.keep(Notice { tone: of_readout(toast.tone), text: toast.message.clone(), key: String::new(), sticky: false, replaces: None });
        self.sidebar.said.toast = (self.sidebar.said.next(), None);
        self.toast = Some(toast);
    }

    /// Says something new in the bar.
    pub(crate) fn say(&mut self, notice: Notice) {
        self.sidebar.said.say(notice);
    }

    /// Takes back what was said under `key`.
    pub(crate) fn unsay(&mut self, key: &str) {
        self.sidebar.said.drop(key);
    }

    /// Says that a stop is confirmed, or takes that back once something runs again.
    pub(crate) fn say_stopped(&mut self, confirmed: bool) {
        self.unsay(STOPPED);
        if confirmed {
            // The bell has what became of each target.
            self.say(Notice {
                tone: NoticeTone::Success, text: ng::EMERGENCY_STOPPED_BANNER.to_string(), key: STOPPED.into(), sticky: false, replaces: None,
            });
        }
    }

    /// Keeps a notice under the bell.
    fn keep(&mut self, notice: Notice) {
        self.sidebar.notices.insert(0, Kept { at: Instant::now(), notice, report: None });
        self.sidebar.notices.truncate(KEPT);
    }

    /// Something the core told by itself. The bell says that it is new.
    pub(crate) fn notify(&mut self, notice: Notice) {
        self.keep(notice);
        self.sidebar.unread = true;
    }

    /// The next answer to a command is a new one, also with the words of the last.
    pub(crate) fn await_answer(&mut self) {
        self.sidebar.said.answer = None;
        self.unsay(ANSWER);
    }

    pub(super) fn hear_answer(&mut self, cx: &NodeGraphContext<'_>) {
        // The bar has the progress and the end of a stop itself.
        let answer = cx.projects.notice
            .filter(|key| !matches!(*key, flow_text::STOPPED | flow_text::STOPPING | flow_text::STOP_FAILED));
        if self.sidebar.said.answer == answer {
            return;
        }
        self.sidebar.said.answer = answer;
        let Some(key) = answer else { return self.unsay(ANSWER) };
        let failed = is_failure(key);
        let text = if key == flow_text::SAVE_FAILED { words::SAVE_FAILED } else { key }.to_string();
        let tone = match key {
            _ if failed => NoticeTone::Failed,
            flow_text::SAVED | flow_text::APPLIED | flow_text::SHARE_OK | flow_text::IMPORT_OK => NoticeTone::Success,
            _ => NoticeTone::Info,
        };
        let notice = Notice { tone, text, key: ANSWER.into(), sticky: failed, replaces: None };
        self.keep(notice.clone());
        self.say(notice);
    }

    /// What has to be known before anything else: the core does not answer, or a stop has not ended.
    fn pressing(&self, cx: &NodeGraphContext<'_>) -> Option<Line> {
        let warning = tone_mark(cx.theme, NoticeTone::Warning);
        let line = |short: astarot_i18n::Key, full: astarot_i18n::Key| Line {
            full: Some(full.to_string()), alert: true, ..Line::new(warning, short.to_string())
        };
        if self.sidebar.offline {
            Some(line(words::UNKNOWN_SHORT, words::UNKNOWN))
        } else if self.stopping(cx) {
            let short = if cx.width < 800. { voice_ui::TOPBAR_STOPPING } else { flow_text::STOPPING };
            Some(Line { alert: false, ..Line {
                icon: IconName::Stop, color: cx.theme.palette.text, ..line(short, flow_text::STOPPING)
            } })
        } else if self.stop_failed(cx) {
            Some(Line { more: Some(tr!(flow_text::STOP_FAILED).to_string()), ..line(words::STOP_UNCONFIRMED, words::UNCONFIRMED) })
        } else {
            None
        }
    }

    pub(super) fn stopping(&self, cx: &NodeGraphContext<'_>) -> bool {
        self.stop_pending || cx.projects.stopping
    }

    pub(super) fn stop_failed(&self, cx: &NodeGraphContext<'_>) -> bool {
        self.sidebar.unconfirmed
            || cx.projects.last_stop.is_some_and(|(_, ok)| !ok)
            || self.sidebar.report.is_some_and(|report| !report.complete())
    }

    fn newest(&self, theme: &SegalTheme) -> Option<Line> {
        let said = &self.sidebar.said;
        let item = said.items.first();
        if let Some(toast) = self.toast.as_ref().filter(|_| said.edit_first()) {
            let undo = toast.can_undo && self.session.as_ref()
                .is_some_and(|open| open.can_undo() && toast.undo_target == Some((open.id(), open.edit_seq())));
            return Some(Line {
                act: undo.then(|| (tr!(ng::stage2::TOAST_UNDO_ACTION).to_string(), Act::Undo)),
                close: Some(Act::CloseToast),
                ..Line::new(tone_mark(theme, of_readout(toast.tone)), toast.message.clone())
            });
        }
        item.map(|Item { seq, notice, .. }| Line {
            alert: matches!(notice.tone, NoticeTone::Warning | NoticeTone::Failed),
            close: Some(Act::Close(*seq)),
            ..Line::new(tone_mark(theme, notice.tone), notice.text.clone())
        })
    }

    /// What is so for as long as it is: nothing to answer, and less pressing than what is new.
    fn lasting(&self, cx: &NodeGraphContext<'_>, graph: bool) -> Option<Line> {
        let t = cx.theme;
        let quiet = |key: astarot_i18n::Key| Line { quiet: true, ..Line::new((IconName::Info, t.palette.secondary_text), key.to_string()) };
        let warning = |text: String| Line::new(tone_mark(t, NoticeTone::Warning), text);
        if cx.audience.recording_phrase {
            // No card stands for this recording.
            Some(Line { icon: IconName::Mic, ..Line::new((IconName::Mic, t.palette.text), flow_text::RECORDING_NOW.to_string()) })
        } else if self.has_stop_receipt() && !(graph && self.shows_stopped(cx)) {
            Some(Line {
                full: Some(ng::EMERGENCY_STOPPED_BANNER.to_string()),
                ..Line::new((IconName::Stop, t.palette.text), words::STOPPED.to_string())
            })
        } else if let Some(reason) = self.preview_refusal.filter(|_| graph) {
            Some(warning(sidebar::preview_notice(reason)))
        } else if graph && self.session.as_ref().is_some_and(|open| open.file() == Some(SavedFile::Changed)) {
            Some(warning(ng::CHANGED_ELSEWHERE.to_string()))
        } else if graph && let Some(words) = cx.projects.translator_words(&self.current_project(cx.projects)) {
            Some(warning(words.to_string()))
        } else if !cx.audience.mic_live && self.sidebar.running.as_ref().is_some_and(has_mic_recognition) {
            Some(quiet(ng::MIC_IDLE))
        } else {
            None
        }
    }

    /// What the bar keeps room for before the icons of what is live: the short words of a state.
    pub(super) fn state_room(&self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, graph: bool) -> f32 {
        let line = self.pressing(cx).or_else(|| if self.newest(cx.theme).is_some() { None } else { self.lasting(cx, graph) });
        line.filter(|line| line.text.chars().count() <= SHORT).map_or(0., |line| self.line_width(ui, &line))
    }

    fn line_width(&self, ui: &mut Ui<'_>, line: &Line) -> f32 {
        let bar = ui.theme();
        let fonts = ui.font_system().clone();
        let measure = |text: &str| fonts.measure(Font::ui(bar.font_size_sm), text);
        let act = line.act.as_ref().map_or(0., |(label, _)| measure(label) + 32.);
        let close = if line.close.is_some() { bar.control_height } else { 0. };
        // The letters may be a little wider than measured.
        measure(&line.text) * 1.02 + 16. + 8. + if line.quiet { 4. } else { 24. } + act + close
    }

    /// Why an IO icon pressed in the bottom bar did not turn on, with the way to what it needs.
    pub(super) fn bar_told_line(&self, cx: &NodeGraphContext<'_>, current: &Project, lights: &super::lights::Lights) -> Option<Line> {
        let io = cx.io?;
        let t = cx.theme;
        let to_page = |page: PageId| (io.current_page != Some(page)).then(|| (open_page(page), Act::OpenSettingsPage(page)));
        let make = |tone: NoticeTone, name: String, reason: String, way: Option<(String, Act)>| {
            let text = tr!(companion::NAMED_REASON, name = name, reason = reason).to_string();
            Line {
                alert: matches!(tone, NoticeTone::Warning | NoticeTone::Failed),
                act: way,
                close: Some(Act::CloseTold),
                ..Line::new(tone_mark(t, tone), text)
            }
        };
        if let Some(chat) = io.chat.filter(|_| lights.contains(Io::Chatbox)) {
            match (chat.on, chat.refusal) {
                (Err(ChatBlock::Node), _) if self.sidebar.chat_told => {
                    let way = Some((flow_text::OPEN_IN_GRAPH.to_string(), Act::OpenInGraph(current.id)));
                    return Some(make(NoticeTone::Warning, Io::Chatbox.name(), chat_words(ChatBlock::Node), way));
                }
                (Err(block), _) if self.sidebar.chat_told => {
                    return Some(make(NoticeTone::Warning, Io::Chatbox.name(), chat_words(block), to_page(PageId::Vrchat)));
                }
                (Ok(_), Some(why)) if self.sidebar.bar_told => {
                    return Some(make(NoticeTone::Failed, Io::Chatbox.name(), why.to_owned(), to_page(PageId::Vrchat)));
                }
                _ => {}
            }
        }
        if !self.sidebar.bar_told {
            return None;
        }
        let refused = io.switch_refusal.and_then(|refusal| Some((refusal.feature?, refusal)));
        if let Some((feature, refusal)) = refused {
            return Some(make(NoticeTone::Failed, feature.label().to_string(), refusal.words.clone(), refusal.page.and_then(to_page)));
        }
        let missing = io.switches.iter()
            .filter(|view| io.explained == Some(view.feature) && refused.is_none_or(|(told, _)| told != view.feature))
            .find_map(|view| Some((view.feature, view.block.as_ref()?)));
        if let Some((feature, block)) = missing {
            let page = block.page(feature);
            return Some(make(NoticeTone::Warning, feature.label().to_string(), block_words(feature, block, io.current_page), to_page(page)));
        }
        None
    }

    /// Draws what the bar says now at the right end of `room`. Answers a line that has no room
    /// there, for [`Self::show_over`].
    pub(super) fn show_said(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        graph: bool,
        room: f32,
        told: Option<Line>,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) -> Option<Line> {
        self.sidebar.said.rect = None;
        let now = ui.input().time.unwrap_or_else(Instant::now);
        if let Some(wait) = self.sidebar.said.age(now, &mut self.toast) {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let (pressing, newest) = (self.pressing(cx), told.or_else(|| self.newest(cx.theme)));
        // What is new does not wait for what is pressing to end: it stands over it.
        let (line, over) = match (pressing, newest) {
            (Some(state), over) => (state, over),
            (None, Some(new)) => (new, None),
            (None, None) => (self.lasting(cx, graph)?, None),
        };
        let natural = self.line_width(ui, &line);
        // A state in few words has its room in every window. One in more words stays in the bar, cut short, while something else has the place over it.
        let covered = over.is_some() || self.sidebar.notifications_open || self.sidebar.io_more_open;
        let state = line.close.is_none() && (covered || line.text.chars().count() <= SHORT);
        let least = LEAST_ROOM * (cx.theme.ui_scaling_percent as f32 / 100.).clamp(1., 1.4);
        let needs_full = matches!(line.act, Some((_, Act::OpenSettingsPage(_) | Act::OpenInGraph(_))));
        if natural > room && !state && (room < least || line.text.contains('\n') || needs_full) {
            return Some(line);
        }
        let act = ui.row().max_w(room.max(0.)).justify_end().children(|ui| show_line(ui, cx.theme, &line, true, blocked));
        if !blocked {
            self.act(ui, graph, act, actions);
        }
        over
    }

    /// Draws a line that has no room in the bar right over it, with all its words. The open list of
    /// what was said before stands there too, and has it.
    pub(super) fn show_over(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        graph: bool,
        line: &Line,
        bar: Rect,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        if self.sidebar.notifications_open || self.sidebar.io_more_open || blocked {
            return;
        }
        let t = cx.theme;
        let width = self.line_width(ui, line).min(bar.w);
        let (act, response) = ui.overlay(Place::Anchored { anchor: bar, side: Side::Top, align: Align::End })
            .w(width).rounded(t.radii.control).bg(t.palette.surface_elevated).border(1., t.palette.field_border)
            .children_with_response(|ui| show_line(ui, t, line, false, blocked));
        self.sidebar.said.rect = Some(response.rect());
        self.act(ui, graph, act, actions);
    }

    fn act(&mut self, ui: &mut Ui<'_>, graph: bool, act: Option<Act>, actions: &mut Vec<NodeGraphAction>) {
        match act {
            Some(Act::Undo) => {
                self.undo_current();
                self.toast = None;
            }
            Some(Act::CloseToast) => self.toast = None,
            Some(Act::Close(seq)) => self.sidebar.said.items.retain(|item| item.seq != seq),
            Some(Act::OpenSettingsPage(page)) => {
                self.sidebar.chat_told = false;
                self.sidebar.bar_told = false;
                actions.push(NodeGraphAction::DismissIoReason);
                let step = NodeGraphAction::OpenCommonSettings(Some(page));
                if !graph || self.may_leave(step.clone()) {
                    actions.push(step);
                }
            }
            Some(Act::OpenInGraph(id)) => {
                self.sidebar.chat_told = false;
                self.sidebar.bar_told = false;
                actions.push(NodeGraphAction::DismissIoReason);
                if graph {
                    self.open_workflow(id);
                } else {
                    actions.push(NodeGraphAction::OpenInGraph(id));
                }
            }
            Some(Act::CloseTold) => {
                self.sidebar.chat_told = false;
                self.sidebar.bar_told = false;
                actions.push(NodeGraphAction::DismissIoReason);
            }
            None => return,
        }
        ui.request_repaint();
    }
}

/// One line with its icon, its action and the button that puts it away. `inline` keeps it on one
/// line of the bar; the hint has the rest.
fn show_line(ui: &mut Ui<'_>, theme: &SegalTheme, line: &Line, inline: bool, blocked: bool) -> Option<Act> {
    let p = theme.palette;
    let bar = ui.theme();
    let small = line_theme(ui);
    let mut act = None;
    let full = line.full.as_deref().unwrap_or(&line.text);
    let row = ui.row().gap(8.).items_center().when(!line.quiet, |row| row.pl(10.).pr(if line.close.is_some() || line.act.is_some() { 2. } else { 14. }));
    let row = if inline {
        row.h(bar.control_height).rounded(theme.radii.control).when(!line.quiet, |row| row.bg(p.surface))
    } else {
        row.w_fill().min_h(bar.control_height + 4.).py(4.)
    };
    let ((), said) = row.children_with_response(|ui| {
        ui.icon(line.icon).size(16).text_color(line.color);
        let role = if line.alert { Role::Alert } else { Role::Status };
        let text = ui.text(&line.text).text_size(bar.font_size_sm).aria_role(role).aria_label(full)
            .text_color(if line.quiet { p.secondary_text } else { p.text });
        let text = match &line.more {
            Some(more) => text.aria_description(more),
            None => text,
        };
        if inline { text.truncate(); } else { text.w_fill(); }
        ui.with_theme(small, |ui| {
            if let Some((label, does)) = &line.act
                && ui.button(label).small().ghost().disabled(blocked).clicked()
                && !blocked
            {
                act = Some(does.clone());
            }
            if let Some(does) = &line.close {
                let label = tr!(ng::INSPECTOR_CLOSE).to_string();
                let (style, side) = crate::icon_square(ui, true);
                let close_btn = ui.with_theme(style, |ui| {
                    ui.button("").w(side).icon(IconName::Close).small().ghost().disabled(blocked).aria_label(&label).response()
                });
                segal_cpui::tooltip(ui, theme, &close_btn, &label);
                if close_btn.clicked() && !blocked {
                    act = Some(does.clone());
                }
            }
        });
    });
    if inline {
        segal_cpui::tooltip(ui, theme, &said, full.to_owned()).side(Side::Top);
    }
    act
}

fn age_of(at: Instant) -> String {
    match at.elapsed().as_secs() / 60 {
        0 => ng::NOTICE_NOW.to_string(),
        minutes @ 1..60 => tr!(ng::NOTICE_MINUTES, count = minutes).to_string(),
        minutes => tr!(ng::NOTICE_HOURS, count = minutes / 60).to_string(),
    }
}

/// One entry under the bell: its icon, its words, and how long ago it was.
fn entry(ui: &mut Ui<'_>, theme: &SegalTheme, tone: NoticeTone, at: Option<Instant>, body: impl FnOnce(&mut Ui<'_>)) {
    let (icon, color) = tone_mark(theme, tone);
    segal_cpui::view!(ui, theme, {
        <row class="w-full px-[8] py-[8] gap-[10] items-start">
            {
                ui.icon(icon).size(16).text_color(color).mt(1);
                ui.column().w_fill().gap(3.).children(body);
                if let Some(at) = at {
                    ui.text(age_of(at)).truncate().layout_priority(2.0)
                        .text_size(theme.typography.description).text_color(theme.palette.description_text);
                }
            }
        </row>
    });
}

impl NodeGraphViewState {
    /// The bell and, while it is open, everything said before over it.
    pub(super) fn bell(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, icons: cpui::Theme, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        let t = cx.theme;
        self.sidebar.notice_rect = None;
        let label = if self.sidebar.unread { ng::UNREAD_NOTIFICATIONS } else { ng::NOTIFICATIONS }.to_string();
        let bell = ui.with_theme(icons, |ui| {
            segal_cpui::compact_controls::compact_notification_button(
                ui,
                t,
                &label,
                self.sidebar.unread,
                self.sidebar.notifications_open,
                blocked,
            )
        });
        if !blocked && std::mem::take(&mut self.sidebar.focus_bell) {
            ui.focus(&bell);
        }
        if bell.clicked() && !blocked {
            self.sidebar.notifications_open = !self.sidebar.notifications_open;
            if self.sidebar.notifications_open {
                self.sidebar.io_more_open = false;
            }
            self.sidebar.notice_query.clear();
        }
        if !self.sidebar.notifications_open || blocked {
            return;
        }
        self.sidebar.unread = false;
        let pending = self.stopping(cx);
        let report = self.sidebar.report.filter(|_| !pending);
        let failed = self.stop_failed(cx);
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let anchor = bell.rect();
        let width = (cx.width - 32.).clamp(180., 380. * scale.min(1.3));
        let most = (anchor.y - 96. * scale.min(1.3)).clamp(48., 400.);
        let ((), shown) = ui.overlay(Place::Anchored { anchor, side: Side::Top, align: Align::End })
            .w(width).bg(t.palette.surface_elevated).border(1., t.palette.border).rounded(t.radii.group)
            .children_with_response(segal_cpui::on_raised(t, |ui| {
                ui.column().w_fill().p(8.).gap(6.).children(|ui| {
                    let has_report = report.is_some() || (failed && !pending);
                    let total = self.sidebar.notices.len() + usize::from(has_report) + cx.projects.problems.len();
                    let searchable = total >= 5;
                    if !searchable {
                        self.sidebar.notice_query.clear();
                    }
                    let attention = self.sidebar.notices.iter().filter(|item| matches!(item.notice.tone, NoticeTone::Failed | NoticeTone::Warning)).count()
                        + usize::from(has_report && !report.is_some_and(|result| result.complete())) + cx.projects.problems.len();
                    let query = self.sidebar.notice_query.trim().to_lowercase();
                    let matches = |text: &str| text.to_lowercase().contains(&query);
                    let problems: Vec<_> = cx.projects.problems.iter().filter(|line| matches(line)).collect();
                    let show_report = has_report && matches(&report_text(report));
                    let count = self.sidebar.notices.iter().filter(|kept| matches(&kept.notice.text)).count() + usize::from(show_report) + problems.len();
                    let mut close = false;
                    ui.row().w_fill().pl(8.).items_center().gap(t.spacing.small).children(|ui| {
                        ui.heading(ng::NOTIFICATIONS.to_string()).w_fill().text_size(t.typography.body).font_weight(FontWeight::SEMIBOLD);
                        if attention > 0 {
                            ui.row().bg(segal_cpui::tint_over(t.palette.warning_tint, t.palette.surface)).rounded(t.radii.group).px(t.spacing.small).children(|ui| {
                                ui.text(tr!(ng::ATTENTION_COUNT, count = attention)).text_size(t.typography.description);
                            });
                        }
                        if query.is_empty() && !self.sidebar.notices.is_empty() && ui.button(tr!(ng::CLEAR_NOTIFICATIONS)).small().ghost().clicked() {
                            self.sidebar.notices.clear();
                            self.sidebar.focus_filter = true;
                        }
                        let label = ng::CLOSE_NOTIFICATIONS.to_string();
                        let (style, side) = crate::icon_square(ui, true);
                        let dismiss = ui.with_theme(style, |ui| {
                            ui.button("").w(side).small().ghost().icon(IconName::Close).aria_label(&label).response()
                        });
                        segal_cpui::tooltip(ui, t, &dismiss, &label);
                        if !searchable && (bell.clicked() || std::mem::take(&mut self.sidebar.focus_filter)) {
                            ui.focus(&dismiss);
                        }
                        close = dismiss.clicked();
                    });
                    if searchable {
                        ui.column().w_fill().px(8.).children(|ui| {
                            let hint = ng::FILTER_NOTICES.to_string();
                            let field = segal_cpui::compact_controls::list_input(ui, &mut self.sidebar.notice_query, &hint, &hint);
                            if bell.clicked() {
                                // Focus after the unread bell changes its accessible name.
                                self.sidebar.focus_filter = true;
                                ui.request_repaint();
                            } else if std::mem::take(&mut self.sidebar.focus_filter) {
                                ui.focus(&field);
                            }
                            if field.changed() {
                                ui.request_repaint();
                            }
                        });
                    }
                    if close || (ui.input().preedit.is_empty() && ui.take_key(Key::Escape)) {
                        self.sidebar.notifications_open = false;
                        self.sidebar.focus_bell = true;
                    }
                    ui.request_repaint_after(Duration::from_secs(60));
                    ui.scroll().w_fill().max_h(most).children(|ui| {
                        ui.column().w_fill().children(|ui| {
                            if count == 0 {
                                ui.column().w_fill().px(8.).pt(4.).pb(12.).gap(4.).children(|ui| {
                                    let reason = if query.is_empty() { ng::NO_NOTIFICATIONS } else { ng::NO_NOTICE_MATCH };
                                    ui.text(reason.to_string());
                                    if query.is_empty() {
                                        ui.text(ng::NOTIFICATIONS_HELD.to_string()).w_fill()
                                            .text_size(t.typography.description).text_color(t.palette.description_text);
                                    }
                                });
                            }
                            if !problems.is_empty() {
                                entry(ui, t, NoticeTone::Failed, None, |ui| {
                                    for problem in problems {
                                        ui.text(problem).w_fill();
                                    }
                                    if ui.button(words::RETRY.to_string()).small().outline().clicked() {
                                        actions.push(NodeGraphAction::ReloadWorkflows);
                                    }
                                });
                            }
                            if show_report {
                                let tone = if report.is_some_and(|report| report.complete()) { NoticeTone::Success } else { NoticeTone::Warning };
                                entry(ui, t, tone, self.sidebar.report_at, |ui| show_report_of(ui, t, report));
                            }
                            for Kept { at, notice, report } in self.sidebar.notices.iter().filter(|kept| matches(&kept.notice.text)) {
                                entry(ui, t, notice.tone, Some(*at), |ui| match report {
                                    Some(_) => show_report_of(ui, t, *report),
                                    None => {
                                        ui.text(&notice.text).w_fill();
                                    }
                                });
                            }
                        });
                    });
                });
            }));
        self.sidebar.notice_rect = Some(shown.rect());
    }

    /// Takes the state of the setup and the result of the last stop, which moves the one before
    /// it to what the bell keeps.
    pub(crate) fn guidance(&mut self, setup: Option<crate::setup_progress::SetupProgress>, report: Option<StopReport>) {
        self.sidebar.setup = setup;
        if self.sidebar.report != report {
            if let (Some(previous), Some(at)) = (self.sidebar.report, self.sidebar.report_at) {
                let archived = Notice {
                    tone: if previous.complete() { NoticeTone::Success } else { NoticeTone::Warning },
                    text: report_text(Some(previous)),
                    key: String::new(),
                    sticky: false,
                    replaces: None,
                };
                let index = self.sidebar.notices.partition_point(|kept| kept.at > at);
                self.sidebar.notices.insert(index, Kept { at, notice: archived, report: Some(previous) });
                self.sidebar.notices.truncate(KEPT);
            }
            self.sidebar.report_at = report.map(|_| Instant::now());
            self.sidebar.unread |= report.is_some();
        }
        self.sidebar.report = report;
    }
}

/// What became of the last stop, a line for each target.
fn show_report_of(ui: &mut Ui<'_>, theme: &SegalTheme, report: Option<StopReport>) {
    ui.text(tr!(words::REPORT)).aria_description(waiting_targets(report));
    let line = |ui: &mut Ui<'_>, text: String, stopped: bool| {
        let color = if stopped { theme.palette.secondary_text } else { theme.palette.state_warning };
        ui.row().rounded(theme.radii.group).bg(theme.palette.canvas).px(theme.spacing.small).children(|ui| {
            ui.text(text).text_size(theme.typography.description).text_color(color);
        });
    };
    match report {
        Some(result) => ui.flow().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            for (key, state) in report_items(result) {
                line(ui, format!("{key}　{}", state_label(state)), state == StopState::Stopped);
            }
        }),
        None => line(ui, tr!(flow_text::STOP_FAILED).to_string(), false),
    }
}

/// The targets that a stop has not ended, for a reader.
pub(super) fn waiting_targets(report: Option<StopReport>) -> String {
    let targets: Vec<_> = report.into_iter().flat_map(report_items)
        .filter(|(_, state)| *state != StopState::Stopped).map(|(key, _)| key.to_string()).collect();
    if targets.is_empty() { words::REPORT.to_string() } else { targets.join(&flow_text::LIST_SEPARATOR.to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_switches::Feature;
    use segal_cpui::ItemMark;

    fn notice(tone: NoticeTone, key: &str, sticky: bool) -> Notice {
        Notice { tone, text: key.into(), key: key.into(), sticky, replaces: None }
    }

    fn says(view: &NodeGraphView) -> Option<String> {
        view.newest(&SegalTheme::lilac()).map(|line| line.text)
    }

    #[test]
    fn what_is_new_goes_by_itself_and_a_failure_stays_until_it_is_put_away() {
        let mut view = NodeGraphView::new();
        let start = Instant::now();
        let age = |view: &mut NodeGraphView, seconds: u64| {
            let view = &mut **view;
            view.sidebar.said.age(start + Duration::from_secs(seconds), &mut view.toast)
        };
        view.say(notice(NoticeTone::Failed, "failure", true));
        view.say(notice(NoticeTone::Warning, "warning", false));
        assert_eq!(says(&view).as_deref(), Some("warning"));
        assert_eq!(age(&mut view, 0), Some(SAID_FOR));
        view.say(notice(NoticeTone::Warning, "unseen", false));
        // An edit is newer than all of them. The one that nobody has seen has its time after it.
        view.tell(GraphToast { tone: ReadoutTone::Info, message: "edit".into(), can_undo: false, undo_target: None });
        assert_eq!(says(&view).as_deref(), Some("edit"));
        assert_eq!(age(&mut view, 5), Some(Duration::from_secs(4)));
        assert_eq!(age(&mut view, 10), Some(Duration::from_secs(4)));
        assert_eq!(says(&view).as_deref(), Some("edit"));
        assert_eq!(age(&mut view, 14), Some(SAID_FOR));
        assert_eq!(says(&view).as_deref(), Some("unseen"));
        assert_eq!(age(&mut view, 23), None);
        assert_eq!(says(&view).as_deref(), Some("failure"));
        assert_eq!(age(&mut view, 9_000), None);
        assert_eq!(says(&view).as_deref(), Some("failure"));
        view.say(Notice { replaces: Some("failure".into()), ..notice(NoticeTone::Info, "over", false) });
        view.unsay("over");
        assert_eq!(says(&view), None);
        // The bell keeps the edit without calling it unread: the user made it.
        assert_eq!(view.sidebar.notices.iter().map(|kept| kept.notice.text.as_str()).collect::<Vec<_>>(), ["edit"]);
        assert!(!view.sidebar.unread);
    }

    #[test]
    fn the_end_of_a_stop_is_said_before_what_ends_with_it() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut view = NodeGraphView::new();
        view.say_stopped(true);
        view.say(notice(NoticeTone::Failed, "file", true));
        assert_eq!(says(&view), Some(ng::EMERGENCY_STOPPED_BANNER.to_string()));
        // Something runs again: nothing says that all is stopped.
        view.say_stopped(false);
        assert_eq!(says(&view).as_deref(), Some("file"));
    }

    #[test]
    fn a_stop_in_a_sidebar_dialog_keeps_an_import_failure_in_history() {
        use cpui::{App, Context, Offscreen};
        let _lang = astarot_i18n::testing::use_language("ja");
        struct Dialog(NodeGraphView, crate::io_flow::Projects);
        impl App for Dialog {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.open_dialog(crate::settings::SIDEBAR_DIALOG);
                let cx = NodeGraphContext {
                    theme: &SegalTheme::lilac(), projects: &self.1, voice: &VoiceState::default(),
                    voice_ready: true, audience: &LiveAudienceSummary::default(), io: None, width: 800., height: 600.,
                };
                self.0.status_bar(ui, &cx, true, false, &mut Vec::new());
            }
        }
        let mut dialog = Dialog(NodeGraphView::new(), super::super::tests::sample_projects());
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        let mut target = Offscreen::new(800., 600., 1.).unwrap();
        for answer in [flow_text::IMPORT_FAILED, flow_text::IMPORT_FAILED, flow_text::STOPPING] {
            dialog.1.notice = Some(answer);
            let _ = ctx.frame(&mut target, &mut dialog);
        }
        assert_eq!(dialog.0.sidebar.notices.len(), 1);
        assert_eq!(dialog.0.sidebar.notices[0].notice.text, flow_text::IMPORT_FAILED.to_string());
    }

    #[test]
    fn the_same_answer_to_a_second_command_is_said_again() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut projects = super::super::tests::sample_projects();
        let (theme, voice, audience) = (SegalTheme::lilac(), VoiceState::default(), LiveAudienceSummary::default());
        let mut view = NodeGraphView::new();
        let mut hear = |view: &mut NodeGraphView, answer| {
            projects.notice = answer;
            let cx = NodeGraphContext {
                theme: &theme, projects: &projects, voice: &voice, voice_ready: true, audience: &audience, io: None, width: 1280., height: 720.,
            };
            view.hear_answer(&cx);
        };
        hear(&mut view, Some(flow_text::SAVED));
        hear(&mut view, Some(flow_text::SAVED));
        assert_eq!(view.sidebar.notices.len(), 1);
        view.await_answer();
        assert_eq!(says(&view), None);
        hear(&mut view, Some(flow_text::SAVED));
        assert_eq!((says(&view), view.sidebar.notices.len()), (Some(flow_text::SAVED.to_string()), 2));
        // A failure stays, and the bar itself has what a stop comes to.
        for failure in [flow_text::SAVE_BUSY, flow_text::SAVE_FULL, flow_text::SAVE_FAILED] {
            hear(&mut view, Some(failure));
            assert!(view.sidebar.said.items[0].notice.sticky, "{failure}");
        }
        hear(&mut view, Some(flow_text::STOPPING));
        assert_eq!(says(&view), None);
    }

    #[test]
    fn a_workflow_tells_a_start_a_failure_and_a_hold_from_one_that_runs() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = super::super::tests::sample_projects();
        let (theme, voice) = (SegalTheme::lilac(), VoiceState::default());
        let view = NodeGraphView::new();
        let state = |audience: LiveAudienceSummary| {
            let cx = NodeGraphContext {
                theme: &theme, projects: &projects, voice: &voice, voice_ready: true, audience: &audience, io: None, width: 1280., height: 720.,
            };
            let run = view.run_state(&cx, 0, &projects.default, false);
            (run.mark, run.short)
        };
        let live = || LiveAudienceSummary { mic_live: true, ..Default::default() };
        let words = |key: astarot_i18n::Key| Some(key.to_string());
        assert_eq!(state(LiveAudienceSummary::default()), (ItemMark::Off, None));
        assert_eq!(state(live()).0, ItemMark::Running);
        let starting = || vec![Feature::MicInput];
        assert_eq!(state(LiveAudienceSummary { starting: starting(), ..Default::default() }), (ItemMark::Starting, words(words::STARTING)));
        assert_eq!(state(LiveAudienceSummary { budget_holds: starting(), ..live() }), (ItemMark::Attention, words(words::HELD)));
        let failed = vec![(Feature::MicInput, "why".to_owned())];
        assert_eq!(state(LiveAudienceSummary { failed: failed.clone(), ..live() }), (ItemMark::Failed, words(words::FAILED)));
        // With nothing on, a failure is told by its card and its notice.
        assert_eq!(state(LiveAudienceSummary { failed, ..Default::default() }), (ItemMark::Off, None));
    }
}
