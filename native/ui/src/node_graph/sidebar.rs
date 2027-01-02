//! Workflow navigation. Selection never changes the applied project or its live routes.
use super::*;
use astarot_core::controller::messages::plan::workflow::{
    SidebarChange, StartChoice, StartPrompt, StartResult, StopReport, StopState,
};
use crate::feature_switches::Feature;
use segal_cpui::{ItemCommand, ItemEvent, ItemFace, ItemLabels, ItemLine, ItemList, ItemMark, ItemRow};

impl segal_cpui::ItemConfirmation for crate::settings::stop_question::ArmedConfirm {
    fn show(&self, ui: &mut Ui<'_>, theme: &SegalTheme) -> cpui::Response {
        let label = flow_text::CONFIRM_STOP_ALL.to_string();
        let button = crate::confirm::armed_button(ui, theme, &label, Some(&self.detail), self.remaining, true);
        if self.focus {
            ui.focus(&button);
        }
        button
    }
}

#[derive(Clone, Copy)]
pub(super) enum Command {
    Rename,
    Duplicate,
    Export,
    Delete,
}

#[derive(Default)]
struct Rows(ItemList<u64>);
impl std::fmt::Debug for Rows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Workflow rows")
    }
}

#[derive(Debug)]
enum Prompt {
    Start(u64, Box<StartPrompt>),
    Rename(u64, String),
    Delete(Box<Project>),
    Import,
    Export(Box<Project>),
    /// What the workflow saves to files, and whether the window has opened the dialog.
    Files(bool),
}
const DIALOG: &str = "sidebar-confirm";

/// What a workflow's row says. The words are its tooltip and its accessible name: the name, the
/// mark, a dot for unsaved changes and the line of its inputs and outputs are drawn.
struct RowState {
    id: u64,
    name: String,
    detail: String,
    line: RunLine,
    on: bool,
    mark: ItemMark,
    unsaved: bool,
    /// Its file cannot be read.
    missing: bool,
    /// Something in its file is unknown to this version, so it can only be read.
    read_only: bool,
}

use super::list_tools::{ListTools, place_among_all, tool_buttons};
use super::rail::{self, Column, Shown, Words};
use super::run_line::RunLine;
use super::run_state::{Observed, RunState};
#[cfg(test)]
use super::run_state::capture_detail;
use crate::drawn_button::drawn_button;
use ng::sidebar as words;

/// How much the bottom bar grows with the UI: a little, so that it stays a line under the screen.
fn bar_growth(theme: &SegalTheme) -> f32 {
    (theme.ui_scaling_percent as f32 / 100.).clamp(1., 1.2)
}

/// The height of the bottom bar.
pub(super) fn bar_height(theme: &SegalTheme) -> f32 {
    (40. * bar_growth(theme)).round()
}

#[derive(Debug, Default, PartialEq)]
enum Page {
    #[default]
    Graph,
    List,
    Resources,
    Log,
    /// The app's settings, which their host draws beside the sidebar.
    Settings,
}

impl Page {
    /// Whether the workflows' own icon stands for this page.
    fn shows_workflows(&self) -> bool {
        matches!(self, Page::Graph | Page::List)
    }
}

#[derive(Debug, Default)]
pub(super) struct Sidebar {
    selection: crate::selection::Selection,
    page: Page,
    pub(super) unconfirmed: bool,
    pub(super) offline: bool,
    rows: Rows,
    pub(super) tools: ListTools,
    pub(super) heading: super::list_heading::ListHeading,
    pub(super) collapsed: bool,
    pub(super) width: super::list_width::ListWidth,
    pub(super) running: Option<Project>,
    prompt: Option<Prompt>,
    share: super::share::Share,
    files: super::save_files::SaveFiles,
    message: Option<astarot_i18n::Key>,
    undo: bool,
    refocus: bool,
    pub(super) compact: bool,
    return_plus: bool,
    return_resources: bool,
    return_settings: bool,
    return_models: bool,
    return_hotkeys: bool,
    return_log: bool,
    pub(super) log: super::log_page::LogPage,
    pub(super) setup: Option<crate::setup_progress::SetupProgress>,
    /// Whether the setup card shows what to do next. The app starts with it folded.
    setup_open: bool,
    pub(super) report: Option<StopReport>,
    pub(super) report_at: Option<Instant>,
    pub(super) said: super::bar_notices::Said,
    pub(super) notices: Vec<super::bar_notices::Kept>,
    pub(super) notice_query: String,
    pub(super) focus_filter: bool,
    pub(super) unread: bool,
    pub(super) notifications_open: bool,
    pub(super) notice_rect: Option<Rect>,
    pub(super) io_more_open: bool,
    pub(super) io_more_rect: Option<Rect>,
    pub(super) focus_io_more: bool,
    pub(super) chat_told: bool,
    pub(super) bar_told: bool,
    stopped_on_press: bool,
    pub(super) focus_bell: bool,
    /// The sidebar as it was drawn last. The keyboard comes in at the button of the screen that is
    /// shown.
    area: Area,
    /// Where the keyboard comes in on a screen of the sidebar's that is not the graph.
    page_entry: Option<cpui::Response>,
    /// Inline 5-second confirmation state shown at the bottom-bar Stop all button spot.
    pub(super) confirming_row: Option<u64>,
    pub(super) armed_confirm: Option<crate::settings::stop_question::ArmedConfirm>,
    /// Restores keyboard focus to Stop all on the frame Escape disarms inline confirmation.
    pub(super) refocus_stop: bool,
}

impl Sidebar {
    /// Notes whether `control`, one of the sidebar's, has the keyboard.
    pub(super) fn note(&mut self, control: &cpui::Response) {
        self.area.keys |= control.focused();
    }

    pub(super) fn page_shows_workflows(&self) -> bool {
        self.page.shows_workflows()
    }

    /// The keyboard comes into the sidebar at `control`.
    pub(super) fn enter_at(&mut self, control: cpui::Response) {
        self.area.entry = Some(control);
    }

    pub(super) fn shows_resources(&self) -> bool {
        self.page == Page::Resources
    }

    /// The settings open in place of the resources. A way back leads to the resources' button.
    pub(super) fn leave_resources_for_settings(&mut self) {
        self.page = Page::Graph;
        self.return_resources = true;
    }

    /// Shows the resources in place of the graph.
    pub(super) fn show_resources(&mut self) {
        self.page = Page::Resources;
    }

    fn stop_requested(&mut self, pressed: bool, down: bool, released: bool, clicked: bool) -> bool {
        // Suppress only the click paired with a Stop press. An unrelated release
        // can arrive in the same frame as a keyboard or accessibility click.
        let duplicate = released && self.stopped_on_press;
        self.stopped_on_press = down && (pressed || self.stopped_on_press);
        pressed || (clicked && !duplicate)
    }
}

pub(super) fn preview_notice(reason: astarot_core::controller::PreviewMemoryRefusal) -> String {
    use astarot_core::controller::PreviewMemoryRefusal;
    let label = match reason {
        PreviewMemoryRefusal::Unavailable => words::UNAVAILABLE,
        PreviewMemoryRefusal::Insufficient => words::GPU_INSUFFICIENT,
    };
    tr!(words::PREVIEW_SKIPPED, reason = label.to_string()).to_string()
}

/// The side of every icon in the sidebar. The buttons around them are larger.
const ICON_SIDE: f32 = 16.;

/// The side of every icon in the bottom bar.
const BAR_ICON_SIDE: f32 = 20.;

/// The open list shares the window's outer margin. Keep the marks on the rail's axis.
pub(super) const LIST_INSET: f32 = 6.;

/// The room CPUI keeps for the scrollbar of the list.
pub(super) const LIST_GUTTER: f32 = 14.;

/// The least room between two things in the rows over the list.
const HEADING_GAP: f32 = 8.;

/// How far the ground of the heading goes over and under its row.
const HEADING_OVER: f32 = 2.;

/// The room right of the last button over the list, which puts its icon over the switches.
pub(super) const TOOLS_INSET: f32 = 11.;

/// The least room between the words of the heading and its buttons.
pub(super) const HEADING_OVER_NAMES: f32 = 8.;

/// The room between two buttons at the end of a row.
pub(super) const TOOLS_GAP: f32 = 2.;

/// [`ICON_SIDE`] at the UI size in use. It stops at 20 px, since the rail does not grow with the
/// UI, and never goes below its own size.
pub(super) fn icon_side(theme: &SegalTheme) -> f32 {
    (ICON_SIDE * theme.ui_scaling_percent as f32 / 100.).clamp(ICON_SIDE, 20.)
}

/// [`BAR_ICON_SIDE`] at the UI size in use, up to 24 px as the bar does not grow either.
pub(super) fn bar_icon_side(theme: &SegalTheme) -> f32 {
    (BAR_ICON_SIDE * theme.ui_scaling_percent as f32 / 100.).clamp(BAR_ICON_SIDE, 24.)
}

/// `base` for buttons of the usual size that show an icon alone, `side` large. CPUI makes a button's
/// icon 2 px larger than its words would be. The small text stays that of the app: their tooltips
/// have it, as every other one.
pub(super) fn icon_buttons(base: cpui::Theme, theme: &SegalTheme, side: f32) -> cpui::Theme {
    cpui::Theme { font_size: side - 2., font_size_sm: theme.typography.description, ..base }
}

/// The mute of the app's audio output, as an icon. It shows the mute that the core reports, and
/// keeps no state of its own.
pub(crate) fn mute_button(ui: &mut Ui<'_>, theme: &SegalTheme, voice: &VoiceState, enabled: bool) -> cpui::Response {
    let muted = voice.muted();
    let notice = voice.mute_notice();
    let scope = tr!(voice_ui::MUTE_ROW_DESCRIPTION, scope = voice.mute_scope().to_string()).to_string();
    let name = voice_ui::MUTE_ROW.to_string();
    let (title, description) = match notice {
        Some(reason) => (name.clone(), format!("{reason}\n{scope}")),
        None if muted => (voice_ui::TOPBAR_MUTED.to_string(), format!("{}\n{scope}", voice_ui::RESUME_OUTPUT)),
        None => (name.clone(), scope),
    };
    let tip = format!("{title}\n{description}");
    let uncertain = notice.is_some() && voice.mute_known();
    let icon = if uncertain {
        IconName::Alert
    } else if muted {
        IconName::VolumeOff
    } else {
        IconName::VolumeHigh
    };
    let mut colors = icon_buttons(ui.theme(), theme, bar_icon_side(theme));
    colors.spacing = 0.0;
    if muted || uncertain {
        colors.secondary = segal_cpui::tint_over(theme.palette.warning_tint, theme.palette.surface);
        colors.foreground = theme.palette.state_warning;
        colors.muted_foreground = colors.foreground;
    }
    let mut pressed = muted;
    let side = colors.control_height;
    let response = ui.column().w(side).children(|ui| {
        ui.with_theme(colors, |ui| {
            ui.toggle(&mut pressed, "").self_stretch().icon(icon)
                .aria_label(&name).aria_description(&description)
                .disabled(!enabled).response()
        })
    });
    segal_cpui::tooltip(ui, theme, &response, &tip);
    response
}

