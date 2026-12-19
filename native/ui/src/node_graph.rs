//! Graph-first settings workspace (Report C: "graph-first" design).
//!
//! Layout structure:
//! - Top bar: Route preset selector, Duplicate, Common settings, Mute, Stop speech, Stop all.
//! - Live status strip (pinned outside zoom/drawer): active routes & who can hear/see them.
//! - Canvas toolbar: Search & List (`/`), To selection, Undo/Redo, wheel mode, zoom controls, Fit view (`0`).
//! - Central workspace: full canvas when unselected; right pane (30%, 320–400px) at >= 960px or
//!   bottom pane (44%, 145–320px) below 960px when a node or Search & List is open; vertical flow
//!   below 620px without altering saved `[x, y]` coordinates.
//! - Bottom bar: active plan name, draft/unapplied/stopped status, plan name input, Discard, Save,
//!   and Stop all & Apply.

pub mod canvas;
pub mod inspector;
pub mod search;

use std::collections::HashMap;

use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::default_xy;
use astarot_core::controller::messages::plan::view_state::{GraphViewState, SavedViewport};
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::voice_ui;
use astarot_i18n::tr;
use cpui::{FontWeight, Key, Place, Rect, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, danger_theme, idle_danger_theme, status_readout};

use crate::io_flow::Projects;
use crate::settings_frame::PageId;
use crate::voice_controls::VoiceState;

use self::canvas::{CanvasEvent, GraphCanvas, VERTICAL_BREAKPOINT, ZOOM_STEP};
use self::inspector::{InspectorAction, show_inspector};
use self::search::{NodeMeta, SearchAction, SearchPanel, build_node_catalog};

/// App-width breakpoint (logical px) switching the overlay panel from bottom (< 960) to right (>= 960).
pub const RIGHT_DRAWER_BREAKPOINT: f32 = 960.0;
/// App-width breakpoint (logical px) entering compact mode (< 680) while keeping Emergency Stop,
/// live audience status, and Search & List permanently visible.
pub const COMPACT_BREAKPOINT: f32 = 680.0;
/// Approved mock overlay panel width (logical px) at >= 960px app width.
pub const OVERLAY_RIGHT_WIDTH: f32 = 398.0;
/// Approved mock inset (logical px) for the right overlay panel (right/top/bottom = 14px).
pub const OVERLAY_RIGHT_MARGIN: f32 = 14.0;
/// Approved mock inset (logical px) for the bottom overlay panel (left/right/bottom = 12px).
pub const OVERLAY_BOTTOM_MARGIN: f32 = 12.0;
/// Approved mock maximum height ratio of graph viewport for the bottom overlay panel (52%).
pub const OVERLAY_BOTTOM_HEIGHT_RATIO: f32 = 0.52;
/// Approved mock maximum height (logical px) for the bottom overlay panel (460px).
pub const OVERLAY_BOTTOM_MAX_HEIGHT: f32 = 460.0;

/// Maximum undo entries kept per open plan draft.
const MAX_UNDO: usize = 64;

/// Which detail drawer is open, if any (at most one, per Report C §2).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum DetailDrawer {
    #[default]
    Closed,
    Node(String),
    Search,
}

/// Summary of what is currently live and who can hear or see it (always pinned outside canvas).
#[derive(Debug, Clone, Default)]
pub struct LiveAudienceSummary {
    pub active_routes: Vec<String>,
    pub has_external_audience: bool,
    pub recording_files: Option<u64>,
}

/// Inputs passed to [`NodeGraphView::show`] each frame.
pub struct NodeGraphContext<'a> {
    pub theme: &'a SegalTheme,
    pub projects: &'a Projects,
    pub voice: &'a VoiceState,
    pub voice_ready: bool,
    pub audience: &'a LiveAudienceSummary,
    pub width: f32,
    pub height: f32,
}

/// Actions requested by [`NodeGraphView`] for its host (`SettingsApp`) to execute.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeGraphAction {
    OpenCommonSettings(Option<PageId>),
    SaveProject(Box<Project>),
    ApplyProject(Box<Project>),
    StopAll,
    StopSpeech,
    ToggleMute,
    StopFiles(u64),
    PersistViewState(Box<GraphViewState>),
}

/// Per-plan draft and undo/redo history so switching plans preserves unsaved drafts (Report C §3).
#[derive(Debug, Clone)]
struct PlanDraft {
    project: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
}

impl PlanDraft {
    fn new(project: Project) -> Self {
        Self { project, undo: Vec::new(), redo: Vec::new() }
    }

    fn push_undo(&mut self, snapshot: Project) {
        if self.undo.len() >= MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(snapshot);
        self.redo.clear();
    }

    fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.project.clone());
        self.project = prev;
        true
    }

    fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.project.clone());
        self.project = next;
        true
    }
}

/// Measured rectangles from the last frame, used for layout & responsive tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct GraphLayoutMetrics {
    pub vertical_mode: bool,
    pub compact: bool,
    pub right_drawer: bool,
    pub drawer_open: bool,
    pub canvas_w: f32,
    pub canvas_h: f32,
    pub drawer_w: f32,
    pub drawer_h: f32,
    pub panel_rect: Option<Rect>,
}

