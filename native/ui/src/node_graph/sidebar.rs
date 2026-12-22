//! Workflow navigation. Selection never changes the applied project or its live routes.
use super::*;
use astarot_core::controller::messages::plan::workflow::{
    SidebarChange, StartChoice, StartPrompt, StartResult, StopReport, StopState,
};
use segal_cpui::{ItemCommand, ItemEvent, ItemFace, ItemLabels, ItemList, ItemMark, ItemRow};

#[derive(Clone, Copy)]
pub(super) enum Command {
    Rename,
    Duplicate,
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
}
const DIALOG: &str = "sidebar-confirm";

/// What a workflow's row says. The words are its tooltip and its accessible name: only the name,
/// the mark and a dot for unsaved changes are drawn.
struct RowState {
    name: String,
    detail: String,
    on: bool,
    mark: ItemMark,
    unsaved: bool,
}

use super::rail::{self, Column, Shown, Words};
use card_frame::draw_kind_icon;
use crate::drawn_button::drawn_button;
use crate::io_flow::{MemoryLine, format_bytes};
use segal_cpui::setting_surface::setting_group;
use cpui::accesskit::Role;
use ng::sidebar as words;

pub(super) const BAR_HEIGHT: f32 = 52.;

/// What the shown workflow keeps of a narrow bar: two steps and its menu.
const WORKFLOW_ROOM: f32 = 150.;

#[derive(Debug, Default, PartialEq)]
enum Page {
    #[default]
    Graph,
    List,
    Resources,
    /// The app's settings, which their host draws beside the sidebar.
    Settings,
}

#[derive(Debug, Default)]
pub(super) struct Sidebar {
    page: Page,
    pub(super) open: Option<u64>,
    pub(super) unconfirmed: bool,
    offline: bool,
    memory: Option<(u64, Option<u64>)>,
    memory_lines: Vec<MemoryLine>,
    rows: Rows,
    pub(super) collapsed: bool,
    pub(super) running: Option<Project>,
    prompt: Option<Prompt>,
    message: Option<astarot_i18n::Key>,
    undo: bool,
    refocus: bool,
    pub(super) compact: bool,
    return_plus: bool,
    return_resources: bool,
    return_settings: bool,
    setup: Option<crate::setup_progress::SetupProgress>,
    report: Option<StopReport>,
    notices: Vec<(std::time::Instant, crate::notices::Notice)>,
    notice_query: String,
    focus_filter: bool,
    report_at: Option<std::time::Instant>,
    fallback_at: Option<std::time::Instant>,
    unread: bool,
    pub(super) notifications_open: bool,
    pub(super) notice_rect: Option<Rect>,
    stopped_on_press: bool,
    pub(super) focus_bell: bool,
}