/// Paints `words` with `icon` before or after them, [`icon_side`] large, in the middle of a small
/// button. CPUI's own button ties the icon's size to that of the words.
fn icon_and_words(p: &mut cpui::Painter<'_>, theme: &SegalTheme, icon: IconName, icon_first: bool, words: &str, disabled: bool) {
    let (w, h) = p.size();
    let (size, gap, base_color) = (p.theme().font_size_sm, 0.75 * p.theme().spacing, p.theme().foreground);
    let color = if disabled { base_color.alpha(p.theme().disabled_opacity) } else { base_color };
    let side = icon_side(theme);
    let font = cpui::Font::ui(size);
    let length = p.measure(font, words);
    let left = ((w - length - gap - side) / 2.).max(0.);
    let (icon_x, words_x) = if icon_first { (left, left + side + gap) } else { (left + length + gap, left) };
    p.icon(icon, cpui::Rect::new(icon_x.round(), ((h - side) / 2.).round(), side, side), color);
    p.text(font, (words_x.round(), ((h - size * 1.35) / 2.).round()), words, color);
}

/// A button of the sidebar's column that shows `icon` alone and says `hint`.
fn icon_button(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    column: Column,
    icon: IconName,
    words: Words<'_>,
    current: bool,
    enabled: bool,
) -> cpui::Response {
    let side = icon_side(theme);
    column.button(ui, theme, words, current, enabled, |p, ink| p.icon(icon, rail::icon_box(p, side), ink))
}

impl NodeGraphViewState {
    /// Measures the names in the sidebar, which decide whether it can be open. Before the first
    /// question for its width in a frame.
    pub(crate) fn measure_sidebar(&mut self, ui: &mut Ui<'_>, projects: &Projects) {
        let first = words::DEFAULT_NAME.to_string();
        let open = self.session.as_ref().map(|open| open.project.name.as_str()).filter(|_| self.current_plan_id() != 0);
        self.sidebar.width.measure(ui, projects.saved.iter().map(|project| project.name.as_str()).chain((!projects.default_deleted).then_some(first.as_str())).chain(open));
    }

    /// Whether the sidebar is a rail of icons in a window this large: folded by the user, or
    /// without room for its names.
    pub(super) fn sidebar_folds(&self, theme: &SegalTheme, base: &cpui::Theme, width: f32, height: f32) -> bool {
        self.sidebar.collapsed || width < COMPACT_BREAKPOINT || height < 380. || !self.sidebar.width.fit(theme, base, width).names
    }

    /// The width the sidebar leaves to the settings in a window `width` wide.
    pub(crate) fn width_beside_sidebar(&self, theme: &SegalTheme, base: &cpui::Theme, width: f32, height: f32) -> f32 {
        let folds = self.sidebar_folds(theme, base, width, height);
        let side = if folds { rail::WIDTH } else { self.sidebar.width.fit(theme, base, width).shown };
        (width - 2. * super::EDGE - side - theme.spacing.small).max(1.)
    }

    /// Draws the sidebar while the settings stand beside it: the same one as beside the graph and
    /// the resources. `cx` has the height of the whole workspace, as [`NodeGraphViewState::show`]
    /// takes it. The host puts it as deep in its containers as that method does, so that the list
    /// keeps its place and the keyboard its button from one screen to the next.
    pub(crate) fn settings_sidebar(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        self.sidebar.page = Page::Settings;
        self.follow_library(cx.projects);
        self.observe_stop(cx.projects.stopping, cx.projects.last_stop, cx.audience);
        let compact = self.sidebar_folds(cx.theme, &ui.theme(), cx.width, cx.height);
        let beside = NodeGraphContext { height: (cx.height - bar_height(cx.theme)).max(1.), ..*cx };
        self.render_sidebar(ui, &beside, compact, blocked || self.workflow_dialog_open(), actions);
    }

    /// Ends the frame of the settings: the dialogs the sidebar opens, and the workflow picked in
    /// it. Returns whether the user went to another screen, which the host then shows.
    pub(crate) fn end_settings(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, actions: &mut Vec<NodeGraphAction>) -> bool {
        self.workflow_dialog(ui, cx, actions);
        // The settings opened with nothing unsaved, so another workflow opens at once.
        self.settle_leaving(ui, cx, !cx.projects.busy, actions);
        if self.leaving.is_some() {
            self.close_sidebar_page();
        }
        let left = self.sidebar.page != Page::Settings;
        if left {
            // The keyboard is where the user picked the other screen.
            self.sidebar.return_settings = false;
            self.sidebar.return_models = false;
            self.sidebar.return_hotkeys = false;
            self.sidebar.return_resources = false;
            ui.request_repaint();
        }
        left
    }

    /// The sidebar for F6, as it was drawn in this frame.
    pub(crate) fn sidebar_area(&self) -> Area {
        self.sidebar.area
    }

    /// The graph or another screen of the sidebar's for F6, as it was drawn in this frame.
    pub(crate) fn screen_area(&self) -> Area {
        let entry = if self.sidebar.page == Page::Graph { self.canvas.entry } else { self.sidebar.page_entry };
        Area { keys: false, entry }
    }

    pub(crate) fn sidebar_online(&mut self, online: bool) {
        self.sidebar.offline = !online;
    }