/// Stateful graph-first workspace.
#[derive(Debug, Default)]
pub struct NodeGraphView {
    /// Currently displayed plan ID (`0` = default, or saved plan ID, or `u64::MAX` for an unsaved new copy).
    current_plan_id: u64,
    /// Drafts keyed by plan ID so switching plans does not destroy unsaved edits.
    drafts: HashMap<u64, PlanDraft>,
    /// Persisted revisit state (`lastPlanId`, per-plan camera, `wheel_zoom`).
    view_state: GraphViewState,
    view_state_loaded: bool,
    needs_initial_fit: bool,
    view_state_dirty: bool,
    pub canvas: GraphCanvas,
    /// Currently selected node ID (independent of whether the detail drawer is open, so × / Esc
    /// close the panel while keeping selection, whereas empty-space click clears selection).
    pub selected_node: Option<String>,
    pub drawer: DetailDrawer,
    previous_drawer: Option<DetailDrawer>,
    search: SearchPanel,
    focus_inspector_next: bool,
    /// True after Emergency Stop (`StopAll`) is triggered until any route becomes active again.
    pub emergency_stopped: bool,
    pub metrics: GraphLayoutMetrics,
}

impl NodeGraphView {
    pub fn new() -> Self {
        Self {
            needs_initial_fit: true,
            ..Self::default()
        }
    }

    /// Loads persisted revisit state (`lastPlanId`, zoom, pan, wheel mode) once on entry.
    pub fn restore_view_state(&mut self, state: GraphViewState, projects: &Projects) {
        if self.view_state_loaded {
            return;
        }
        self.view_state_loaded = true;
        self.view_state = state;
        // Reopen last edited plan if it still exists; otherwise fall back to default (0).
        let target_id = if self.view_state.last_plan_id == 0
            || projects.saved.iter().any(|p| p.id == self.view_state.last_plan_id)
        {
            self.view_state.last_plan_id
        } else {
            0
        };
        self.current_plan_id = target_id;
        if let Some(vp) = self.view_state.viewport_for(target_id) {
            self.canvas.camera.zoom = vp.zoom;
            self.canvas.camera.pan_x = vp.pan[0];
            self.canvas.camera.pan_y = vp.pan[1];
            self.needs_initial_fit = false;
        } else {
            self.needs_initial_fit = true;
        }
    }

    /// Called by the host after `Core::save_project` succeeds.
    pub fn on_saved_project(&mut self, saved: Project) {
        self.drafts.remove(&u64::MAX);
        let id = saved.id;
        self.drafts.insert(id, PlanDraft::new(saved));
        self.current_plan_id = id;
        self.view_state.last_plan_id = id;
        self.record_viewport_dirty();
    }

    /// Currently opened plan ID (`0` = default, `u64::MAX` = unsaved duplicate).
    pub fn current_plan_id(&self) -> u64 {
        self.current_plan_id
    }

    /// Currently selected node ID (persists when closing the panel via × or Esc).
    pub fn selected_node_id(&self) -> Option<&str> {
        self.selected_node.as_deref()
    }

    /// Returns the live edited project snapshot for testing/inspection.
    pub fn current_project(&self, projects: &Projects) -> Project {
        if let Some(draft) = self.drafts.get(&self.current_plan_id) {
            return draft.project.clone();
        }
        Self::base_project(self.current_plan_id, projects)
    }

    fn base_project(id: u64, projects: &Projects) -> Project {
        if id == 0 {
            projects.default.clone()
        } else {
            projects
                .saved
                .iter()
                .find(|p| p.id == id)
                .cloned()
                .unwrap_or_else(|| projects.default.clone())
        }
    }

    fn ensure_draft(&mut self, projects: &Projects) {
        if self.current_plan_id == 0 {
            // Default plan tracks live config unless duplicated.
            let fresh = projects.default.clone();
            self.drafts.insert(0, PlanDraft::new(fresh));
            return;
        }
        if !self.drafts.contains_key(&self.current_plan_id) {
            let base = Self::base_project(self.current_plan_id, projects);
            self.drafts.insert(self.current_plan_id, PlanDraft::new(base));
        }
    }

    fn is_dirty(&self, projects: &Projects) -> bool {
        if self.current_plan_id == 0 {
            return false;
        }
        if self.current_plan_id == u64::MAX {
            return true;
        }
        let Some(draft) = self.drafts.get(&self.current_plan_id) else {
            return false;
        };
        let base = Self::base_project(self.current_plan_id, projects);
        draft.project != base
    }

    fn record_viewport_dirty(&mut self) {
        self.view_state.last_plan_id = if self.current_plan_id == u64::MAX { 0 } else { self.current_plan_id };
        self.view_state.set_viewport(
            self.view_state.last_plan_id,
            SavedViewport {
                zoom: self.canvas.camera.zoom,
                pan: [self.canvas.camera.pan_x, self.canvas.camera.pan_y],
            },
        );
        self.view_state_dirty = true;
    }

    fn switch_plan(&mut self, plan_id: u64, projects: &Projects) {
        if self.current_plan_id == plan_id {
            return;
        }
        self.current_plan_id = plan_id;
        self.selected_node = None;
        self.drawer = DetailDrawer::Closed;
        self.previous_drawer = None;
        self.search.clear();
        self.canvas.cancel_drag();
        self.ensure_draft(projects);
        if let Some(vp) = self.view_state.viewport_for(plan_id) {
            self.canvas.camera.zoom = vp.zoom;
            self.canvas.camera.pan_x = vp.pan[0];
            self.canvas.camera.pan_y = vp.pan[1];
            self.needs_initial_fit = false;
        } else {
            self.needs_initial_fit = true;
        }
        self.record_viewport_dirty();
    }

