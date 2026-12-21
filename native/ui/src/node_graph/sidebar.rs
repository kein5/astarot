//! Workflow navigation. Selection never changes the applied project or its live routes.
use super::*;
use astarot_core::controller::messages::plan::workflow::{
    SidebarChange, StartChoice, StartPrompt, StartResult, StopReport, StopState,
};
use segal_cpui::{ItemCommand, ItemEvent, ItemLabels, ItemList, ItemRow};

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
    Report,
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
    compact: bool,
    return_plus: bool,
    return_resources: bool,
    return_settings: bool,
    setup: Option<crate::setup_progress::SetupProgress>,
    report: Option<StopReport>,
}

fn memory_label(memory: Option<(u64, Option<u64>)>, compact: bool) -> (String, bool) {
    let gib = |n: u64| n as f64 / 1073741824.0;
    match memory {
        None if compact => ("—".into(), false),
        None => (words::UNAVAILABLE.to_string(), false),
        Some((used, limit)) => {
            let over = limit.is_some_and(|max| used > max);
            let label = match limit {
                Some(max) if !compact => format!("{:.1} / {:.1} GiB", gib(used), gib(max)),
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
        let width = if compact {
            70.
        } else if cx.width < RIGHT_DRAWER_BREAKPOINT {
            230.
        } else {
            let available = (cx.width * 0.25).max(270.);
            // Make room for scaled row controls without crowding the canvas.
            (270. * (t.ui_scaling_percent as f32 / 100.).max(1.)).min(available)
        };
        let short = cx.height < 380.;
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let created = !cx.projects.saved.is_empty() || !self.unsaved_order.is_empty();
        let setup = match (self.sidebar.setup.is_some(), created) {
            (false, _) => 0.,
            (true, true) => 76.,
            (true, false) => 440.,
        };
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
            .bg(t.palette.rail)
            // Two 32 px controls and a 4 px gap fit in the 70 px rail.
            .px(if compact { 1. } else { 10. })
            .py(if short {
                2.
            } else {
                10.
            })
            .gap(if short { 1. } else { 4. })
            .children(|ui| {
                // Both widths share a hit target. Keep it outside scrolling content.
                if !short && cx.width >= COMPACT_BREAKPOINT {
                    let label = if compact { words::EXPAND } else { words::COLLAPSE }.to_string();
                    let mut controls = ui.theme();
                    controls.control_height_sm = controls.control_height_sm.clamp(32., 48.);
                    controls.font_size_sm = controls.font_size_sm.min(22.);
                    ui.with_theme(controls, |ui| {
                        ui.row().w_fill().px(if compact { 9. } else { 0. }).children(|ui| {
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
                    if !short && !tight {
                        // i18n-exempt: ASTAROT brand and its initial on the compact rail.
                        ui.text(if compact { "A" } else { "ASTAROT" })
                            .font_weight(FontWeight::BOLD)
                            .text_size(17.)
                            .text_color(t.palette.primary);
                    }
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
                            .font_weight(FontWeight::SEMIBOLD);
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
                    self.page_buttons(ui, t, compact, blocked, actions);
                };
                if tight {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(4.).children(navigation);
                    });
                } else {
                    let mut navigation = navigation;
                    navigation(ui);
                }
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
                        .outline()
                        .w_fill()
                        .clicked()
                    });
                    if stop_files && !blocked {
                        actions.push(NodeGraphAction::StopFiles(id));
                    }
                }
            });
    }

    pub(crate) fn status_bar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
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
        if cx.width < 800. {
            bar.font_size_sm = bar.font_size_sm.min(16.);
        }
        bar.spacing = 4.;
        ui.with_theme(bar, |ui| {
            ui.row()
                .w_fill()
                .h(BAR_HEIGHT)
                .gap(8.)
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
                    } else if self.has_stop_receipt() {
                        Some((words::STOPPED, ng::EMERGENCY_STOPPED_BANNER))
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
                    if report.is_some() || (failed && !pending) {
                        let (summary, caption) = report_caption(report);
                        if ui
                            .button(if cx.width < 640. { "" } else { &summary })
                            .when(cx.width < 640., |b| b.icon(IconName::List).icon_only())
                            .small()
                            .outline()
                            .aria_label(tr!(words::REPORT))
                            .aria_description(&caption)
                            .tooltip(&caption)
                            .clicked()
                            && !blocked
                        {
                            self.sidebar.page = Page::Report;
                            open = true;
                        }
                    }
                    ui.row().w_fill().items_center().gap(4.).children(|ui| {
                        if !self.sidebar.offline && cx.audience.any_live() {
                            let detail = cx.audience.description();
                            if ui
                                .button("")
                                .icon(IconName::ChevronUp)
                                .icon_only()
                                .small()
                                .outline()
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
                    let mut danger = danger_theme(&ui.theme(), t);
                    danger.control_height = 44.;
                    danger.font_size = 22.;
                    danger = danger.with_accent(t.palette.state_failed);
                    let scope = ng::STOP_SCOPE.to_string();
                    let tip = format!("{} · {scope}", flow_text::STOP_ALL);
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
                    if stop.clicked() && !pending && !self.sidebar.offline && !blocked {
                        self.request_stop(cx, actions);
                    }
                });
        });
        open
    }

    fn page_buttons(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        compact: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let (usage, over) = memory_label(self.sidebar.memory, compact);
        let full = memory_label(self.sidebar.memory, false).0;
        let hint = format!("{} {full}", words::RESOURCES);
        let mut controls = ui.theme();
        if compact {
            controls.control_height_sm = 32.;
            controls.font_size_sm = controls.font_size_sm.min(20.);
        }
        let below = compact || theme.typography.description > 12.;
        let value = |ui: &mut Ui<'_>| {
            let color = if over {
                theme.palette.state_warning
            } else {
                theme.palette.secondary_text
            };
            ui.text(if compact {
                usage.trim_end_matches(" GiB")
            } else {
                &usage
            })
            .mono()
            .w_fill()
            .text_size(theme.typography.description.max(12.))
            .text_color(color);
        };
        ui.with_theme(controls, |ui| {
            ui.row().w_fill().gap(4.).items_center().children(|ui| {
                let mut meter = ui.theme();
                if over {
                    meter.foreground = theme.palette.state_warning;
                }
                let resources = ui.with_theme(meter, |ui| {
                    ui.button("")
                        .small()
                        .outline()
                        .icon(IconName::Cpu)
                        .icon_only()
                        .aria_label(&hint)
                        .tooltip(&hint)
                        .response()
                });
                if !blocked && std::mem::take(&mut self.sidebar.return_resources) {
                    ui.focus(&resources);
                }
                if resources.clicked() && !blocked {
                    self.sidebar.page = Page::Resources;
                }
                if !below {
                    value(ui);
                }
                let settings = ui
                    .button("")
                    .small()
                    .outline()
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
        if below {
            value(ui);
        }
    }

    pub(super) fn close_sidebar_page(&mut self) {
        self.sidebar.page = Page::Graph;
    }

    fn plus(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool) {
        let add = ui
            .button("")
            .icon(IconName::Plus)
            .icon_only()
            .small()
            .outline()
            .aria_label(tr!(ng::stage2::NEW_WORKFLOW))
            .tooltip(tr!(ng::stage2::NEW_WORKFLOW))
            .disabled(cx.projects.busy)
            .response();
        if self.sidebar.return_plus && !blocked {
            ui.focus(&add);
            self.sidebar.return_plus = false;
        }
        if add.clicked() && !blocked && !cx.projects.busy {
            self.template_dialog.open_dialog();
            self.sidebar.return_plus = true;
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
                let exception = if missing.binary_search(&id).is_ok() {
                    Some(words::MISSING_SOURCE.to_string())
                } else if differs {
                    Some(words::DIFFERENT.to_string())
                } else if !item.unresolved.is_empty() {
                    Some(ng::STATE_READ_ONLY.to_string())
                } else if self.sidebar.offline
                    || (applied
                        && !running
                        && (self.sidebar.unconfirmed
                            || projects.last_stop.is_some_and(|(_, ok)| !ok)))
                {
                    Some(words::UNKNOWN_SHORT.to_string())
                } else {
                    None
                };
                let explain = exception.is_some() || draft.is_some();
                let detail = exception.unwrap_or_else(|| if running {
                    tr!(
                        words::LIVE,
                        live = live.len(),
                        count = active.graph.nodes.len()
                    )
                    .to_string()
                } else {
                    tr!(words::OFF, count = count).to_string()
                });
                // Keep the source out of the middle-ellipsized title.
                if let Some((_, source)) = draft.and_then(|d| d.recovered_from.as_ref()) {
                    let from = tr!(flow_text::RECOVERED_DRAFT, source = source).to_string();
                    return (format!("{}  {name}", ng::STATE_DRAFT), format!("{from}  {detail}"), running, explain);
                }
                if draft.is_some() && t.ui_scaling_percent >= 150 {
                    return (name, format!("{} · {detail}", ng::STATE_DRAFT), running, explain);
                }
                let title = if draft.is_some() {
                    format!("{} · {name}", ng::STATE_DRAFT)
                } else {
                    name
                };
                (title, detail, running, explain)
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
            .map(|(&(id, p), (name, detail, on, _))| ItemRow {
                id,
                name,
                detail,
                on: *on,
                busy: blocked || projects.busy || projects.stopping,
                toggle_disabled_reason: if self.sidebar.offline {
                    Some(unknown.as_str())
                } else if !*on && missing.binary_search(&id).is_ok() {
                    Some(missing_reason.as_str())
                } else if !p.unresolved.is_empty() {
                    Some(readonly.as_str())
                } else {
                    None
                },
                commands: &commands[..if id == 0 || missing.binary_search(&id).is_ok() {
                    1
                } else if is_unsaved_plan_id(id) {
                    2
                } else {
                    3
                }],
            })
            .collect();
        self.sidebar.rows.0.context_actions();
        let event = self.sidebar.rows.0.show_with_details(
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
            |index| data[index].3,
        );
        let single = rows.len() == 1;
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
        if single && !self.sidebar.offline && projects.problems.is_empty() {
            ui.text(tr!(words::EMPTY))
                .w_fill()
                .text_size(13.)
                .text_color(t.palette.secondary_text);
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
                < cx.width - 160.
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
                let size = if cx.width < 640. { 22. } else { 28. };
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
            ui.text(label.to_string()).text_size(text_size).truncate();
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
                    let back = ui
                        .button(tr!(ng::BACK_TO_GRAPH))
                        .small()
                        .outline()
                        .response();
                    Self::voice_actions(ui, cx, actions);
                    back
                });
            if !blocked
                && (back.clicked() || ui.input().preedit.is_empty() && ui.take_key(Key::Escape))
            {
                self.sidebar.return_resources = self.sidebar.page == Page::Resources;
                self.sidebar.page = Page::Graph;
                return;
            }
            match self.sidebar.page {
                Page::Report => {
                    ui.scroll().fill().children(|ui| {
                        ui.column()
                            .w_fill()
                            .gap(cx.theme.spacing.small)
                            .children(|ui| {
                                if self.stop_pending || cx.projects.stopping {
                                    ui.text(tr!(flow_text::STOPPING)).w_fill();
                                } else if let Some(report) = self.sidebar.report {
                                    for (key, state) in report_items(report) {
                                        let text = format!("{}　{}", key, state_label(state));
                                        let tone = if state == StopState::Stopped {
                                            ReadoutTone::Info
                                        } else {
                                            ReadoutTone::Warning
                                        };
                                        status_readout(ui, cx.theme, tone, &text);
                                    }
                                } else if self.sidebar.unconfirmed || cx.projects.last_stop.is_some_and(|(_, ok)| !ok) {
                                    ui.text(tr!(flow_text::STOP_FAILED)).w_fill();
                                } else {
                                    self.sidebar.page = Page::Graph;
                                }
                            });
                    });
                }
                Page::Resources => {
                    ui.text(tr!(words::RESOURCES)).font_weight(FontWeight::BOLD);
                    ui.text(memory_label(self.sidebar.memory, false).0).mono();
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(8.).children(|ui| {
                            if ui.button(tr!(words::CATALOG)).outline().clicked() && !blocked {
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
                                    if ui.button(label).w_fill().outline().clicked() && !blocked {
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
        if captions_live(&default, project, listening_on, ocr_on) {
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
    fn limits_and_missing_measurements_are_distinct_from_measured_zero() {
        let gib = 1 << 30;
        assert_ne!(
            memory_label(None, false),
            memory_label(Some((0, None)), false)
        );
        assert_eq!(
            memory_label(Some((gib, Some(2 * gib))), false),
            ("1.0 / 2.0 GiB".into(), false)
        );
        assert_eq!(
            memory_label(Some((2 * gib, Some(gib))), true),
            ("2.0 GiB".into(), true)
        );
        assert!(!memory_label(Some((gib, Some(gib))), false).1);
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
                        |ui: &mut Ui<'_>| ui.button(tr!(words::CANCEL)).outline().clicked();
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
    let full = format!(
        "{label} · {}",
        targets.join(&flow_text::LIST_SEPARATOR.to_string())
    );
    let summary = if targets.len() > 1 {
        format!("{label} · {first} +{}", targets.len() - 1)
    } else {
        full.clone()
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
        use crate::setup_progress::{SetupStepId, StepStatus};
        use astarot_i18n::keys::cpui::first_run as first;
        use cpui::IconName;
        use segal_cpui::{StatusCard, StatusLine};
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
                    "{} · {}",
                    name,
                    crate::first_run::step_status_label(step.status)
                )
            },
        );
        let card = StatusCard {
            title: &title,
            lines: &[],
            fallback: StatusLine {
                icon: if next.is_none() {
                    IconName::Check
                } else {
                    IconName::List
                },
                text: &detail,
            },
            alert: next.is_some_and(|step| step.status == StepStatus::Failed),
            action: (),
            label: &words::CHECKLIST.to_string(),
            action_icon: IconName::List,
            destructive: false,
        };
        if created && !compact {
            ui.row().w_fill().gap(4.).children(|ui| {
                if ui
                    .button(format!("{} / {}", progress.completed, progress.total))
                    .small()
                    .outline()
                    .icon(IconName::List)
                    .w_fill()
                    .aria_label(tr!(words::CHECKLIST))
                    .aria_description(&title)
                    .tooltip(&title)
                    .clicked()
                    && !blocked
                {
                    actions.push(NodeGraphAction::Checklist);
                }
                if ui
                    .button("")
                    .icon(IconName::ChevronDown)
                    .icon_only()
                    .small()
                    .ghost()
                    .aria_label(tr!(words::CLOSE_SETUP))
                    .tooltip(tr!(words::CLOSE_SETUP))
                    .disabled(blocked)
                    .clicked()
                    && !blocked
                {
                    actions.push(NodeGraphAction::SetupCard(true));
                }
            });
        } else if card
            .show(ui, theme, compact, |p, i, r, c| p.icon(i, r, c))
            .is_some()
            && !blocked
        {
            actions.push(NodeGraphAction::Checklist);
        }
        if !compact {
            for item in progress
                .features
                .iter()
                .filter(|f| f.status != StepStatus::Ready)
                .take(if created { 1 } else { usize::MAX })
            {
                let why = crate::first_run::feature_status_words(item)
                    .unwrap_or_else(|| crate::first_run::step_status_label(item.status));
                let label = format!("{} · {}", item.feature.label(), why);
                if !created {
                    ui.text(&why)
                        .w_fill()
                        .text_size(theme.typography.description);
                }
                if ui
                    .button(item.feature.label().to_string())
                    .aria_label(&label)
                    .tooltip(&label)
                    .small()
                    .outline()
                    .w_fill()
                    .clicked()
                    && !blocked
                {
                    let target = match item.block.as_ref().map(|b| b.reason.as_str()) {
                        Some("asr_engine") => NodeGraphAction::OpenSetting("transcription.engine"),
                        Some("asr_models") => {
                            NodeGraphAction::OpenSetting("transcription.downloads")
                        }
                        Some("translation_model" | "translation_downloading") => {
                            NodeGraphAction::OpenSetting("translation.downloads")
                        }
                        _ => NodeGraphAction::OpenCommonSettings(Some(item.target)),
                    };
                    actions.push(target);
                }
            }
            if created
                && progress
                    .features
                    .iter()
                    .any(|f| f.status != StepStatus::Ready)
            {
                return;
            }
            for step in &progress.steps[1..] {
                if step.status == StepStatus::Ready {
                    continue;
                }
                if ui
                    .button(step.id.default_page().label().to_string())
                    .small()
                    .w_fill()
                    .clicked()
                    && !blocked
                {
                    actions.push(NodeGraphAction::OpenCommonSettings(Some(
                        step.id.default_page(),
                    )));
                }
                if created {
                    return;
                }
            }
            // The collapsed setup summary already has its own close button.
            if created {
                return;
            }
        }
        let close = words::CLOSE_SETUP.to_string();
        if ui
            .button(if compact { "" } else { &close })
            .when(compact, |b| b.icon(IconName::Close).tooltip(&close))
            .aria_label(&close)
            .small()
            .ghost()
            .w_fill()
            .disabled(blocked)
            .clicked()
            && !blocked
        {
            actions.push(NodeGraphAction::SetupCard(true));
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
                self.0.sidebar_page(ui, &cx, false, false, &mut Vec::new());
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
        app.0.sidebar.page = Page::Report;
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
                    self.view.status_bar(ui, &cx, false, &mut actions);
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
            let result = &find(words::REPORT).1;
            let detail = result.description().unwrap();
            for key in [words::DOWNLOADS, words::SERVERS, words::CONNECTIONS] {
                assert!(detail.contains(&key.to_string()));
            }
            let stop = find(flow_text::STOP_ALL).1.bounds().unwrap();
            assert_eq!(stop.x1, if width == 400. { 388. } else { width as f64 });
            assert_eq!((stop.width(), stop.height()), (44., 44.));
            assert!(result.bounds().unwrap().x1 <= find(words::AUDIENCE).1.bounds().unwrap().x0);
            assert!(find(words::SPEAKER).1.bounds().unwrap().x1 <= stop.x0);
            assert!(find(words::UNCONFIRMED).1.bounds().unwrap().x1 <= result.bounds().unwrap().x0);
            if width == 400. {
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
