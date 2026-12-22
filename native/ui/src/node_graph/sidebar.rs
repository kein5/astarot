//! Workflow navigation. Selection never changes the applied project or its live routes.
use super::*;
use astarot_core::controller::messages::plan::workflow::{
    SidebarChange, StartChoice, StartPrompt, StartResult, StopReport, StopState,
};
use segal_cpui::{ItemCommand, ItemEvent, ItemFace, ItemLabels, ItemList, ItemMark, ItemRow};

#[derive(Clone, Copy)]
enum Command {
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

use card_frame::{CardIconGlyph, draw_kind_icon};
use cpui::accesskit::Role;
use ng::sidebar as words;

pub(super) const BAR_HEIGHT: f32 = 52.;

#[derive(Debug, Default, PartialEq)]
enum Page {
    #[default]
    Graph,
    List,
    Resources,
    Audience,
}

#[derive(Debug, Default)]
pub(super) struct Sidebar {
    page: Page,
    pub(super) open: Option<u64>,
    pub(super) unconfirmed: bool,
    offline: bool,
    memory: Option<(u64, Option<u64>)>,
    rows: Rows,
    pub(super) collapsed: bool,
    running: Option<Project>,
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
    zoom_drag: bool,
    stopped_on_press: bool,
    pub(super) focus_bell: bool,
}

impl Sidebar {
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

impl NodeGraphViewState {
    pub(crate) fn sidebar_memory(&mut self, memory: Option<(u64, Option<u64>)>, online: bool) {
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
        let width = if compact {
            70.
        } else if cx.width < RIGHT_DRAWER_BREAKPOINT {
            230.
        } else {
            // Reserve the original 250 px of content, excluding the two insets.
            let base = 250. + 2. * inset;
            let available = (cx.width * 0.25).max(base);
            // Make room for scaled row controls without crowding the canvas.
            (base * (t.ui_scaling_percent as f32 / 100.).max(1.)).min(available)
        };
        let short = cx.height < 380.;
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let created = !cx.projects.saved.is_empty() || !self.unsaved_order.is_empty();
        let setup = if self.sidebar.setup.is_some() { 48. } else { 0. };
        // Leave space for a complete row, including its controls.
        let reserved = 192.
            + setup
            + if cx.audience.recording_files.is_some() {
                44.
            } else {
                0.
            };
        let tight = cx.height < reserved * scale;
        let changed = self.sidebar.compact != compact;
        if changed && !self.sidebar.collapsed {
            actions.push(NodeGraphAction::AutoWidth);
        }
        self.sidebar.compact = compact;
        if changed && !compact && self.sidebar.page == Page::List {
            self.sidebar.page = Page::Graph;
        }
        ui.column()
            .w(width)
            .h(cx.height)
            .bg(t.palette.canvas).rounded(10.)
            // Two 32 px controls and a 4 px gap fit in the 70 px rail.
            .px(if compact { 1. } else { inset })
            .py(if short { t.spacing.xsmall } else { inset })
            .gap(if short { 1. } else { 4. })
            .children(|ui| {
                // Both widths share a hit target. Keep it outside scrolling content.
                if !short && cx.width >= COMPACT_BREAKPOINT {
                    let label = if compact { words::EXPAND } else { words::COLLAPSE }.to_string();
                    let mut controls = ui.theme();
                    controls.control_height_sm = controls.control_height_sm.clamp(32., 48.);
                    controls.font_size_sm = controls.font_size_sm.clamp(18., 22.);
                    ui.with_theme(controls, |ui| {
                        ui.row().w_fill().px(if compact { inset - 1. } else { 0. }).children(|ui| {
                            let fold = ui.button("").ghost().small().icon(IconName::Sidebar).icon_only()
                                .aria_label(&label).tooltip(&label).response();
                            if fold.clicked() && !blocked {
                                self.sidebar.refocus = compact;
                                actions.push(NodeGraphAction::Collapse(!compact));
                            }
                        });
                    });
                }
                let navigation = |ui: &mut Ui<'_>| {
                    if compact {
                        if self.sidebar.page != Page::List {
                            self.workflow_list(ui, cx, blocked, actions);
                        }
                        if !tight {
                            ui.column().h_fill().children(|_| {});
                        }
                    } else {
                        ui.row().w_fill().items_center().children(|ui| {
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
                            self.plus(ui, cx, blocked);
                        });
                        if tight {
                            ui.column()
                                .w_fill()
                                .h(if created && scale >= 1.5 { 84. } else { 104. } * scale)
                                .children(|ui| self.workflow_list(ui, cx, blocked, actions));
                        } else {
                            self.workflow_list(ui, cx, blocked, actions);
                        }
                    }
                    if compact {
                        self.plus(ui, cx, blocked);
                    }
                    self.setup_card(ui, t, compact, created, blocked, actions);
                };
                if tight {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(4.).children(navigation);
                    });
                } else {
                    let mut navigation = navigation;
                    navigation(ui);
                }
                self.page_buttons(ui, compact, inset, blocked, actions);
                if let Some(id) = cx.audience.recording_files {
                    let label = flow_text::FILE_STOP.to_string();
                    let mut controls = ui.theme();
                    if compact {
                        controls.control_height_sm = 40.;
                        controls.font_size_sm = 14.;
                        controls.spacing = 2.;
                    }
                    let stop_files = ui.with_theme(controls, |ui| {
                        ui.button(if compact {
                            words::STOP.to_string()
                        } else {
                            label.clone()
                        })
                        .when(compact, |b| b.icon(IconName::File))
                        .aria_label(&label)
                        .tooltip(&label)
                        .small()
                        .ghost()
                        .w_fill()
                        .clicked()
                    });
                    if stop_files && !blocked {
                        actions.push(NodeGraphAction::StopFiles(id));
                    }
                }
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