    fn promote_default_to_draft(&mut self, projects: &Projects) {
        let base = self.current_project(projects);
        let base_name = if base.name.is_empty() {
            ng::PRESET_DEFAULT.to_string()
        } else {
            base.name.clone()
        };
        let copy = base.duplicate(tr!(flow_text::COPY_NAME, name = base_name).to_string());
        self.drafts.insert(u64::MAX, PlanDraft::new(copy));
        self.current_plan_id = u64::MAX;
    }

    /// Renders the complete C-plan node graph workspace and returns host actions.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>) -> Vec<NodeGraphAction> {
        let mut actions = Vec::new();
        let theme = cx.theme;
        self.ensure_draft(cx.projects);
        if !cx.audience.active_routes.is_empty() || cx.audience.recording_files.is_some() {
            self.emergency_stopped = false;
        }

        // Switching widths follow app width directly (< 960 narrow, < 680 compact).
        let vertical_mode = cx.width <= VERTICAL_BREAKPOINT;
        let compact = cx.width < COMPACT_BREAKPOINT;
        let right_drawer = cx.width >= RIGHT_DRAWER_BREAKPOINT;
        let drawer_open = !matches!(self.drawer, DetailDrawer::Closed);

        // Keyboard Undo / Redo (when not typing inside a text input).
        if ui.input().preedit.is_empty() && self.current_plan_id != 0 {
            if ui.take_key(Key::Undo)
                && let Some(draft) = self.drafts.get_mut(&self.current_plan_id)
            {
                draft.undo();
            } else if ui.take_key(Key::Redo)
                && let Some(draft) = self.drafts.get_mut(&self.current_plan_id)
            {
                draft.redo();
            }
        }

        let project_snapshot = self.current_project(cx.projects);
        let catalog = build_node_catalog(&project_snapshot);
        let is_editable_copy = self.current_plan_id != 0 && project_snapshot.unresolved.is_empty();
        let dirty = self.is_dirty(cx.projects);
        let unlocked = !cx.projects.busy;

        // Initial Fit View once viewport dimensions are known.
        if self.needs_initial_fit && self.canvas.viewport.w > 1.0 && self.canvas.viewport.h > 1.0 {
            self.canvas
                .camera
                .fit_nodes(&project_snapshot.graph.nodes, self.canvas.viewport.w, self.canvas.viewport.h);
            self.needs_initial_fit = false;
        }