    pub(super) fn render_sidebar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        compact: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let t = cx.theme;
        self.sidebar.area = Area::default();
        let inset = pane_inset(t);
        let base = ui.theme();
        let width = if compact { rail::WIDTH } else { self.sidebar.width.fit(t, &base, cx.width).shown };
        let short = cx.height < 380.;
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let guides = self.sidebar.setup_open && self.sidebar.setup.is_some();
        let setup = if self.sidebar.setup.is_some() { 48. } else { 0. };
        let padding = if compact { rail::INSET } else { LIST_INSET };
        let column = Column::new(t, padding);
        // Leave space for a complete row, including its controls, and for the page buttons under
        // the first.
        // Only the list and setup area scale freely. Page buttons stop growing at 40 px.
        let pages = rail::PAGES * (column.side + rail::GAP) + 1.;
        let reserved = (164. + setup) * scale + pages;
        let tight = cx.height < reserved;
        // Too low a window for the page buttons and a row: they scroll with the rest.
        // Short windows omit the search row. Otherwise reserve the scaled heading too.
        let low = cx.height < pages + if short { column.side + 20. } else { 100. * scale };
        let changed = self.sidebar.compact != compact;
        if changed && !self.sidebar.collapsed {
            actions.push(NodeGraphAction::AutoWidth);
        }
        self.sidebar.compact = compact;
        if changed && !compact && self.sidebar.page == Page::List {
            self.sidebar.page = Page::Graph;
        }
        // A window without room for the names has the rail alone.
        let by_hand = !short && cx.width >= COMPACT_BREAKPOINT;
        // The list runs to the right edge: the room its scrollbar needs is the margin of its rows.
        let edge = if compact { 0. } else { padding };
        // The page buttons end where the rows of the list do.
        let end = if compact { 0. } else { LIST_GUTTER };
        ui.column()
            .w(width)
            .h(cx.height)
            .pl(padding)
            .pr(padding - edge)
            .py(if short { t.spacing.xsmall } else { inset })
            .gap(if short { 1. } else { 4. })
            .children(|ui| {
                // Both widths share a hit target. Keep it outside scrolling content.
                if by_hand {
                    let label = if compact { words::EXPAND } else { words::COLLAPSE }.to_string();
                    let say = Words { name: &label, description: "", hint: &label };
                    ui.row().w_fill().pr(if compact { 0. } else { TOOLS_INSET }).gap(HEADING_GAP).items_center().children(|ui| {
                        let wide = ui.column();
                        (if compact { wide.w_fill() } else { wide.w(column.end()) }).children(|ui| column.show(ui, |ui| {
                            let fold = icon_button(ui, t, column, IconName::Sidebar, say, false, !blocked);
                            self.sidebar.note(&fold);
                            if fold.clicked() && !blocked {
                                self.sidebar.refocus = compact;
                                if compact {
                                    self.sidebar.width.open(t, &base, cx.width, actions);
                                }
                                actions.push(NodeGraphAction::Collapse(!compact));
                            }
                        }));
                        if !compact {
                            self.sidebar.area.keys |= self.sidebar.tools.search(ui, t, column, blocked);
                        }
                    });
                }
                let mut data = self.row_states(cx);
                let shown = self.shown_workflow(cx.projects, &data);
                if !compact {
                    data.retain(|row| self.sidebar.tools.finds(&row.name));
                }
                let navigation = |ui: &mut Ui<'_>| {
                    if compact {
                        column.show(ui, |ui| self.rail_heading(ui, cx, column, &shown, blocked, actions));
                        if !tight {
                            ui.column().h_fill().children(|_| {});
                        }
                    } else {
                        if self.sidebar.refocus {
                            self.sidebar.rows.0.focus_row(self.current_plan_id());
                            self.sidebar.refocus = false;
                        }
                        // Over the list it is as far from the first row as the rows are from each other.
                        let over = if tight { 0. } else { HEADING_OVER };
                        self.list_heading(ui, cx, column, over, blocked, actions);
                        if self.sidebar.tools.folded() {
                            if !tight {
                                ui.column().h_fill().children(|_| {});
                            }
                            self.list_notes(ui, cx, blocked, actions);
                        } else if tight {
                            ui.column()
                                .w_fill()
                                .h(if guides && scale >= 1.5 { 84. } else { 104. } * scale)
                                .children(|ui| self.workflow_list(ui, cx, &data, blocked, actions));
                        } else {
                            self.workflow_list(ui, cx, &data, blocked, actions);
                        }
                    }
                    if compact {
                        self.setup_disc(ui, t, column, !by_hand, blocked, actions);
                    } else {
                        self.setup_card(ui, t, column, width - padding - LIST_GUTTER, blocked, actions);
                    }
                    if low {
                        ui.column().w_fill().pr(end).children(|ui| self.page_buttons(ui, t, column, compact, blocked, actions));
                    }
                };
                if tight {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(4.).children(navigation);
                    });
                } else {
                    let mut navigation = navigation;
                    navigation(ui);
                }
                if !low {
                    ui.column().w_fill().pr(end).children(|ui| self.page_buttons(ui, t, column, compact, blocked, actions));
                }
                if !compact {
                    let room = t.spacing.small;
                    ui.column().absolute().top(0.).right(-room).w(room).h_fill().children(|ui| {
                        self.sidebar.area.keys |= self.sidebar.width.edge(ui, t, cx.width, (room, cx.height), blocked, actions);
                    });
                }
            });
    }

    pub(crate) fn poll_speaker_names(&mut self, link: &crate::core_link::CoreLink, rt: Option<&crate::RealtimeController>, notices: &mut crate::notices::Notices) {
        let page = &mut self.sidebar.log;
        page.editor.poll(link, rt, notices, &page.log);
    }

    /// Reads what went in and out into the log, whether its page is open or not, up to the core's
    /// line `read`, and takes the notices that came until then, each with the line it came after.
    /// `talk_ai`: whether Talk AI is on, whose answers the log then says it has.
    /// `stopped`: when the user last stopped the speech.
    pub(crate) fn hear(
        &mut self, link: &crate::core_link::CoreLink, read: u64, notices: Vec<(u64, crate::notices::Notice)>, talk_ai: bool, stopped: Option<Instant>,
    ) {
        self.sidebar.log.talk_ai = talk_ai;
        self.sidebar.log.log.poll(link, read, &notices);
        self.sidebar.log.log.speech_stopped(stopped);
        for (_, notice) in notices {
            self.notify(notice);
        }
    }

    /// Draws the bar. Answers its Stop button where it takes a press: it works over a dialog too.
    pub(crate) fn status_bar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        graph: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) -> Option<cpui::Response> {
        let t = cx.theme;
        // Record answers even when a dialog hides the bell and a stop may replace the answer.
        self.hear_answer(cx);
        if ui.is_dialog_open(crate::settings::SIDEBAR_DIALOG) {
            return None;
        }
        let pending = self.stopping(cx);
        let mut bar = ui.theme();
        let growth = bar_growth(t);
        bar.control_height = (32. * growth).round();
        bar.control_height_sm = (28. * growth).round();
        bar.font_size_sm = t.typography.description.clamp(13., 16.);
        let narrow = cx.width < 500.;
        let gap = if narrow { 2. } else { 6. };
        bar.spacing = 4.;
        let icons = icon_buttons(bar, t, bar_icon_side(t));
        // What concerns the open workflow alone is said beside it.
        let workflow = graph && matches!(self.sidebar.page, Page::Graph | Page::List);
        let height = bar_height(t);
        let mut over = None;
        let (stop, row) = ui.with_theme(bar, |ui| {
            ui.row()
                .w_fill()
                .h(height)
                .gap(gap)
                .items_center()
                .bg(t.palette.rail)
                .children_with_response(|ui| {
                    // The bell, the mute and Stop keep their places, whatever is said beside them.
                    let armed = self.sidebar.armed_confirm.clone();
                    let armed_extra = if armed.is_some() { 96. * growth } else { 0. };
                    let buttons = if graph { 3. } else { 2. } * (bar.control_height + gap) + armed_extra;
                    let room = cx.width - 2. * super::EDGE - buttons;
                    let kept = self.state_room(ui, cx, workflow);
                    // Nothing is known of a core that does not answer.
                    let active_workflow = self.sidebar.running.as_ref().or(cx.projects.active.as_ref()).unwrap_or(&cx.projects.default);
                    let lights = if self.sidebar.offline { Default::default() } else { super::lights::Lights::of(cx, active_workflow) };
                    let told = if self.sidebar.offline { None } else { self.bar_told_line(cx, active_workflow, &lights) };
                    let lit = lights.width(t).min(room - kept).max(0.);
                    let room = room - lit - if lights.is_empty() { 0. } else { gap };
                    ui.row().w_fill().justify_end().items_center().children(|ui| {
                        over = self.show_said(ui, cx, workflow, room, told, blocked, actions);
                    });
                    lights.show(ui, cx, &mut self.sidebar, lit, blocked, actions);
                    self.bell(ui, cx, icons, blocked, actions);
                    if graph {
                        let enabled = !blocked && cx.voice_ready && !cx.voice.resume_blocked();
                        if mute_button(ui, t, cx.voice, enabled).changed() {
                            actions.push(NodeGraphAction::ToggleMute);
                        }
                    }
                    let (stop, available, action) = ui.key("bottom-bar-stop", |ui| if let Some(armed) = armed {
                        let is_quit = armed.kind == crate::settings::stop_question::ArmedKind::Quit;
                        let label = if is_quit {
                            astarot_i18n::keys::cpui::safeguard::CONFIRM_QUIT.to_string()
                        } else {
                            flow_text::CONFIRM_STOP_ALL.to_string()
                        };
                        let stop = crate::confirm::armed_button(ui, t, &label, Some(&armed.detail), armed.remaining, true);
                        if armed.focus && self.sidebar.confirming_row.is_none() {
                            ui.focus(&stop);
                        }
                        let available = armed.confirmable && (is_quit || !self.sidebar.offline);
                        let action = if is_quit { NodeGraphAction::ConfirmQuit } else { NodeGraphAction::ConfirmStopAll };
                        (stop, available, action)
                    } else {
                        // A red square alone, with the ground of the other buttons under the pointer.
                        let mut danger = cpui::Theme { muted: icons.muted, ..danger_theme(&icons, t) };
                        let stop_side = danger.control_height;
                        danger.spacing = 0.0;
                        let scope = ng::STOP_SCOPE.to_string();
                        let tip = format!("{}\n{scope}", flow_text::STOP_ALL);
                        let stop = ui.with_theme(danger, |ui| {
                            ui.button("")
                                .w(stop_side)
                                .ghost()
                                .icon(IconName::Stop)
                                .aria_label(tr!(flow_text::STOP_ALL))
                                .aria_description(&scope)
                                .disabled(pending || self.sidebar.offline)
                                .response()
                        });
                        segal_cpui::tooltip(ui, t, &stop, &tip);
                        if std::mem::take(&mut self.sidebar.refocus_stop) && !pending && !self.sidebar.offline {
                            ui.focus(&stop);
                        }
                        (stop, !pending && !self.sidebar.offline, NodeGraphAction::StopAll)
                    });
                    // Modal focus scopes consume ordinary widget clicks. Keep Stop / Quit inline
                    // confirmation reachable across scopes, using the rendered button bounds.
                    let input = ui.input();
                    let pressed = input.pressed && input.pointer.is_some_and(|(x, y)| stop.rect().contains(x, y));
                    if self.sidebar.stop_requested(pressed && available, input.down, input.released, stop.clicked()) && available {
                        actions.push(action);
                    }
                    available.then_some(stop)
                })
        });
        if let Some(line) = over {
            self.show_over(ui, cx, workflow, &line, row.rect(), blocked, actions);
        }
        stop
    }

    fn page_buttons(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        column: Column,
        compact: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let page = |ui: &mut Ui<'_>, icon: IconName, name: astarot_i18n::Key, current: bool| {
            let name = name.to_string();
            let selected = if current { words::SELECTED.to_string() } else { String::new() };
            if compact {
                icon_button(ui, theme, column, icon, Words { name: &name, description: &selected, hint: &name }, current, !blocked)
            } else {
                column.named_button(ui, theme, icon, &name, &selected, current, !blocked)
            }
        };
        let buttons = |ui: &mut Ui<'_>| {
            let in_settings = self.sidebar.page == Page::Settings;
            // The keyboard comes back to the button of the screen that was left. The settings have
            // the same sidebar, but only the graph takes it back.
            let returns = |ui: &mut Ui<'_>, button: &cpui::Response, back: &mut bool| {
                if !blocked && !in_settings && std::mem::take(back) {
                    ui.focus(button);
                }
            };
            let in_log = self.sidebar.page == Page::Log;
            let log = self.sidebar.selection.row(ui, theme, in_log, |ui, moving| {
                page(ui, IconName::History, words::LOG, in_log && !moving)
            });
            returns(ui, &log, &mut self.sidebar.return_log);
            self.sidebar.note(&log);
            if in_log {
                self.sidebar.area.entry = Some(log);
            } else if log.clicked() && !blocked {
                self.sidebar.log.opened();
                self.sidebar.page = Page::Log;
            }
            segal_cpui::separator(ui, theme);
            let models = page(ui, IconName::Cube, words::MODELS, false);
            returns(ui, &models, &mut self.sidebar.return_models);
            self.sidebar.note(&models);
            if models.clicked() && !blocked {
                self.sidebar.return_models = !in_settings;
                actions.push(NodeGraphAction::OpenModelDialog);
            }
            let hotkeys = page(ui, IconName::Keyboard, PageId::Hotkeys.label(), false);
            returns(ui, &hotkeys, &mut self.sidebar.return_hotkeys);
            self.sidebar.note(&hotkeys);
            if hotkeys.clicked() && !blocked {
                if !in_settings {
                    self.sidebar.return_hotkeys = true;
                }
                actions.push(NodeGraphAction::OpenHotkeyList);
            }
            let in_resources = self.sidebar.page == Page::Resources;
            let resources = page(ui, IconName::Layers, words::RESOURCES, in_resources);
            returns(ui, &resources, &mut self.sidebar.return_resources);
            self.sidebar.note(&resources);
            if resources.clicked() && !blocked {
                self.sidebar.return_resources = !in_settings;
                actions.push(NodeGraphAction::OpenResourceDialog);
            }
            let settings = page(ui, IconName::Settings, words::SETTINGS, in_settings);
            returns(ui, &settings, &mut self.sidebar.return_settings);
            self.sidebar.note(&settings);
            for (shown, button) in [(in_resources, resources), (in_settings, settings)] {
                if shown {
                    self.sidebar.area.entry = Some(button);
                }
            }
            if settings.clicked() && !blocked && !in_settings {
                self.sidebar.return_settings = true;
                actions.push(NodeGraphAction::OpenSettings(None));
            }
        };
        if compact {
            column.show(ui, buttons);
        } else {
            ui.column().w_fill().gap(rail::GAP).children(buttons);
        }
    }

    pub(super) fn close_sidebar_page(&mut self) {
        self.sidebar.page = Page::Graph;
    }

    /// The workspace is drawn again after the settings: it opens on the graph.
    pub(super) fn leave_settings(&mut self) {
        if self.sidebar.page == Page::Settings {
            self.sidebar.page = Page::Graph;
        }
    }

    pub(crate) fn open_templates(&mut self) {
        self.close_sidebar_page();
        self.template_dialog.open_dialog();
        self.sidebar.return_plus = true;
    }

    /// The button that adds a workflow: one of the `column` in the rail, one of the heading otherwise.
    pub(super) fn plus(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, column: Column, blocked: bool) -> cpui::Response {
        let empty = cx.projects.saved.is_empty() && self.session.is_none()
            && !self.sidebar.offline && cx.projects.problems.is_empty();
        let hint = if empty { words::EMPTY } else { ng::stage2::NEW_WORKFLOW }.to_string();
        let name = ng::stage2::NEW_WORKFLOW.to_string();
        let hidden = !self.sidebar.compact && !self.sidebar.heading.show_add;
        let add = ui.column().children(|ui| if self.sidebar.compact {
            let say = Words { name: &name, description: &hint, hint: &hint };
            icon_button(ui, cx.theme, column, IconName::Plus, say, false, !cx.projects.busy && !blocked)
        } else {
            // Opacity on the container would remove the button from keyboard traversal.
            let mut colors = tool_buttons(ui, cx.theme, column);
            let plus_side = colors.control_height;
            colors.spacing = 0.0;
            if hidden {
                colors.foreground = colors.foreground.alpha(0.);
                colors.muted_foreground = colors.muted_foreground.alpha(0.);
            }
            let response = ui.with_theme(colors, |ui| {
                ui.button("")
                    .w(plus_side)
                    .icon(IconName::Plus)
                    .ghost()
                    .aria_label(&name)
                    .aria_description(&hint)
                    .disabled(cx.projects.busy || blocked)
                    .response()
            });
            segal_cpui::tooltip(ui, cx.theme, &response, &hint);
            response
        });
        self.sidebar.note(&add);
        if self.sidebar.return_plus && !blocked {
            ui.focus(&add);
            self.sidebar.return_plus = false;
        }
        if add.clicked() && !blocked && !cx.projects.busy {
            self.sidebar.tools.show_all();
            self.open_templates();
        }
        add
    }

    /// What the workflow `id` does, as `item` has it with the changes made to it. `missing` is
    /// whether its file cannot be read.
    pub(super) fn run_state(&self, cx: &NodeGraphContext<'_>, id: u64, item: &Project, missing: bool) -> RunState {
        let projects = cx.projects;
        let observed = Observed {
            default: &projects.default,
            applied: projects.active.as_ref(),
            running: self.sidebar.running.as_ref(),
            audience: cx.audience,
            offline: self.sidebar.offline,
            stop_failed: self.sidebar.unconfirmed || projects.last_stop.is_some_and(|(_, ok)| !ok),
            just_stopped: self.has_stop_receipt(),
        };
        observed.run_state(id, item, missing)
    }

    /// What the row of each workflow says, in the order of the list.
    fn row_states(&self, cx: &NodeGraphContext<'_>) -> Vec<RowState> {
        let projects = cx.projects;
        let mut rows = Vec::new();
        if !projects.default_deleted {
            rows.push((0, &projects.default));
        }
        rows.extend(projects.saved.iter().map(|p| (p.id, p)));
        // The open workflow keeps its row while no file holds it.
        let open = self.session.as_ref();
        let missing = open.filter(|open| open.is_missing()).map(EditSession::id);
        rows.extend(open.filter(|open| open.is_new() || open.is_missing()).map(|open| (open.id(), &open.project)));
        rows.iter()
            .map(|&(id, p)| {
                let missing = missing == Some(id);
                let edited = open.filter(|open| open.id() == id && open.has_unsaved_edits());
                let item = edited.map_or(p, |open| &open.project);
                let name = if id == 0 {
                    words::DEFAULT_NAME.to_string()
                } else {
                    item.name.clone()
                };
                let run = self.run_state(cx, id, item, missing);
                let mut detail = run.detail;
                // The row shows a dot for it.
                if edited.is_some() {
                    detail = format!("{} · {detail}", ng::STATE_DRAFT);
                }
                RowState { id, name, detail, line: run.line, on: run.on, mark: run.mark, unsaved: edited.is_some(), missing, read_only: !p.unresolved.is_empty() }
            })
            .collect()
    }

    /// The workflow the icon of all of them stands for: the one that is on, or the applied one
    /// while it is not known whether that runs.
    fn shown_workflow(&self, projects: &Projects, data: &[RowState]) -> Shown {
        if let Some(row) = data.iter().find(|row| row.on) {
            Shown { mark: row.mark, hint: format!("{}\n{}", row.name, row.detail) }
        } else if self.sidebar.offline || self.sidebar.unconfirmed || projects.last_stop.is_some_and(|(_, ok)| !ok) {
            let applied = projects.active.as_ref().map_or(0, |p| p.id);
            let name = data.iter().find(|row| row.id == applied).map_or("", |row| row.name.as_str());
            Shown { mark: ItemMark::Failed, hint: format!("{name}\n{}", words::UNKNOWN_SHORT) }
        } else {
            Shown { mark: ItemMark::Off, hint: String::new() }
        }
    }

    /// The workflows, a row for each of `data`.
    fn workflow_list(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        data: &[RowState],
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let t = cx.theme;
        let projects = cx.projects;
        let rename = words::RENAME.to_string();
        let duplicate = ng::DUPLICATE_PLAN.to_string();
        let export = ng::share::EXPORT_ITEM.to_string();
        let delete = words::REMOVE.to_string();
        // The default skips rename. Unsaved workflows offer only rename and duplicate.
        let commands = [
            ItemCommand {
                action: Command::Rename,
                label: &rename,
                destructive: false,
            },
            ItemCommand {
                action: Command::Duplicate,
                label: &duplicate,
                destructive: false,
            },
            ItemCommand {
                action: Command::Export,
                label: &export,
                destructive: false,
            },
            ItemCommand {
                action: Command::Delete,
                label: &delete,
                destructive: true,
            },
        ];
        let unknown = words::UNKNOWN.to_string();
        let missing_reason = words::MISSING_SOURCE.to_string();
        let readonly = ng::STATE_READ_ONLY.to_string();
        let items: Vec<_> = data
            .iter()
            .map(|row| ItemRow {
                id: row.id,
                name: &row.name,
                detail: &row.detail,
                on: row.on,
                busy: projects.busy || projects.stopping,
                toggle_disabled_reason: if self.sidebar.offline {
                    Some(unknown.as_str())
                } else if !row.on && row.missing {
                    Some(missing_reason.as_str())
                } else if row.read_only {
                    Some(readonly.as_str())
                } else {
                    None
                },
                commands: &commands[if row.id == 0 {
                    1..4
                } else if is_unsaved_plan_id(row.id) || row.missing {
                    0..2
                } else {
                    0..4
                }],
            })
            .collect();
        self.sidebar.rows.0.context_actions();
        // Beside the graph the marks stand in the column of the sidebar's icons.
        let beside = !self.sidebar.compact;
        let edge = LIST_INSET;
        self.sidebar.rows.0.align_marks(beside.then(|| Column::new(t, edge).center()));
        if data.is_empty() && beside {
            ListTools::show_none(ui, t, Column::new(t, edge).end());
            return self.list_notes(ui, cx, blocked, actions);
        }
        // A dialog over the screen makes this list ignore its events below.
        self.sidebar.rows.0.lock_switches(blocked);
        let mut list_theme = *t;
        list_theme.palette.selected = t.palette.rail.mix(t.palette.selected, 0.48);
        let event = self.sidebar.rows.0.show_with_faces(
            ui,
            &list_theme,
            &items,
            Some(self.current_plan_id()),
            false,
            ItemLabels {
                open: &words::WORKFLOWS.to_string(),
                selected: &words::SELECTED.to_string(),
                pending: &words::PENDING.to_string(),
                menu: &ng::ROW_ACTIONS.to_string(),
                reorder: &words::REORDER.to_string(),
                moving: &words::MOVING.to_string(),
            },
            |index| {
                let row = &data[index];
                let line = (!row.line.is_empty()).then_some(&row.line as &dyn ItemLine);
                let confirmation = self.sidebar.armed_confirm.as_ref()
                    .filter(|_| row.on && self.sidebar.confirming_row == Some(row.id))
                    .map(|armed| armed as &dyn segal_cpui::ItemConfirmation);
                ItemFace { confirmation, mark: Some(row.mark), line, unsaved: row.unsaved, ..ItemFace::default() }
            },
        );
        // The rail opens the list on a page of its own.
        if beside {
            self.sidebar.area.keys |= self.sidebar.rows.0.has_keyboard();
        }
        if !blocked && let Some(mut event) = event {
            if let ItemEvent::Move { id, to } = &mut event
                && beside
                && self.sidebar.tools.narrows()
            {
                let listed: Vec<_> = (!projects.default_deleted).then_some(0).into_iter()
                    .chain(projects.saved.iter().map(|p| p.id)).collect();
                let shown: Vec<_> = data.iter().map(|row| row.id).collect();
                *to = place_among_all(&listed, &shown, *id, *to);
            }
            self.handle_row(ui, projects, event, actions);
            ui.request_repaint();
        }
        self.list_notes(ui, cx, blocked, actions);
    }

    /// What there is to say about the list, under it: also while it is folded.
    fn list_notes(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        let (t, projects) = (cx.theme, cx.projects);
        let edge = if self.sidebar.compact { 0. } else { pane_inset(t) };
        let undo = self.sidebar.undo;
        if self.sidebar.message.is_none() && !undo && projects.problems.is_empty() {
            return;
        }
        ui.column().w_fill().pr(edge).gap(4.).children(|ui| {
            if let Some(key) = self.sidebar.message {
                status_readout(ui, t, ReadoutTone::Warning, &key.to_string());
            }
            let beside = !self.sidebar.compact;
            let mut pressed = |ui: &mut Ui<'_>, words: String| {
                let button = ui.button(words).small().disabled(blocked).response();
                self.sidebar.area.keys |= beside && button.focused();
                button.clicked() && !blocked
            };
            if undo && pressed(ui, tr!(words::UNDO_DELETE).to_string()) {
                actions.push(NodeGraphAction::UndoDelete);
            }
            if self.sidebar.notifications_open {
                return;
            }
            for problem in &projects.problems {
                status_readout(ui, t, ReadoutTone::Warning, problem);
            }
            if !projects.problems.is_empty() && pressed(ui, tr!(words::RETRY).to_string()) {
                actions.push(NodeGraphAction::ReloadWorkflows);
            }
        });
    }

    /// What the rail has in place of the heading: the icon of the list, with its "+" and its menu.
    fn rail_heading(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, column: Column, shown: &Shown, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        let ((list, add), both) = ui.column().w(column.side).gap(rail::GAP).children_with_response(|ui| {
            let list = self.rail_list(ui, cx.theme, column, shown, blocked);
            (list, self.plus(ui, cx, column, blocked))
        });
        self.list_menu(ui, cx, [&both, &add, &list], &list, blocked, actions);
    }

    /// The rail's one icon for all workflows, with the mark of the one that is on. It opens the
    /// list, and leads from there and from the other screens back to the graph.
    fn rail_list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, column: Column, shown: &Shown, blocked: bool) -> cpui::Response {
        let name = words::WORKFLOWS.to_string();
        let listed = self.sidebar.page == Page::List;
        let current = listed;
        let selected = words::SELECTED.to_string();
        let says: Vec<_> = [current.then_some(selected.as_str()), Some(shown.hint.as_str())]
            .into_iter().flatten().filter(|part| !part.is_empty()).collect();
        let hint = if shown.hint.is_empty() { &name } else { &shown.hint };
        let say = Words { name: &name, description: &says.join("\n"), hint };
        let turn = segal_cpui::mark_turn(ui, theme, shown.mark);
        let open = self.sidebar.selection.row(ui, theme, current, |ui, moving| {
            column.button(ui, theme, say, current && !moving, !blocked, |p, ink| {
                rail::paint_workflows(p, theme, (shown.mark, turn), ink, theme.palette.rail)
            })
        });
        self.sidebar.note(&open);
        // F6 enters at the workflow list on both the graph and the list, even
        // though only the button for the current screen is highlighted.
        if self.sidebar.page.shows_workflows() {
            self.sidebar.area.entry = Some(open);
        }
        // While the list is open, it stands on a page of its own and keeps its own focus.
        let asked = if listed { open.clicked() } else { self.sidebar.rows.0.folded(ui, &open, Some(self.current_plan_id())) };
        if asked && !blocked {
            self.sidebar.message = None;
            if listed {
                self.sidebar.page = Page::Graph;
            } else {
                self.sidebar.page = Page::List;
                self.sidebar.rows.0.focus_row(self.current_plan_id());
            }
            ui.request_repaint();
        }
        open
    }

    pub(super) fn sidebar_page(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        compact: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) -> bool {
        self.sidebar.page_entry = None;
        if self.sidebar.page == Page::Graph {
            return false;
        }
        let theme = cx.theme;
        if self.sidebar.page == Page::Log {
            // Escape closes an open entry before it leaves the page.
            if !blocked && !self.sidebar.log.close_details(ui) && ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
                self.sidebar.return_log = true;
                self.sidebar.page = Page::Graph;
                ui.request_repaint();
            }
            self.sidebar.page_entry = self.sidebar.log.show(ui, theme, blocked);
            return true;
        }
        let inset = pane_inset(theme);
        // What scrolls runs to the pane's lower edge, as on a settings page.
        let foot = if self.sidebar.page == Page::List { inset } else { 0. };
        let pane = ui.column().fill().px(inset).pt(inset).pb(foot).gap(theme.spacing.medium);
        pane.bg(theme.palette.canvas).rounded(theme.radii.group).children(|ui| {
            // One column for the name and the cards, as wide as a settings page's.
            let column = |ui: &mut Ui<'_>, fill: bool, body: &mut dyn FnMut(&mut Ui<'_>)| {
                let outer = if fill { ui.scroll().fill().items_center() } else { ui.column().w_fill().items_center() };
                outer.children(|ui| {
                    let width = segal_cpui::setting_content_max_width(theme);
                    let foot = if fill { 2. * inset } else { 0. };
                    ui.column().w_fill().max_w(width).pb(foot).gap(theme.spacing.medium).children(|ui| body(ui));
                });
            };
            let resources = self.sidebar.page == Page::Resources;
            let mut back = false;
            column(ui, false, &mut |ui| {
                // As high as the row with a page's name in the settings, which has a button.
                let height = ui.theme().control_height_sm;
                ui.row().w_fill().min_h(height).gap(theme.spacing.small).items_center().children(|ui| {
                    if resources {
                        ui.heading(words::RESOURCES.to_string())
                            .w_fill()
                            .text_size(theme.typography.title)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.palette.text);
                    }
                    // The rows of the sidebar lead from the resources back to the graph.
                    if !resources {
                        let button = ui.button(ng::BACK_TO_GRAPH.to_string()).icon(IconName::ArrowLeft).small().response();
                        self.sidebar.page_entry = Some(button);
                        back = button.clicked();
                    }
                });
            });
            if !blocked && (back || ui.input().preedit.is_empty() && ui.take_key(Key::Escape)) {
                self.sidebar.return_resources = self.sidebar.page == Page::Resources;
                self.sidebar.page = Page::Graph;
                return;
            }
            match self.sidebar.page {
                Page::Resources => column(ui, true, &mut |ui| self.sidebar.page_entry = self.resource_cards(ui, cx, blocked, actions)),
                Page::List if compact => {
                    let data = self.row_states(cx);
                    self.workflow_list(ui, cx, &data, blocked, actions);
                }
                _ => {}
            }
        });
        true
    }
}