    fn zoom_controls(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool) {
        use astarot_core::controller::messages::plan::view_state::{ZOOM_MIN, ZOOM_MAX};
        let mut value = self.canvas.camera.zoom_percent();
        let response = ui.row().w((cx.width * 0.18).clamp(142., 252.)).children(|ui| {
            segal_cpui::percent_slider(ui, cx.theme, &ng::GRAPH_ZOOM.to_string(), &mut value,
                (ZOOM_MIN * 100.).round() as i32..=(ZOOM_MAX * 100.).round() as i32)
        });
        if !blocked && response.changed() {
            let v = self.canvas.viewport;
            self.canvas.camera.zoom_at(v.w * 0.5, v.h * 0.5, value as f32 / 100.);
            self.sidebar.zoom_drag = true;
            ui.request_repaint();
        }
        if self.sidebar.zoom_drag && !response.pressed() {
            self.sidebar.zoom_drag = false;
            self.record_viewport_dirty();
        }
        let mut tools = segal_cpui::IconTools::default();
        if tools.command(ui, IconName::Refresh, &ng::RESET_ZOOM.to_string(), None).clicked() && !blocked {
            self.step_zoom(1. - self.canvas.camera.zoom);
        }
        if tools.command(ui, IconName::Expand, &ng::FIT_VIEW.to_string(), None).clicked() && !blocked {
            let project = self.current_project(cx.projects);
            self.fit_view(&project);
            if let Some(id) = self.selected_node_id().map(str::to_owned).or_else(|| self.canvas.roving_focus_id.clone()).or_else(|| project.graph.nodes.first().map(|n| n.id.clone())) {
                self.canvas.request_focus_node(id);
            }
        }
        tools.finish(ui);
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
        let mut colors = ui.theme();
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
    ) -> bool {
        let t = cx.theme;
        let pending = self.stop_pending || cx.projects.stopping;
        let failed = self.sidebar.unconfirmed
            || cx.projects.last_stop.is_some_and(|(_, ok)| !ok)
            || self.sidebar.report.is_some_and(|report| !report.complete());
        let report = self.sidebar.report.filter(|_| !pending);
        let mut open = false;
        let mut bar = ui.theme();
        bar.control_height = 44.;
        bar.control_height_sm = 40.;
        bar.font_size_sm = t.typography.description.max(13.);
        // Leave room for the bell, output mute and Stop even with four live outputs.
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
        ui.with_theme(bar, |ui| {
            ui.row()
                .w_fill()
                .h(BAR_HEIGHT)
                .gap(if narrow { tight_gap } else { gap })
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
                    } else if cx.audience.mic_live {
                        Some((ng::CAPTURING, ng::CAPTURING))
                    } else if self.has_stop_receipt() {
                        Some((words::STOPPED, ng::EMERGENCY_STOPPED_BANNER))
                    } else if let Some(left) = self.sidebar.fallback_at
                        .and_then(|at| std::time::Duration::from_secs(12).checked_sub(at.elapsed())) {
                        ui.request_repaint_after(left);
                        Some((ng::NOTICE_CPU, ng::NOTICE_CPU))
                    } else if self.sidebar.running.as_ref().is_some_and(super::has_mic_recognition) {
                        Some((ng::MIC_IDLE, ng::MIC_IDLE))
                    } else if !cx.audience.any_live() {
                        // Keep the idle state in the accessibility tree without painting a label.
                        ui.canvas(1., 1.).aria_role(Role::Status)
                            .aria_label(ng::LIVE_STRIP_IDLE.to_string()).paint(|_| {});
                        None
                    } else {
                        None
                    };
                    if let Some((short, full)) = status {
                        ui.text(short.to_string())
                            .when(narrow, |text| text.w(80.))
                            .aria_role(Role::Status)
                            .aria_label(full.to_string())
                            .when(full == words::UNCONFIRMED, |text| text.aria_description(tr!(flow_text::STOP_FAILED)))
                            .text_size(bar.font_size_sm)
                            .text_color(if warning {
                                t.palette.state_warning
                            } else {
                                t.palette.text
                            });
                    }
                    ui.row().w_fill().items_center().gap(if cx.width > 960. { gap } else { tight_gap }).children(|ui| {
                        if !self.sidebar.offline && cx.audience.any_live() {
                            let detail = cx.audience.description();
                            if ui
                                .button("")
                                .icon(IconName::ChevronUp)
                                .icon_only()
                                .small()
                                .ghost()
                                .aria_label(tr!(words::AUDIENCE))
                                .aria_description(&detail)
                                .tooltip(&detail)
                                .clicked()
                                && !blocked
                            {
                                self.sidebar.page = Page::Audience;
                                open = true;
                            }
                            self.route_icons(ui, cx);
                        }
                    });
                    self.sidebar.notice_rect = None;
                    if graph && self.sidebar.page == Page::Graph && cx.width > super::canvas::VERTICAL_BREAKPOINT {
                        self.zoom_controls(ui, cx, blocked);
                    }
                    let label = if self.sidebar.unread { ng::UNREAD_NOTIFICATIONS } else { ng::NOTIFICATIONS }.to_string();
                    let bell = segal_cpui::notification_button(ui, t, &label, self.sidebar.unread, self.sidebar.notifications_open);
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
                            .w(w).h(h).bg(t.palette.surface_elevated).rounded(t.radii.control).children(|ui| {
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
                        });
                    }
                    if graph {
                        Self::output_mute(ui, cx, blocked, actions);
                    }
                    let mut danger = danger_theme(&ui.theme(), t);
                    danger.control_height = 44.;
                    danger.font_size = 22.;
                    danger = danger.with_accent(t.palette.state_failed);
                    let scope = ng::STOP_SCOPE.to_string();
                    let tip = format!("{}\n{scope}", flow_text::STOP_ALL);
                    let stop = ui.with_theme(danger, |ui| {
                        ui.button("")
                            .primary()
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
                        self.request_stop(cx, actions);
                    }
                });
        });
        open
    }

    fn page_buttons(
        &mut self,
        ui: &mut Ui<'_>,
        compact: bool,
        inset: f32,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let mut controls = ui.theme();
        controls.control_height_sm = 32.;
        controls.font_size_sm = controls.font_size_sm.min(20.);
        ui.with_theme(controls, |ui| {
            // Align both buttons with the 70 px rail even when the list is open.
            ui.row().w_fill().ml(if compact { 0. } else { 1. - inset }).gap(4.).items_center().children(|ui| {
                let resources = ui.button("")
                    .small()
                    .ghost()
                    .icon(IconName::Layers)
                    .icon_only()
                    .aria_label(tr!(words::RESOURCES))
                    .tooltip(tr!(words::RESOURCES))
                    .response();
                if !blocked && std::mem::take(&mut self.sidebar.return_resources) {
                    ui.focus(&resources);
                }
                if resources.clicked() && !blocked {
                    self.sidebar.page = Page::Resources;
                }
                let settings = ui
                    .button("")
                    .small()
                    .ghost()
                    .icon(IconName::Settings)
                    .icon_only()
                    .aria_label(tr!(ng::COMMON_SETTINGS))
                    .tooltip(tr!(ng::COMMON_SETTINGS))
                    .response();
                if !blocked && std::mem::take(&mut self.sidebar.return_settings) {
                    ui.focus(&settings);
                }
                if settings.clicked() && !blocked {
                    self.sidebar.return_settings = true;
                    actions.push(NodeGraphAction::OpenCommonSettings(Some(
                        PageId::Appearance,
                    )));
                }
            });
        });
    }

    pub(super) fn close_sidebar_page(&mut self) {
        self.sidebar.page = Page::Graph;
    }

    pub(crate) fn open_templates(&mut self) {
        self.close_sidebar_page();
        self.template_dialog.open_dialog();
        self.sidebar.return_plus = true;
    }

    fn plus(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool) {
        let empty = cx.projects.saved.is_empty() && self.unsaved_order.is_empty()
            && self.missing_draft_ids(cx.projects).is_empty()
            && !self.sidebar.offline && cx.projects.problems.is_empty();
        let hint = if empty { words::EMPTY } else { ng::stage2::NEW_WORKFLOW }.to_string();
        let add = ui
            .button("")
            .icon(IconName::Plus)
            .icon_only()
            .small()
            .ghost()
            .aria_label(tr!(ng::stage2::NEW_WORKFLOW))
            .aria_description(&hint)
            .tooltip(&hint)
            .disabled(cx.projects.busy)
            .response();
        if self.sidebar.return_plus && !blocked {
            ui.focus(&add);
            self.sidebar.return_plus = false;
        }
        if add.clicked() && !blocked && !cx.projects.busy {
            self.open_templates();
        }
    }

    fn workflow_list(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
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
        let compact = self.sidebar.compact && self.sidebar.page != Page::List;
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
                    Some(Problem::MissingSource)
                } else if differs {
                    Some(Problem::Different)
                } else if !item.unresolved.is_empty() {
                    Some(Problem::ReadOnly)
                } else if self.sidebar.offline
                    || (applied
                        && !running
                        && (self.sidebar.unconfirmed
                            || projects.last_stop.is_some_and(|(_, ok)| !ok)))
                {
                    Some(Problem::Unknown)
                } else {
                    None
                };
                let mic_route = running && applied && super::has_mic_recognition(active);
                // The mark stands for the state. The words stay in the detail, which the tooltip
                // and a reader have: the reason for a problem, the node counts, and a capture,
                // which has no mark.
                let mark = row_mark(problem, running, live.len());
                let detail = problem.map(Problem::words).unwrap_or_else(|| if running {
                    if mic_route {
                        capture_detail(active, cx.audience, live.len())
                    } else {
                        tr!(words::LIVE, live = live.len(), count = active.graph.nodes.len()).to_string()
                    }
                } else {
                    tr!(words::OFF, count = count).to_string()
                });
                // Keep the source out of the middle-ellipsized title.
                if let Some((_, source)) = draft.and_then(|d| d.recovered_from.as_ref()) {
                    let from = tr!(flow_text::RECOVERED_DRAFT, source = source).to_string();
                    let title = format!("{}  {name}", ng::STATE_DRAFT);
                    let detail = format!("{from}  {detail}");
                    return RowState { title, detail, running, mark, note: Some(from) };
                }
                if draft.is_some() && t.ui_scaling_percent >= 150 {
                    let draft = ng::STATE_DRAFT.to_string();
                    let detail = format!("{draft} · {detail}");
                    return RowState { title: name, detail, running, mark, note: Some(draft) };
                }
                let title = if draft.is_some() {
                    format!("{}  {name}", ng::STATE_DRAFT)
                } else {
                    name
                };
                RowState { title, detail, running, mark, note: None }
            })
            .collect();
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
                name: &row.title,
                detail: &row.detail,
                on: row.running,
                busy: projects.busy || projects.stopping,
                toggle_disabled_reason: if self.sidebar.offline {
                    Some(unknown.as_str())
                } else if !row.running && missing.binary_search(&id).is_ok() {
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
        // A dialog over the screen makes this list ignore its events below.
        self.sidebar.rows.0.lock_switches(blocked);
        let event = self.sidebar.rows.0.show_with_faces(
            ui,
            t,
            &items,
            Some(self.current_plan_id),
            compact,
            ItemLabels {
                open: &words::WORKFLOWS.to_string(),
                selected: &words::SELECTED.to_string(),
                pending: &words::PENDING.to_string(),
                menu: &ng::ROW_ACTIONS.to_string(),
                reorder: &words::REORDER.to_string(),
                moving: &words::MOVING.to_string(),
            },
            |index| ItemFace { mark: Some(data[index].mark), note: data[index].note.as_deref() },
        );
        if !blocked && let Some(event) = event {
            self.handle_row(ui, projects, event, actions);
            ui.request_repaint();
        }
        if compact {
            return;
        }
        if let Some(key) = self.sidebar.message {
            status_readout(ui, t, ReadoutTone::Warning, &key.to_string());
        }
        if self.sidebar.undo && ui.button(tr!(words::UNDO_DELETE)).small().clicked() && !blocked {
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
    }

    fn route_icons(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>) {
        let text_size = ui.theme().font_size_sm;
        let a = cx.audience;
        let tone = if a.has_external_audience {
            cx.theme.palette.state_warning
        } else {
            cx.theme.palette.text
        };
        let show_text = cx.width > 960.
            && a.description().chars().count() as f32 * cx.theme.typography.description
                < cx.width - 580.
            && a.active_routes.len() <= 2
            && !self.sidebar.unconfirmed
            && self.sidebar.report.is_none();
        for route in &a.active_routes {
            let glyph = if *route == words::CHAT.to_string()
                || *route == ng::LIVE_AUDIENCE_PUBLIC_CHATBOX.to_string()
            {
                CardIconGlyph::Chatbox
            } else if *route == words::VOICE.to_string()
                || *route == ng::LIVE_AUDIENCE_VIRTUAL_MIC.to_string()
            {
                CardIconGlyph::VirtualMic
            } else if *route == words::CAPTIONS.to_string()
                || *route == ng::LIVE_AUDIENCE_CAPTIONS.to_string()
            {
                CardIconGlyph::Caption
            } else {
                CardIconGlyph::SpeakerOut
            };
            if *route == words::UNCERTAIN.to_string() {
                ui.text(words::UNKNOWN_SHORT.to_string())
                    .aria_label(route)
                    .text_color(cx.theme.palette.state_warning);
            } else if show_text {
                ui.text(route)
                    .aria_role(Role::Status)
                    .aria_label(route)
                    .text_size(text_size)
                    .text_color(tone);
            } else {
                let size = if cx.width < 500. { 20. } else if cx.width < 640. { 22. } else { 28. };
                let icon = ui
                    .canvas(size, size)
                    .aria_label(route)
                    .aria_role(Role::Status)
                    .paint(move |p| draw_kind_icon(p, glyph, (size / 2., size / 2.), tone));
                ui.tooltip(&icon, route);
            }
        }
        if a.recording_phrase || a.recording_files.is_some() || a.active_routes.is_empty() {
            let label = if a.recording_phrase {
                flow_text::RECORDING_NOW
            } else if a.recording_files.is_some() && cx.width < 800. {
                flow_text::FILE_LIVE
            } else if a.recording_files.is_some() {
                ng::LIVE_AUDIENCE_RECORDING
            } else {
                words::UNKNOWN_SHORT
            };
            if cx.width < 500. && (a.recording_phrase || a.recording_files.is_some()) {
                let glyph = if a.recording_phrase { CardIconGlyph::Mic } else { CardIconGlyph::SubtitleFile };
                let icon = ui.canvas(20., 20.).aria_role(Role::Status).aria_label(label.to_string())
                    .paint(move |p| draw_kind_icon(p, glyph, (10., 10.), tone));
                ui.tooltip(&icon, &label.to_string());
            } else {
                ui.text(label.to_string()).aria_label(label.to_string()).tooltip(label.to_string()).text_size(text_size);
            }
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
        ui.column().fill().gap(8.).children(|ui| {
            let back = ui
                .flow()
                .w_fill()
                .gap(cx.theme.spacing.small)
                .items_center()
                .children(|ui| {
                    ui.button(tr!(ng::BACK_TO_GRAPH)).small().ghost().response()
                });
            if !blocked
                && (back.clicked() || ui.input().preedit.is_empty() && ui.take_key(Key::Escape))
            {
                self.sidebar.return_resources = self.sidebar.page == Page::Resources;
                self.sidebar.page = Page::Graph;
                return;
            }
            match self.sidebar.page {
                Page::Resources => {
                    ui.text(tr!(words::RESOURCES)).font_weight(FontWeight::BOLD);
                    let (usage, over) = memory_label(self.sidebar.memory);
                    let palette = cx.theme.palette;
                    ui.text(usage).mono().text_color(if over { palette.state_warning } else { palette.text });
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(8.).children(|ui| {
                            if let Some(reason) = self.preview_refusal {
                                status_readout(ui, cx.theme, ReadoutTone::Warning, &preview_notice(reason));
                            }
                            // Do not offer a dead link in builds without the resource page.
                            if let Some(page) = PageId::from_id("resources") {
                                let label = words::RESOURCE_SETTINGS.to_string();
                                let open = ui.button(&label).ghost().icon(IconName::Settings).aria_label(&label).response();
                                if open.clicked() && !blocked {
                                    self.sidebar.page = Page::Graph;
                                    self.sidebar.return_resources = true;
                                    actions.push(NodeGraphAction::OpenCommonSettings(Some(page)));
                                }
                            }
                            if ui.button(tr!(words::CATALOG)).ghost().clicked() && !blocked {
                                actions.push(NodeGraphAction::OpenSetting("models.catalog"));
                            }
                            for line in &cx.projects.forecast {
                                ui.text(line).w_fill();
                            }
                            let project = self.current_project(cx.projects);
                            if project.unresolved.is_empty() {
                                ui.text(tr!(words::NODE_LINKS))
                                    .font_weight(FontWeight::SEMIBOLD);
                                for node in search::build_node_catalog(&project) {
                                    let label = format!("{:02}  {}", node.number, node.title);
                                    if ui.button(label).w_fill().ghost().clicked() && !blocked {
                                        self.sidebar.page = Page::Graph;
                                        self.apply_search_action(
                                            SearchAction::JumpToNode(node.id),
                                            &project,
                                            cx.width >= RIGHT_DRAWER_BREAKPOINT,
                                        );
                                    }
                                }
                            }
                        });
                    });
                }
                Page::List if compact => self.workflow_list(ui, cx, blocked, actions),
                Page::Audience => {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(4.).children(|ui| {
                            let detail = if self.sidebar.offline { words::UNKNOWN.to_string() } else { cx.audience.description() };
                            ui.text(detail).w_fill();
                        });
                    });
                }
                _ => {}
            }
        });
        true
    }
}