impl Sidebar {
    pub(super) fn shows_resources(&self) -> bool {
        self.page == Page::Resources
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

fn memory_label(memory: Option<(u64, Option<u64>)>) -> (String, bool) {
    let gib = |n: u64| n as f64 / 1073741824.0;
    match memory {
        None => (words::UNAVAILABLE.to_string(), false),
        Some((used, limit)) => {
            let over = limit.is_some_and(|max| used > max);
            let label = match limit {
                Some(max) => format!("{:.1} / {:.1} GiB", gib(used), gib(max)),
                _ => format!("{:.1} GiB", gib(used)),
            };
            (label, over)
        }
    }
}

/// The side of every icon in the sidebar and in the bottom bar.
const ICON_SIDE: f32 = 20.;

/// The room right of the button that adds a workflow, which puts the plus over the switches.
const PLUS_INSET: f32 = 17.;

/// [`ICON_SIDE`] at the UI size in use. It stops at 24 px, since neither the rail nor the bottom
/// bar grows with the UI, and never goes below its own size.
pub(super) fn icon_side(theme: &SegalTheme) -> f32 {
    (ICON_SIDE * theme.ui_scaling_percent as f32 / 100.).clamp(ICON_SIDE, 24.)
}

/// `base` for buttons that show an icon alone, `side` large. CPUI makes a button's icon 2 px
/// larger than its words would be.
pub(super) fn icon_buttons(base: cpui::Theme, side: f32) -> cpui::Theme {
    let size = side - 2.;
    cpui::Theme { font_size: size, font_size_sm: size, ..base }
}

/// Paints `words` with `icon` before or after them, [`icon_side`] large, in the middle of a small
/// button. CPUI's own button ties the icon's size to that of the words.
fn icon_and_words(p: &mut cpui::Painter<'_>, theme: &SegalTheme, icon: IconName, icon_first: bool, words: &str) {
    let (w, h) = p.size();
    let (size, gap, color) = (p.theme().font_size_sm, 0.75 * p.theme().spacing, p.theme().foreground);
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
    /// Whether the sidebar is a rail of icons in a window this large: folded by the user, or in a
    /// window without room for its names.
    pub(super) fn sidebar_folds(&self, width: f32, height: f32) -> bool {
        self.sidebar.collapsed || width < COMPACT_BREAKPOINT || height < 380.
    }

    /// The width the sidebar leaves to the settings in a window `width` wide.
    pub(crate) fn width_beside_sidebar(&self, theme: &SegalTheme, width: f32, height: f32) -> f32 {
        let side = if self.sidebar_folds(width, height) { rail::WIDTH } else { super::sidebar_width(theme, width) };
        (width - 2. * super::EDGE - side - theme.spacing.small).max(1.)
    }

    /// Draws the sidebar while the settings stand beside it: the same one as beside the graph and
    /// the resources. `cx` has the height of the whole workspace, as [`NodeGraphViewState::show`]
    /// takes it. The host puts it as deep in its containers as that method does, so that the list
    /// keeps its place and the keyboard its button from one screen to the next.
    pub(crate) fn settings_sidebar(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, actions: &mut Vec<NodeGraphAction>) {
        self.sidebar.page = Page::Settings;
        self.ensure_draft(cx.projects);
        self.observe_stop(cx.projects.stopping, cx.projects.last_stop, cx.audience);
        let compact = self.sidebar_folds(cx.width, cx.height);
        let beside = NodeGraphContext { height: (cx.height - BAR_HEIGHT).max(1.), ..*cx };
        self.render_sidebar(ui, &beside, compact, self.workflow_dialog_open(), actions);
    }

    /// Ends the frame of the settings: the dialogs the sidebar opens, and the workflow picked in
    /// it. Returns whether the user went to another screen, which the host then shows.
    pub(crate) fn end_settings(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, actions: &mut Vec<NodeGraphAction>) -> bool {
        self.workflow_dialog(ui, cx, actions);
        if let Some(id) = self.sidebar.open.take() {
            self.switch_plan(id, cx.projects);
        }
        let left = self.sidebar.page != Page::Settings;
        if left {
            // The keyboard is where the user picked the other screen.
            self.sidebar.return_settings = false;
            self.sidebar.return_resources = false;
            ui.request_repaint();
        }
        left
    }

    pub(crate) fn sidebar_memory(&mut self, memory: Option<(u64, Option<u64>)>, lines: &[MemoryLine], online: bool) {
        if self.sidebar.memory_lines != lines {
            self.sidebar.memory_lines = lines.to_vec();
        }
        self.sidebar.memory = if online { memory } else { None };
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
        let inset = pane_inset(t);
        let width = if compact { rail::WIDTH } else { super::sidebar_width(t, cx.width) };
        let short = cx.height < 380.;
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let created = !cx.projects.saved.is_empty() || !self.unsaved_order.is_empty();
        let setup = if self.sidebar.setup.is_some() { 48. } else { 0. };
        // Leave space for a complete row, including its controls, and for the second page button
        // under the first.
        let reserved = 240. + setup;
        let tight = cx.height < reserved * scale;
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
        let padding = if compact { rail::INSET } else { inset };
        let column = Column::new(t, padding);
        // The list runs to the right edge: the room its scrollbar needs is the margin of its rows.
        let edge = if compact { 0. } else { padding };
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
                    column.show(ui, |ui| {
                        if icon_button(ui, t, column, IconName::Sidebar, say, false, true).clicked() && !blocked {
                            self.sidebar.refocus = compact;
                            actions.push(NodeGraphAction::Collapse(!compact));
                        }
                    });
                }
                let navigation = |ui: &mut Ui<'_>| {
                    if compact {
                        column.show(ui, |ui| {
                            self.workflow_list(ui, cx, Some(column), blocked, actions);
                            self.plus(ui, cx, Some(column), blocked);
                        });
                        if !tight {
                            ui.column().h_fill().children(|_| {});
                        }
                    } else {
                        // The name starts over the icons of the column, and the plus ends over the
                        // switches of the rows.
                        let from = column.center() - icon_side(t) / 2.;
                        ui.row().w_fill().pl(from).pr(PLUS_INSET).items_center().children(|ui| {
                            ui.text(if scale > 1.4 {
                                words::LIST.to_string()
                            } else {
                                words::WORKFLOWS.to_string()
                            })
                            .when(tight, |heading| {
                                heading.text_size(t.typography.description.max(12.))
                            })
                            .w_fill()
                            .text_color(t.palette.secondary_text);
                            if self.sidebar.refocus {
                                self.sidebar.rows.0.focus_row(self.current_plan_id);
                                self.sidebar.refocus = false;
                            }
                            self.plus(ui, cx, None, blocked);
                        });
                        if tight {
                            ui.column()
                                .w_fill()
                                .h(if created && scale >= 1.5 { 84. } else { 104. } * scale)
                                .children(|ui| self.workflow_list(ui, cx, None, blocked, actions));
                        } else {
                            self.workflow_list(ui, cx, None, blocked, actions);
                        }
                    }
                    ui.column().w_fill().pr(edge).gap(4.).children(|ui| {
                        self.setup_card(ui, t, column, compact, !(compact && by_hand), created, blocked, actions);
                    });
                };
                if tight {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(4.).children(navigation);
                    });
                } else {
                    let mut navigation = navigation;
                    navigation(ui);
                }
                self.page_buttons(ui, t, column, blocked, actions);
            });
    }

    pub(crate) fn notify(&mut self, notice: crate::notices::Notice) {
        let now = std::time::Instant::now();
        if notice.key == "/run/translation_compute_device_fallback" {
            self.sidebar.fallback_at = Some(now);
        }
        self.sidebar.notices.insert(0, (now, notice));
        self.sidebar.notices.truncate(32);
        self.sidebar.unread = true;
    }

    fn output_mute(ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        let voice = cx.voice;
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
        let mut colors = icon_buttons(ui.theme(), icon_side(cx.theme));
        if muted || uncertain {
            colors.secondary = segal_cpui::tint_over(cx.theme.palette.warning_tint, cx.theme.palette.surface);
            colors.foreground = cx.theme.palette.state_warning;
            colors.muted_foreground = colors.foreground;
        }
        let enabled = !blocked && cx.voice_ready && !voice.resume_blocked();
        let mut pressed = muted;
        let response = ui.with_theme(colors, |ui| {
            ui.toggle(&mut pressed, "").icon(icon).icon_only()
                .aria_label(&name).aria_description(&description).tooltip(&tip)
                .disabled(!enabled).response()
        });
        if enabled && response.changed() {
            actions.push(NodeGraphAction::ToggleMute);
        }
    }

    pub(crate) fn status_bar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        graph: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let t = cx.theme;
        let pending = self.stop_pending || cx.projects.stopping;
        let failed = self.sidebar.unconfirmed
            || cx.projects.last_stop.is_some_and(|(_, ok)| !ok)
            || self.sidebar.report.is_some_and(|report| !report.complete());
        let report = self.sidebar.report.filter(|_| !pending);
        let mut bar = ui.theme();
        bar.control_height = 44.;
        bar.control_height_sm = 40.;
        bar.font_size_sm = t.typography.description.max(13.);
        // Leave room for the bell, output mute and Stop.
        let narrow = cx.width < 500.;
        if narrow {
            bar.font_size_sm = 14.;
        } else if cx.width < 800. {
            bar.font_size_sm = bar.font_size_sm.min(16.);
        }
        // Keep the fixed-height stop row within the window even at double scale.
        let tight_gap = t.spacing.xsmall.min(if narrow { 2. } else { 4. });
        let gap = t.spacing.small.min(8.);
        bar.spacing = tight_gap;
        let icons = icon_buttons(bar, icon_side(t));
        // The words start under the icons of the sidebar.
        let left = Column::new(t, 0.).center() - icon_side(t) / 2.;
        // Save would look like the settings' own on their page, which keeps every change by itself.
        let workflow = graph && matches!(self.sidebar.page, Page::Graph | Page::List);
        let edge = if narrow { tight_gap } else { gap };
        ui.with_theme(bar, |ui| {
            ui.row()
                .w_fill()
                .h(BAR_HEIGHT)
                .pl(left)
                .gap(edge)
                .items_center()
                .bg(t.palette.rail)
                .children(|ui| {
                    let warning = failed || self.sidebar.offline;
                    let status = if self.sidebar.offline {
                        Some((words::UNKNOWN_SHORT, words::UNKNOWN))
                    } else if pending {
                        let short = if cx.width < 800. { astarot_i18n::keys::voice_ui::TOPBAR_STOPPING } else { flow_text::STOPPING };
                        Some((short, flow_text::STOPPING))
                    } else if failed {
                        Some((words::STOP_UNCONFIRMED, words::UNCONFIRMED))
                    } else if cx.audience.recording_phrase {
                        // No card stands for this recording.
                        Some((flow_text::RECORDING_NOW, flow_text::RECORDING_NOW))
                    } else if self.has_stop_receipt() {
                        Some((words::STOPPED, ng::EMERGENCY_STOPPED_BANNER))
                    } else if let Some(left) = self.sidebar.fallback_at
                        .and_then(|at| std::time::Duration::from_secs(12).checked_sub(at.elapsed())) {
                        ui.request_repaint_after(left);
                        Some((ng::NOTICE_CPU, ng::NOTICE_CPU))
                    } else if !cx.audience.mic_live && self.sidebar.running.as_ref().is_some_and(super::has_mic_recognition) {
                        Some((ng::MIC_IDLE, ng::MIC_IDLE))
                    } else {
                        None
                    };
                    // The bell, the mute and Stop keep their places, whatever is said beside them.
                    let said = status.map_or(0., |(short, _)| {
                        ui.font_system().measure(cpui::Font::ui(bar.font_size_sm), &short.to_string()) + edge
                    });
                    let room = cx.width - 2. * super::EDGE - left - 3. * (44. + edge) - said - edge;
                    // Nothing is known of a core that does not answer.
                    let lights = if self.sidebar.offline { Default::default() } else { super::lights::Lights::of(cx.audience) };
                    let lit = lights.width(t).min(room - if workflow { WORKFLOW_ROOM } else { 0. }).max(0.);
                    if workflow {
                        let room = room - lit - edge;
                        // Over an open sidebar the steps start under the tools of the graph.
                        let start = (!self.sidebar.compact)
                            .then(|| super::sidebar_width(t, cx.width) + t.spacing.small + pane_inset(t) - left);
                        self.workflow_bar(ui, cx, room, start, blocked, actions);
                    }
                    ui.row().w_fill().justify_end().items_center().overflow_hidden().children(|ui| {
                        let Some((short, full)) = status else { return };
                        ui.text(short.to_string())
                            .truncate()
                            .aria_role(Role::Status)
                            .aria_label(full.to_string())
                            .when(full == words::UNCONFIRMED, |text| text.aria_description(tr!(flow_text::STOP_FAILED)))
                            .text_size(bar.font_size_sm)
                            .text_color(if warning {
                                t.palette.state_warning
                            } else {
                                t.palette.text
                            });
                    });
                    lights.show(ui, t, lit);
                    self.sidebar.notice_rect = None;
                    let label = if self.sidebar.unread { ng::UNREAD_NOTIFICATIONS } else { ng::NOTIFICATIONS }.to_string();
                    let bell = ui.with_theme(icons, |ui| {
                        segal_cpui::notification_button(ui, t, &label, self.sidebar.unread, self.sidebar.notifications_open)
                    });
                    if !blocked && std::mem::take(&mut self.sidebar.focus_bell) { ui.focus(&bell); }
                    if bell.clicked() && !blocked { self.sidebar.notifications_open = !self.sidebar.notifications_open; self.sidebar.notice_query.clear(); }
                    if self.sidebar.notifications_open && !blocked {
                        self.sidebar.unread = false;
                        let r = bell.rect();
                        let w = (cx.width - 32.).clamp(180., 460.);
                        let empty = report.is_none() && !failed && self.sidebar.notices.is_empty();
                        let desired = if empty { 168. * (t.ui_scaling_percent as f32 / 100.).max(1.) } else { 388. };
                        let h = (r.y - 16.).clamp(72., desired);
                        let rect = cpui::Rect::new((r.x + r.w - w).max(4.), (r.y - h - 8.).max(0.), w, h);
                        self.sidebar.notice_rect = Some(rect);
                        ui.overlay(cpui::Place::At(rect.x, rect.y))
                            .w(w).h(h).bg(t.palette.surface_elevated).rounded(t.radii.control).children(segal_cpui::on_raised(t, |ui| {
                            ui.column().fill().p(pane_inset(t)).gap(gap).children(|ui| {
                                let query = self.sidebar.notice_query.trim().to_lowercase();
                                let matches = |text: &str| text.to_lowercase().contains(&query);
                                let show_report = (report.is_some() || (failed && !pending))
                                    && matches(&report_text(report));
                                let count = self.sidebar.notices.iter().filter(|(_, n)| matches(&n.text)).count()
                                    + usize::from(show_report);
                                let close = segal_cpui::compact_controls::list_header(ui, t, &ng::NOTIFICATIONS.to_string(),
                                    &tr!(ng::LIST_COUNT, count = count).to_string(), &ng::CLOSE_NOTIFICATIONS.to_string());
                                let hint = ng::FILTER_NOTICES.to_string();
                                let field = segal_cpui::compact_controls::list_input(ui, &mut self.sidebar.notice_query, &hint, &hint);
                                if bell.clicked() {
                                    // Focus after the unread bell changes its accessible name.
                                    self.sidebar.focus_filter = true;
                                    ui.request_repaint();
                                } else if std::mem::take(&mut self.sidebar.focus_filter) {
                                    ui.focus(&field);
                                }
                                if field.changed() { ui.request_repaint(); }
                                if close.clicked() || (ui.input().preedit.is_empty() && ui.take_key(Key::Escape)) {
                                    self.sidebar.notifications_open = false;
                                    self.sidebar.focus_bell = true;
                                }
                                ui.request_repaint_after(std::time::Duration::from_secs(60));
                                ui.scroll().fill().children(|ui| {
                                    ui.column().w_fill().gap(gap).children(|ui| {
                                        if count == 0 {
                                            let reason = if query.is_empty() { ng::NO_NOTIFICATIONS } else { ng::NO_NOTICE_MATCH };
                                            ui.text(reason.to_string());
                                        }
                                        if show_report {
                                            if let Some(at) = self.sidebar.report_at { timestamp(ui, t, at); }
                                            ui.text(tr!(words::REPORT)).aria_description(report_caption(report).1);
                                            if let Some(result) = report {
                                                for (key,state) in report_items(result) {
                                                    let color = if state == StopState::Stopped { t.palette.text } else { t.palette.state_warning };
                                                    ui.text(format!("{}　{}",key,state_label(state))).w_fill().text_color(color);
                                                }
                                            } else {
                                                ui.text(tr!(flow_text::STOP_FAILED)).w_fill().text_color(t.palette.state_warning);
                                            }
                                        }
                                        for (at, notice) in &self.sidebar.notices {
                                            if !matches(&notice.text) { continue; }
                                            timestamp(ui, t, *at);
                                            let color = match notice.tone {
                                                crate::notices::NoticeTone::Failed => t.palette.state_failed,
                                                crate::notices::NoticeTone::Warning => t.palette.state_warning,
                                                _ => t.palette.text,
                                            };
                                            ui.text(&notice.text).text_color(color).w_fill();
                                        }
                                        if query.is_empty() && !self.sidebar.notices.is_empty() && ui.button(tr!(ng::CLEAR_NOTIFICATIONS)).ghost().clicked() {
                                            self.sidebar.notices.clear();
                                        }
                                    });
                                });
                            });
                        }));
                    }
                    if graph {
                        Self::output_mute(ui, cx, blocked, actions);
                    }
                    // A red square alone, with the ground of the other buttons under the pointer.
                    let danger = cpui::Theme { muted: icons.muted, ..danger_theme(&icons, t) };
                    let scope = ng::STOP_SCOPE.to_string();
                    let tip = format!("{}\n{scope}", flow_text::STOP_ALL);
                    let stop = ui.with_theme(danger, |ui| {
                        ui.button("")
                            .ghost()
                            .icon(IconName::Stop)
                            .icon_only()
                            .w(44.)
                            .aria_label(tr!(flow_text::STOP_ALL))
                            .aria_description(&scope)
                            .tooltip(&tip)
                            .disabled(pending || self.sidebar.offline)
                            .response()
                    });
                    // Modal focus scopes consume ordinary widget clicks. Keep only
                    // Stop reachable across scopes, using the rendered button bounds.
                    let input = ui.input();
                    let pressed = input.pressed && input.pointer.is_some_and(|(x, y)| stop.rect().contains(x, y));
                    let available = !pending && !self.sidebar.offline;
                    if self.sidebar.stop_requested(pressed && available, input.down, input.released, stop.clicked()) && available {
                        actions.push(NodeGraphAction::StopAll);
                    }
                });
        });
    }

    /// The resources and the settings, one above the other in the column of the fold button: folding
    /// the sidebar moves neither.
    fn page_buttons(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        column: Column,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        column.show(ui, |ui| {
            let in_settings = self.sidebar.page == Page::Settings;
            let page = |ui: &mut Ui<'_>, icon: IconName, name: String, current: bool| {
                let selected = if current { words::SELECTED.to_string() } else { String::new() };
                icon_button(ui, theme, column, icon, Words { name: &name, description: &selected, hint: &name }, current, true)
            };
            let in_resources = self.sidebar.page == Page::Resources;
            let resources = page(ui, IconName::Layers, words::RESOURCES.to_string(), in_resources);
            if !blocked && !in_settings && std::mem::take(&mut self.sidebar.return_resources) {
                ui.focus(&resources);
            }
            if resources.clicked() && !blocked {
                self.sidebar.page = Page::Resources;
            }
            let settings = page(ui, IconName::Settings, ng::COMMON_SETTINGS.to_string(), in_settings);
            if !blocked && !in_settings && std::mem::take(&mut self.sidebar.return_settings) {
                ui.focus(&settings);
            }
            if settings.clicked() && !blocked && !in_settings {
                self.sidebar.return_settings = true;
                actions.push(NodeGraphAction::OpenCommonSettings(Some(
                    PageId::Appearance,
                )));
            }
        });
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

    fn plus(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, rail: Option<Column>, blocked: bool) {
        let empty = cx.projects.saved.is_empty() && self.unsaved_order.is_empty()
            && self.missing_draft_ids(cx.projects).is_empty()
            && !self.sidebar.offline && cx.projects.problems.is_empty();
        let hint = if empty { words::EMPTY } else { ng::stage2::NEW_WORKFLOW }.to_string();
        let name = ng::stage2::NEW_WORKFLOW.to_string();
        let add = if let Some(column) = rail {
            let say = Words { name: &name, description: &hint, hint: &hint };
            icon_button(ui, cx.theme, column, IconName::Plus, say, false, !cx.projects.busy)
        } else {
            ui.with_theme(icon_buttons(ui.theme(), icon_side(cx.theme)), |ui| {
                ui.button("")
                    .icon(IconName::Plus)
                    .icon_only()
                    .small()
                    .ghost()
                    .aria_label(&name)
                    .aria_description(&hint)
                    .tooltip(&hint)
                    .disabled(cx.projects.busy)
                    .response()
            })
        };
        if self.sidebar.return_plus && !blocked {
            ui.focus(&add);
            self.sidebar.return_plus = false;
        }
        if add.clicked() && !blocked && !cx.projects.busy {
            self.open_templates();
        }
    }

    /// The workflows: a row for each, or in the `rail` the one icon they share.
    fn workflow_list(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        rail: Option<Column>,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let t = cx.theme;
        let projects = cx.projects;
        let active = projects.active.as_ref().unwrap_or(&projects.default);
        let live = compute_live_node_ids(active, cx.audience);
        let mut rows = vec![(0, &projects.default)];
        rows.extend(projects.saved.iter().map(|p| (p.id, p)));
        let missing = self.missing_draft_ids(projects);
        rows.extend(missing.iter().map(|&id| (id, &self.drafts[&id].project)));
        rows.extend(
            self.unsaved_order
                .iter()
                .filter_map(|id| self.drafts.get(id).map(|d| (*id, &d.project))),
        );
        let data: Vec<_> = rows
            .iter()
            .map(|&(id, p)| {
                let draft = self.drafts.get(&id).filter(|d| d.is_dirty() || missing.binary_search(&id).is_ok());
                let item = draft.map_or(p, |d| &d.project);
                let name = if id == 0 {
                    words::DEFAULT_NAME.to_string()
                } else {
                    item.name.clone()
                };
                let applied = id == projects.active.as_ref().map_or(0, |p| p.id);
                // A runtime snapshot takes precedence over the applied workflow fallback.
                let current = self.sidebar.running.as_ref()
                    .or_else(|| cx.audience.any_live().then_some(active))
                    .filter(|current| current.id == id);
                let running = !self.sidebar.offline && current.is_some();
                let differs = running && current.is_some_and(|current| current != item);
                let count = item.graph.nodes.len();
                let problem = if missing.binary_search(&id).is_ok() {
                    Some((words::MISSING_SOURCE, ItemMark::Attention))
                } else if differs {
                    Some((words::DIFFERENT, ItemMark::Attention))
                } else if !item.unresolved.is_empty() {
                    Some((ng::STATE_READ_ONLY, ItemMark::Attention))
                } else if self.sidebar.offline
                    || (applied
                        && !running
                        && (self.sidebar.unconfirmed
                            || projects.last_stop.is_some_and(|(_, ok)| !ok)))
                {
                    Some((words::UNKNOWN_SHORT, ItemMark::Unknown))
                } else {
                    None
                };
                let mark = match problem {
                    Some((_, mark)) => mark,
                    None if !running => ItemMark::Off,
                    None if live.is_empty() => ItemMark::Stopped,
                    None => ItemMark::Running,
                };
                let mut detail = problem.map(|(words, _)| words.to_string()).unwrap_or_else(|| if running {
                    if applied && super::has_mic_recognition(active) {
                        capture_detail(active, cx.audience, live.len())
                    } else {
                        tr!(words::LIVE, live = live.len(), count = active.graph.nodes.len()).to_string()
                    }
                } else {
                    tr!(words::OFF, count = count).to_string()
                });
                // The row shows a dot for it.
                if let Some(draft) = draft {
                    let source = draft.recovered_from.as_ref()
                        .map(|(_, source)| format!("{}  ", tr!(flow_text::RECOVERED_DRAFT, source = source)));
                    detail = format!("{} · {}{detail}", ng::STATE_DRAFT, source.unwrap_or_default());
                }
                RowState { name, detail, on: running, mark, unsaved: draft.is_some() }
            })
            .collect();
        if let Some(column) = rail {
            let shown = if let Some(row) = data.iter().find(|row| row.on) {
                Shown { mark: row.mark, hint: format!("{}\n{}", row.name, row.detail) }
            } else if self.sidebar.offline || self.sidebar.unconfirmed || projects.last_stop.is_some_and(|(_, ok)| !ok) {
                let applied = projects.active.as_ref().map_or(0, |p| p.id);
                let name = rows.iter().position(|&(id, _)| id == applied).map_or("", |at| data[at].name.as_str());
                Shown { mark: ItemMark::Unknown, hint: format!("{name}\n{}", words::UNKNOWN_SHORT) }
            } else {
                Shown { mark: ItemMark::Off, hint: String::new() }
            };
            self.rail_list(ui, t, column, &shown, blocked);
            return;
        }
        let rename = words::RENAME.to_string();
        let duplicate = ng::DUPLICATE_PLAN.to_string();
        let delete = words::REMOVE.to_string();
        let commands = [
            ItemCommand {
                action: Command::Duplicate,
                label: &duplicate,
                destructive: false,
            },
            ItemCommand {
                action: Command::Rename,
                label: &rename,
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
        let items: Vec<_> = rows
            .iter()
            .zip(&data)
            .map(|(&(id, p), row)| ItemRow {
                id,
                name: &row.name,
                detail: &row.detail,
                on: row.on,
                busy: projects.busy || projects.stopping,
                toggle_disabled_reason: if self.sidebar.offline {
                    Some(unknown.as_str())
                } else if !row.on && missing.binary_search(&id).is_ok() {
                    Some(missing_reason.as_str())
                } else if !p.unresolved.is_empty() {
                    Some(readonly.as_str())
                } else {
                    None
                },
                commands: &commands[..if id == 0 {
                    1
                } else if is_unsaved_plan_id(id) || missing.binary_search(&id).is_ok() {
                    2
                } else {
                    3
                }],
            })
            .collect();
        self.sidebar.rows.0.context_actions();
        // Beside the graph the marks stand in the column of the sidebar's icons.
        let beside = !self.sidebar.compact;
        let edge = pane_inset(t);
        self.sidebar.rows.0.align_marks(beside.then(|| Column::new(t, edge).center()));
        // A dialog over the screen makes this list ignore its events below.
        self.sidebar.rows.0.lock_switches(blocked);
        let event = self.sidebar.rows.0.show_with_faces(
            ui,
            t,
            &items,
            Some(self.current_plan_id),
            false,
            ItemLabels {
                open: &words::WORKFLOWS.to_string(),
                selected: &words::SELECTED.to_string(),
                pending: &words::PENDING.to_string(),
                menu: &ng::ROW_ACTIONS.to_string(),
                reorder: &words::REORDER.to_string(),
                moving: &words::MOVING.to_string(),
            },
            |index| ItemFace { mark: Some(data[index].mark), unsaved: data[index].unsaved, ..ItemFace::default() },
        );
        if !blocked && let Some(event) = event {
            self.handle_row(ui, projects, event, actions);
            ui.request_repaint();
        }
        let undo = self.sidebar.undo;
        if self.sidebar.message.is_none() && !undo && projects.problems.is_empty() {
            return;
        }
        ui.column().w_fill().pr(if beside { edge } else { 0. }).gap(4.).children(|ui| {
            if let Some(key) = self.sidebar.message {
                status_readout(ui, t, ReadoutTone::Warning, &key.to_string());
            }
            if undo && ui.button(tr!(words::UNDO_DELETE)).small().clicked() && !blocked {
                actions.push(NodeGraphAction::UndoDelete);
            }
            for problem in &projects.problems {
                status_readout(ui, t, ReadoutTone::Warning, problem);
            }
            if !projects.problems.is_empty()
                && ui.button(tr!(words::RETRY)).small().response().clicked()
                && !blocked
            {
                actions.push(NodeGraphAction::ReloadWorkflows);
            }
        });
    }

    /// The rail's one icon for all workflows, with the mark of the one that is on. It opens the
    /// list, and leads from there and from the other screens back to the graph.
    fn rail_list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, column: Column, shown: &Shown, blocked: bool) {
        let name = words::WORKFLOWS.to_string();
        let listed = self.sidebar.page == Page::List;
        let current = !matches!(self.sidebar.page, Page::Resources | Page::Settings);
        let selected = words::SELECTED.to_string();
        let says: Vec<_> = [current.then_some(selected.as_str()), Some(shown.hint.as_str())]
            .into_iter().flatten().filter(|part| !part.is_empty()).collect();
        let hint = if shown.hint.is_empty() { &name } else { &shown.hint };
        let say = Words { name: &name, description: &says.join("\n"), hint };
        let side = icon_side(theme);
        let open = column.button(ui, theme, say, current, true, |p, ink| {
            p.icon(IconName::List, rail::icon_box(p, side), ink);
            rail::paint_mark(p, theme, shown.mark);
        });
        // While the list is open, it stands on a page of its own and keeps its own focus.
        let asked = if listed { open.clicked() } else { self.sidebar.rows.0.folded(ui, &open, Some(self.current_plan_id)) };
        if asked && !blocked {
            self.sidebar.message = None;
            if listed {
                self.sidebar.page = Page::Graph;
            } else {
                self.sidebar.page = Page::List;
                self.sidebar.rows.0.focus_row(self.current_plan_id);
            }
            ui.request_repaint();
        }
    }

    pub(super) fn sidebar_page(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        compact: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) -> bool {
        if self.sidebar.page == Page::Graph {
            return false;
        }
        let theme = cx.theme;
        let inset = pane_inset(theme);
        // What scrolls runs to the pane's lower edge, as on a settings page.
        let foot = if self.sidebar.page == Page::List { inset } else { 0. };
        let pane = ui.column().fill().px(inset).pt(inset).pb(foot).gap(theme.spacing.medium);
        pane.bg(theme.palette.canvas).rounded(super::PANE_RADIUS).children(|ui| {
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
                        back = ui.button(ng::BACK_TO_GRAPH.to_string()).icon(IconName::ArrowLeft).small().clicked();
                    }
                });
            });
            if !blocked && (back || ui.input().preedit.is_empty() && ui.take_key(Key::Escape)) {
                self.sidebar.return_resources = self.sidebar.page == Page::Resources;
                self.sidebar.page = Page::Graph;
                return;
            }
            match self.sidebar.page {
                Page::Resources => column(ui, true, &mut |ui| self.resource_cards(ui, cx, blocked, actions)),
                Page::List if compact => self.workflow_list(ui, cx, None, blocked, actions),
                _ => {}
            }
        });
        true
    }

    /// What the GPU memory holds now, and the way to each node of the open workflow.
    fn resource_cards(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        use astarot_i18n::keys::cpui::resources as text;
        let theme = cx.theme;
        let p = theme.palette;
        let small = theme.typography.description;
        setting_group(ui, theme, &text::SECTION_VRAM.to_string(), |ui| {
            ui.column().w_fill().py(theme.spacing.small).gap(theme.spacing.small).children(|ui| {
                let (usage, over) = memory_label(self.sidebar.memory);
                ui.row().w_fill().flex_wrap().gap(theme.spacing.small).items_center().children(|ui| {
                    ui.text(usage)
                        .mono()
                        .text_size(theme.typography.display)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if over { p.state_warning } else { p.text });
                    if let Some((_, limit)) = self.sidebar.memory {
                        let words = if limit.is_some() { text::USED_OF_LIMIT } else { text::USED };
                        ui.text(words.to_string()).text_size(small).text_color(p.secondary_text);
                    }
                });
                if let Some((used, Some(limit))) = self.sidebar.memory.filter(|(_, limit)| limit.is_some_and(|limit| limit > 0)) {
                    ui.canvas(cpui::Sizing::FILL, theme.typography.body).paint(|painter| {
                        let (w, h) = painter.size();
                        let part = (used as f64 / limit as f64).clamp(0., 1.) as f32 * w;
                        painter.rounded(cpui::Rect::new(0., 0., w, h), theme.radii.small, p.track);
                        painter.rounded(cpui::Rect::new(0., 0., part, h), theme.radii.small, if over { p.state_warning } else { p.primary });
                    });
                }
                if let Some(reason) = self.preview_refusal {
                    status_readout(ui, theme, ReadoutTone::Warning, &preview_notice(reason));
                }
                memory_table(ui, theme, &self.sidebar.memory_lines);
                ui.row().w_fill().flex_wrap().gap(theme.spacing.small).items_center().children(|ui| {
                    // Do not offer a dead link in builds without the resource page.
                    if let Some(page) = PageId::from_id("resources") {
                        let label = words::RESOURCE_SETTINGS.to_string();
                        let open = ui.button(&label).outline().small().icon(IconName::Settings).aria_label(&label).response();
                        if open.clicked() && !blocked {
                            self.sidebar.page = Page::Graph;
                            self.sidebar.return_resources = true;
                            actions.push(NodeGraphAction::OpenCommonSettings(Some(page)));
                        }
                    }
                    if ui.button(words::CATALOG.to_string()).outline().small().clicked() && !blocked {
                        actions.push(NodeGraphAction::OpenSetting("models.catalog"));
                    }
                });
            });
        });
        let project = self.current_project(cx.projects);
        if !project.unresolved.is_empty() {
            return;
        }
        setting_group(ui, theme, &words::NODE_LINKS.to_string(), |ui| {
            for node in search::build_node_catalog(&project) {
                if ui.key(("resource-node", node.id.as_str()), |ui| node_link(ui, theme, &node)).clicked() && !blocked {
                    self.sidebar.page = Page::Graph;
                    self.apply_search_action(SearchAction::JumpToNode(node.id), &project, cx.width >= RIGHT_DRAWER_BREAKPOINT);
                }
            }
        });
    }
}