        ui.column()
            .fill()
            .gap(theme.spacing.xsmall)
            .bg(theme.palette.canvas)
            .children(|ui| {
                // 1. Top bar (Route preset selector | Common settings, Mute, Stop speech, Stop all).
                self.render_top_bar(ui, cx, compact, unlocked, &mut actions);

                // 2. Always-visible live status & audience strip (never hidden by zoom, panels, or < 680px).
                self.render_live_audience_strip(ui, cx, compact, &mut actions);

                // 3. Canvas toolbar (Search & list, To selection, Undo/Redo | Wheel mode, Zoom, Fit).
                self.render_canvas_toolbar(ui, theme, compact, &project_snapshot, &catalog, &mut actions);

                // 4. Central area: canvas always gets 100% of the workspace width/height.
                // Detail and Search panels float as overlays and never push the graph by even 1px.
                let selected_id_owned = self.selected_node_id().map(str::to_owned);
                let mut canvas_events = Vec::new();
                let mut inspector_action = None;
                let mut search_action = None;
                let mut return_to_default = false;

                // Compute overlay rect from last-frame canvas viewport (updated after layout).
                let panel_rect = if drawer_open && project_snapshot.unresolved.is_empty() {
                    self.compute_overlay_rect(right_drawer)
                } else {
                    None
                };
                self.canvas.overlay_rect = panel_rect;

                if !project_snapshot.unresolved.is_empty() {
                    let kinds = project_snapshot.unresolved.join(", ");
                    ui.column()
                        .fill()
                        .p(theme.spacing.large)
                        .gap(theme.spacing.medium)
                        .bg(theme.palette.rail)
                        .rounded(theme.radii.control)
                        .border(1.0, theme.palette.border)
                        .children(|ui| {
                            ui.heading(tr!(ng::STATE_READ_ONLY))
                                .text_size(theme.typography.subheading)
                                .font_weight(FontWeight::SEMIBOLD);
                            status_readout(
                                ui,
                                theme,
                                ReadoutTone::Warning,
                                &tr!(ng::UNRESOLVED_NOTICE, kinds = kinds).to_string(),
                            );
                            let back_btn = ui
                                .button(tr!(ng::PRESET_DEFAULT))
                                .small()
                                .primary()
                                .response();
                            if back_btn.clicked() {
                                return_to_default = true;
                            }
                        });
                } else {
                    ui.column().fill().children(|ui| {
                        canvas_events = self.canvas.show(
                            ui,
                            theme,
                            &project_snapshot,
                            &catalog,
                            selected_id_owned.as_deref(),
                            self.view_state.wheel_zoom,
                            project_snapshot.unresolved.is_empty(),
                            vertical_mode,
                        );
                    });

                    // Recompute overlay rect against the live canvas viewport so it tracks resizes immediately.
                    let active_overlay = if drawer_open {
                        self.compute_overlay_rect(right_drawer)
                    } else {
                        None
                    };
                    self.canvas.overlay_rect = active_overlay;

                    if let Some(rect) = active_overlay {
                        ui.overlay(Place::At(rect.x, rect.y))
                            .w(rect.w)
                            .h(rect.h)
                            .rounded(theme.radii.control)
                            .border(1.0, theme.palette.border)
                            .overflow_hidden()
                            .children(|ui| match &self.drawer {
                                DetailDrawer::Closed => {}
                                DetailDrawer::Node(node_id) => {
                                    if let Some(meta) = catalog.iter().find(|m| &m.id == node_id) {
                                        inspector_action = show_inspector(
                                            ui,
                                            theme,
                                            &project_snapshot,
                                            meta,
                                            is_editable_copy,
                                            unlocked,
                                            compact,
                                            self.emergency_stopped,
                                            &mut self.focus_inspector_next,
                                        );
                                    }
                                }
                                DetailDrawer::Search => {
                                    search_action = self.search.show(
                                        ui,
                                        theme,
                                        &catalog,
                                        selected_id_owned.as_deref(),
                                    );
                                }
                            });
                    }
                }

                let final_overlay = if drawer_open && project_snapshot.unresolved.is_empty() {
                    self.compute_overlay_rect(right_drawer)
                } else {
                    None
                };
                self.metrics = GraphLayoutMetrics {
                    vertical_mode,
                    compact,
                    right_drawer,
                    drawer_open,
                    canvas_w: self.canvas.viewport.w,
                    canvas_h: self.canvas.viewport.h,
                    drawer_w: final_overlay.map_or(0.0, |r| r.w),
                    drawer_h: final_overlay.map_or(0.0, |r| r.h),
                    panel_rect: final_overlay,
                };

                if return_to_default {
                    self.switch_plan(0, cx.projects);
                }

                // Global Escape closes Search or Node panel while keeping selection (per screen rules).
                if ui.input().preedit.is_empty() && drawer_open && ui.take_key(Key::Escape) {
                    match &self.drawer {
                        DetailDrawer::Search => self.close_search(),
                        DetailDrawer::Node(_) => self.close_inspector_keeping_selection(),
                        DetailDrawer::Closed => {}
                    }
                }

                // Apply canvas, search, and inspector events.
                self.apply_canvas_events(canvas_events, &project_snapshot, cx.projects, right_drawer);
                if let Some(sa) = search_action {
                    self.apply_search_action(sa, &project_snapshot, right_drawer);
                }
                if let Some(ia) = inspector_action {
                    self.apply_inspector_action(ia, cx.projects, &mut actions);
                }

                // 5. Bottom bar (Active plan name, status badge, plan name, Discard, Save, Stop all & Apply).
                self.render_bottom_bar(ui, cx, dirty, unlocked, &mut actions);
            });