/// One row of the workflow list.
struct RowState {
    title: String,
    /// Every word of the state, for the accessible name and the tooltip.
    detail: String,
    running: bool,
    mark: ItemMark,
    /// The second line: only what the mark cannot say.
    note: Option<String>,
}

/// What is wrong with a workflow, in the order its row names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Problem {
    MissingSource,
    Different,
    ReadOnly,
    /// Nobody could confirm what the workflow does.
    Unknown,
}

impl Problem {
    fn words(self) -> String {
        match self {
            Self::MissingSource => words::MISSING_SOURCE.to_string(),
            Self::Different => words::DIFFERENT.to_string(),
            Self::ReadOnly => ng::STATE_READ_ONLY.to_string(),
            Self::Unknown => words::UNKNOWN_SHORT.to_string(),
        }
    }
}

/// The mark a workflow row leads with, in place of the words of its state. A problem comes
/// first, and a state nobody could confirm has a mark of its own. A workflow that is on tells
/// whether any of its nodes runs: `live` is the number of cards the canvas shows as running.
/// A capture has no mark.
fn row_mark(problem: Option<Problem>, running: bool, live: usize) -> ItemMark {
    match problem {
        Some(Problem::Unknown) => ItemMark::Unknown,
        Some(_) => ItemMark::Attention,
        None if !running => ItemMark::Off,
        None if live == 0 => ItemMark::Stopped,
        None => ItemMark::Running,
    }
}