/// The measured memory, the estimates and the limits, each on a line of its own.
fn memory_table(ui: &mut Ui<'_>, theme: &SegalTheme, lines: &[MemoryLine]) {
    use astarot_i18n::keys::resource_usage::short;
    if lines.is_empty() {
        return;
    }
    let p = theme.palette;
    let small = theme.typography.description;
    let scale = theme.ui_scaling_percent as f32 / 100.;
    // In a small window the names keep about half of the line.
    let figure_width = (96. * scale).min(0.25 * ui.available_width()).round();
    let line = |ui: &mut Ui<'_>, name: &str, figures: [&str; 2], color| {
        ui.row().w_fill().min_h((26. * scale).round()).gap(theme.spacing.small).items_center().children(|ui| {
            ui.text(name).w_fill().text_size(theme.typography.readout).text_color(color);
            for figure in figures {
                ui.column().w(figure_width).items_end().children(|ui| {
                    ui.text(figure).mono().text_size(small).text_color(color);
                });
            }
        });
    };
    ui.column().w_fill().children(|ui| {
        line(ui, "", [&short::VRAM.to_string(), &short::RAM.to_string()], p.description_text);
        for each in lines {
            let (vram, ram) = (format_bytes(each.vram), format_bytes(each.ram));
            line(ui, &each.label.to_string(), [&vram, &ram], p.text);
        }
    });
    ui.text(flow_text::UNKNOWN_LOAD.to_string()).w_fill().text_size(small).text_color(p.secondary_text);
}