pub(crate) fn route_enabled(default: &Project, project: &Project, id: &str) -> bool {
    default.routes.get(id).on && project.routes.get(id).on
}

fn captions_live(default: &Project, project: &Project, listening: bool, ocr: bool) -> bool {
    (listening && route_enabled(default, project, "speaker_caption"))
        || (ocr && route_enabled(default, project, "ocr_caption"))
}

impl LiveAudienceSummary {
    /// Adds what could not start or stopped with an error, as the voice pipeline has it.
    pub(crate) fn tell_failures(&mut self, snap: &crate::RealtimeSnapshot) {
        self.failed.extend(snap.tts_start_error.map(|why| (Feature::Tts, why.to_string())));
        if snap.phase == crate::RealtimePhase::Error {
            let why = snap.last_error.clone().unwrap_or_else(|| astarot_i18n::keys::realtime::SWITCH_FAILED.to_string());
            self.failed.push((Feature::MicInput, why));
        }
    }

    /// Always pass the applied project, never an editor draft.
    pub fn read(
        controller: &crate::RealtimeController,
        project: &Project,
        recording_files: Option<u64>,
    ) -> Self {
        use astarot_core::config::keys;
        let mut summary = Self {
            recording_files,
            ..Self::default()
        };
        let core = controller.backend().core();
        // The default workflow runs without the outputs that wait for consent, which its settings
        // may have on.
        let running = core.running_workflow();
        let project = running.as_ref().unwrap_or(project);
        summary.recording_phrase = core.recording_phrase();
        // Running feature order from `Core::running_features`:
        // [translation, mic_input, listening, chat_reading, tts, rvc]
        let active = core.running_features();
        let mic_on = active[1];
        let listening_on = active[2];
        let ocr_on = active[3];
        let tts_on = active[4];
        let rvc_on = active[5];
        let send_to_chatbox = core.config().read(keys::SEND_MESSAGE_TO_VRC);
        let overlay = core.config().overlay();
        summary.captions_off = !(overlay.desktop || overlay.small_log || overlay.large_log);
        summary.chatbox_off = !send_to_chatbox;
        let default = core.default_project();
        let enabled = |id: &str| route_enabled(&default, project, id);
        let mic_chatbox_route_on = enabled("mic_chatbox");
        summary.mic_live = mic_on;
        summary.mic_captions_live = mic_on && core.captions_take(astarot_core::controller::messages::plan::node_values::TextSource::Mic) && {
            let snap = controller.snapshot();
            snap.caption_overlay_available && snap.caption_overlay_enabled && snap.caption_overlay_note.is_none()
        };
        summary.translation_live = active[0];
        summary.talk_live = core.talk_ai_active();
        summary.avatar_link_live = project.graph.nodes.iter().any(|node| node.kind == "core.avatar_link")
            && core.avatar_link_enabled();
        summary.manual_chat_live =
            core.manual_chat_active() && send_to_chatbox && enabled("chat_chatbox");
        let mic_chatbox_live = mic_on && send_to_chatbox && mic_chatbox_route_on;
        summary.mic_chatbox_live = mic_chatbox_live;
        summary.tts_live = tts_on;
        summary.rvc_live = rvc_on;
        if mic_chatbox_live || summary.manual_chat_live {
            summary.active_routes.push(words::CHAT.to_string());
        }
        if tts_on || rvc_on {
            let (virtual_mic, local) = core.voice_output_routes();
            if virtual_mic {
                summary.virtual_mic_live = true;
                summary.active_routes.push(words::VOICE.to_string());
            }
            if local {
                summary.local_speaker_live = true;
                summary.active_routes.push(words::SPEAKER.to_string());
            }
        }
        // A live processor with no confirmed output is not evidence of privacy.
        if ((tts_on || rvc_on) && !summary.local_speaker_live && !summary.virtual_mic_live)
            || summary.talk_live
            || (mic_on && !mic_chatbox_live)
        {
            summary.active_routes.push(words::UNCERTAIN.to_string());
        }
        summary.listening_live = listening_on;
        summary.speaker_app_waiting = core.speaker_app_waiting().map(|app| app.display_label().to_owned());
        summary.ocr_live = ocr_on;
        if summary.mic_captions_live || (!summary.captions_off && captions_live(&default, project, listening_on, ocr_on)) {
            summary.captions_live = true;
            summary.active_routes.push(words::CAPTIONS.to_string());
        }
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stop_deduplicates_its_own_release_but_accepts_an_independent_click() {
        let mut bar = Sidebar::default();
        assert!(bar.stop_requested(true, true, false, false));
        assert!(!bar.stop_requested(false, true, false, false));
        assert!(!bar.stop_requested(false, false, true, true));
        assert!(bar.stop_requested(false, false, false, true));
        assert!(!bar.stop_requested(false, true, false, false));
        assert!(bar.stop_requested(false, false, true, true));
    }

    #[test]
    fn the_sidebar_folds_below_a_window_size_and_by_hand() {
        let shown = super::rail::tests::Shown::new((1280., 720.), 100);
        let (theme, mut view) = (shown.0.theme, shown.0.view);
        let folds = |view: &NodeGraphView, width, height| view.sidebar_folds(&theme, &theme.to_cpui_theme(), width, height);
        assert!(folds(&view, 1280., 720.));
        view.sidebar.collapsed = false;
        for (width, height, folded) in [(680., 380., false), (679., 380., true), (680., 379., true), (1280., 720., false)] {
            assert_eq!(folds(&view, width, height), folded, "{width}x{height}");
        }
    }

    #[test]
    fn the_name_of_an_open_workflow_that_is_not_saved_counts_for_the_width() {
        let mut shown = super::rail::tests::Shown::new((1280., 720.), 100);
        let saved = shown.0.view.sidebar.width.needs.name;
        let mut project = shown.0.projects.default.duplicate("A new workflow with a much longer name".into());
        project.id = 9;
        shown.0.view.session = Some(super::super::EditSession::open(project));
        shown.frames(2);
        assert!(shown.0.view.sidebar.width.needs.name > saved, "{saved}");
    }

    #[test]
    fn captions_require_a_running_source_and_both_route_switches() {
        let mut default = super::super::tests::sample_projects().default;
        let mut project = default.clone();
        for (route, listening) in [("speaker_caption", true), ("ocr_caption", false)] {
            for (live, saved) in [(false, true), (true, false), (true, true), (false, false)] {
                default.routes.get_mut(route).unwrap().on = live;
                project.routes.get_mut(route).unwrap().on = saved;
                assert_eq!(captions_live(&default, &project, listening, !listening), live && saved);
                assert!(!captions_live(&default, &project, false, false));
            }
        }
    }

    #[test]
    fn a_capture_outside_the_nodes_is_named_instead_of_counted_as_theirs() {
        use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = super::super::tests::sample_projects().default;
        project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        let idle = LiveAudienceSummary::default();
        let capturing = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
        let detail = |project: &Project, audience: &LiveAudienceSummary| {
            capture_detail(project, audience, compute_live_node_ids(project, audience).len())
        };
        // The speech recognition page can capture even with all workflow nodes off.
        for node in &mut project.graph.nodes {
            node.settings.insert("enabled".into(), false.into());
        }
        assert_eq!(detail(&project, &idle), "マイクは収音していません  0/4 ノードが動作中");
        assert_eq!(detail(&project, &capturing), "ノード外で収音中");
        // A microphone node alone does not recognize speech: its count stays beside the capture.
        project.graph.set_node_enabled("tpl.mic", true).unwrap();
        assert_eq!(detail(&project, &capturing), "ノード外で収音中  1/4 ノードが動作中");
        // Switched-on nodes account for the capture, and the count is the cards shown as running.
        for id in ["tpl.asr", "tpl.caption"] {
            project.graph.set_node_enabled(id, true).unwrap();
        }
        assert_eq!(detail(&project, &capturing), "収音中  3/4 ノードが動作中");
        assert_eq!(detail(&project, &idle), "マイクは収音していません  0/4 ノードが動作中");
        let live = compute_live_node_ids(&project, &capturing);
        let cards = search::build_node_catalog_with_state(&project, &project.config_summary, false, &BTreeSet::new(), &live);
        assert_eq!(cards.iter().filter(|card| card.card_state == catalog::NodeCardState::Running).count(), 3);
    }

    #[test]
    fn resource_measurements_stay_on_the_page_but_preview_refusals_reach_the_graph() {
        use astarot_core::controller::PreviewMemoryRefusal::*;
        use cpui::{App, Context, Offscreen};
        let _lang = astarot_i18n::testing::use_language("ja");
        struct Host(NodeGraphView, Projects);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::lilac(), projects: &self.1,
                    voice: &VoiceState::default(), voice_ready: true,
                    audience: &LiveAudienceSummary::default(), io: None, width: 1280., height: 720.,
                });
            }
        }
        let mut host = Host(NodeGraphView::new(), super::super::tests::sample_projects());
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        let mut target = Offscreen::new(1280., 720., 1.).unwrap();
        let unknown = astarot_i18n::keys::resource_usage::state::MEASURING.to_string();
        for (page, refusal, missing, low) in [
            (Page::Graph, None, false, false),
            (Page::Resources, None, true, false),
            (Page::Graph, Some(Unavailable), false, false),
            (Page::Graph, Some(Insufficient), false, true),
            (Page::Resources, Some(Insufficient), true, true),
            (Page::Graph, None, false, false),
        ] {
            host.0.sidebar.page = page;
            host.0.preview_refusal = refusal;
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            let tree = ctx.accessibility();
            let has = |s: &str| tree.nodes.iter().any(|(_, n)| [n.label(), n.value(), n.description()]
                .into_iter().flatten().any(|label| label.contains(s)));
            assert_eq!(has(&unknown), missing, "{:?} {refusal:?}", host.0.sidebar.page);
            assert_eq!(has("6.5 GiB"), low);
            if let Some(reason) = refusal { assert!(has(&preview_notice(reason))); }
        }
    }

    #[test]
    fn a_phrase_recording_or_a_voice_without_a_confirmed_destination_counts_as_live() {
        assert!(LiveAudienceSummary { recording_phrase: true, ..Default::default() }.any_live());
        assert!(LiveAudienceSummary { tts_live: true, ..Default::default() }.any_live());
    }
}