        if std::mem::take(&mut self.view_state_dirty) {
            actions.push(NodeGraphAction::PersistViewState(Box::new(self.view_state.clone())));
        }
        actions
    }

    fn render_top_bar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        compact: bool,
        unlocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let theme = cx.theme;
        // Build preset options: Default (0) + saved plans + unsaved copy if active.
        let mut options: Vec<(String, String)> = Vec::new();
        options.push(("0".to_owned(), ng::PRESET_DEFAULT.to_string()));
        for p in &cx.projects.saved {
            let label = if !p.unresolved.is_empty() {
                format!("{} ({})", p.name, ng::STATE_READ_ONLY)
            } else {
                p.name.clone()
            };
            options.push((p.id.to_string(), label));
        }
        if self.current_plan_id == u64::MAX {
            let name = self
                .drafts
                .get(&u64::MAX)
                .map_or_else(|| ng::STATE_DRAFT.to_string(), |d| d.project.name.clone());
            options.push((u64::MAX.to_string(), format!("{name} ({})", ng::STATE_DRAFT)));
        }

        let mut chosen_key = self.current_plan_id.to_string();
        let can_stop_speech = cx.voice_ready && cx.voice.can_stop();
        let can_mute = cx.voice_ready && !cx.voice.resume_blocked();
        let muted = cx.voice.muted();

        ui.flow()
            .w_fill()
            .gap(theme.spacing.small)
            .items_center()
            .children(|ui| {
                // Left: Route preset selector + Duplicate button.
                if !compact {
                    ui.text(tr!(ng::ROUTE_PRESET))
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                }
                let _sel = ui
                    .select(&mut chosen_key, &options)
                    .w(if compact { 148.0 } else { 200.0 })
                    .disabled(!unlocked)
                    .aria_label(tr!(ng::ROUTE_PRESET))
                    .response();
                if chosen_key != self.current_plan_id.to_string()
                    && let Ok(parsed_id) = chosen_key.parse::<u64>()
                {
                    self.switch_plan(parsed_id, cx.projects);
                }

                let dup = ui
                    .button(tr!(ng::DUPLICATE_PLAN))
                    .small()
                    .outline()
                    .disabled(!unlocked || !self.current_project(cx.projects).unresolved.is_empty())
                    .response();
                if dup.clicked() {
                    self.promote_default_to_draft(cx.projects);
                }

                // Right: Common settings + Mute + Stop speech + Stop all (never hidden in a menu).
                let common = ui
                    .button(tr!(ng::COMMON_SETTINGS))
                    .small()
                    .outline()
                    .response();
                if common.clicked() {
                    actions.push(NodeGraphAction::OpenCommonSettings(None));
                }

                let mut mute_on = muted;
                let mute_label = if muted {
                    voice_ui::TOPBAR_MUTED.to_string()
                } else {
                    voice_ui::MUTE_SHORT.to_string()
                };
                let mute_resp = ui
                    .toggle(&mut mute_on, &mute_label)
                    .small()
                    .outline()
                    .disabled(!can_mute)
                    .aria_label(tr!(voice_ui::MUTE_ROW))
                    .response();
                if mute_resp.changed() && can_mute {
                    actions.push(NodeGraphAction::ToggleMute);
                }

                let stop_theme = if can_stop_speech {
                    danger_theme(&ui.theme(), theme)
                } else {
                    idle_danger_theme(&ui.theme(), theme)
                };
                let stop_speech = ui.with_theme(stop_theme, |ui| {
                    ui.button(cx.voice.stop_words())
                        .small()
                        .outline()
                        .aria_label(cx.voice.stop_name())
                        .disabled(!can_stop_speech)
                        .response()
                });
                if stop_speech.clicked() && can_stop_speech {
                    actions.push(NodeGraphAction::StopSpeech);
                }

                let stop_all = ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
                    ui.button(tr!(flow_text::STOP_ALL))
                        .small()
                        .outline()
                        .disabled(!unlocked)
                        .response()
                });
                if stop_all.clicked() && unlocked {
                    self.emergency_stopped = true;
                    actions.push(NodeGraphAction::StopAll);
                }
            });
    }

    /// Always-pinned one-line Winc-style status strip showing which routes are running and who can hear them.
    /// Remains visible below 680px so Emergency Stop and audience visibility are never hidden.
    fn render_live_audience_strip(
        &self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        _compact: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let theme = cx.theme;
        let (tone, message) = if self.emergency_stopped {
            (ReadoutTone::Failed, ng::EMERGENCY_STOPPED_BANNER.to_string())
        } else if cx.audience.active_routes.is_empty() && cx.audience.recording_files.is_none() {
            (ReadoutTone::Info, ng::LIVE_STRIP_IDLE.to_string())
        } else {
            let mut items = cx.audience.active_routes.clone();
            if cx.audience.recording_files.is_some() {
                items.push(ng::LIVE_AUDIENCE_RECORDING.to_string());
            }
            let joined = items.join(&flow_text::LIST_SEPARATOR.to_string());
            let tone = if cx.audience.has_external_audience {
                ReadoutTone::Warning
            } else {
                ReadoutTone::Active
            };
            (tone, tr!(ng::LIVE_STRIP_ACTIVE, routes = joined).to_string())
        };

        ui.row().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
            ui.column().w_fill().children(|ui| {
                status_readout(ui, theme, tone, &message);
            });
            if let Some(run_id) = cx.audience.recording_files {
                let stop_files = ui
                    .button(tr!(flow_text::FILE_STOP))
                    .small()
                    .outline()
                    .response();
                if stop_files.clicked() {
                    actions.push(NodeGraphAction::StopFiles(run_id));
                }
            }
        });
    }

    fn render_canvas_toolbar(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        compact: bool,
        project: &Project,
        catalog: &[NodeMeta],
        _actions: &mut Vec<NodeGraphAction>,
    ) {
        let can_undo = self
            .drafts
            .get(&self.current_plan_id)
            .is_some_and(|d| !d.undo.is_empty());
        let can_redo = self
            .drafts
            .get(&self.current_plan_id)
            .is_some_and(|d| !d.redo.is_empty());
        let has_selection = self.selected_node_id().is_some();

        ui.flow()
            .w_fill()
            .gap(theme.spacing.xsmall)
            .items_center()
            .children(|ui| {
                let mut search_open = matches!(self.drawer, DetailDrawer::Search);
                let search_btn = ui
                    .toggle(&mut search_open, tr!(ng::SEARCH_LIST))
                    .small()
                    .outline()
                    .response();
                if search_btn.changed() {
                    if search_open {
                        self.open_search();
                    } else {
                        self.close_search();
                    }
                }

                if has_selection {
                    let center = ui
                        .button(tr!(ng::CENTER_SELECTION))
                        .small()
                        .outline()
                        .response();
                    if center.clicked() {
                        self.center_on_selected(project);
                    }
                }

                let undo = ui
                    .button(tr!(ng::UNDO))
                    .small()
                    .outline()
                    .disabled(!can_undo)
                    .response();
                if undo.clicked()
                    && let Some(draft) = self.drafts.get_mut(&self.current_plan_id)
                {
                    draft.undo();
                }

                let redo = ui
                    .button(tr!(ng::REDO))
                    .small()
                    .outline()
                    .disabled(!can_redo)
                    .response();
                if redo.clicked()
                    && let Some(draft) = self.drafts.get_mut(&self.current_plan_id)
                {
                    draft.redo();
                }

                if !compact {
                    let wheel_label = if self.view_state.wheel_zoom {
                        ng::WHEEL_ZOOM.to_string()
                    } else {
                        ng::WHEEL_PAN.to_string()
                    };
                    let wheel_btn = ui.button(&wheel_label).small().outline().response();
                    if wheel_btn.clicked() {
                        self.view_state.wheel_zoom = !self.view_state.wheel_zoom;
                        self.record_viewport_dirty();
                    }
                }

                let zoom_out = ui.button("−").small().outline().aria_label(tr!(ng::ZOOM_OUT)).response();
                if zoom_out.clicked() {
                    self.step_zoom(-ZOOM_STEP);
                }
                // i18n-exempt: percentage readout
                ui.text(format!("{}%", self.canvas.camera.zoom_percent()))
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.secondary_text);
                let zoom_in = ui.button("+").small().outline().aria_label(tr!(ng::ZOOM_IN)).response();
                if zoom_in.clicked() {
                    self.step_zoom(ZOOM_STEP);
                }

                let fit = ui.button(tr!(ng::FIT_VIEW)).small().outline().response();
                if fit.clicked() {
                    self.fit_view(project);
                    if let Some(id) = self
                        .selected_node_id()
                        .map(str::to_owned)
                        .or_else(|| self.canvas.roving_focus_id.clone())
                        .or_else(|| catalog.first().map(|m| m.id.clone()))
                    {
                        self.canvas.request_focus_node(id);
                    }
                }
            });
    }

    fn render_bottom_bar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        dirty: bool,
        unlocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let theme = cx.theme;
        let active_name = cx
            .projects
            .active
            .as_ref()
            .map_or_else(|| ng::PRESET_DEFAULT.to_string(), |p| p.name.clone());
        let project = self.current_project(cx.projects);
        let active_ref = cx.projects.active.as_ref().unwrap_or(&cx.projects.default);
        let is_applied = active_ref == &project;
        let state_label = if !project.unresolved.is_empty() {
            ng::STATE_READ_ONLY
        } else if dirty {
            ng::STATE_DRAFT
        } else if !is_applied {
            ng::STATE_UNAPPLIED
        } else if cx.audience.active_routes.is_empty() {
            ng::STATE_STOPPED
        } else {
            ng::STATE_RUNNING
        };

        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            if let Some(notice) = cx.projects.notice {
                let tone = match notice {
                    flow_text::STOP_FAILED
                    | flow_text::SAVE_FAILED
                    | flow_text::INVALID_PROJECT
                    | flow_text::FILE_ERROR
                    | flow_text::SHARE_FAILED
                    | flow_text::IMPORT_FAILED
                    | flow_text::RECOVERY_FAILED => ReadoutTone::Failed,
                    _ => ReadoutTone::Info,
                };
                status_readout(ui, theme, tone, &notice.to_string());
            }
            if !project.provider_matches(&cx.projects.default) {
                status_readout(ui, theme, ReadoutTone::Warning, &flow_text::PROVIDER_CHANGED.to_string());
            }

            ui.flow()
                .w_fill()
                .gap(theme.spacing.small)
                .items_center()
                .children(|ui| {
                    ui.text(tr!(flow_text::ACTIVE_PROJECT, name = active_name))
                        .text_size(theme.typography.description)
                        .font_weight(FontWeight::SEMIBOLD);
                    ui.text(state_label.to_string())
                        .text_size(theme.typography.description)
                        .text_color(if dirty {
                            theme.palette.state_warning
                        } else {
                            theme.palette.secondary_text
                        });

                    if self.current_plan_id != 0 && project.unresolved.is_empty() {
                        if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                            ui.text_input(&mut draft.project.name)
                                .w(inspector::INPUT_WIDTH_MEDIUM)
                                .placeholder(tr!(flow_text::PLAN_NAME))
                                .aria_label(tr!(flow_text::PLAN_NAME))
                                .disabled(!unlocked);
                        }
                    }

                    let current = self.current_project(cx.projects);
                    let can_save = unlocked
                        && dirty
                        && current.unresolved.is_empty()
                        && !current.name.trim().is_empty()
                        && ui.input().preedit.is_empty();
                    if dirty {
                        let discard = ui
                            .button(tr!(flow_text::DISCARD))
                            .small()
                            .outline()
                            .disabled(!unlocked)
                            .response();
                        if discard.clicked() && unlocked {
                            if self.current_plan_id == u64::MAX {
                                self.drafts.remove(&u64::MAX);
                                self.current_plan_id = 0;
                            } else {
                                let base = Self::base_project(self.current_plan_id, cx.projects);
                                self.drafts.insert(self.current_plan_id, PlanDraft::new(base));
                            }
                        }
                    }

                    let save = ui
                        .button(tr!(flow_text::SAVE_PLAN))
                        .small()
                        .when(can_save, |b| b.primary())
                        .when(!can_save, |b| b.outline())
                        .disabled(!can_save)
                        .response();
                    if save.clicked() && can_save {
                        actions.push(NodeGraphAction::SaveProject(Box::new(current.clone())));
                    }

                    let can_apply = unlocked
                        && !dirty
                        && current.unresolved.is_empty()
                        && current.provider_matches(&cx.projects.default)
                        && !is_applied;
                    let apply = ui
                        .button(tr!(flow_text::APPLY_PLAN))
                        .small()
                        .when(can_apply, |b| b.primary())
                        .when(!can_apply, |b| b.outline())
                        .disabled(!can_apply)
                        .response();
                    if apply.clicked() && can_apply {
                        actions.push(NodeGraphAction::ApplyProject(Box::new(current)));
                    }
                });
        });
    }

    /// Computes the approved overlay rectangle anchored inside `self.canvas.viewport`.
    /// >= 960px: right 14, top 14, bottom 14, width = min(398, vp.w - 28).
    /// < 960px: left 12, right 12, bottom 12, height = min(vp.h * 0.52, 460).
    fn compute_overlay_rect(&self, right_drawer: bool) -> Option<Rect> {
        let vp = self.canvas.viewport;
        if vp.w <= 1.0 || vp.h <= 1.0 {
            return None;
        }
        if right_drawer {
            let max_w = (vp.w - OVERLAY_RIGHT_MARGIN * 2.0).max(0.0);
            let w = OVERLAY_RIGHT_WIDTH.min(max_w);
            let h = (vp.h - OVERLAY_RIGHT_MARGIN * 2.0).max(0.0);
            if w <= 1.0 || h <= 1.0 {
                return None;
            }
            Some(Rect::new(
                vp.x + vp.w - OVERLAY_RIGHT_MARGIN - w,
                vp.y + OVERLAY_RIGHT_MARGIN,
                w,
                h,
            ))
        } else {
            let w = (vp.w - OVERLAY_BOTTOM_MARGIN * 2.0).max(0.0);
            let max_h = (vp.h - OVERLAY_BOTTOM_MARGIN * 2.0).max(0.0);
            let h = (vp.h * OVERLAY_BOTTOM_HEIGHT_RATIO)
                .min(OVERLAY_BOTTOM_MAX_HEIGHT)
                .min(max_h);
            if w <= 1.0 || h <= 1.0 {
                return None;
            }
            Some(Rect::new(
                vp.x + OVERLAY_BOTTOM_MARGIN,
                vp.y + vp.h - OVERLAY_BOTTOM_MARGIN - h,
                w,
                h,
            ))
        }
    }

    /// Returns the viewport-local unobstructed region when the detail panel is open.
    fn unobstructed_local_rect(&self, right_drawer: bool) -> Rect {
        let vp = self.canvas.viewport;
        let Some(overlay) = self.compute_overlay_rect(right_drawer) else {
            return Rect::new(0.0, 0.0, vp.w, vp.h);
        };
        if right_drawer {
            let free_w = (overlay.x - vp.x).max(0.0);
            Rect::new(0.0, 0.0, free_w, vp.h)
        } else {
            let free_h = (overlay.y - vp.y).max(0.0);
            Rect::new(0.0, 0.0, vp.w, free_h)
        }
    }

    /// Minimal pan so `node_id` is not covered by the overlaid panel. Does not move the camera
    /// if the node is already completely visible in the unobstructed region.
    fn reveal_node_avoiding_panel(&mut self, node_id: &str, project: &Project, right_drawer: bool) {
        let Some(node) = project.graph.nodes.iter().find(|n| n.id == node_id) else {
            return;
        };
        let free = self.unobstructed_local_rect(right_drawer);
        if self.canvas.camera.reveal_node_in_bounds(node, free) {
            self.record_viewport_dirty();
        }
    }

    fn close_inspector_keeping_selection(&mut self) {
        if let Some(sel) = self.selected_node.clone() {
            self.canvas.request_focus_node(sel);
        }
        self.drawer = DetailDrawer::Closed;
    }

    fn apply_canvas_events(
        &mut self,
        events: Vec<CanvasEvent>,
        project: &Project,
        projects: &Projects,
        right_drawer: bool,
    ) {
        for event in events {
            match event {
                CanvasEvent::SelectNode { id, focus_inspector } => {
                    self.selected_node = Some(id.clone());
                    self.drawer = DetailDrawer::Node(id.clone());
                    self.focus_inspector_next = focus_inspector;
                    // Minimal pan ONLY when the selected node is outside or hidden under the overlay panel.
                    self.reveal_node_avoiding_panel(&id, project, right_drawer);
                }
                CanvasEvent::ClearSelection => {
                    // Empty-space click closes panel AND clears selection (per screen rules).
                    self.selected_node = None;
                    self.drawer = DetailDrawer::Closed;
                }
                CanvasEvent::CloseDrawer => {
                    // Escape closes Search or Node panel while keeping selection (per screen rules).
                    match &self.drawer {
                        DetailDrawer::Search => self.close_search(),
                        DetailDrawer::Node(_) => self.close_inspector_keeping_selection(),
                        DetailDrawer::Closed => {}
                    }
                }
                CanvasEvent::FocusNode(id) => {
                    if let Some(node) = project.graph.nodes.iter().find(|n| n.id == id) {
                        let bounds = if matches!(self.drawer, DetailDrawer::Closed) {
                            Rect::new(0.0, 0.0, self.canvas.viewport.w, self.canvas.viewport.h)
                        } else {
                            self.unobstructed_local_rect(right_drawer)
                        };
                        if self.canvas.camera.reveal_node_in_bounds(node, bounds) {
                            self.record_viewport_dirty();
                        }
                    }
                }
                CanvasEvent::MoveNodePreview { id, xy } => {
                    // Dragging selects the node without opening a closed panel; if already open, switches content.
                    self.selected_node = Some(id.clone());
                    if matches!(self.drawer, DetailDrawer::Node(_)) {
                        self.drawer = DetailDrawer::Node(id.clone());
                    }
                    if self.current_plan_id == 0 {
                        self.promote_default_to_draft(projects);
                    }
                    if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                        draft.project.set_node_xy(&id, xy);
                    }
                }
                CanvasEvent::CommitNodeMove { id, from_xy, to_xy } => {
                    self.selected_node = Some(id.clone());
                    if matches!(self.drawer, DetailDrawer::Node(_)) {
                        self.drawer = DetailDrawer::Node(id.clone());
                    }
                    if from_xy == to_xy {
                        continue;
                    }
                    if self.current_plan_id == 0 {
                        self.promote_default_to_draft(projects);
                    }
                    if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                        let mut before = draft.project.clone();
                        before.set_node_xy(&id, from_xy);
                        draft.push_undo(before);
                        draft.project.set_node_xy(&id, to_xy);
                    }
                }
                CanvasEvent::CameraChanged => {
                    self.record_viewport_dirty();
                }
                CanvasEvent::OpenSearch => self.open_search(),
                CanvasEvent::ZoomIn => self.step_zoom(ZOOM_STEP),
                CanvasEvent::ZoomOut => self.step_zoom(-ZOOM_STEP),
                CanvasEvent::FitView => self.fit_view(project),
                CanvasEvent::CenterSelection => self.center_on_selected(project),
            }
        }
    }

    fn apply_search_action(&mut self, action: SearchAction, project: &Project, right_drawer: bool) {
        match action {
            SearchAction::JumpToNode(id) => {
                self.previous_drawer = None;
                self.selected_node = Some(id.clone());
                self.drawer = DetailDrawer::Node(id.clone());
                self.canvas.roving_focus_id = Some(id.clone());
                self.focus_inspector_next = true;
                if let Some(node) = project.graph.nodes.iter().find(|n| n.id == id) {
                    let free = self.unobstructed_local_rect(right_drawer);
                    self.canvas.camera.center_on(node, free.w.max(200.0), free.h.max(160.0), true);
                    self.record_viewport_dirty();
                }
            }
            SearchAction::Close => self.close_search(),
        }
    }

    fn apply_inspector_action(
        &mut self,
        action: InspectorAction,
        projects: &Projects,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        match action {
            InspectorAction::Close => {
                // Closing via × keeps selection and restores focus to the selected node.
                self.close_inspector_keeping_selection();
            }
            InspectorAction::DuplicateToEdit => {
                self.promote_default_to_draft(projects);
            }
            InspectorAction::SetRouteOn { route, on } => {
                if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                    let prev = draft.project.clone();
                    if let Some(r) = draft.project.routes.get_mut(route) {
                        r.on = on;
                        draft.project.sync_graph();
                        draft.push_undo(prev);
                    }
                }
            }
            InspectorAction::SetRouteTranslate { route, translate } => {
                if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                    let prev = draft.project.clone();
                    if let Some(r) = draft.project.routes.get_mut(route) {
                        r.translate = translate;
                        draft.project.sync_graph();
                        draft.push_undo(prev);
                    }
                }
            }
            InspectorAction::SetLanguageTab(tab) => {
                if let Some(draft) = self.drafts.get_mut(&self.current_plan_id)
                    && draft.project.tab != tab
                {
                    let prev = draft.project.clone();
                    draft.project.tab = tab;
                    draft.project.sync_graph();
                    draft.push_undo(prev);
                }
            }
            InspectorAction::SetFileBit { source_index, bit, on } => {
                if let Some(draft) = self.drafts.get_mut(&self.current_plan_id)
                    && source_index < 4
                {
                    let prev = draft.project.clone();
                    if on {
                        draft.project.files[source_index] |= bit;
                    } else {
                        draft.project.files[source_index] &= !bit;
                    }
                    draft.project.sync_graph();
                    draft.push_undo(prev);
                }
            }
            InspectorAction::ResetNodePosition(id) => {
                if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                    let prev = draft.project.clone();
                    if draft.project.set_node_xy(&id, default_xy(&id)) {
                        draft.push_undo(prev);
                    }
                }
            }
            InspectorAction::OpenCommonSettingsPage(page) => {
                actions.push(NodeGraphAction::OpenCommonSettings(Some(page)));
            }
        }
    }

    fn open_search(&mut self) {
        if !matches!(self.drawer, DetailDrawer::Search) {
            self.previous_drawer = Some(self.drawer.clone());
            self.drawer = DetailDrawer::Search;
            self.search.request_focus();
        }
    }

    fn close_search(&mut self) {
        self.drawer = self.previous_drawer.take().unwrap_or(DetailDrawer::Closed);
    }

    fn step_zoom(&mut self, delta: f32) {
        let cx = self.canvas.viewport.w * 0.5;
        let cy = self.canvas.viewport.h * 0.5;
        let next = self.canvas.camera.zoom + delta;
        self.canvas.camera.zoom_at(cx, cy, next);
        self.record_viewport_dirty();
    }

    fn fit_view(&mut self, project: &Project) {
        self.canvas
            .camera
            .fit_nodes(&project.graph.nodes, self.canvas.viewport.w, self.canvas.viewport.h);
        self.record_viewport_dirty();
    }

    fn center_on_selected(&mut self, project: &Project) {
        if let Some(id) = self.selected_node_id().map(str::to_owned)
            && let Some(node) = project.graph.nodes.iter().find(|n| n.id == id)
        {
            self.canvas
                .camera
                .center_on(node, self.canvas.viewport.w, self.canvas.viewport.h, true);
            self.record_viewport_dirty();
        }
    }
}