/// A line that leads to a node on the canvas: its number, what it is and its name.
fn node_link(ui: &mut Ui<'_>, theme: &SegalTheme, node: &search::NodeMeta) -> cpui::Response {
    let p = theme.palette;
    let scale = theme.ui_scaling_percent as f32 / 100.;
    let number = format!("{:02}", node.number);
    let label = format!("{number}  {}", node.title);
    let height = ui.theme().control_height;
    let size = theme.typography.body;
    let face = |painter: &mut cpui::Painter<'_>| {
        let (w, h) = painter.size();
        let line = |size: f32| ((h - size * 1.35) * 0.5).round();
        let (mono, ui_font) = (cpui::Font::mono(theme.typography.description), cpui::Font::ui(size));
        painter.text(mono, (8. * scale, line(theme.typography.description)), &number, p.description_text);
        draw_kind_icon(painter, catalog::kind_visual(&node.kind, theme).0, (48. * scale, h * 0.5), p.secondary_text);
        painter.text(ui_font, (70. * scale, line(size)), &node.title, p.text);
        let side = 16. * scale;
        // What the node is set to, at the row's end, where there is room for it.
        let small = cpui::Font::ui(theme.typography.description);
        let from = 70. * scale + painter.measure(ui_font, &node.title) + 24. * scale;
        let to = w - side - 12. * scale;
        if to - from > 60. * scale {
            let words = segal_cpui::compact_text::middle_ellipsis(&node.summary, to - from, |text| painter.measure(small, text));
            let x = to - painter.measure(small, &words);
            painter.text(small, (x.round(), line(theme.typography.description)), &words, p.description_text);
        }
        painter.icon(IconName::ChevronRight, cpui::Rect::new(w - side - 4. * scale, (h - side) * 0.5, side, side), p.description_text);
    };
    drawn_button(ui, theme, (cpui::Sizing::FILL, height), face, |ui| {
        ui.button(&label).ghost().w_fill().aria_label(&label).response()
    })
}