impl NodeGraphViewState {
    pub(super) fn handle_row(
        &mut self,
        ui: &mut Ui<'_>,
        projects: &Projects,
        event: ItemEvent<u64, Command>,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        self.sidebar.message = None;
        let item = |id| {
            if id == self.current_plan_id() {
                return self.current_project(projects);
            }
            projects.saved.iter().find(|p| p.id == id).unwrap_or(&projects.default).clone()
        };
        match event {
            ItemEvent::Open => {
                self.sidebar.page = Page::List;
                self.sidebar.rows.0.focus_row(self.current_plan_id());
            }
            ItemEvent::Select(id) => self.open_workflow(id),
            ItemEvent::Toggle { id, on } => {
                if on {
                    actions.push(NodeGraphAction::StartWorkflow(id, Box::new(item(id)), None));
                } else {
                    self.sidebar.rows.0.finish_toggle(id);
                    if self.sidebar.confirming_row == Some(id) && let Some(armed) = &self.sidebar.armed_confirm {
                        if armed.confirmable {
                            actions.push(NodeGraphAction::ConfirmStopAll);
                        }
                    } else {
                        self.sidebar.confirming_row = Some(id);
                        actions.push(NodeGraphAction::StopAll);
                    }
                }
            }
            ItemEvent::Move { id, to } => {
                let mut ids: Vec<_> = projects.saved.iter().map(|p| p.id).collect();
                let offset = usize::from(!projects.default_deleted);
                if let Some(from) = ids.iter().position(|&v| v == id)
                    && (offset..offset + ids.len()).contains(&to)
                {
                    ids.remove(from);
                    ids.insert(to - offset, id);
                    actions.push(NodeGraphAction::Reorder(ids));
                } else {
                    self.sidebar.message = Some(words::FIXED);
                }
            }
            ItemEvent::Command { id, action } => {
                let project = item(id);
                match action {
                    Command::Duplicate => {
                        let other = (id != self.current_plan_id()).then_some(id);
                        self.ask_to_leave(Leaving::Duplicate(other));
                    }
                    Command::Rename => self.sidebar.prompt = Some(Prompt::Rename(id, project.name)),
                    Command::Export => {
                        // What is saved: the edits are not in a file yet.
                        let saved = projects.saved.iter().find(|p| p.id == id).unwrap_or(&projects.default).clone();
                        actions.push(NodeGraphAction::Files(FileAction::Preview(Box::new(saved.clone()))));
                        self.sidebar.prompt = Some(Prompt::Export(Box::new(saved)));
                    }
                    Command::Delete => {
                        if (id != 0 && id == self.current_plan_id())
                            || self.sidebar.running.as_ref().is_some_and(|p| p.id == id)
                            || projects.active.as_ref().is_some_and(|p| p.id == id)
                            || !project.unresolved.is_empty()
                        {
                            self.sidebar.message = Some(words::PROTECTED);
                        } else {
                            self.sidebar.prompt = Some(Prompt::Delete(Box::new(project)));
                        }
                    }
                }
                if self.sidebar.prompt.is_some() {
                    ui.open_dialog(DIALOG);
                }
            }
        }
    }