/// The words for a running workflow that has a microphone path, for its row's accessible name
/// and tooltip. `live` is the number of cards the canvas shows as running. A capture that no
/// switched-on microphone path accounts for is named as on the cards, and a count of zero is
/// left out beside it.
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
            summary.has_external_audience = true;
        }
        if tts_on || rvc_on {
            let (virtual_mic, local) = core.voice_output_routes();
            if virtual_mic {
                summary.virtual_mic_live = true;
                summary.active_routes.push(words::VOICE.to_string());
                summary.has_external_audience = true;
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
            summary.has_external_audience = true;
        }
        summary.listening_live = listening_on;
        summary.ocr_live = ocr_on;
        if summary.mic_captions_live || captions_live(&default, project, listening_on, ocr_on) {
            summary.active_routes.push(words::CAPTIONS.to_string());
        }
        summary
    }

    pub fn description(&self) -> String {
        let mut destinations = self.active_routes.clone();
        if self.recording_phrase {
            destinations.push(flow_text::RECORDING_NOW.to_string());
        }
        if self.recording_files.is_some() {
            destinations.push(ng::LIVE_AUDIENCE_RECORDING.to_string());
        }
        if destinations.is_empty() {
            return if self.any_live() {
                words::UNKNOWN.to_string()
            } else {
                ng::LIVE_STRIP_IDLE.to_string()
            };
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
    fn a_row_leads_with_the_mark_of_what_it_does_and_a_problem_comes_first() {
        // Arguments: a problem, the switch, the running cards. The running cards belong to the
        // applied workflow and say nothing about a row that is off.
        assert_eq!(row_mark(None, false, 0), ItemMark::Off);
        assert_eq!(row_mark(None, false, 3), ItemMark::Off);
        // A workflow that is on tells whether any of its nodes runs.
        assert_eq!(row_mark(None, true, 0), ItemMark::Stopped);
        assert_eq!(row_mark(None, true, 1), ItemMark::Running);
        assert_eq!(row_mark(None, true, 3), ItemMark::Running);
        // A problem is never hidden behind what the workflow does, and a state nobody could
        // confirm has its own mark.
        for (running, live) in [(false, 0), (true, 0), (true, 2)] {
            for problem in [Problem::MissingSource, Problem::Different, Problem::ReadOnly] {
                assert_eq!(row_mark(Some(problem), running, live), ItemMark::Attention, "{problem:?} {running} {live}");
            }
            assert_eq!(row_mark(Some(Problem::Unknown), running, live), ItemMark::Unknown, "{running} {live}");
        }
    }

    #[test]
    fn a_row_writes_a_second_line_only_for_a_draft_and_its_recovery_source() {
        use cpui::{App, Context, Offscreen};
        let _lang = astarot_i18n::testing::use_language("en");
        struct Host(NodeGraphView, Projects, SegalTheme);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(
                    ui,
                    &NodeGraphContext {
                        theme: &self.2,
                        projects: &self.1,
                        voice: &VoiceState::default(),
                        voice_ready: true,
                        audience: &LiveAudienceSummary::default(),
                        width: 1280.,
                        height: 720.,
                    },
                );
            }
        }
        let draft = ng::STATE_DRAFT.to_string();
        for scale in [100, 125, 150, 200] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(scale).with_reduced_motion(true);
            let mut host = Host(NodeGraphView::new(), super::super::tests::sample_projects(), theme);
            // An edit of Plan A that is not saved makes its row a draft.
            host.0.switch_plan(1, &host.1);
            host.0.rename_current_plan("Edited".into());
            // An edit of Plan B is undone, and then the saved workflow changes from outside. The
            // list keeps the undone edit as a draft of its own, which names where it came from.
            host.0.switch_plan(2, &host.1);
            host.0.rename_current_plan("Undone".into());
            assert!(host.0.undo_current());
            host.1.saved[1].revision += 1;
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(1280., 720., 1.).unwrap();
            // Each row from the top: what a reader hears, and the line its name starts at.
            let mut rows = |host: &mut Host| {
                for _ in 0..4 {
                    let _ = ctx.frame(&mut target, host);
                }
                let tree = ctx.accessibility();
                let shot = target.snapshot();
                let pixel = |x: u32, y: u32| shot.pixels[(y * shot.width + x) as usize] & 0x00ff_ffff;
                let row_of = |index: usize| {
                    let prefix = format!("{index} / 4  ");
                    let named = |n: &cpui::accesskit::Node| {
                        let label = n.label().filter(|label| n.role() == Role::Button && label.starts_with(&prefix))?;
                        Some((label.to_owned(), n.bounds().unwrap()))
                    };
                    let (label, row) = tree.nodes.iter().find_map(|(_, n)| named(n)).expect("the list has four rows");
                    let (left, right, top, bottom) = (row.x0 as u32, row.x1 as u32, row.y0 as u32, row.y1 as u32);
                    // The row's own fill, then the text past the mark and its gap.
                    let background = pixel(left + 6, (top + bottom) / 2);
                    let text = left + 12 + 16 * scale as u32 / 100;
                    let line = (top..bottom).find(|&y| (text..right).any(|x| pixel(x, y) != background));
                    (label, line.expect("the row has a name") - top)
                };
                (1..=4).map(row_of).collect::<Vec<_>>()
            };
            let seen = rows(&mut host);
            let [default, edited, saved, recovered] = &seen[..] else { panic!("{seen:?}") };
            // A row without a draft has its name at the row's middle, and nothing below it. Its
            // words are those of a workflow that is off.
            let off = tr!(words::OFF, count = host.1.saved[1].graph.nodes.len()).to_string();
            assert_eq!(default.1, saved.1, "{scale}%: {seen:?}");
            assert!(saved.0.starts_with(&format!("3 / 4  Plan B  {off}  ")), "{}", saved.0);
            // A draft says so before its name, and on the second line where the text is large.
            let below = scale >= 150;
            assert_eq!(edited.0.starts_with(&format!("2 / 4  {draft}  Edited  ")), !below, "{}", edited.0);
            assert_eq!(edited.0.starts_with(&format!("2 / 4  Edited  {draft} · ")), below, "{}", edited.0);
            assert_eq!(edited.1 < default.1, below, "{scale}%: {seen:?}");
            // A recovered draft names its source on the second line at every scale.
            let from = tr!(flow_text::RECOVERED_DRAFT, source = "Plan B").to_string();
            assert!(recovered.0.starts_with(&format!("4 / 4  {draft}  Undone  {from}  ")), "{}", recovered.0);
            assert!(recovered.1 < default.1, "{scale}%: {seen:?}");
            // A change on its way adds its notice for a reader and writes on no row.
            host.1.busy = true;
            let waiting = rows(&mut host);
            let pending = words::PENDING.to_string();
            for (now, before) in waiting.iter().zip(&seen) {
                assert!(now.0.contains(&pending) && !before.0.contains(&pending), "{} / {}", now.0, before.0);
                assert_eq!(now.1, before.1, "{scale}%: {}", now.0);
            }
            // A problem gives its reason to a reader and writes on no row either.
            host.1.busy = false;
            host.1.saved[1].unresolved.push("external".into());
            let locked = rows(&mut host);
            let reason = ng::STATE_READ_ONLY.to_string();
            assert!(locked[2].0.starts_with(&format!("3 / 4  Plan B  {reason}  ")), "{}", locked[2].0);
            assert_eq!(locked[2].1, saved.1, "{scale}%");
            assert!(!locked[0].0.contains(&reason) && !locked[1].0.contains(&reason), "{locked:?}");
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
    fn handle_row(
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

    fn setup_card(
        &self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        compact: bool,
        created: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        use crate::setup_progress::SetupStepId;
        use astarot_i18n::keys::cpui::first_run as first;
        use cpui::IconName;
        let Some(progress) = &self.sidebar.setup else {
            return;
        };
        let title = tr!(
            first::PROGRESS,
            done = progress.completed,
            total = progress.total
        )
        .to_string();
        let next = progress.next_step();
        let detail = next.map_or_else(
            || first::STATE_READY.to_string(),
            |step| {
                let name = match step.id {
                    SetupStepId::Models => first::STEP_MODELS,
                    SetupStepId::Device => first::STEP_DEVICE,
                    SetupStepId::Vrchat => first::STEP_VRCHAT,
                    SetupStepId::Captions => first::STEP_CAPTIONS,
                };
                format!(
                    "{}\n{}",
                    name,
                    crate::first_run::step_status_label(step.status)
                )
            },
        );
        let hint = format!("{title}\n{detail}");
        let mut tools = segal_cpui::IconTools::default();
        let mut style = ui.theme();
        if compact {
            style.control_height_sm = 32.;
            style.font_size_sm = 16.;
        }
        ui.with_theme(style, |ui| {
        if compact {
            ui.row().w_fill().children(|ui| {
                segal_cpui::step_meter(ui, theme, &title, progress.completed, progress.total);
            });
        }
        ui.row().w_fill().gap(4.).items_center().children(|ui| {
            let open = ui.button("").ghost().small().icon(if next.is_none() {IconName::Check} else {IconName::List})
                .icon_only().aria_label(tr!(words::CHECKLIST)).aria_description(&hint).tooltip(&hint).response();
            if open.clicked() && !blocked { actions.push(NodeGraphAction::Checklist); }
            if !compact {
                ui.text(tr!(ng::SETUP_SHORT)).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                segal_cpui::step_meter(ui, theme, &title, progress.completed, progress.total);
            }
            let close = words::CLOSE_SETUP.to_string();
            if tools.command(ui, IconName::ChevronDown, &close, blocked.then_some(close.as_str())).clicked() && !blocked {
                actions.push(NodeGraphAction::SetupCard(true));
            }
        });
        tools.finish(ui);
        });
        if !compact && created && let Some(item) = progress.features.iter().find(|item| item.status != crate::setup_progress::StepStatus::Ready) {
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
                if ui.button(&label).small().ghost().icon_end(IconName::ChevronRight)
                    .aria_label(&label).aria_description(&why).tooltip(format!("{label}\n{why}")).clicked() && !blocked {
                    actions.push(target);
                }
            });
        }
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
    fn open_details_track_disconnect_and_pending_retry() {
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
                if self.0.sidebar.notifications_open {
                    self.0.status_bar(ui, &cx, true, false, &mut Vec::new());
                } else {
                    self.0.sidebar_page(ui, &cx, false, false, &mut Vec::new());
                }
            }
        }
        let mut app = Details(NodeGraphView::new(), super::super::tests::sample_projects(), LiveAudienceSummary::default());
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        let mut target = Offscreen::new(800., 600., 1.).unwrap();
        let has = |ctx: &Context, key: astarot_i18n::Key| {
            ctx.accessibility().nodes.iter().any(|(_, n)| n.label().or_else(|| n.value()) == Some(&key.to_string()))
        };
        app.0.sidebar.page = Page::Audience;
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, ng::LIVE_STRIP_IDLE));
        app.2.active_routes.push(words::VOICE.to_string());
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, words::VOICE));
        assert!(!has(&ctx, ng::LIVE_STRIP_IDLE));
        app.0.sidebar_memory(None, false);
        app.2 = LiveAudienceSummary::default();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, words::UNKNOWN));
        assert!(!has(&ctx, ng::LIVE_STRIP_IDLE));
        app.0.sidebar_memory(None, true);
        app.2.active_routes.push(words::CHAT.to_string());
        let _ = ctx.frame(&mut target, &mut app);
        assert!(has(&ctx, words::CHAT));
        assert!(!has(&ctx, words::UNKNOWN));
        app.0.sidebar.page = Page::Graph;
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
            assert!(find(words::AUDIENCE).1.bounds().unwrap().x1 <= result.bounds().unwrap().x0);
            assert!(find(words::SPEAKER).1.bounds().unwrap().x1 <= stop.x0);
            assert!(find(words::UNCONFIRMED).1.bounds().unwrap().x1 <= result.bounds().unwrap().x0);
            if width == 400. {
                let mute = find(voice_ui::MUTE_ROW).1.bounds().unwrap();
                let recording = find(flow_text::FILE_LIVE).1.bounds().unwrap();
                assert!(recording.x1 <= result.bounds().unwrap().x0);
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