/// The second line of a running workflow that has a microphone path. `live` is the number of
/// cards the canvas shows as running. A capture that no switched-on microphone path accounts
/// for is named as on the cards, and a count of zero is left out beside it.
fn capture_detail(project: &Project, audience: &LiveAudienceSummary, live: usize) -> String {
    let nodes = tr!(words::LIVE, live = live, count = project.graph.nodes.len()).to_string();
    if !audience.mic_live {
        format!("{}  {nodes}", ng::MIC_IDLE)
    } else if super::mic_recognition_on(project) {
        format!("{}  {nodes}", ng::CAPTURING)
    } else if live == 0 {
        words::OUTSIDE_CAPTURE.to_string()
    } else {
        format!("{}  {nodes}", words::OUTSIDE_CAPTURE)
    }
}

fn route_enabled(default: &Project, project: &Project, id: &str) -> bool {
    default.routes.get(id).on && project.routes.get(id).on
}

fn captions_live(default: &Project, project: &Project, listening: bool, ocr: bool) -> bool {
    (listening && route_enabled(default, project, "speaker_caption"))
        || (ocr && route_enabled(default, project, "ocr_caption"))
}

impl LiveAudienceSummary {
    /// Shared by the graph and the VR log. Always pass the applied project, never an editor draft.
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
        let default = core.default_project();
        let enabled = |id: &str| route_enabled(&default, project, id);
        let mic_chatbox_route_on = enabled("mic_chatbox");
        summary.mic_live = mic_on;
        summary.mic_captions_live = mic_on && {
            let snap = controller.snapshot();
            snap.caption_overlay_available && snap.caption_overlay_enabled && snap.caption_overlay_note.is_none()
        };
        summary.translation_live = active[0];
        summary.talk_live = core.talk_ai_active();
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
        summary.ocr_live = ocr_on;
        if summary.mic_captions_live || captions_live(&default, project, listening_on, ocr_on) {
            summary.captions_live = true;
            summary.active_routes.push(words::CAPTIONS.to_string());
        }
        summary
    }

    /// The words of the VR log while something is live.
    pub fn description(&self) -> String {
        let mut destinations = self.active_routes.clone();
        if self.recording_phrase {
            destinations.push(flow_text::RECORDING_NOW.to_string());
        }
        if self.recording_files.is_some() {
            destinations.push(ng::LIVE_AUDIENCE_RECORDING.to_string());
        }
        if destinations.is_empty() {
            return words::UNKNOWN.to_string();
        }
        destinations.join(&flow_text::LIST_SEPARATOR.to_string())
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
        // A template starts with every node off, and the speech recognition page can still capture.
        assert_eq!(detail(&project, &idle), "収音停止中  0/4 ノードが動作中");
        assert_eq!(detail(&project, &capturing), "ノード外で収音中");
        // A microphone node alone does not recognize speech: its count stays beside the capture.
        project.graph.set_node_enabled("tpl.mic", true).unwrap();
        assert_eq!(detail(&project, &capturing), "ノード外で収音中  1/4 ノードが動作中");
        // Switched-on nodes account for the capture, and the count is the cards shown as running.
        for id in ["tpl.asr", "tpl.caption"] {
            project.graph.set_node_enabled(id, true).unwrap();
        }
        assert_eq!(detail(&project, &capturing), "収音中  3/4 ノードが動作中");
        assert_eq!(detail(&project, &idle), "収音停止中  0/4 ノードが動作中");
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
                    theme: &SegalTheme::dark_studio(), projects: &self.1,
                    voice: &VoiceState::default(), voice_ready: true,
                    audience: &LiveAudienceSummary::default(), width: 1280., height: 720.,
                });
            }
        }
        let mut host = Host(NodeGraphView::new(), super::super::tests::sample_projects());
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        let mut target = Offscreen::new(1280., 720., 1.).unwrap();
        let unknown = memory_label(None).0;
        for (page, refusal, missing, low) in [
            (Page::Graph, None, false, false),
            (Page::Resources, None, true, false),
            (Page::Graph, Some(Unavailable), true, false),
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
    fn limits_and_missing_measurements_are_distinct_from_measured_zero() {
        let gib = 1 << 30;
        assert_ne!(
            memory_label(None),
            memory_label(Some((0, None)))
        );
        assert_eq!(
            memory_label(Some((gib, Some(2 * gib)))),
            ("1.0 / 2.0 GiB".into(), false)
        );
        assert_eq!(
            memory_label(Some((2 * gib, Some(gib)))),
            ("2.0 / 1.0 GiB".into(), true)
        );
        assert!(!memory_label(Some((gib, Some(gib)))).1);
    }

    #[test]
    fn phrase_recording_never_reads_as_idle_in_the_vr_log() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let summary = LiveAudienceSummary {
            recording_phrase: true,
            ..Default::default()
        };
        assert!(summary.any_live());
        assert_eq!(summary.description(), flow_text::RECORDING_NOW.to_string());
    }

    #[test]
    fn active_voice_without_a_confirmed_destination_never_reads_as_idle() {
        let _lang = astarot_i18n::testing::use_language("en");
        let summary = LiveAudienceSummary {
            tts_live: true,
            ..Default::default()
        };
        assert_eq!(summary.description(), words::UNKNOWN.to_string());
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
            self.drafts
                .get(&id)
                .map(|d| d.project.clone())
                .unwrap_or_else(|| Self::base_project(id, projects))
        };
        match event {
            ItemEvent::Open => {
                self.sidebar.page = Page::List;
                self.sidebar.rows.0.focus_row(self.current_plan_id);
            }
            ItemEvent::Select(id) => {
                self.sidebar.open = Some(id);
                self.sidebar.page = Page::Graph;
            }
            ItemEvent::Toggle { id, on } => {
                if on {
                    actions.push(NodeGraphAction::StartWorkflow(id, Box::new(item(id)), None));
                } else {
                    self.sidebar.rows.0.finish_toggle(id);
                    actions.push(NodeGraphAction::StopAll);
                }
            }
            ItemEvent::Move { id, to } => {
                let mut ids: Vec<_> = projects.saved.iter().map(|p| p.id).collect();
                if let Some(from) = ids.iter().position(|&v| v == id)
                    && (1..=ids.len()).contains(&to)
                {
                    ids.remove(from);
                    ids.insert(to - 1, id);
                    actions.push(NodeGraphAction::Reorder(ids));
                } else {
                    self.sidebar.message = Some(words::FIXED);
                }
            }
            ItemEvent::Command { id, action } => {
                let project = item(id);
                match action {
                    Command::Duplicate => {
                        self.switch_plan(id, projects);
                        self.promote_default_to_draft(projects);
                        self.sidebar.page = Page::Graph;
                    }
                    Command::Rename => self.sidebar.prompt = Some(Prompt::Rename(id, project.name)),
                    Command::Delete => {
                        if id == self.current_plan_id
                            || projects.active.as_ref().is_some_and(|p| p.id == id)
                            || self.drafts.get(&id).is_some_and(PlanDraft::is_dirty)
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

    pub(super) fn workflow_dialog_open(&self) -> bool {
        self.sidebar.prompt.is_some()
    }

    pub(super) fn workflow_dialog(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let Some(mut prompt) = self.sidebar.prompt.take() else {
            return;
        };
        let mut done = false;
        let mut accepted = None;
        let mut focus = None;
        ui.dialog(DIALOG).children(|ui| {
            ui.column()
                .w_fill()
                .gap(cx.theme.spacing.small)
                .children(|ui| {
                    let cancel =
                        |ui: &mut Ui<'_>| ui.button(tr!(words::CANCEL)).ghost().clicked();
                    match &mut prompt {
                        Prompt::Start(id, request) => {
                            let name = |p: &Project| {
                                if p.name.is_empty() {
                                    words::DEFAULT_NAME.to_string()
                                } else {
                                    p.name.clone()
                                }
                            };
                            let after = name(&request.starting);
                            let question = if let Some(before) = &request.stopping {
                                tr!(
                                    flow_text::SWITCH_WORKFLOW,
                                    before = name(before),
                                    after = after
                                )
                                .to_string()
                            } else {
                                after
                            };
                            ui.text(&question)
                                .aria_role(Role::Heading)
                                .aria_label(&question)
                                .w_fill();
                            if request.dirty {
                                ui.text(tr!(words::UNSAVED)).w_fill();
                            }
                            done = cancel(ui);
                            if request.dirty && ui.button(tr!(words::SAVE_START)).w_fill().clicked()
                            {
                                accepted = Some(StartChoice::SaveAndStart);
                            }
                            let label = if request.dirty {
                                words::USE_SAVED
                            } else {
                                words::START
                            };
                            if ui
                                .button(label.to_string())
                                .w_fill()
                                .disabled(request.saved.is_none())
                                .clicked()
                            {
                                accepted = Some(StartChoice::UseSaved);
                            }
                            focus = Some(*id);
                        }
                        Prompt::Rename(id, name) => {
                            ui.text_input(name)
                                .aria_label(tr!(words::RENAME))
                                .w_fill()
                                .response();
                            let repeated =
                                cx.projects
                                    .saved
                                    .iter()
                                    .any(|p| p.id != *id && p.name == name.trim())
                                    || self.drafts.iter().any(|(other, d)| {
                                        other != id && d.project.name == name.trim()
                                    });
                            if repeated {
                                ui.text(tr!(words::DUPLICATE));
                            }
                            done = cancel(ui);
                            if ui
                                .button(tr!(words::RENAME))
                                .disabled(name.trim().is_empty() || repeated)
                                .clicked()
                            {
                                self.switch_plan(*id, cx.projects);
                                self.rename_current_plan(name.trim().into());
                                self.sidebar.page = Page::Graph;
                                done = true;
                            }
                            focus = Some(*id);
                        }
                        Prompt::Delete(p) => {
                            ui.text(p.name.clone()).w_fill();
                            ui.text(tr!(words::DELETED)).w_fill();
                            done = cancel(ui);
                            if ui.button(tr!(words::REMOVE)).clicked() {
                                actions.push(NodeGraphAction::DeleteWorkflow(p.clone()));
                                done = true;
                            }
                            focus = Some(p.id);
                        }
                    }
                });
        });
        if done || accepted.is_some() || !ui.is_dialog_open(DIALOG) {
            ui.close_dialog(DIALOG);
            if let Prompt::Start(id, request) = prompt {
                actions.push(NodeGraphAction::StartWorkflow(
                    id,
                    Box::new(request.starting.clone()),
                    Some((request, accepted.unwrap_or(StartChoice::Cancel))),
                ));
            } else if let Some(id) = focus {
                self.sidebar.rows.0.focus_row(id);
            }
            ui.request_repaint();
        } else {
            self.sidebar.prompt = Some(prompt);
        }
    }

    pub(crate) fn sync_workflows(&mut self, controller: &crate::RealtimeController) {
        let core = controller.backend().core();
        self.sidebar.running = core.running_workflow();
        self.sidebar.collapsed = core
            .config()
            .read(astarot_core::config::keys::WORKFLOW_SIDEBAR_COLLAPSED);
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
                    self.drafts.remove(&p.id);
                    self.sidebar.undo = true;
                    self.sidebar.message = Some(words::DELETED);
                    self.sidebar.rows.0.focus_row(self.current_plan_id);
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

/// Keep the first unresolved target visible even on the compact rail.
/// The description and the result page retain every affected target.
fn timestamp(ui: &mut Ui<'_>, theme: &SegalTheme, at: std::time::Instant) {
    let minutes = at.elapsed().as_secs() / 60;
    let age = match minutes {
        0 => ng::NOTICE_NOW.to_string(),
        1..60 => tr!(ng::NOTICE_MINUTES, count = minutes).to_string(),
        _ => tr!(ng::NOTICE_HOURS, count = minutes / 60).to_string(),
    };
    ui.text(age).text_color(theme.palette.secondary_text).text_size(theme.typography.description);
}

fn report_text(report: Option<StopReport>) -> String {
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

fn report_caption(report: Option<StopReport>) -> (String, String) {
    let targets: Vec<_> = report
        .into_iter()
        .flat_map(report_items)
        .filter(|(_, state)| *state != StopState::Stopped)
        .map(|(key, _)| key.to_string())
        .collect();
    let label = words::REPORT.to_string();
    let Some(first) = targets.first() else {
        return (label.clone(), label);
    };
    let full = targets.join(&flow_text::LIST_SEPARATOR.to_string());
    let summary = if targets.len() > 1 {
        format!("{label}  {first} +{}", targets.len() - 1)
    } else {
        format!("{label}  {first}")
    };
    (summary, full)
}

fn report_items(report: StopReport) -> [(astarot_i18n::Key, StopState); 5] {
    [
        (words::ROUTES, report.routes),
        (words::DOWNLOADS, report.downloads),
        (words::SERVERS, report.speech_servers),
        (words::TRANSLATION, report.translation),
        (words::CONNECTIONS, report.connections),
    ]
}

fn state_label(state: StopState) -> astarot_i18n::Key {
    match state {
        StopState::Stopped => words::STOPPED,
        StopState::StillRunning => words::ACTIVE_RETRY,
        StopState::Unconfirmed => words::UNKNOWN_RETRY,
    }
}

impl NodeGraphViewState {
    pub(crate) fn guidance(
        &mut self,
        setup: Option<crate::setup_progress::SetupProgress>,
        report: Option<StopReport>,
    ) {
        self.sidebar.setup = setup;
        if self.sidebar.report != report {
            if let (Some(previous), Some(at)) = (self.sidebar.report, self.sidebar.report_at) {
                use crate::notices::{Notice, NoticeTone};
                let archived = Notice {
                    tone: if previous.complete() { NoticeTone::Success } else { NoticeTone::Warning },
                    text: report_text(Some(previous)), key: String::new(), sticky: false, replaces: None,
                };
                let index = self.sidebar.notices.partition_point(|(time, _)| *time > at);
                self.sidebar.notices.insert(index, (at, archived));
                self.sidebar.notices.truncate(32);
            }
            self.sidebar.report_at = report.map(|_| std::time::Instant::now());
            self.sidebar.unread |= report.is_some();
        }
        self.sidebar.report = report;
    }

    pub(crate) fn setup_card_result(&mut self, ok: bool) {
        if !ok {
            self.sidebar.message = Some(words::SAVE_FAILED);
        }
    }

    /// How far the setup is: a disc in the column with the next step in its hint. `closes` adds the
    /// way to put the card away, which a rail leaves to the open sidebar if there is one.
    #[allow(clippy::too_many_arguments)]
    fn setup_card(
        &self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        column: Column,
        compact: bool,
        closes: bool,
        created: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        use crate::setup_progress::SetupStepId;
        use astarot_i18n::keys::cpui::first_run as first;
        let Some(progress) = &self.sidebar.setup else {
            return;
        };
        let title = tr!(
            first::PROGRESS,
            done = progress.completed,
            total = progress.total
        )
        .to_string();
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
        let side = icon_side(theme);
        let close = |ui: &mut Ui<'_>, actions: &mut Vec<NodeGraphAction>| {
            let name = words::CLOSE_SETUP.to_string();
            let say = Words { name: &name, description: "", hint: &name };
            if icon_button(ui, theme, column, IconName::ChevronDown, say, false, !blocked).clicked() && !blocked {
                actions.push(NodeGraphAction::SetupCard(true));
            }
        };
        // What else belongs to the card stands over the disc, which keeps its place.
        if compact && closes {
            column.show(ui, |ui| close(ui, actions));
        } else if !compact && created {
            self.setup_shortcut(ui, theme, progress, blocked, actions);
        }
        column.show(ui, |ui| {
            ui.row().w_fill().gap(4.).items_center().children(|ui| {
                let (name, says) = (words::CHECKLIST.to_string(), format!("{title}\n{next}"));
                let hint = format!("{}\n{next}", ng::SETUP_SHORT);
                let say = Words { name: &name, description: &says, hint: &hint };
                let open = column.button(ui, theme, say, false, true, |p, ink| {
                    rail::paint_setup(p, theme, side, (progress.completed, progress.total), ink);
                });
                if open.clicked() && !blocked { actions.push(NodeGraphAction::Checklist); }
                if !compact {
                    ui.text(tr!(ng::SETUP_SHORT)).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                    segal_cpui::step_meter(ui, theme, &title, progress.completed, progress.total);
                    close(ui, actions);
                }
            });
        });
    }

    /// The way to the setting the first feature that is not ready waits for.
    fn setup_shortcut(
        &self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        progress: &crate::setup_progress::SetupProgress,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let Some(item) = progress.features.iter().find(|item| item.status != crate::setup_progress::StepStatus::Ready) else {
            return;
        };
        let why = crate::first_run::feature_status_words(item).unwrap_or_else(|| crate::first_run::step_status_label(item.status));
        let (label, target) = match item.block.as_ref().map(|b| b.reason.as_str()) {
            Some("asr_engine") => (ng::SETUP_ENGINE, NodeGraphAction::OpenSetting("transcription.engine")),
            Some("asr_models") => (ng::SETUP_ASR_MODELS, NodeGraphAction::OpenSetting("transcription.downloads")),
            Some("translation_model" | "translation_downloading") =>
                (ng::SETUP_TRANSLATION_MODEL, NodeGraphAction::OpenSetting("translation.downloads")),
            _ => (item.target.label(), NodeGraphAction::OpenCommonSettings(Some(item.target))),
        };
        let label = label.to_string();
        let mut link = ui.theme();
        link.control_height_sm = link.control_height_sm.min(36.);
        link.font_size_sm = link.font_size_sm.min(18.);
        ui.with_theme(link, |ui| {
            let words = ui.font_system().measure(cpui::Font::ui(link.font_size_sm), &label);
            // As wide as CPUI's small button: the words, the gap, the icon and two paddings.
            let width = (words + icon_side(theme) + 3.25 * link.spacing).ceil();
            let open = drawn_button(
                ui,
                theme,
                (width.into(), link.control_height_sm),
                |p| icon_and_words(p, theme, IconName::ChevronRight, false, &label),
                |ui| {
                    ui.button("").small().ghost().w_fill()
                        .aria_label(&label).aria_description(&why).tooltip(format!("{label}\n{why}")).response()
                },
            );
            if open.clicked() && !blocked {
                actions.push(target);
            }
        });
    }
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
        let (summary, description) = report_caption(Some(report));
        assert!(summary.contains(&words::DOWNLOADS.to_string()) && summary.ends_with("+2"));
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
                    theme: &SegalTheme::dark_studio(),
                    projects: &self.1,
                    voice: &VoiceState::default(),
                    voice_ready: true,
                    audience: &self.2,
                    width: 800.,
                    height: 600.,
                };
                self.0.status_bar(ui, &cx, true, false, &mut Vec::new());
            }
        }
        let mut app = Details(NodeGraphView::new(), super::super::tests::sample_projects(), LiveAudienceSummary::default());
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        let mut target = Offscreen::new(800., 600., 1.).unwrap();
        let has = |ctx: &Context, key: astarot_i18n::Key| {
            ctx.accessibility().nodes.iter().any(|(_, n)| n.label().or_else(|| n.value()) == Some(&key.to_string()))
        };
        app.0.sidebar_memory(None, &[], false);
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, words::UNKNOWN));
        app.0.sidebar_memory(None, &[], true);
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
                theme: SegalTheme::dark_studio().with_ui_scaling(200),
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
            let height = if width == 400. { 200. } else { BAR_HEIGHT };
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
            assert_eq!((stop.width(), stop.height()), (44., 44.));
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