    /// Takes the answers of the file pickers. Call it in every frame of the main window, whatever
    /// screen it shows.
    pub(crate) fn collect_paths(&mut self, ui: &mut Ui<'_>) {
        self.sidebar.share.collect(ui);
        self.sidebar.files.collect(ui);
    }

    pub(crate) fn workflow_dialog_open(&self) -> bool {
        self.sidebar.prompt.is_some()
    }

    pub(super) fn workflow_dialog(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        match self.sidebar.prompt.take() {
            Some(Prompt::Start(id, request)) => self.ask_to_start(ui, cx, id, request, actions),
            Some(Prompt::Rename(id, name)) => self.ask_for_name(ui, cx, id, name),
            Some(Prompt::Delete(project)) => self.ask_to_delete(ui, cx, project, actions),
            Some(Prompt::Import) => {
                let done = self.sidebar.share.import(ui, cx, DIALOG, actions);
                self.end_share(ui, done, Prompt::Import);
            }
            Some(Prompt::Export(project)) => {
                let edited = project.id == self.current_plan_id() && (self.has_unsaved_edits() || self.settings.has_draft());
                let done = self.sidebar.share.export(ui, cx, DIALOG, &project, edited, actions);
                self.end_share(ui, done, Prompt::Export(project));
            }
            Some(Prompt::Files(opened)) => {
                if !opened {
                    ui.open_dialog(DIALOG);
                }
                let done = self.sidebar.files.show(ui, cx, DIALOG, actions);
                self.end_share(ui, done, Prompt::Files(true));
            }
            None => {}
        }
    }

    /// Shows the row of the workflow `id`, with the keyboard on it.
    pub(super) fn show_workflow_row(&mut self, id: u64) {
        self.sidebar.rows.0.focus_row(id);
    }

    pub(super) fn ask_for_import(&mut self, ui: &mut Ui<'_>) {
        self.sidebar.prompt = Some(Prompt::Import);
        ui.open_dialog(DIALOG);
    }

    /// Opens the dialog of the files in the next frame of the main window, unless it asks something
    /// else already.
    pub(crate) fn ask_for_files(&mut self) {
        self.sidebar.prompt.get_or_insert(Prompt::Files(false));
    }

    fn end_share(&mut self, ui: &mut Ui<'_>, done: bool, prompt: Prompt) {
        if done {
            ui.close_dialog(DIALOG);
            ui.request_repaint();
        } else {
            self.sidebar.prompt = Some(prompt);
        }
    }

    fn ask_to_start(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        id: u64,
        request: Box<StartPrompt>,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let name = |p: &Project| if p.name.is_empty() { words::DEFAULT_NAME.to_string() } else { p.name.clone() };
        let after = name(&request.starting);
        let question = match &request.stopping {
            Some(_) => flow_text::SWITCH_TITLE.to_string(),
            None => after.clone(),
        };
        let mut choice = None;
        segal_cpui::dialog(ui, cx.theme, DIALOG, &question, |ui| {
            let theme = cx.theme;
            if let Some(before) = &request.stopping {
                segal_cpui::view!(ui, theme, {
                    <row class="w-full items-center gap-sm">
                        {
                            for (label, value) in [(flow_text::SWITCH_STOP, name(before)), (flow_text::SWITCH_START, after)] {
                                if label == flow_text::SWITCH_START {
                                    segal_cpui::view!(ui, theme, {
                                        <text>{"→"}</text>
                                    });
                                }
                                segal_cpui::view!(ui, theme, {
                                    <col class="w-full p-sm gap-xs bg-surface rounded-control">
                                        <text class="text-description text-secondary">{label.to_string()}</text>
                                        <text class="w-full">{value}</text>
                                    </col>
                                });
                            }
                        }
                    </row>
                });
            }
            if request.dirty {
                ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(segal_cpui::tint_over(theme.palette.warning_tint, theme.palette.surface)).rounded(theme.radii.control).children(|ui| {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{tr!(words::UNSAVED)}</text>
                    });
                });
            }
            crate::confirm::answers(ui, theme, |ui| {
                let cancel = ui.button(tr!(words::CANCEL)).ghost().response();
                ui.focus_on_open(&cancel);
                if cancel.clicked() {
                    choice = Some(StartChoice::Cancel);
                }
                let start = if request.dirty { words::USE_SAVED } else { words::START };
                let button = ui.button(start.to_string());
                let button = if request.dirty { button.outline() } else { button.primary() };
                if button.disabled(request.saved.is_none()).clicked() {
                    choice = Some(StartChoice::UseSaved);
                }
                if request.dirty && ui.button(tr!(words::SAVE_START)).primary().clicked() {
                    choice = Some(StartChoice::SaveAndStart);
                }
            });
        });
        if choice.is_some() || !ui.is_dialog_open(DIALOG) {
            ui.close_dialog(DIALOG);
            let starting = Box::new(request.starting.clone());
            actions.push(NodeGraphAction::StartWorkflow(id, starting, Some((request, choice.unwrap_or(StartChoice::Cancel)))));
            ui.request_repaint();
        } else {
            self.sidebar.prompt = Some(Prompt::Start(id, request));
        }
    }

    fn ask_for_name(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, id: u64, mut name: String) {
        let mut done = false;
        segal_cpui::dialog(ui, cx.theme, DIALOG, &words::RENAME_WORKFLOW.to_string(), |ui| {
            let input = ui.text_input(&mut name).aria_label(tr!(words::RENAME)).w_fill().response();
            segal_cpui::focus_when_shown(ui, &input);
            let taken = workflow_name::is_taken(&name, &cx.projects.saved, self.session.as_ref(), Some(id));
            let refusal = workflow_name::refusal(&name, taken);
            if let Some(refusal) = refusal {
                ui.text(refusal.to_string()).w_fill();
            }
            crate::confirm::answers(ui, cx.theme, |ui| {
                done = ui.button(tr!(words::CANCEL)).outline().clicked();
                if ui.button(tr!(words::RENAME)).primary().disabled(refusal.is_some()).clicked() {
                    let name = name.trim().to_owned();
                    if id == self.current_plan_id() {
                        self.rename_current_plan(name);
                        self.sidebar.page = Page::Graph;
                    } else {
                        self.ask_to_leave(Leaving::Rename { id, name });
                    }
                    done = true;
                }
            });
        });
        if done || !ui.is_dialog_open(DIALOG) {
            ui.close_dialog(DIALOG);
            self.sidebar.rows.0.focus_row(id);
            ui.request_repaint();
        } else {
            self.sidebar.prompt = Some(Prompt::Rename(id, name));
        }
    }

    fn ask_to_delete(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        project: Box<Project>,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let name = if project.id == 0 { words::DEFAULT_NAME.to_string() } else { project.name.clone() };
        let question = tr!(words::DELETE_QUESTION, name = &name).to_string();
        let id = project.id;
        if crate::confirm::ask(ui, cx.theme, DIALOG, &question, Some(&words::DELETED.to_string()), &words::REMOVE.to_string()) {
            actions.push(NodeGraphAction::DeleteWorkflow(project));
        } else if ui.is_dialog_open(DIALOG) {
            self.sidebar.prompt = Some(Prompt::Delete(project));
            return;
        }
        self.sidebar.rows.0.focus_row(id);
        ui.request_repaint();
    }

    pub(crate) fn sync_workflows(&mut self, controller: &crate::RealtimeController) {
        let core = controller.backend().core();
        self.sidebar.running = core.running_workflow();
        self.sidebar.collapsed = core
            .config()
            .read(astarot_core::config::keys::WORKFLOW_SIDEBAR_COLLAPSED);
        self.sidebar.width.sync(core.config().read(astarot_core::config::keys::WORKFLOW_SIDEBAR_WIDTH));
    }

    pub(crate) fn run_workflow_action(
        &mut self,
        ui: &mut Ui<'_>,
        action: NodeGraphAction,
        controller: &crate::RealtimeController,
        flow: &mut crate::io_flow::IoFlow,
    ) {
        let core = controller.backend().core();
        self.sidebar.message = None;
        match action {
            NodeGraphAction::AutoWidth => {
                let _ = core.set_sidebar_collapsed(SidebarChange::Automatic);
                return;
            }
            NodeGraphAction::SidebarWidth(width) => {
                if core.set_sidebar_width(width).is_err() {
                    self.sidebar.message = Some(words::SAVE_FAILED);
                }
            }
            NodeGraphAction::Collapse(value) => {
                if core
                    .set_sidebar_collapsed(SidebarChange::Manual(value))
                    .is_err()
                {
                    self.sidebar.message = Some(words::SAVE_FAILED);
                }
            }
            NodeGraphAction::Reorder(ids) => {
                if core.reorder_workflows(&ids).is_err() {
                    self.sidebar.message = Some(words::CHANGED);
                }
            }
            NodeGraphAction::DeleteWorkflow(p) => {
                if core.delete_workflow(&p).is_ok() {
                    if p.id == 0 && self.current_plan_id() == 0 {
                        let projects = flow.projects(controller, true);
                        if let Some(first) = projects.saved.first() {
                            self.open_plan(first.id, &projects);
                        }
                    }
                    self.sidebar.undo = true;
                    self.sidebar.message = Some(words::DELETED);
                    self.sidebar.rows.0.focus_row(self.current_plan_id());
                } else {
                    self.sidebar.message = Some(words::CHANGED);
                }
            }
            NodeGraphAction::UndoDelete => {
                self.sidebar.undo = false;
                match core.undo_delete_workflow() {
                    Ok(p) => self.sidebar.rows.0.focus_row(p.id),
                    Err(_) => self.sidebar.message = Some(words::EXPIRED),
                }
            }
            NodeGraphAction::StartWorkflow(id, project, answer) => {
                let choice = answer.as_ref().map(|(prompt, c)| (prompt.as_ref(), *c));
                let result = flow.start_workflow(controller, *project, choice);
                if let Ok(StartResult::Confirm(prompt)) = result {
                    self.sidebar.prompt = Some(Prompt::Start(id, prompt));
                    ui.open_dialog(DIALOG);
                    ui.request_repaint();
                    return;
                }
                self.sidebar.rows.0.finish_toggle(id);
                match result {
                    Ok(StartResult::Ready(p))
                        if choice.is_some_and(|(_, c)| c == StartChoice::SaveAndStart) =>
                    {
                        let saved = p.id;
                        self.on_saved_project(id, *p);
                        self.sidebar.rows.0.focus_switch(saved);
                    }
                    Err(_) => {
                        self.sidebar.message = Some(words::CHANGED);
                        self.sidebar.rows.0.focus_row(id);
                    }
                    _ => self.sidebar.rows.0.focus_switch(id),
                }
            }
            _ => unreachable!(),
        }
        flow.refresh_library();
        ui.request_repaint();
    }
}

pub(super) fn report_text(report: Option<StopReport>) -> String {
    let mut text = words::REPORT.to_string();
    if let Some(result) = report {
        for (key, state) in report_items(result) {
            text.push_str(&format!("
{}　{}", key, state_label(state)));
        }
    } else {
        text.push_str(&flow_text::STOP_FAILED.to_string());
    }
    text
}

pub(super) fn report_items(report: StopReport) -> [(astarot_i18n::Key, StopState); 5] {
    [
        (words::ROUTES, report.routes),
        (words::DOWNLOADS, report.downloads),
        (words::SERVERS, report.speech_servers),
        (words::TRANSLATION, report.translation),
        (words::CONNECTIONS, report.connections),
    ]
}

pub(super) fn state_label(state: StopState) -> astarot_i18n::Key {
    match state {
        StopState::Stopped => words::STOPPED,
        StopState::StillRunning => words::ACTIVE_RETRY,
        StopState::Unconfirmed => words::UNKNOWN_RETRY,
    }
}

impl NodeGraphViewState {
    pub(crate) fn setup_card_result(&mut self, ok: bool) {
        if !ok {
            self.sidebar.message = Some(words::SAVE_FAILED);
        }
    }

    /// How far the setup is, as the bar draws it, and its next step in words.
    fn setup_words(progress: &crate::setup_progress::SetupProgress) -> (String, String) {
        use crate::setup_progress::SetupStepId;
        use astarot_i18n::keys::cpui::first_run as first;
        let next = progress.next_step().map_or_else(
            || first::STATE_READY.to_string(),
            |step| {
                let name = match step.id {
                    SetupStepId::Models => first::STEP_MODELS,
                    SetupStepId::Device => first::STEP_DEVICE,
                    SetupStepId::Vrchat => first::STEP_VRCHAT,
                    SetupStepId::Captions => first::STEP_CAPTIONS,
                };
                format!("{name}  {}", crate::first_run::step_status_label(step.status))
            },
        );
        (tr!(first::PROGRESS, done = progress.completed, total = progress.total).to_string(), next)
    }

    /// The setup in the rail: a disc with the next step in its hint. `closes` adds the way to put
    /// it away, for a window without room for the open sidebar, which has it otherwise.
    fn setup_disc(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        column: Column,
        closes: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let Some(progress) = &self.sidebar.setup else {
            return;
        };
        let (title, next) = Self::setup_words(progress);
        let side = icon_side(theme);
        column.show(ui, |ui| {
            if closes {
                let name = words::CLOSE_SETUP.to_string();
                let say = Words { name: &name, description: "", hint: &name };
                let close = icon_button(ui, theme, column, IconName::Close, say, false, !blocked);
                self.sidebar.area.keys |= close.focused();
                if close.clicked() && !blocked {
                    actions.push(NodeGraphAction::SetupCard(true));
                }
            }
            let (name, says) = (words::CHECKLIST.to_string(), format!("{title}\n{next}"));
            let hint = format!("{}\n{next}", ng::SETUP_SHORT);
            let say = Words { name: &name, description: &says, hint: &hint };
            let open = column.button(ui, theme, say, false, !blocked, |p, ink| {
                rail::paint_setup(p, theme, side, (progress.completed, progress.total), ink);
            });
            self.sidebar.area.keys |= open.focused();
            if open.clicked() && !blocked {
                actions.push(NodeGraphAction::Checklist);
            }
        });
    }

    /// The setup in the open sidebar: how far it is, which unfolds what to do next and the way to
    /// put the card away. Folded it is the disc of the rail as a picture, the bar, the count and
    /// the arrow, and its hint says what they are of. The links are at most `room` wide.
    fn setup_card(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        column: Column,
        room: f32,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let Some(progress) = &self.sidebar.setup else {
            return;
        };
        let (title, next) = Self::setup_words(progress);
        let hint = format!("{}\n{next}", ng::SETUP_SHORT);
        // The disc stands over the icons and the bar over the names of the buttons below, and the
        // arrow under that of the list.
        let side = icon_side(theme);
        let (left, names) = (column.center() - side / 2., column.names(theme));
        let mut open = self.sidebar.setup_open;
        let mut closed = false;
        let mut keys = false;
        let ((meter, arrow), row) = ui.row().w_fill().pr(TOOLS_INSET).children(|ui| {
            let disabled_opacity = ui.theme().disabled_opacity;
            let line = ui.row().w_fill().h(column.side).pl(left).gap(names - left - side).items_center();
            let line = line.rounded(theme.radii.control).when(!blocked, |line| line.hover(|style| style.bg(theme.palette.surface)));
            line.children_with_response(|ui| {
                let steps = (progress.completed, progress.total);
                let disc_ink = if blocked { theme.palette.secondary_text.alpha(disabled_opacity) } else { theme.palette.secondary_text };
                ui.canvas(side, side).pointer_events_none().paint(|p| rail::paint_setup(p, theme, side, steps, disc_ink));
                let meter = ui.column().w_fill().when(blocked, |c| c.opacity(disabled_opacity)).children(|ui| {
                    segal_cpui::step_meter(ui, theme, &title, progress.completed, progress.total)
                });
                let base = tool_buttons(ui, theme, column);
                let arrow = ui.with_theme(base, |ui| ui.row().gap(TOOLS_GAP).children(|ui| {
                    if open {
                        let name = words::CLOSE_SETUP.to_string();
                        let (style, side) = crate::icon_square(ui, false);
                        let close = ui.with_theme(style, |ui| {
                            ui.button("").w(side).ghost().icon(IconName::Close).disabled(blocked)
                                .aria_label(&name).response()
                        });
                        segal_cpui::tooltip(ui, theme, &close, &name);
                        (closed, keys) = (close.clicked(), close.focused());
                    }
                    let side = column.tool_side(ui);
                    let icon = if open { IconName::ChevronUp } else { IconName::ChevronDown };
                    let icon_ink = if blocked { base.foreground.alpha(disabled_opacity) } else { base.foreground };
                    ui.stack().w(side).h(side).items_center().justify_center().children(|ui| {
                        ui.icon(icon).size(icon_side(theme)).text_color(icon_ink);
                        // CPUI's own button draws no more than the focus ring here: the row is its face.
                        let unpainted = cpui::Theme { muted: base.muted.alpha(0.), secondary: base.secondary.alpha(0.), ..base };
                        // The key keeps the keyboard on the arrow when the button before it comes and goes.
                        ui.with_theme(unpainted, |ui| ui.key("unfold-setup", |ui| ui.column().w(side).children(|ui| {
                            ui.toggle(&mut open, "").self_stretch().disabled(blocked).aria_label(&title).aria_description(&next).response()
                        })))
                    })
                }));
                (meter, arrow)
            })
        });
        if !blocked && (row.clicked() || meter.clicked()) && !arrow.clicked() && !closed {
            open = !open;
            ui.focus(&arrow);
        }
        self.sidebar.area.keys |= keys || arrow.focused();
        // Over the row: beside it stand the tools of the graph.
        if !blocked {
            segal_cpui::tooltip(ui, theme, if arrow.focused() { &arrow } else { &row }, &hint).side(cpui::Side::Top);
        }
        if closed && !blocked {
            open = false;
            actions.push(NodeGraphAction::SetupCard(true));
        }
        if open && self.sidebar.setup_open {
            let checklist = words::CHECKLIST.to_string();
            let mut links: Vec<_> = Self::setup_shortcut(progress).into_iter().collect();
            links.push((CardLink { label: checklist.clone(), name: checklist, why: next }, NodeGraphAction::Checklist));
            let (action, keys) = card_links(ui, theme, (names, room), blocked, links);
            self.sidebar.area.keys |= keys;
            actions.extend(action.filter(|_| !blocked));
        }
        if open != self.sidebar.setup_open && !blocked {
            self.sidebar.setup_open = open;
            ui.request_repaint();
        }
    }

    /// The way to the setting the feature to prepare next waits for.
    fn setup_shortcut(progress: &crate::setup_progress::SetupProgress) -> Option<(CardLink, NodeGraphAction)> {
        let item = progress.next_feature()?;
        let why = crate::first_run::feature_status_words(item).unwrap_or_else(|| crate::first_run::step_status_label(item.status));
        let setting = |label: astarot_i18n::Key, name: astarot_i18n::Key, id| (label.to_string(), name.to_string(), NodeGraphAction::OpenSetting(id));
        let (label, name, target) = match item.block.as_ref().map(|b| b.reason.as_str()) {
            Some("asr_engine") => setting(ng::SETUP_ENGINE, ng::SETUP_ENGINE_NAME, "transcription.engine"),
            Some("asr_models") => setting(ng::SETUP_ASR_MODELS, ng::SETUP_ASR_MODELS_NAME, "transcription.downloads"),
            Some(crate::setup_progress::ASR_DOWNLOADING) => setting(ng::SETUP_ASR_DOWNLOAD, ng::SETUP_ASR_MODELS_NAME, "transcription.downloads"),
            Some("translation_model") => setting(ng::SETUP_TRANSLATION_MODEL, ng::SETUP_TRANSLATION_MODEL_NAME, "translation.downloads"),
            Some("translation_downloading") =>
                setting(ng::SETUP_TRANSLATION_DOWNLOAD, ng::SETUP_TRANSLATION_MODEL_NAME, "translation.downloads"),
            // The page as a whole is what is left to name.
            _ => {
                let page = item.target.label().to_string();
                (tr!(ng::SETUP_OPEN_PAGE, page = &page).to_string(), page, NodeGraphAction::OpenCommonSettings(Some(item.target)))
            }
        };
        Some((CardLink { label, name, why }, target))
    }
}

/// A link of the open setup card. `label` says what it does, `name` stands there where the sidebar
/// has no room for that, and `why` is read after them.
struct CardLink {
    label: String,
    name: String,
    why: String,
}

/// The links of the open setup card under each other. Returns what the one that was pressed leads
/// to, and whether one of them has the keyboard.
/// Their words start `left` from the edge of what the sidebar holds, which is `room` wide, or all
/// of them closer to it where one needs that.
fn card_links<T>(ui: &mut Ui<'_>, theme: &SegalTheme, (left, room): (f32, f32), blocked: bool, links: Vec<(CardLink, T)>) -> (Option<T>, bool) {
    let mut style = ui.theme();
    style.control_height_sm = style.control_height_sm.min(36.);
    style.font_size_sm = style.font_size_sm.min(18.);
    // The paddings do not grow either: the words need the room.
    style.spacing = style.spacing.min(8.);
    let mut colors = *theme;
    if blocked {
        colors.palette.secondary_hover = colors.palette.secondary_hover.alpha(0.);
    }
    ui.with_theme(style, |ui| {
        // As wide as CPUI's small button: the words, the gap, the icon and two paddings.
        let padding = 1.25 * style.spacing;
        let width_of = |words: &str| {
            (ui.font_system().measure(cpui::Font::ui(style.font_size_sm), words) + icon_side(theme) + 0.75 * style.spacing + 2. * padding).ceil()
        };
        let sizes: Vec<_> = links.iter().map(|(link, _)| {
            let width = width_of(&link.label);
            if width > room { (width_of(&link.name), &link.name) } else { (width, &link.label) }
        }).collect();
        let widest = sizes.iter().fold(0_f32, |widest, size| widest.max(size.0));
        let inset = (left - padding).min(room - TOOLS_INSET - widest).max(0.);
        let (mut pressed, mut keys) = (None, false);
        for (i, ((width, shown), (CardLink { label, why, .. }, _))) in sizes.iter().zip(&links).enumerate() {
            let link = ui.row().ml(inset).children(|ui| drawn_button(
                ui,
                &colors,
                ((*width).into(), style.control_height_sm),
                |p| icon_and_words(p, theme, IconName::ChevronRight, false, shown, blocked),
                |ui| {
                    let response = ui.button("").small().ghost().w_fill().disabled(blocked).aria_label(label).aria_description(why).response();
                    if !blocked {
                        segal_cpui::tooltip(ui, theme, &response, format!("{label}\n{why}"));
                    }
                    response
                },
            ));
            keys |= link.focused();
            if link.clicked() && !blocked {
                pressed = Some(i);
            }
        }
        (pressed.and_then(|i| links.into_iter().nth(i)).map(|(_, to)| to), keys)
    })
}

#[cfg(test)]
mod stop_results {
    use super::*;

    #[test]
    fn a_mixed_report_keeps_each_outcome_and_the_two_different_next_steps() {
        let _language = astarot_i18n::testing::use_language("ja");
        use StopState::*;
        let report = StopReport {
            routes: Stopped,
            downloads: StillRunning,
            speech_servers: Unconfirmed,
            translation: Stopped,
            connections: Unconfirmed,
        };
        assert!(!report.complete());
        let description = super::super::bar_notices::waiting_targets(Some(report));
        for key in [words::DOWNLOADS, words::SERVERS, words::CONNECTIONS] {
            assert!(description.contains(&key.to_string()));
        }
        assert_eq!(
            report_items(report).map(|(_, state)| state_label(state)),
            [
                words::STOPPED,
                words::ACTIVE_RETRY,
                words::UNKNOWN_RETRY,
                words::STOPPED,
                words::UNKNOWN_RETRY
            ]
        );
    }

    #[test]
    fn the_bar_tracks_a_disconnect_and_a_pending_retry() {
        use cpui::{App, Context, Offscreen};
        let _lang = astarot_i18n::testing::use_language("en");
        struct Details(NodeGraphView, Projects, LiveAudienceSummary);
        impl App for Details {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let cx = NodeGraphContext {
                    theme: &SegalTheme::lilac(),
                    projects: &self.1,
                    voice: &VoiceState::default(),
                    voice_ready: true,
                    audience: &self.2,
                    io: None,
                    width: 800.,
                    height: 600.,
                };
                self.0.status_bar(ui, &cx, true, false, &mut Vec::new());
            }
        }
        let mut app = Details(NodeGraphView::new(), super::super::tests::sample_projects(), LiveAudienceSummary::default());
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        let mut target = Offscreen::new(800., 600., 1.).unwrap();
        let has = |ctx: &Context, key: astarot_i18n::Key| {
            ctx.accessibility().nodes.iter().any(|(_, n)| n.label().or_else(|| n.value()) == Some(&key.to_string()))
        };
        app.0.sidebar_online(false);
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, words::UNKNOWN));
        app.0.sidebar_online(true);
        let _ = ctx.frame(&mut target, &mut app);
        assert!(!has(&ctx, words::UNKNOWN));
        app.0.sidebar.notifications_open = true;
        app.1.last_stop = Some((1, false));
        app.1.stopping = true;
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, flow_text::STOPPING));
        assert!(!has(&ctx, flow_text::STOP_FAILED));
        app.1.stopping = false;
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, flow_text::STOP_FAILED));

        // The failure is one entry. Three more leave search hidden, four enable it.
        use astarot_i18n::keys::node_graph as ng;
        app.1.problems = (1..=3).map(|i| format!("Problem {i}")).collect();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(!has(&ctx, ng::FILTER_NOTICES));
        app.1.problems.push("Problem 4".into());
        app.0.sidebar.focus_filter = true;
        ctx.set_window_focused(true);
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut app); }
        assert!(has(&ctx, ng::FILTER_NOTICES));
        ctx.input.text = "xyz-no-match".into();
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.text.clear();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, ng::NO_NOTICE_MATCH));
        app.1.problems.pop();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, flow_text::STOP_FAILED));
        assert!(!has(&ctx, ng::FILTER_NOTICES));
    }

    #[test]
    fn mixed_results_keep_all_targets_and_the_stop_button_at_double_scale() {
        use cpui::{App, Context, Offscreen};
        use segal_cpui::{FontConfig, FontStrategy};
        struct Bar {
            view: NodeGraphView,
            projects: Projects,
            theme: SegalTheme,
            width: f32,
            stops: usize,
        }
        impl App for Bar {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let cx = NodeGraphContext {
                    theme: &self.theme,
                    projects: &self.projects,
                    voice: &VoiceState::default(),
                    voice_ready: true,
                    audience: &LiveAudienceSummary {
                        active_routes: [words::CHAT, words::VOICE, words::CAPTIONS, words::SPEAKER]
                            .map(|key| key.to_string())
                            .to_vec(),
                        recording_files: Some(7),
                        ..Default::default()
                    },
                    io: None,
                    width: self.width,
                    height: 176., // 200 px window minus the two 12 px insets.
                };
                let mut actions = Vec::new();
                if self.width == 400. {
                    ui.column().fill().p(12.).children(|ui| actions = self.view.show(ui, &cx));
                } else {
                    self.view.status_bar(ui, &cx, false, false, &mut actions);
                }
                self.stops += actions.iter().filter(|a| matches!(a, NodeGraphAction::StopAll)).count();
                self.projects.stopping = self.stops > 0;
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let fonts = FontConfig {
            strategy: FontStrategy::discover_bundled_in(&[root]),
            ..Default::default()
        }
        .to_cpui_font_set();
        for (width, lang) in [(860., "ja"), (640., "ja"), (400., "ja"), (400., "en")] {
            let _lang = astarot_i18n::testing::use_language(lang);
            let mut host = Bar {
                view: NodeGraphView::new(),
                projects: super::super::tests::sample_projects(),
                theme: SegalTheme::lilac().with_ui_scaling(200),
                width,
                stops: 0,
            };
            host.view.guidance(
                None,
                Some(StopReport {
                    routes: StopState::Stopped,
                    downloads: StopState::StillRunning,
                    speech_servers: StopState::Unconfirmed,
                    translation: StopState::Stopped,
                    connections: StopState::Unconfirmed,
                }),
            );
            let mut ctx = Context::new(host.theme.to_cpui_theme());
            let height = if width == 400. { 200. } else { bar_height(&host.theme) };
            let mut target = Offscreen::with_fonts(width, height, 1., &fonts).unwrap();
            ctx.set_window_focused(true);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            let tree = ctx.accessibility();
            let find = |key: astarot_i18n::Key| {
                tree.nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(&key.to_string()))
                    .unwrap()
            };
            let result = &find(ng::UNREAD_NOTIFICATIONS).1;
            assert!(result.bounds().unwrap().x1 <= find(flow_text::STOP_ALL).1.bounds().unwrap().x0);
            let stop = find(flow_text::STOP_ALL).1.bounds().unwrap();
            assert_eq!(stop.x1, if width == 400. { 388. } else { width as f64 });
            assert_eq!((stop.width(), stop.height()), (38., 38.));
            assert!(find(words::UNCONFIRMED).1.bounds().unwrap().x1 <= result.bounds().unwrap().x0);
            if width == 400. {
                let mute = find(voice_ui::MUTE_ROW).1.bounds().unwrap();
                assert!(result.bounds().unwrap().x1 <= mute.x0 && mute.x1 <= stop.x0);
                assert!(stop.y0 >= 0. && stop.y1 <= 188., "{lang} {stop:?}");
                ctx.input.pointer = Some(((stop.x0 + 22.) as f32, (stop.y0 + 22.) as f32));
                let _ = ctx.frame(&mut target, &mut host);
                (ctx.input.pressed, ctx.input.down) = (true, true);
                let _ = ctx.frame(&mut target, &mut host);
                (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
                let _ = ctx.frame(&mut target, &mut host);
                assert_eq!(host.stops, 1);
                let _ = ctx.frame(&mut target, &mut host);
                let pending = ctx.accessibility();
                let stop_again = pending.nodes.iter().find(|(_, n)| n.label() == Some(&flow_text::STOP_ALL.to_string())).unwrap();
                assert!(stop_again.1.is_disabled());
                assert_eq!(stop_again.1.bounds(), Some(stop));
            }
        }
    }
}
