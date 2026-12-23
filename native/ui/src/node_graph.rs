//! Graph-first settings workspace (Stage 2: variable-height 3-tier cards, per-port wiring,
//! Add Node & Link Release dialogs, keyboard 2-step wiring, safety boundary enforcement,
//! marquee multi-selection, and Emergency Stop state + snapshot preservation).

pub mod canvas;
pub mod card_frame;
pub mod catalog;
pub mod inspector;
mod log_page;
mod log_times;
pub mod node_models;
pub mod node_settings;
mod bar_notices;
mod plugin;
mod rail;
mod resources;
pub mod search;
mod sidebar;
mod lights;
mod workflow_bar;
mod workflow_preset;

use std::collections::{BTreeSet, HashMap};
use std::time::Instant;

use astarot_core::controller::messages::plan::{Project, workflow::{StartPrompt, StartChoice}};
use astarot_core::controller::messages::plan::free_graph::{
    ConnectOutcome, GraphEditError, WorkflowTemplate, default_xy, ports_for_kind,
    requires_consent_kind,
};
use astarot_core::controller::messages::plan::view_state::{GraphViewState, SavedViewport, ZOOM_MAX, ZOOM_MIN};
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::voice_ui;
use astarot_i18n::tr;
use cpui::{Align, FontWeight, IconName, Key, Place, Rect, Side, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, ToolStrip, danger_theme, island_command, status_readout, tool_island};

use crate::io_flow::Projects;
use crate::settings_frame::{PANE_RADIUS, PageId};
use crate::tab_stops::TabStops;
use crate::voice_controls::VoiceState;

use self::canvas::{CanvasEvent, EdgeKey, GraphCanvas, VERTICAL_BREAKPOINT, ZOOM_STEP};
use self::card_frame::PortDirection;
use self::catalog::{
    AddDialogAction, AddDialogMode, AddNodeDialog, ConsentAction, PendingConsent, TemplateDialog,
    TemplateDialogAction, display_kind_name, show_consent_dialog,
};
use self::inspector::{InspectorAction, show_inspector};
use self::node_settings::{CardSettings, NodeSettings};
use self::search::{NodeMeta, SearchAction, SearchPanel, build_node_catalog_with_state};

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
/// Synthetic plan ID floor for unsaved duplicates (decrements from `u64::MAX`).
const UNSAVED_ID_FLOOR: u64 = 1u64 << 63;
/// Confirmation dialog ID for discarding unsaved graph edits (`DESIGN.md`).
const DISCARD_DIALOG: &str = "node-graph-discard-confirm";

/// Returns whether `plan_id` identifies an in-memory unsaved duplicate draft.
pub const fn is_unsaved_plan_id(plan_id: u64) -> bool {
    plan_id >= UNSAVED_ID_FLOOR
}

/// Which detail drawer is open, if any (at most one, per Report C §2).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum DetailDrawer {
    #[default]
    Closed,
    Node(String),
    Search,
}

/// Summary of what is currently live and who can hear or see it. The graph's cards and the rows of
/// the sidebar show it.
#[derive(Debug, Clone, Default)]
pub struct LiveAudienceSummary {
    /// Where the output goes, in the words of the cards. Not empty while something is live.
    pub active_routes: Vec<String>,
    pub recording_files: Option<u64>,
    pub recording_phrase: bool,
    /// Whether `core.mic -> core.chatbox` is actively sending mic speech to VRChat chatbox.
    pub mic_chatbox_live: bool,
    pub mic_live: bool,
    pub mic_captions_live: bool,
    /// Whether captions reach the user's own screen, from any source.
    pub captions_live: bool,
    pub translation_live: bool,
    pub manual_chat_live: bool,
    pub talk_live: bool,
    pub mic_level: Option<f32>,
    pub speaker_level: Option<f32>,
    pub budget_holds: Vec<crate::feature_switches::Feature>,
    /// The features on their way to run.
    pub starting: Vec<crate::feature_switches::Feature>,
    /// The features that were started and do not run, with why.
    pub failed: Vec<(crate::feature_switches::Feature, String)>,
    /// Whether speaker listening (`core.running_features()[2]`) is actively feeding captions.
    pub listening_live: bool,
    /// Whether OCR chat reading (`core.running_features()[3]`) is actively feeding captions.
    pub ocr_live: bool,
    /// Whether TTS (`core.running_features()[4]`) is actively running on the host.
    pub tts_live: bool,
    /// Whether RVC (`core.running_features()[5]`) is actively running on the host.
    pub rvc_live: bool,
    /// Whether voice output is actively routed to the virtual mic (`core.output`).
    pub virtual_mic_live: bool,
    /// Whether voice output is actively routed to local speakers (`core.speaker_output`).
    pub local_speaker_live: bool,
}

impl LiveAudienceSummary {
    /// Same order as Core::running_features. Use the same sample for the graph and the host.
    pub fn running_switches(&self) -> [bool; 6] {
        [self.translation_live, self.mic_live, self.listening_live, self.ocr_live, self.tts_live, self.rvc_live]
    }

    /// Stop these tasks too, but neither supplies switches to resume.
    pub(crate) fn only_chat_or_phrase(&self) -> bool {
        (self.manual_chat_live || self.recording_phrase) && !self.running_switches().contains(&true)
            && !self.talk_live && self.recording_files.is_none()
    }

    /// Whether any runtime route, caption source, voice stage, or file recording is currently live.
    pub fn any_live(&self) -> bool {
        !self.active_routes.is_empty()
            || self.recording_files.is_some()
            || self.recording_phrase
            || self.mic_chatbox_live
            || self.mic_live || self.translation_live || self.manual_chat_live || self.talk_live
            || self.listening_live
            || self.ocr_live
            || self.tts_live
            || self.rvc_live
            || self.virtual_mic_live
            || self.local_speaker_live
    }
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
    ReloadWorkflows,
    Collapse(bool),
    AutoWidth,
    SetupCard(bool),
    Checklist,
    OpenSetting(&'static str),
    Reorder(Vec<u64>),
    DeleteWorkflow(Box<Project>),
    UndoDelete,
    StartWorkflow(u64, Box<Project>, Option<(Box<StartPrompt>, StartChoice)>),
    OpenCommonSettings(Option<PageId>),
    SaveProject { draft_id: u64, project: Box<Project> },
    ApplyProject(Box<Project>),
    /// Stop everything, once the host has asked.
    StopAll,
    RestorePrevious,
    ToggleMute,
    PersistViewState(Box<GraphViewState>),
}

/// Dismissible workspace toast with an optional Undo action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphToast {
    pub tone: ReadoutTone,
    pub message: String,
    pub can_undo: bool,
    /// `(plan_id, draft_edit_seq)` this toast's Undo button belongs to so switching plans or
    /// performing another edit never undoes the wrong workflow or an unrelated action.
    pub undo_target: Option<(u64, u64)>,
}

/// Pre-emergency-stop active state preserved across manual toggles and stop-display exit
/// so the host can restart only previously active non-consent
/// routes and retain the snapshot for retry on failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmergencyStopSnapshot {
    pub active_node_ids: Vec<String>,
    pub manual_overrides: BTreeSet<String>,
}

/// Per-plan draft and undo/redo history so switching plans preserves unsaved drafts (Report C §3).
#[derive(Debug, Clone)]
struct PlanDraft {
    /// Saved baseline this draft started from (`None` for unsaved duplicates).
    base: Option<Project>,
    project: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    recovered_from: Option<(u64, String)>,
    recovery_full: bool,
    /// Monotonic edit sequence incremented on every edit, undo, or redo.
    edit_seq: u64,
}

impl PlanDraft {
    fn new_saved(project: Project) -> Self {
        Self {
            base: Some(project.clone()),
            project,
            undo: Vec::new(),
            redo: Vec::new(),
            recovered_from: None,
            recovery_full: false,
            edit_seq: 0,
        }
    }

    fn new_unsaved(project: Project) -> Self {
        Self {
            base: None,
            project,
            undo: Vec::new(),
            redo: Vec::new(),
            recovered_from: None,
            recovery_full: false,
            edit_seq: 0,
        }
    }

    fn is_dirty(&self) -> bool {
        self.base.as_ref() != Some(&self.project)
    }

    fn push_undo(&mut self, snapshot: Project) {
        if self.undo.len() >= MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(snapshot);
        self.redo.clear();
        self.recovery_full = false;
        self.edit_seq = self.edit_seq.wrapping_add(1);
    }

    fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.project.clone());
        self.project = prev;
        self.edit_seq = self.edit_seq.wrapping_add(1);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.project.clone());
        self.project = next;
        self.edit_seq = self.edit_seq.wrapping_add(1);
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
    /// The view commands over the canvas, or `None` where they are not shown.
    pub tools_rect: Option<Rect>,
}

/// Stateful graph-first workspace.
///
/// Heap-boxed so embedding `NodeGraphView` inside [`crate::SettingsApp`] adds only one pointer
/// to stack frames (preventing debug-build stack overflows on Windows' 1 MiB thread stack).
#[derive(Debug, Default)]
pub struct NodeGraphView(Box<NodeGraphViewState>);

impl std::ops::Deref for NodeGraphView {
    type Target = NodeGraphViewState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for NodeGraphView {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl NodeGraphView {
    pub fn new() -> Self {
        Self::default()
    }

    /// Renders the complete Stage 2 node graph workspace and returns host actions.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>) -> Vec<NodeGraphAction> {
        self.0.show(ui, cx)
    }
}

#[derive(Debug, Default)]
pub(crate) struct RecoveryDisplay {
    pub available: bool,
    pub pending: bool,
    pub message: String,
    pub held: BTreeSet<String>,
    pub consent: bool,
    pub budget: bool,
    pub plan: u64,
}

/// Inner heap-allocated state of [`NodeGraphView`].
#[derive(Debug)]
pub struct NodeGraphViewState {
    pub(crate) preview_refusal: Option<astarot_core::controller::PreviewMemoryRefusal>,
    sidebar: sidebar::Sidebar,
    plugins: plugin::Panel,
    /// Currently displayed plan ID (`0` = default, saved plan ID, or synthetic `>= UNSAVED_ID_FLOOR` for unsaved duplicates).
    current_plan_id: u64,
    /// Next synthetic ID to assign to a newly created unsaved duplicate (decrements from `u64::MAX`).
    next_unsaved_id: u64,
    /// Creation order of active unsaved duplicate IDs so all remain reachable in the workflow selector.
    unsaved_order: Vec<u64>,
    /// Drafts keyed by plan ID so switching plans does not destroy unsaved edits.
    drafts: HashMap<u64, PlanDraft>,
    /// In-memory camera states for unsaved duplicates (never written over Default plan ID `0`).
    unsaved_viewports: HashMap<u64, SavedViewport>,
    /// Persisted revisit state (`lastPlanId`, per-plan camera, `wheel_zoom`).
    view_state: GraphViewState,
    view_state_loaded: bool,
    needs_initial_fit: bool,
    view_state_dirty: bool,
    pub canvas: GraphCanvas,
    /// The main settings of the nodes, on their cards and in the detail panel.
    pub settings: NodeSettings,
    /// The models and the memory of the node in the detail panel.
    pub(crate) models: node_models::NodeModels,
    /// What the Resources screen shows, while it is shown.
    pub(crate) resources: crate::resources_page::ResourcesSnapshot,
    /// Currently selected node ID (independent of whether the detail drawer is open, so × / Esc
    /// close the panel while keeping selection, whereas empty-space click clears selection).
    pub selected_node: Option<String>,
    pub drawer: DetailDrawer,
    previous_drawer: Option<DetailDrawer>,
    /// Whether the menu of the workflow's language preset keeps the pointer and the keys from the graph.
    preset_menu_open: bool,
    return_to_search: bool,
    search: SearchPanel,
    focus_inspector_next: bool,
    /// True after the user clicks Emergency Stop (`StopAll`) until core confirms stopped or failed.
    pub stop_pending: bool,
    /// Sequence number of `Projects::last_stop` observed when `StopAll` was requested.
    stop_pending_after: u64,
    /// Sequence of the last successful stop shown in the UI. Never gates a start.
    confirmed_stop: Option<u64>,
    pub(crate) recovery: RecoveryDisplay,
    /// Where the words of a stop stand over the graph.
    stopped_rect: Option<Rect>,
    pub metrics: GraphLayoutMetrics,
    /// Add Node / Link Release modal dialog.
    pub add_dialog: AddNodeDialog,
    /// New Workflow from Template modal dialog (5 bundled templates + Empty workflow).
    pub template_dialog: TemplateDialog,
    /// The controls Tab goes round among while one of those two dialogs is open.
    dialog_stops: TabStops,
    /// First-time confirmation modal for consent-requiring nodes (`core.talk_ai`, `core.chatbox`, `core.plugin`).
    pub pending_consent: Option<PendingConsent>,
    /// Workspace toast (single-input replacement, delete+Undo, safety boundary refusal).
    pub toast: Option<GraphToast>,
    /// Snapshot captured when Stop All is clicked, promoted to `pre_stop_snapshot` once core confirms stop.
    pending_stop_snapshot: Option<EmergencyStopSnapshot>,
    /// Preserved pre-stop snapshot kept intact for Emergency Stop recovery.
    pre_stop_snapshot: Option<EmergencyStopSnapshot>,
}

impl Default for NodeGraphViewState {
    fn default() -> Self {
        Self {
            preview_refusal: None,
            sidebar: sidebar::Sidebar::default(),
            plugins: Default::default(),
            current_plan_id: 0,
            next_unsaved_id: u64::MAX,
            unsaved_order: Vec::new(),
            drafts: HashMap::new(),
            unsaved_viewports: HashMap::new(),
            view_state: GraphViewState::default(),
            view_state_loaded: false,
            needs_initial_fit: true,
            view_state_dirty: false,
            canvas: GraphCanvas::new(),
            settings: NodeSettings::default(),
            models: node_models::NodeModels::default(),
            resources: Default::default(),
            selected_node: None,
            drawer: DetailDrawer::Closed,
            previous_drawer: None,
            preset_menu_open: false,
            return_to_search: false,
            search: SearchPanel::default(),
            focus_inspector_next: false,
            stop_pending: false,
            stop_pending_after: 0,
            confirmed_stop: None,
            recovery: RecoveryDisplay::default(),
            stopped_rect: None,
            metrics: GraphLayoutMetrics::default(),
            add_dialog: AddNodeDialog::default(),
            template_dialog: TemplateDialog::default(),
            dialog_stops: TabStops::new().closed(),
            pending_consent: None,
            toast: None,
            pending_stop_snapshot: None,
            pre_stop_snapshot: None,
        }
    }
}

impl NodeGraphViewState {

    /// Loads persisted revisit state (`lastPlanId`, zoom, pan, wheel mode) once on entry.
    pub fn restore_view_state(&mut self, state: GraphViewState, projects: &Projects) {
        if self.view_state_loaded {
            return;
        }
        self.view_state_loaded = true;
        self.view_state = state;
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

    /// Called by the host after a save initiated by THIS graph workspace (`draft_id`) succeeds.
    pub fn on_saved_project(&mut self, draft_id: u64, saved: Project) {
        let saved_id = saved.id;
        let carried_vp = if is_unsaved_plan_id(draft_id) {
            self.drafts.remove(&draft_id);
            self.unsaved_order.retain(|&id| id != draft_id);
            self.unsaved_viewports.remove(&draft_id)
        } else {
            None
        };
        self.drafts.insert(saved_id, PlanDraft::new_saved(saved));
        self.settings.plan_renumbered(draft_id, saved_id);
        if self.current_plan_id == draft_id {
            self.current_plan_id = saved_id;
            self.view_state.last_plan_id = saved_id;
            let vp = carried_vp.unwrap_or_else(|| self.current_viewport());
            self.view_state.set_viewport(saved_id, vp);
            self.view_state_dirty = true;
        } else if let Some(vp) = carried_vp {
            self.view_state.set_viewport(saved_id, vp);
            self.view_state_dirty = true;
        }
    }

    /// Called by the host when an external surface (control panel save or preset import) updates
    /// the plan library. Never deletes unsaved graph duplicates or overwrites dirty graph drafts.
    pub fn on_external_project_saved(&mut self, saved: Project) {
        if self.refresh_saved(&saved) && self.current_plan_id == saved.id {
            self.reset_graph_state();
        }
    }

    // Both library polling and explicit import callbacks can replace a clean draft.
    // Redo replays whole projects, so keep the old timeline on a separate unsaved ID.
    fn refresh_saved(&mut self, saved: &Project) -> bool {
        let Some(old) = self.drafts.get(&saved.id) else { return false };
        if old.is_dirty() || old.project == *saved || is_unsaved_plan_id(saved.id) {
            return false;
        }
        if old.undo.is_empty() && old.redo.is_empty() {
            self.drafts.insert(saved.id, PlanDraft::new_saved(saved.clone()));
            return true;
        }

        // Reserve before changing any snapshot. The old timeline already owns the graphs.
        let id = self.next_unsaved_id;
        let old = self.drafts.get_mut(&saved.id).unwrap();
        if !is_unsaved_plan_id(id) || old.undo.try_reserve(old.redo.len()).is_err()
            || self.unsaved_order.try_reserve(1).is_err() || self.drafts.try_reserve(1).is_err()
            || self.drafts.contains_key(&id)
        {
            self.drafts.get_mut(&saved.id).unwrap().recovery_full = true;
            return false;
        }
        let fresh = PlanDraft::new_saved(saved.clone());
        let old = std::mem::replace(self.drafts.get_mut(&saved.id).unwrap(), fresh);
        let mut undo = old.undo;
        let mut project = old.project;
        for next in old.redo.into_iter().rev() {
            undo.push(project);
            project = next;
        }
        for snapshot in undo.iter_mut().chain([&mut project]) {
            snapshot.reset_as_unsaved_copy();
        }
        let mut recovered = PlanDraft::new_unsaved(project);
        recovered.recovered_from = old.base.map(|base| (saved.id, base.name));
        recovered.undo = undo;
        let duplicate = self.unsaved_order.iter().filter_map(|id| self.drafts.get(id)).any(|d| {
            d.recovered_from == recovered.recovered_from && d.project == recovered.project
                && d.undo == recovered.undo && d.redo.is_empty()
        });
        if !duplicate {
            self.drafts.insert(id, recovered);
            self.unsaved_order.push(id);
            self.next_unsaved_id -= 1;
        }
        true
    }

    /// Currently opened plan ID (`0` = default, `u64::MAX` = unsaved duplicate).
    pub fn current_plan_id(&self) -> u64 {
        self.current_plan_id
    }

    /// Currently selected node ID (persists when closing the panel via × or Esc).
    pub fn selected_node_id(&self) -> Option<&str> {
        self.selected_node.as_deref()
    }

    /// Whether the latest stop acknowledgement is still shown.
    pub fn has_stop_receipt(&self) -> bool {
        self.confirmed_stop.is_some()
    }

    /// Whether a pre-emergency-stop snapshot is preserved for restore.
    pub fn has_pre_stop_snapshot(&self) -> bool {
        self.pre_stop_snapshot.is_some()
    }

    /// Read-only view of the preserved pre-emergency-stop snapshot, if any.
    pub fn pre_stop_snapshot(&self) -> Option<&EmergencyStopSnapshot> {
        self.pre_stop_snapshot.as_ref()
    }

    /// Current toast message, if any.
    pub fn toast_message(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.message.as_str())
    }

    /// Captures the exact set of nodes actively live according to `audience` (never falling back
    /// to all enabled nodes when `live_ids` is empty, so idle nodes never leak into the snapshot).
    fn capture_stop_snapshot_for_audience(
        project: &Project,
        audience: &LiveAudienceSummary,
    ) -> EmergencyStopSnapshot {
        let live_ids = compute_live_node_ids(project, audience);
        let active_node_ids: Vec<String> = project
            .graph
            .nodes
            .iter()
            .filter(|n| live_ids.contains(&n.id))
            .map(|n| n.id.clone())
            .collect();
        EmergencyStopSnapshot {
            active_node_ids,
            manual_overrides: BTreeSet::new(),
        }
    }

    #[cfg(test)]
    fn capture_stop_snapshot_from_enabled(project: &Project) -> EmergencyStopSnapshot {
        let active_node_ids: Vec<String> = project
            .graph
            .nodes
            .iter()
            .filter(|n| project.graph.node_is_enabled_in_graph(&n.id))
            .map(|n| n.id.clone())
            .collect();
        EmergencyStopSnapshot {
            active_node_ids,
            manual_overrides: BTreeSet::new(),
        }
    }

    /// Enters Emergency Stop immediately without altering individual node on/off settings
    /// (test/offline helper when no live host `LiveAudienceSummary` is attached).
    #[cfg(test)]
    fn trigger_emergency_stop(&mut self, project: &Project) {
        self.stop_pending = false;
        self.pending_stop_snapshot = None;
        self.pre_stop_snapshot = Some(Self::capture_stop_snapshot_from_enabled(project));
        self.confirmed_stop = Some(0);
    }

    pub(crate) fn begin_stop(&mut self, projects: &Projects, audience: &LiveAudienceSummary) {
        self.recovery = RecoveryDisplay::default();
        // Another stop request can come from a hotkey. Idle frames cannot replace
        // a live snapshot while its acknowledgement is in flight.
        let preserve_existing = self.pending_stop_snapshot.is_some() || self.pre_stop_snapshot.is_some();
        if !preserve_existing || (audience.any_live() && !audience.only_chat_or_phrase()) {
            let live_project = projects.active.as_ref().unwrap_or(&projects.default);
            self.pending_stop_snapshot =
                Some(Self::capture_stop_snapshot_for_audience(live_project, audience));
        }
        self.stop_pending_after = projects.last_stop.map_or(0, |(seq, _)| seq);
        self.stop_pending = true;
        self.confirmed_stop = None;
        self.say_stopped(false);
    }

    pub(crate) fn retire_stop_result(&mut self) {
        self.sidebar.unconfirmed = false;
        self.confirmed_stop = None;
        self.say_stopped(false);
    }

    pub(crate) fn observe_stop(&mut self, stopping: bool, result: Option<(u64, bool)>, audience: &LiveAudienceSummary) {
        let any_live = audience.any_live();
        if self.stop_pending {
            if !stopping
                && let Some((seq, ok)) = result
                && seq > self.stop_pending_after
            {
                self.stop_pending = false;
                self.sidebar.unconfirmed = !ok || any_live;
                if ok {
                    self.confirmed_stop = (!any_live).then_some(seq);
                    self.say_stopped(!any_live);
                    if let Some(snapshot) = self.pending_stop_snapshot.take() {
                        self.pre_stop_snapshot = Some(snapshot);
                    }
                } else {
                    self.confirmed_stop = None;
                    self.pending_stop_snapshot = None;
                }
            }
        } else if self.has_stop_receipt() && any_live && !self.recovery.pending {
            self.confirmed_stop = None;
            self.say_stopped(false);
        }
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
        // Refresh every open, unedited copy, including those behind another tab.
        // Never advance the revision on which a local edit was based.
        let mut reset = false;
        for saved in &projects.saved {
            if self.refresh_saved(saved) {
                reset |= saved.id == self.current_plan_id;
            }
        }
        if reset {
            self.reset_graph_state();
        }
        if self.current_plan_id == 0 {
            let fresh = projects.default.clone();
            self.drafts.insert(0, PlanDraft::new_saved(fresh));
            return;
        }
        if is_unsaved_plan_id(self.current_plan_id) {
            if !self.drafts.contains_key(&self.current_plan_id) {
                self.current_plan_id = 0;
                self.drafts.insert(0, PlanDraft::new_saved(projects.default.clone()));
            }
            return;
        }
        if !self.drafts.contains_key(&self.current_plan_id) {
            if let Some(base) = projects.saved.iter().find(|p| p.id == self.current_plan_id) {
                self.drafts.insert(base.id, PlanDraft::new_saved(base.clone()));
            } else {
                // No saved file or cached draft. Never alias the default under a saved ID.
                self.current_plan_id = 0;
                self.drafts.insert(0, PlanDraft::new_saved(projects.default.clone()));
            }
        }
    }

    fn is_applied(project: &Project, projects: &Projects) -> bool {
        // A library refresh can replace a clean draft while the previous revision keeps running.
        projects.active.as_ref().unwrap_or(&projects.default) == project
    }

    fn is_dirty(&self, projects: &Projects) -> bool {
        if self.current_plan_id == 0 {
            return false;
        }
        if is_unsaved_plan_id(self.current_plan_id) {
            return true;
        }
        let Some(draft) = self.drafts.get(&self.current_plan_id) else {
            return false;
        };
        !self.has_base(projects) || draft.is_dirty()
    }

    fn current_viewport(&self) -> SavedViewport {
        let camera = self.canvas.resting_camera();
        SavedViewport { zoom: camera.zoom, pan: [camera.pan_x, camera.pan_y] }
    }

    fn record_viewport_dirty(&mut self) {
        let vp = self.current_viewport();
        if is_unsaved_plan_id(self.current_plan_id) {
            // Keep unsaved duplicate cameras in memory so they never overwrite Default (ID 0).
            self.unsaved_viewports.insert(self.current_plan_id, vp);
            return;
        }
        self.view_state.last_plan_id = self.current_plan_id;
        self.view_state.set_viewport(self.current_plan_id, vp);
        self.view_state_dirty = true;
    }

    fn reset_transient_workspace_state(&mut self) {
        self.reset_graph_state();
        // A move of the camera belongs to the workflow it started in.
        self.canvas.stop_glide();
        self.template_dialog.close();
    }

    // An external revision invalidates graph edits, not a separate template in progress.
    fn reset_graph_state(&mut self) {
        self.selected_node = None;
        self.drawer = DetailDrawer::Closed;
        self.previous_drawer = None;
        self.search.clear();
        self.canvas.cancel_drag();
        self.canvas.selected_edge = None;
        self.canvas.placing_kind = None;
        self.canvas.keyboard_wire = None;
        self.canvas.inline_rename = None;
        self.canvas.multi_selected.clear();
        self.add_dialog.close();
        self.pending_consent = None;
        self.toast = None;
    }

    fn set_undo_toast(&mut self, tone: ReadoutTone, message: String) {
        let target = self
            .drafts
            .get(&self.current_plan_id)
            .map(|d| (self.current_plan_id, d.edit_seq));
        self.tell(GraphToast { tone, message, can_undo: target.is_some(), undo_target: target });
    }

    fn switch_plan(&mut self, plan_id: u64, projects: &Projects) {
        if self.current_plan_id == plan_id {
            return;
        }
        if is_unsaved_plan_id(self.current_plan_id) && !self.needs_initial_fit {
            self.unsaved_viewports.insert(self.current_plan_id, self.current_viewport());
        }
        self.current_plan_id = plan_id;
        self.reset_transient_workspace_state();
        self.ensure_draft(projects);
        let saved_vp = if is_unsaved_plan_id(plan_id) {
            self.unsaved_viewports.get(&plan_id).copied()
        } else {
            self.view_state.viewport_for(plan_id)
        };
        if let Some(vp) = saved_vp {
            self.canvas.camera.zoom = vp.zoom;
            self.canvas.camera.pan_x = vp.pan[0];
            self.canvas.camera.pan_y = vp.pan[1];
            self.needs_initial_fit = false;
        } else {
            // Defer recording the new plan's viewport until its initial Fit View finishes.
            self.needs_initial_fit = true;
        }
        if !is_unsaved_plan_id(plan_id) {
            self.view_state.last_plan_id = plan_id;
            self.view_state_dirty = true;
        }
    }

    fn discard_current_draft(&mut self, projects: &Projects) {
        if is_unsaved_plan_id(self.current_plan_id) {
            let removed_id = self.current_plan_id;
            self.drafts.remove(&removed_id);
            self.unsaved_order.retain(|&id| id != removed_id);
            self.unsaved_viewports.remove(&removed_id);
            self.switch_plan(0, projects);
        } else if let Some(base) = projects.saved.iter().find(|p| p.id == self.current_plan_id) {
            self.drafts.insert(self.current_plan_id, PlanDraft::new_saved(base.clone()));
        }
    }

    fn missing_draft_ids(&self, projects: &Projects) -> Vec<u64> {
        let mut ids: Vec<_> = self.drafts.keys().copied().filter(|&id| {
            id != 0 && !is_unsaved_plan_id(id) && !projects.saved.iter().any(|p| p.id == id)
        }).collect();
        ids.sort_unstable();
        ids
    }

    // A retry can remove the selected file while the confirmation dialog is open.
    fn has_base(&self, projects: &Projects) -> bool {
        self.current_plan_id == 0
            || is_unsaved_plan_id(self.current_plan_id)
            || projects.saved.iter().any(|p| p.id == self.current_plan_id)
    }

    fn promote_default_to_draft(&mut self, projects: &Projects) {
        let base = self.current_project(projects);
        let base_name = if base.name.is_empty() {
            ng::sidebar::DEFAULT_NAME.to_string()
        } else {
            base.name.clone()
        };
        let copy = base.duplicate(tr!(flow_text::COPY_NAME, name = base_name).to_string());
        let id = self.next_unsaved_id;
        self.next_unsaved_id = self.next_unsaved_id.saturating_sub(1);
        self.drafts.insert(id, PlanDraft::new_unsaved(copy));
        self.unsaved_order.push(id);
        if !self.needs_initial_fit {
            self.unsaved_viewports.insert(id, self.current_viewport());
        }
        self.current_plan_id = id;
    }

    fn ensure_editable_draft(&mut self, projects: &Projects) {
        if self.current_plan_id == 0 {
            self.promote_default_to_draft(projects);
            self.settings.plan_copied(0, self.current_plan_id);
        }
    }

    /// Gives the nodes what their settings were changed to, each in the workflow it was changed in:
    /// a field is also left by going to another one.
    fn apply_node_edits(&mut self, projects: &Projects) {
        if projects.busy {
            return;
        }
        let shown = self.current_plan_id;
        let mut copy = None;
        for edit in self.settings.take_edits() {
            let plan = if edit.plan == 0 { copy.unwrap_or(0) } else { edit.plan };
            // A draft that was thrown away takes its changes along.
            if plan != 0 && !self.drafts.contains_key(&plan) {
                continue;
            }
            self.current_plan_id = plan;
            let mut candidate = self.current_project(projects);
            let node = candidate.graph.nodes.iter_mut().find(|node| node.id == edit.node);
            let changed = node.is_some_and(|node| match &edit.value {
                Some(value) => node.set_own(value),
                None => node.clear_own(),
            });
            if changed {
                self.commit_candidate_edit(candidate, projects);
            }
            if plan == 0 && self.current_plan_id != 0 {
                copy = Some(self.current_plan_id);
            }
        }
        self.current_plan_id = match copy {
            Some(copy) if shown == 0 => copy,
            Some(copy) => {
                // The camera is the one of the workflow shown now.
                self.unsaved_viewports.remove(&copy);
                shown
            }
            None => shown,
        };
    }

    fn undo_current(&mut self) -> bool {
        if self.current_plan_id == 0 {
            return false;
        }
        let undone = self.drafts.get_mut(&self.current_plan_id).is_some_and(PlanDraft::undo);
        if undone && self.toast.as_ref().is_some_and(|toast| toast.can_undo) {
            self.toast = None;
        }
        undone
    }

    fn redo_current(&mut self) -> bool {
        if self.current_plan_id == 0 {
            return false;
        }
        self.drafts
            .get_mut(&self.current_plan_id)
            .is_some_and(PlanDraft::redo)
    }

    fn graph_history_keys(&mut self, ui: &mut Ui<'_>) {
        if ui.take_key(Key::Undo) {
            self.undo_current();
        } else if ui.take_key(Key::Redo) {
            self.redo_current();
        }
    }

    /// Renders the complete Stage 2 node graph workspace and returns host actions.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>) -> Vec<NodeGraphAction> {
        let mut actions = Vec::new();
        let theme = cx.theme;
        self.leave_settings();
        self.ensure_draft(cx.projects);
        let any_live = cx.audience.any_live();
        self.observe_stop(cx.projects.stopping, cx.projects.last_stop, cx.audience);

        // Switching widths follow app width directly (< 960 narrow, < 680 compact).
        let vertical_mode = cx.width <= VERTICAL_BREAKPOINT;
        let compact = self.sidebar_folds(cx.width, cx.height);
        let right_drawer = cx.width >= RIGHT_DRAWER_BREAKPOINT;
        let drawer_open = !matches!(self.drawer, DetailDrawer::Closed);

        // Escape priority order (Dialog -> Placement/InlineRename/KeyboardWire -> Panel/Selection)
        // plus Ctrl+Z / Ctrl+Shift+Z Undo/Redo when not editing text.
        let discard_open = ui.is_dialog_open(DISCARD_DIALOG) || self.workflow_dialog_open()
            || ui.is_dialog_open(crate::confirm::STOP_ALL) || self.models.dialog_open;
        let modal_open =
            self.pending_consent.is_some() || self.add_dialog.is_open() || self.template_dialog.open;
        self.canvas.input_blocked = modal_open || discard_open;
        if !self.canvas.input_blocked && self.sidebar.notifications_open && ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
            self.sidebar.notifications_open = false;
            self.sidebar.focus_bell = true;
        }
        // A press beside the open menu closes it, and does nothing to the graph until it ends.
        let preset_menu_open = self.preset_menu_open;
        self.preset_menu_open &= ui.input().down || ui.input().released;
        self.canvas.input_blocked |= self.sidebar.notifications_open || preset_menu_open;
        if modal_open || discard_open {
            self.canvas.keyboard_wire = None;
        }
        self.settings.show_plan(self.current_plan_id);
        let typed_before = self.settings.begin();
        self.apply_node_edits(cx.projects);
        if self.settings.has_edits() {
            ui.request_repaint();
        }
        let mut defer_history = false;
        if ui.input().preedit.is_empty() && !discard_open {
            if modal_open && ui.take_key(Key::Escape) {
                if self.pending_consent.is_some() {
                    self.pending_consent = None;
                } else if self.template_dialog.open {
                    self.template_dialog.close();
                } else if self.add_dialog.is_open() {
                    self.add_dialog.close();
                }
            } else if !self.canvas.input_blocked && self.canvas.inline_rename.is_none() && self.current_plan_id != 0
            {
                // Tab or a click can move focus to the query in this same input batch.
                defer_history = matches!(self.drawer, DetailDrawer::Search) || typed_before;
                if !defer_history {
                    self.graph_history_keys(ui);
                }
            }
        }

        let project_snapshot = self.current_project(cx.projects);
        let config_summary = &cx.projects.default.config_summary;
        let is_editable_copy = self.current_plan_id != 0 && project_snapshot.unresolved.is_empty();
        // What is typed into a node's setting is a change to save as well.
        let dirty = self.is_dirty(cx.projects) || (self.current_plan_id != 0 && self.settings.has_draft());
        let active_plan_id = cx.projects.active.as_ref().map_or(0, |p| p.id);
        let displayed_is_active = !is_unsaved_plan_id(self.current_plan_id)
            && !dirty && Self::is_applied(&project_snapshot, cx.projects);
        let running = cx.projects.active.as_ref().unwrap_or(&cx.projects.default);
        let mut live_nodes = BTreeSet::new();
        if any_live && !self.stop_pending && !cx.projects.stopping && running.id == self.current_plan_id {
            live_nodes = compute_live_node_ids(running, cx.audience);
            if !displayed_is_active {
                live_nodes.retain(|id| runs_as_shown(id, running, &project_snapshot, config_summary));
            }
        }
        self.canvas.animate_active_edges = self.view_state.animate_edges;
        let holds = project_snapshot.graph.nodes.iter()
            .filter(|node| cx.audience.budget_holds.iter().any(|f| feature_kinds(*f).contains(&node.kind.as_str())))
            .map(|node| node.id.clone()).collect();
        let mut catalog = build_node_catalog_with_state(
            &project_snapshot,
            config_summary,
            false,
            &holds,
            &live_nodes,
        );
        if displayed_is_active && cx.audience.mic_live {
            mark_independent_capture(&project_snapshot, &mut catalog, cx.audience);
        }
        self.plugins.decorate(&project_snapshot, &mut catalog);
        for card in &mut catalog {
            if displayed_is_active && !live_nodes.contains(&card.id)
                && self.recovery.plan == active_plan_id && self.recovery.held.contains(&card.id) {
                card.card_state = catalog::NodeCardState::ConsentRequired;
                card.status_line = ng::RESTORE_CARD.to_string();
            } else if live_nodes.contains(&card.id) {
                card.level = match card.kind.as_str() {
                    "core.mic" => cx.audience.mic_level,
                    "core.speaker" => cx.audience.speaker_level,
                    _ => None,
                };
            } else if displayed_is_active {
                card.show_start(cx.audience);
            }
        }
        let unlocked = !cx.projects.busy;
        let can_edit_graph =
            project_snapshot.unresolved.is_empty() && unlocked && !modal_open && !discard_open;

        self.canvas.taller = self.settings.heights(&catalog, theme);
        if self.canvas.is_gliding() {
            let now = ui.input().time.unwrap_or_else(Instant::now);
            if self.canvas.advance_glide(now, theme.motion.reduced) {
                ui.request_repaint();
            } else {
                self.record_viewport_dirty();
            }
        }

        // Initial Fit View once viewport dimensions are known.
        if self.needs_initial_fit && self.canvas.viewport.w > 1.0 && self.canvas.viewport.h > 1.0 {
            self.canvas.fit(&project_snapshot.graph.nodes);
            self.needs_initial_fit = false;
            self.record_viewport_dirty();
        }

        let mut add_dialog_action = None;
        let mut template_dialog_action = None;
        let mut consent_action = None;

        let full = cx;
        let workspace = NodeGraphContext { height: (cx.height - sidebar::bar_height(theme)).max(1.), ..*cx };
        let cx = &workspace;
        ui.column().fill().bg(theme.palette.rail).children(|ui| {
        ui.stack().fill().max_h(cx.height).children(|ui| {
            ui.row().fill().items_start().gap(theme.spacing.small).children(|ui| {
                self.render_sidebar(ui, cx, compact, modal_open || discard_open, &mut actions);
                if self.sidebar_page(ui, cx, compact, modal_open || discard_open, &mut actions) {
                    return;
                }
                // The graph runs to the edges of its pane. Only what stands in rows keeps clear of them.
                let inset = if cx.height < 380. { theme.spacing.xsmall }
                    else if vertical_mode { theme.spacing.small }
                    else { pane_inset(theme) };
                ui.column()
                .fill()
                .bg(theme.palette.canvas).rounded(PANE_RADIUS)
                .children(|ui| {
                    // In a shallow window, let the open drawer own the workspace.
                    // Escape or Close restores the same toolbar and draft.
                    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
                    let shallow = cx.height < 282. * scale;
                    let focus_drawer = drawer_open && project_snapshot.unresolved.is_empty()
                        && (shallow || (!right_drawer && cx.height < 432. * scale));
                    let preset_editing = workflow_preset::Editing { can_edit: can_edit_graph, makes_copy: self.current_plan_id() == 0 };
                    let mut preset_field = None;
                    // With the graph in rows, or in a shallow window, the words of a stop stand in a row too.
                    let stopped_floats = !vertical_mode && !shallow;
                    if !focus_drawer {
                        ui.column().w_fill().px(inset).pt(inset).pb(theme.spacing.xsmall).gap(theme.spacing.xsmall).children(|ui| {
                        let mut controls = |ui: &mut Ui<'_>| {
                            let bar = if shallow { ui.flow() } else { ui.flow().w_fill() };
                            bar.items_center().gap(theme.spacing.small).children(|ui| {
                                self.render_canvas_toolbar(ui, theme, &project_snapshot, unlocked);
                                preset_field = Some(workflow_preset::show_field(ui, theme, &project_snapshot, preset_editing, shallow));
                            });
                            if !stopped_floats && self.shows_stopped(cx) {
                                self.stopped_band(ui, cx, cx.width, &mut actions);
                            }
                        };
                        if shallow {
                            // Keep one row of controls reachable by Tab and leave space for the canvas.
                            ui.scroll().flex_row().w_fill().h(48. * scale).gap(theme.spacing.small).children(controls);
                        } else {
                            controls(ui);
                        }
                        self.render_active_banners(ui, theme, &project_snapshot, &catalog, cx.projects);
                        });
                    }

                    let selected_id_owned = self.selected_node_id().map(str::to_owned);
                    let mut canvas_events = Vec::new();
                    let mut inspector_action = None;
                    let mut search_action = None;
                    let mut return_to_default = false;

                    // Compute overlay rect from last-frame canvas viewport (updated after layout).
                    let panel_rect = if drawer_open && project_snapshot.unresolved.is_empty() {
                        self.compute_overlay_rect(right_drawer, focus_drawer)
                    } else {
                        None
                    };
                    self.canvas.overlay_rect = panel_rect;
                    self.canvas.notice_rects = [self.sidebar.notice_rect, self.sidebar.said.rect, self.stopped_rect.take()];
                    let show_tools = !vertical_mode && project_snapshot.unresolved.is_empty();
                    self.canvas.tools_rect = show_tools
                        .then(|| self.view_tools(theme, right_drawer, panel_rect))
                        .flatten()
                        .map(|strip| strip.rect());

                    if !project_snapshot.unresolved.is_empty() {
                        let kinds = project_snapshot.unresolved.join(", ");
                        ui.column().fill().px(inset).pb(inset).children(|ui| ui.column()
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
                            }));
                    } else {
                        // What floats stands in the order it is declared. While a card shows its settings,
                        // the view commands and the panel come first, so that the list of a field in it
                        // opens over them.
                        let lists_on_top = self.settings.any_open();
                        let viewport = self.canvas.viewport;
                        let show_canvas = |view: &mut Self, ui: &mut Ui<'_>, events: &mut Vec<CanvasEvent>| {
                            ui.column().fill().children(|ui| {
                                events.extend(view.canvas.show(
                                    ui,
                                    theme,
                                    &project_snapshot,
                                    &catalog,
                                    selected_id_owned.as_deref(),
                                    view.view_state.wheel_zoom,
                                    can_edit_graph,
                                    vertical_mode,
                                    // Only what runs can say where something flows.
                                    !displayed_is_active,
                                    CardSettings {
                                        state: &mut view.settings,
                                        can_edit: is_editable_copy && unlocked,
                                        unlocked,
                                    },
                                ));
                            });
                        };
                        if !lists_on_top {
                            show_canvas(self, ui, &mut canvas_events);
                        }

                        // Recompute overlay rect against the live canvas viewport so it tracks resizes immediately.
                        let active_overlay = if drawer_open {
                            self.compute_overlay_rect(right_drawer, focus_drawer)
                        } else {
                            None
                        };
                        self.canvas.overlay_rect = active_overlay;

                        let strip = show_tools.then(|| self.view_tools(theme, right_drawer, active_overlay)).flatten();
                        self.canvas.tools_rect = strip.map(|strip| strip.rect());
                        if let Some(strip) = strip
                            && let Some(command) =
                                self.show_view_tools(ui, theme, strip, &project_snapshot, modal_open || discard_open)
                        {
                            canvas_events.push(command);
                        }

                        if stopped_floats && !focus_drawer && self.shows_stopped(cx) {
                            let free = self.canvas.viewport;
                            let right = active_overlay.filter(|_| right_drawer).map_or(free.x + free.w, |panel| panel.x);
                            let room = right - free.x - 2. * inset;
                            let ((), band) = ui.overlay(Place::At(free.x + inset, free.y + theme.spacing.xsmall))
                                .max_w(room)
                                .children_with_response(|ui| self.stopped_band(ui, cx, room, &mut actions));
                            self.stopped_rect = Some(band.rect());
                        }

                        if let Some(rect) = active_overlay {
                            ui.overlay(Place::At(rect.x, rect.y))
                                .w(rect.w)
                                .h(rect.h)
                                .rounded(theme.radii.control)
                                .bg(theme.palette.surface_elevated)
                                .overflow_hidden()
                                .children(|ui| match &self.drawer {
                                    DetailDrawer::Closed => {}
                                    DetailDrawer::Node(node_id) => {
                                        if let Some(meta) = catalog.iter().find(|m| &m.id == node_id) {
                                            inspector_action = show_inspector(
                                                ui,
                                                theme,
                                                &inspector::Inspected {
                                                    project: &project_snapshot,
                                                    meta,
                                                    panel: rect,
                                                    is_editable_copy,
                                                    unlocked,
                                                    compact,
                                                    emergency_stopped: self.has_stop_receipt() && displayed_is_active,
                                                },
                                                &mut self.focus_inspector_next,
                                                &mut self.plugins,
                                                CardSettings {
                                                    state: &mut self.settings,
                                                    can_edit: is_editable_copy && unlocked,
                                                    unlocked,
                                                },
                                                &mut self.models,
                                            );
                                        }
                                    }
                                    DetailDrawer::Search => {
                                        search_action = self.search.show_in_rect(
                                            ui,
                                            theme,
                                            &catalog,
                                            selected_id_owned.as_deref(),
                                            rect,
                                        );
                                    }
                                });
                        }
                        if lists_on_top {
                            show_canvas(self, ui, &mut canvas_events);
                            if self.canvas.viewport != viewport {
                                ui.request_repaint();
                            }
                        }
                    }

                    if let Some(field) = preset_field.filter(|_| preset_editing.can_edit) {
                        let (open, chosen) = workflow_preset::show_menu(ui, &project_snapshot, preset_editing, &field);
                        self.preset_menu_open |= open;
                        if let Some(tab) = chosen {
                            self.choose_workflow_preset(tab, cx.projects);
                        }
                    }

                    if defer_history && !self.search.editing_query() && !self.settings.typing() {
                        self.graph_history_keys(ui);
                    }

                    let final_overlay = if drawer_open && project_snapshot.unresolved.is_empty() {
                        self.compute_overlay_rect(right_drawer, focus_drawer)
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
                        tools_rect: self.canvas.tools_rect,
                    };

                    if return_to_default {
                        self.switch_plan(0, cx.projects);
                    }

                    // Global Escape closes Search or Node panel while keeping selection (per screen rules),
                    // only when no higher-priority modal / confirmation dialog / placement / inline-rename / keyboard-wire is active.
                    // A menu or a list that is open claims the key, and closes alone.
                    let canvas_submode = self.canvas.placing_kind.is_some()
                        || self.canvas.inline_rename.is_some()
                        || self.canvas.keyboard_wire.is_some();
                    if ui.input().preedit.is_empty()
                        && !modal_open
                        && !discard_open
                        && !canvas_submode
                        && !preset_menu_open
                        && drawer_open
                        && ui.key_pressed(Key::Escape)
                        && ui.take_key(Key::Escape)
                    {
                        match &self.drawer {
                            DetailDrawer::Search => self.close_search(),
                            DetailDrawer::Node(_) => self.close_inspector_keeping_selection(),
                            DetailDrawer::Closed => {}
                        }
                    }

                    // Apply canvas, search, and inspector events.
                    self.apply_canvas_events(
                        canvas_events,
                        &project_snapshot,
                        cx.projects,
                        right_drawer,
                        can_edit_graph,
                        &mut actions,
                    );
                    if let Some(sa) = search_action {
                        self.apply_search_action(sa, &project_snapshot, right_drawer);
                    }
                    if let Some(ia) = inspector_action {
                        self.apply_inspector_action(ia, cx.projects, &mut actions);
                    }
                    self.apply_node_edits(cx.projects);

                });
            });

            // Modal overlays (Add Node / Link Release, New Workflow from Template, Consent confirmation).
            // Mounted via `ui.overlay` AFTER the inspector overlay so modals and their scrim always sit on top.
            self.dialog_stops.begin();
            if modal_open {
                ui.overlay(Place::At(0.0, 0.0))
                    .w(cx.width)
                    .h(cx.height)
                    .children(|ui| {
                        if self.add_dialog.is_open() {
                            add_dialog_action = self.add_dialog.show(ui, theme, &mut self.dialog_stops);
                        }
                        if self.template_dialog.open {
                            template_dialog_action = self.template_dialog.show(ui, theme, &mut self.dialog_stops, |name| {
                                cx.projects.saved.iter().any(|p| p.name.trim() == name)
                                    || self.drafts.values().any(|d| d.project.name.trim() == name)
                            });
                        }
                        if let Some(pending) = self.pending_consent.as_mut() {
                            consent_action = show_consent_dialog(ui, theme, pending);
                        }
                    });
            }
        });

        let stop = self.status_bar(ui, full, true, modal_open || discard_open, &mut actions);
        // A dialog of the graph keeps Tab among its own controls and Stop, which works over it.
        if modal_open && self.pending_consent.is_none() && !discard_open {
            if let Some(stop) = &stop {
                self.dialog_stops.add(stop);
            }
            self.dialog_stops.end_apart(ui);
        } else {
            self.dialog_stops = TabStops::new().closed();
        }
        });
        self.workflow_dialog(ui, cx, &mut actions);
        if let Some(id) = self.sidebar.open.take() {
            self.switch_plan(id, cx.projects);
            ui.request_repaint();
        }
        if let Some(action) = add_dialog_action {
            self.apply_add_dialog_action(
                action,
                cx.projects,
                vertical_mode,
                unlocked && project_snapshot.unresolved.is_empty(),
            );
        }
        if let Some(action) = template_dialog_action {
            self.apply_template_dialog_action(action, cx.projects);
        }
        if let Some(action) = consent_action {
            self.apply_consent_action(action, cx.projects);
        }

        // Confirmation dialog before discarding unsaved edits (DESIGN.md: safe initial focus).
        if ui.is_dialog_open(DISCARD_DIALOG) {
            if unlocked && dirty && self.has_base(cx.projects) {
                let name = self.current_project(cx.projects).name;
                let detail = if name.trim().is_empty() {
                    ng::STATE_DRAFT.to_string()
                } else {
                    name
                };
                if crate::confirm::ask(
                    ui,
                    theme,
                    DISCARD_DIALOG,
                    &astarot_i18n::keys::cpui::safeguard::DISCARD.to_string(),
                    Some(&detail),
                    &flow_text::DISCARD.to_string(),
                ) {
                    self.discard_current_draft(cx.projects);
                }
            } else {
                ui.close_dialog(DISCARD_DIALOG);
            }
        }

        if std::mem::take(&mut self.view_state_dirty) {
            actions.push(NodeGraphAction::PersistViewState(Box::new(self.view_state.clone())));
        }
        actions
    }

    fn choose_workflow_preset(&mut self, tab: &str, projects: &Projects) {
        let mut candidate = self.current_project(projects);
        candidate.tab = tab.to_owned();
        candidate.sync_graph();
        self.commit_candidate_edit(candidate, projects);
    }

    /// Whether the graph says that everything is stopped, with the way back.
    fn shows_stopped(&self, cx: &NodeGraphContext<'_>) -> bool {
        !self.stopping(cx) && (self.recovery.available || (self.recovery.pending && !cx.audience.any_live()))
    }

    /// Says that a stop holds and what it left as it was, and leads back to what ran before it.
    fn stopped_band(&self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, room: f32, actions: &mut Vec<NodeGraphAction>) {
        let t = cx.theme;
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let live = cx.audience.any_live();
        let title = if self.recovery.pending { ng::RESTORE_PENDING } else if live { ng::RESTORE_OFFER } else { ng::ALL_STOPPED }.to_string();
        // Why the way back failed comes before what the stop did.
        let failed = !self.recovery.message.is_empty();
        let detail = if failed { self.recovery.message.clone() } else if live || self.recovery.pending { String::new() } else { ng::ALL_STOPPED_DETAIL.to_string() };
        let one_line = room >= 620. * scale && !failed;
        let size = t.typography.description.max(12.5);
        ui.row().max_w(room.max(120.)).min_h(38. * scale).pl(12.).pr(if self.recovery.available { 4. } else { 14. }).py(3.).gap(10.).items_center()
            .bg(t.palette.surface_elevated).border(1., t.palette.border).rounded(t.radii.control)
            .children(|ui| {
                ui.icon(IconName::Stop).size(16).text_color(t.palette.state_failed);
                let words = |ui: &mut Ui<'_>| {
                    ui.text(&title).font_weight(FontWeight::SEMIBOLD).aria_role(cpui::accesskit::Role::Status)
                        .aria_label(&title).aria_description(&detail).truncate().layout_priority(2.0);
                    if !detail.is_empty() && (one_line || failed) {
                        let text = ui.text(&detail).text_size(size).text_color(if failed { t.palette.state_warning } else { t.palette.secondary_text });
                        let text = if failed { text.aria_role(cpui::accesskit::Role::Status).aria_label(&detail) } else { text };
                        if one_line { text.truncate(); }
                    }
                };
                if one_line {
                    ui.row().gap(10.).items_center().children(words);
                } else {
                    ui.column().gap(2.).children(words);
                }
                if self.recovery.available
                    && ui.button(tr!(ng::RESTORE_PREVIOUS)).small().outline().disabled(cx.projects.busy).clicked()
                {
                    actions.push(NodeGraphAction::RestorePrevious);
                }
            });
    }

    /// The tools at the upper left of the graph: adding a node stands alone, and what goes with
    /// the edits made so far shares one island.
    fn render_canvas_toolbar(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, project: &Project, unlocked: bool) {
        let draft = self.drafts.get(&self.current_plan_id);
        let can_undo = draft.is_some_and(|d| !d.undo.is_empty());
        let can_redo = draft.is_some_and(|d| !d.redo.is_empty());
        let can_add = unlocked && project.unresolved.is_empty();
        // The words give way in a narrow graph, where the sidebar leaves them no room.
        let labelled = self.canvas.viewport.w >= 380. * (theme.ui_scaling_percent as f32 / 100.).max(1.);
        ui.row().items_center().gap(theme.spacing.small).children(|ui| {
            let locked = ng::EDIT_LOCKED.to_string();
            let add = island_command(ui, theme, IconName::Plus, &ng::stage2::ADD_NODE.to_string(), labelled, (!can_add).then_some(locked.as_str()));
            if add.clicked() && can_add {
                self.add_dialog.open(AddDialogMode::Palette);
            }
            tool_island(ui, theme, |ui, tools| {
                if tools.command(ui, IconName::Undo, &ng::UNDO.to_string(), (!can_undo).then_some(&ng::NO_UNDO.to_string())).clicked() && can_undo {
                    self.undo_current();
                }
                if tools.command(ui, IconName::Redo, &ng::REDO.to_string(), (!can_redo).then_some(&ng::NO_REDO.to_string())).clicked() && can_redo {
                    self.redo_current();
                }
                let mut search_open = matches!(self.drawer, DetailDrawer::Search);
                let search_btn = tools.toggle(ui, theme, IconName::Search, &ng::SEARCH_LIST.to_string(), &mut search_open);
                if std::mem::take(&mut self.return_to_search) {
                    ui.focus(&search_btn);
                }
                if search_btn.changed() {
                    if search_open {
                        self.open_search();
                    } else {
                        self.close_search();
                    }
                }
            });
        });
    }

    /// Starts to connect a node with the keyboard or with presses alone, instead of a drag.
    fn start_wire(&mut self, node: &str, project: &Project) {
        if !self.canvas.start_keyboard_wire(node, project) {
            self.tell(GraphToast {
                tone: ReadoutTone::Info,
                message: ng::stage2::KEYBOARD_WIRE_NO_TARGETS.to_string(),
                can_undo: false,
                undo_target: None,
            });
        }
    }

    fn render_active_banners(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        project: &Project,
        catalog: &[NodeMeta],
        projects: &Projects,
    ) {
        // 1. Placement Mode top banner.
        if let Some(kind) = self.canvas.placing_kind.clone() {
            let kind_name = display_kind_name(&kind);
            let msg = tr!(ng::stage2::PLACEMENT_BANNER, kind = kind_name).to_string();
            ui.row().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
                ui.column().w_fill().children(|ui| {
                    status_readout(ui, theme, ReadoutTone::Active, &msg);
                });
                let cancel = ui.button(tr!(ng::INSPECTOR_CLOSE)).small().ghost().response();
                if cancel.clicked() {
                    self.canvas.placing_kind = None;
                }
            });
        }

        // 2. Keyboard 2-step wiring status banner (names both source and current target node + port).
        if let Some(kw) = self.canvas.keyboard_wire.clone() {
            let base_name = catalog
                .iter()
                .find(|m| m.id == kw.from_node)
                .map(|m| m.title.clone())
                .unwrap_or_else(|| kw.from_node.clone());
            let from_name = if let Some(cand) = kw.current()
                && let Some(node) = project.graph.nodes.iter().find(|n| n.id == kw.from_node)
                && ports_for_kind(&node.kind).1.len() > 1
            {
                let port_label = catalog::port_display_label(
                    &node.kind,
                    PortDirection::Out,
                    &cand.from_port,
                    cand.port_kind,
                );
                format!("{base_name}: {port_label}")
            } else {
                base_name
            };
            let to_name = if let Some(cand) = kw.current() {
                let target_title = catalog
                    .iter()
                    .find(|m| m.id == cand.to_node)
                    .map(|m| m.title.clone())
                    .unwrap_or_else(|| cand.to_node.clone());
                if let Some(node) = project.graph.nodes.iter().find(|n| n.id == cand.to_node) {
                    let port_label = catalog::port_display_label(
                        &node.kind,
                        PortDirection::In,
                        &cand.to_port,
                        cand.port_kind,
                    );
                    format!("{target_title}: {port_label}")
                } else {
                    target_title
                }
            } else {
                String::new()
            };
            let msg = tr!(
                ng::stage2::KEYBOARD_WIRE_BANNER,
                from = from_name,
                to = to_name,
                current = kw.candidate_index + 1,
                total = kw.candidates.len()
            )
            .to_string();
            ui.row().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
                ui.column().w_fill().children(|ui| {
                    status_readout(ui, theme, ReadoutTone::Active, &msg);
                });
                let cancel = ui.button(tr!(ng::INSPECTOR_CLOSE)).small().outline().response();
                if cancel.clicked() {
                    self.canvas.keyboard_wire = None;
                }
            });
        }

        // 3. Multi-selection Toolbox (Align left / Align top / Duplicate / Delete).
        if self.canvas.multi_selected.len() >= 2 {
            let count = self.canvas.multi_selected.len();
            let mut align_left = false;
            let mut align_top = false;
            let mut dup_multi = false;
            let mut del_multi = false;
            ui.row()
                .w_fill()
                .bg(theme.palette.surface)
                .rounded(theme.radii.control)
                .border(1.0, theme.palette.border)
                .px(theme.spacing.small)
                .py(4.0)
                .gap(theme.spacing.small)
                .items_center()
                .children(|ui| {
                    ui.text(tr!(ng::stage2::SELECTION_COUNT, count = count))
                        .text_size(theme.typography.description)
                        .font_weight(FontWeight::SEMIBOLD);
                    if ui.button(tr!(ng::stage2::SELECTION_ALIGN_LEFT)).small().outline().clicked() {
                        align_left = true;
                    }
                    if ui.button(tr!(ng::stage2::SELECTION_ALIGN_TOP)).small().outline().clicked() {
                        align_top = true;
                    }
                    if ui.button(tr!(ng::stage2::SELECTION_DUPLICATE)).small().outline().clicked() {
                        dup_multi = true;
                    }
                    if ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
                        ui.button(tr!(ng::stage2::SELECTION_DELETE)).small().outline().clicked()
                    }) {
                        del_multi = true;
                    }
                });
            if align_left {
                self.align_multi_selected(true, projects);
            } else if align_top {
                self.align_multi_selected(false, projects);
            } else if dup_multi {
                self.duplicate_multi_selected(projects);
            } else if del_multi {
                self.delete_multi_selected(projects);
            }
        }
    }

    /// Computes the approved overlay rectangle anchored inside `self.canvas.viewport`.
    /// >= 960px: right 14, top 14, bottom 14, width = min(398, vp.w - 28).
    /// < 960px: left 12, right 12, bottom 12, height = min(vp.h * 0.52, 460).
    fn compute_overlay_rect(&self, right_drawer: bool, focus_drawer: bool) -> Option<Rect> {
        let vp = self.canvas.viewport;
        if vp.w <= 1.0 || vp.h <= 1.0 {
            return None;
        }
        // The short-window search needs the full remaining height for its first result.
        if focus_drawer {
            // CPUI clamps overlays to a four-pixel window inset.
            return (vp.w > 8. && vp.h > 8.).then(|| Rect::new(vp.x + 4., vp.y + 4., vp.w - 8., vp.h - 8.));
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
        let Some(overlay) = self.compute_overlay_rect(right_drawer, false) else {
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
        if self.canvas.reveal(node, free) {
            self.record_viewport_dirty();
        }
    }

    /// Minimal pan so `node_id` is in view and clear of an open panel.
    fn reveal_focused(&mut self, node_id: &str, project: &Project, right_drawer: bool) {
        let Some(node) = project.graph.nodes.iter().find(|n| n.id == node_id) else {
            return;
        };
        let bounds = if matches!(self.drawer, DetailDrawer::Closed) {
            Rect::new(0.0, 0.0, self.canvas.viewport.w, self.canvas.viewport.h)
        } else {
            self.unobstructed_local_rect(right_drawer)
        };
        if self.canvas.reveal(node, bounds) {
            self.record_viewport_dirty();
        }
    }

    /// The lists of models that the open detail panel shows, and whether it says what its node uses.
    pub(crate) fn models_shown(&self, projects: &Projects) -> (Vec<node_models::ListOf>, bool) {
        let DetailDrawer::Node(id) = &self.drawer else {
            return Default::default();
        };
        if self.sidebar.shows_resources() {
            return Default::default();
        }
        let project = self.current_project(projects);
        project.graph.nodes.iter().find(|node| node.id == *id)
            .map(|node| (node_models::ListOf::node(node, &project.graph), node_models::has_usage(&node.kind))).unwrap_or_default()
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
        can_edit_graph: bool,
        actions: &mut Vec<NodeGraphAction>,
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
                    self.reveal_focused(&id, project, right_drawer);
                }
                CanvasEvent::Setting(action) => self.apply_inspector_action(action, projects, actions),
                CanvasEvent::ResizeNode { id, width } => {
                    if !can_edit_graph { continue; }
                    let mut candidate = self.current_project(projects);
                    let Some(node) = candidate.graph.nodes.iter_mut().find(|n| n.id == id) else { continue; };
                    let old = node.card_width();
                    node.set_card_width(width);
                    if node.card_width() == old { continue; }
                    self.ensure_editable_draft(projects);
                    if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                        draft.push_undo(draft.project.clone());
                        if let Some(node) = draft.project.graph.nodes.iter_mut().find(|n| n.id == id) { node.set_card_width(width); }
                    }
                }
                CanvasEvent::MoveNodePreview { id, xy } => {
                    if !can_edit_graph {
                        continue;
                    }
                    // Dragging selects the node without opening a closed panel; if already open, switches content.
                    self.selected_node = Some(id.clone());
                    if matches!(self.drawer, DetailDrawer::Node(_)) {
                        self.drawer = DetailDrawer::Node(id.clone());
                    }
                    self.ensure_editable_draft(projects);
                    if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                        draft.project.set_node_xy(&id, xy);
                    }
                }
                CanvasEvent::CommitNodeMove { id, from_xy, to_xy } => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.selected_node = Some(id.clone());
                    if matches!(self.drawer, DetailDrawer::Node(_)) {
                        self.drawer = DetailDrawer::Node(id.clone());
                    }
                    if from_xy == to_xy {
                        continue;
                    }
                    self.ensure_editable_draft(projects);
                    if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                        let mut before = draft.project.clone();
                        before.set_node_xy(&id, from_xy);
                        draft.push_undo(before);
                        draft.project.set_node_xy(&id, to_xy);
                    }
                }
                CanvasEvent::ToggleNode { id } => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.toggle_node_with_consent(&id, None, projects);
                }
                CanvasEvent::CommitInlineRename { id, new_name } => {
                    if !can_edit_graph {
                        continue;
                    }
                    let mut candidate = self.current_project(projects);
                    if matches!(candidate.graph.rename_node(&id, &new_name), Ok(true)) {
                        self.commit_candidate_edit(candidate, projects);
                    }
                }
                CanvasEvent::ConnectPorts {
                    from_node,
                    from_port,
                    to_node,
                    to_port,
                } => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.connect_ports_in_draft(&from_node, &from_port, &to_node, &to_port, projects);
                }
                CanvasEvent::LinkRelease(filter) => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.add_dialog.open(AddDialogMode::LinkRelease(filter));
                }
                CanvasEvent::DeleteEdge(edge_key) => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.delete_edge_in_draft(&edge_key, projects);
                }
                CanvasEvent::DeleteNode(id) => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.delete_node_in_draft(&id, projects);
                }
                CanvasEvent::DeleteMultiSelected => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.delete_multi_selected(projects);
                }
                CanvasEvent::PlaceNodeAt { kind, xy } => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.place_new_node(&kind, xy, projects);
                }
                CanvasEvent::CancelPlacement => {
                    self.canvas.placing_kind = None;
                }
                CanvasEvent::EmptyDoubleClick { xy } => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.add_dialog.open(AddDialogMode::DirectPlace(xy));
                }
                CanvasEvent::StartKeyboardWire(id) => {
                    if !can_edit_graph {
                        continue;
                    }
                    self.start_wire(&id, project);
                }
                CanvasEvent::CameraChanged => {
                    self.record_viewport_dirty();
                }
                CanvasEvent::OpenSearch => self.open_search(),
                CanvasEvent::ZoomIn => self.step_zoom(ZOOM_STEP),
                CanvasEvent::ZoomOut => self.step_zoom(1. / ZOOM_STEP),
                CanvasEvent::ResetZoom => self.set_zoom(1.),
                CanvasEvent::FitView => self.fit_view(project, right_drawer),
                CanvasEvent::CenterSelection => self.center_on_selected(project),
            }
        }
    }

    fn default_vertical_placement_xy(&self, projects: &Projects) -> [i32; 2] {
        let project = self.current_project(projects);
        let max_y = project
            .graph
            .nodes
            .iter()
            .map(|n| n.xy[1])
            .max()
            .map_or(80, |y| y.saturating_add(168).clamp(-50_000, 50_000));
        [40, max_y]
    }

    fn apply_add_dialog_action(
        &mut self,
        action: AddDialogAction,
        projects: &Projects,
        vertical_mode: bool,
        can_edit: bool,
    ) {
        match action {
            AddDialogAction::Close => {
                self.add_dialog.close();
            }
            AddDialogAction::ChooseKind { kind, mode } => {
                self.add_dialog.close();
                if !can_edit {
                    return;
                }
                match mode {
                    AddDialogMode::Palette => {
                        if vertical_mode {
                            let xy = self.default_vertical_placement_xy(projects);
                            self.place_new_node(&kind, xy, projects);
                        } else {
                            self.canvas.placing_kind = Some(kind);
                        }
                    }
                    AddDialogMode::DirectPlace(xy) => {
                        self.place_new_node(&kind, xy, projects);
                    }
                    AddDialogMode::LinkRelease(filter) => {
                        self.place_and_connect_link_release(&kind, &filter, projects);
                    }
                }
            }
        }
    }

    fn apply_template_dialog_action(&mut self, action: TemplateDialogAction, projects: &Projects) {
        self.template_dialog.close();
        if let TemplateDialogAction::Create { name, template } = action {
            self.close_sidebar_page();
            self.create_workflow_from_template(name, template, projects);
        }
    }

    /// Creates a new unsaved draft workflow from one of the 5 bundled templates (or empty canvas).
    /// All routes and nodes start OFF; consent-requiring nodes keep consent unconfirmed.
    pub fn create_workflow_from_template(
        &mut self,
        name: String,
        template: WorkflowTemplate,
        projects: &Projects,
    ) {
        let mut copy = projects.default.duplicate(name);
        for route_id in ["mic_chatbox", "chat_chatbox", "speaker_caption", "ocr_caption"] {
            if let Some(r) = copy.routes.get_mut(route_id) {
                r.on = false;
            }
        }
        copy.files = [0; 4];
        copy.graph = template.build_graph(&copy.tab);
        copy.sync_runtime_from_graph();
        if is_unsaved_plan_id(self.current_plan_id) && !self.needs_initial_fit {
            self.unsaved_viewports.insert(self.current_plan_id, self.current_viewport());
        }
        let id = self.next_unsaved_id;
        self.next_unsaved_id = self.next_unsaved_id.saturating_sub(1);
        self.drafts.insert(id, PlanDraft::new_unsaved(copy));
        self.unsaved_order.push(id);
        self.current_plan_id = id;
        self.reset_transient_workspace_state();
        self.needs_initial_fit = true;
    }

    fn apply_consent_action(&mut self, action: ConsentAction, projects: &Projects) {
        let Some(pending) = self.pending_consent.take() else { return };
        if let ConsentAction::Approved { node_id } = action
            && node_id == pending.node_id
        {
            // Approve against the copy so a first edit cannot restore other default routes.
            self.ensure_editable_draft(projects);
            let mut candidate = self.current_project(projects);
            if pending.node_kind == "core.plugin" {
                if let (Some(core), Some(grant)) = (self.plugins.core.upgrade(), pending.plugin)
                    && core.approve_plugin(&mut candidate, &grant).is_ok()
                {
                    self.commit_candidate_edit(candidate, projects);
                } else {
                    self.plugin_warning(ng::stage2::PLUGIN_CHANGED.to_string());
                }
                return;
            }
            match pending.approve(&mut candidate) {
                Ok(_) => {
                    self.commit_candidate_edit(candidate, projects);
                    // Emergency stop Fix 1: manual enable during emergency stop does NOT discard pre_stop_snapshot!
                    if let Some(snap) = self.pre_stop_snapshot.as_mut() {
                        snap.manual_overrides.insert(node_id);
                    }
                }
                Err(err) => {
                    self.show_edit_error(err);
                }
            }
        }
    }

    fn place_new_node(&mut self, kind: &str, xy: [i32; 2], projects: &Projects) {
        self.ensure_editable_draft(projects);
        if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
            let prev = draft.project.clone();
            match draft.project.graph.add_node(kind, xy) {
                Ok(new_id) => {
                    draft.project.sync_runtime_from_graph();
                    draft.push_undo(prev);
                    self.selected_node = Some(new_id.clone());
                    self.drawer = DetailDrawer::Node(new_id.clone());
                    self.canvas.roving_focus_id = Some(new_id);
                    self.canvas.selected_edge = None;
                }
                Err(err) => self.show_edit_error(err),
            }
        }
    }

    /// Single commit point for every graph edit: derives runtime `routes` and `files` purely from
    /// `candidate.graph` via [`Project::sync_runtime_from_graph`] and records undo history.
    fn commit_candidate_edit(&mut self, mut candidate: Project, projects: &Projects) {
        // The first edit was prepared against the default plan. Apply the same consent
        // reset as the draft it will replace, including for edits unrelated to Chatbox.
        if self.current_plan_id == 0 {
            candidate = candidate.duplicate(String::new());
        }
        candidate.sync_runtime_from_graph();
        self.ensure_editable_draft(projects);
        if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
            let prev = draft.project.clone();
            candidate.id = draft.project.id;
            candidate.revision = draft.project.revision;
            candidate.name = draft.project.name.clone();
            draft.project = candidate;
            draft.push_undo(prev);
        }
    }

    fn commit_wiring(&mut self, candidate: Project, projects: &Projects) {
        // Only prompt when the wire would turn on an unconfirmed sink. Respect an
        // explicit OFF (including templates). Cancellation keeps the wire safely off.
        let before = self.current_project(projects);
        let held = candidate.graph.nodes.iter().find(|node| {
            node.kind == "core.chatbox"
                && node.explicit_enabled() == Some(false)
                && !node.consent_confirmed()
                && before.graph.nodes.iter().any(|old| {
                    old.id == node.id && old.explicit_enabled() != Some(false)
                })
        }).map(|n| n.id.clone());
        self.commit_candidate_edit(candidate, projects);
        if let Some(id) = held {
            self.toggle_node_with_consent(&id, Some(true), projects);
        }
    }

    fn place_and_connect_link_release(
        &mut self,
        kind: &str,
        filter: &catalog::LinkReleaseFilter,
        projects: &Projects,
    ) {
        let (in_ports, out_ports) = ports_for_kind(kind);
        let target_port = match filter.dragged_from {
            PortDirection::Out => in_ports.iter().find(|p| p.kind == filter.port_kind),
            PortDirection::In => out_ports.iter().find(|p| p.kind == filter.port_kind),
        };
        let Some(target_port) = target_port else {
            return;
        };

        let mut candidate = self.current_project(projects);
        let new_id = match candidate.graph.add_node(kind, filter.drop_graph_xy) {
            Ok(id) => id,
            Err(err) => {
                self.show_edit_error(err);
                return;
            }
        };
        let connect_res = match filter.dragged_from {
            PortDirection::Out => candidate.graph.connect_ports(
                &filter.from_node,
                &filter.from_port,
                &new_id,
                target_port.id,
            ),
            PortDirection::In => candidate.graph.connect_ports(
                &new_id,
                target_port.id,
                &filter.from_node,
                &filter.from_port,
            ),
        };
        match connect_res {
            Ok(ConnectOutcome::Unchanged) => {}
            Ok(outcome) => {
                self.commit_wiring(candidate, projects);
                self.selected_node = Some(new_id.clone());
                self.drawer = DetailDrawer::Node(new_id.clone());
                self.canvas.roving_focus_id = Some(new_id);
                if matches!(outcome, ConnectOutcome::Replaced { .. }) {
                    self.set_undo_toast(ReadoutTone::Info, ng::stage2::TOAST_REPLACED_INPUT.to_string());
                }
            }
            Err(err) => {
                self.show_edit_error(err);
            }
        }
    }

    fn toggle_node_with_consent(&mut self, node_id: &str, explicit_target: Option<bool>, projects: &Projects) {
        let snap = self.current_project(projects);
        let Some(node) = snap.graph.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let currently_on = snap.graph.node_is_enabled(node_id, &snap.routes);
        let target_on = explicit_target.unwrap_or(!currently_on);

        // First-time enabling of a consent-requiring kind opens the confirmation modal.
        if target_on && requires_consent_kind(&node.kind) {
            if node.kind == "core.plugin" || !node.consent_confirmed() {
                let node_name = node
                    .custom_name()
                    .map(str::to_owned)
                    .unwrap_or_else(|| display_kind_name(&node.kind));
                let plan_name = if snap.name.is_empty() {
                    ng::sidebar::DEFAULT_NAME.to_string()
                } else {
                    snap.name.clone()
                };
                let plugin = if node.kind == "core.plugin" {
                    let Some(core) = self.plugins.core.upgrade() else { return };
                    match core.plugin_proposal(&snap, node_id) {
                        Ok(grant) => Some(grant),
                        Err(error) => {
                            let label = match error.kind() {
                                std::io::ErrorKind::InvalidData => ng::stage2::PLUGIN_CHANGED,
                                std::io::ErrorKind::NotFound => ng::stage2::PLUGIN_UNAVAILABLE,
                                _ => ng::stage2::PLUGIN_WIRE,
                            };
                            self.plugin_warning(label.to_string());
                            return;
                        }
                    }
                } else { None };
                self.pending_consent = Some(PendingConsent {
                    plugin,
                    node_id: node.id,
                    route: None,
                    node_kind: node.kind,
                    node_name,
                    plan_name,
                    checks: [false; 3],
                });
                return;
            }
        }

        let mut candidate = snap;
        match candidate.graph.set_node_enabled(node_id, target_on) {
            Ok(true) => {
                self.commit_candidate_edit(candidate, projects);
                // Emergency stop Fix 1: manually toggling a node ON while emergency-stopped
                // must NOT discard `pre_stop_snapshot`.
                if target_on
                    && let Some(es) = self.pre_stop_snapshot.as_mut()
                {
                    es.manual_overrides.insert(node_id.to_owned());
                }
            }
            Ok(false) => {}
            Err(err) => self.show_edit_error(err),
        }
    }

    fn connect_ports_in_draft(
        &mut self,
        from_node: &str,
        from_port: &str,
        to_node: &str,
        to_port: &str,
        projects: &Projects,
    ) {
        let mut candidate = self.current_project(projects);
        match candidate.graph.connect_ports(from_node, from_port, to_node, to_port) {
            Ok(ConnectOutcome::Unchanged) => {}
            Ok(outcome) => {
                self.commit_wiring(candidate, projects);
                if matches!(outcome, ConnectOutcome::Replaced { .. }) {
                    self.set_undo_toast(ReadoutTone::Info, ng::stage2::TOAST_REPLACED_INPUT.to_string());
                }
            }
            Err(err) => self.show_edit_error(err),
        }
    }

    fn delete_edge_in_draft(&mut self, key: &EdgeKey, projects: &Projects) {
        let mut candidate = self.current_project(projects);
        if candidate
            .graph
            .disconnect_edge(&key.from_node, &key.from_port, &key.to_node, &key.to_port)
            .is_some()
        {
            self.commit_candidate_edit(candidate, projects);
            self.set_undo_toast(ReadoutTone::Info, ng::stage2::TOAST_EDGE_DELETED.to_string());
        }
    }

    fn delete_node_in_draft(&mut self, id: &str, projects: &Projects) {
        let mut candidate = self.current_project(projects);
        match candidate.graph.remove_node(id) {
            Ok(removed) => {
                self.commit_candidate_edit(candidate, projects);
                if self.selected_node_id() == Some(id) {
                    self.selected_node = None;
                    self.drawer = DetailDrawer::Closed;
                }
                self.canvas.multi_selected.remove(id);
                let name = removed
                    .node
                    .custom_name()
                    .map(str::to_owned)
                    .unwrap_or_else(|| display_kind_name(&removed.node.kind));
                self.set_undo_toast(
                    ReadoutTone::Info,
                    tr!(ng::stage2::TOAST_NODE_DELETED, name = name).to_string(),
                );
            }
            Err(err) => self.show_edit_error(err),
        }
    }

    fn align_multi_selected(&mut self, align_left: bool, projects: &Projects) {
        let ids: Vec<String> = self.canvas.multi_selected.iter().cloned().collect();
        if ids.len() < 2 {
            return;
        }
        let mut candidate = self.current_project(projects);
        let target = ids
            .iter()
            .filter_map(|id| candidate.graph.nodes.iter().find(|n| &n.id == id))
            .map(|n| if align_left { n.xy[0] } else { n.xy[1] })
            .min();
        let Some(val) = target else {
            return;
        };
        let mut changed = false;
        for id in &ids {
            if let Some(n) = candidate.graph.nodes.iter().find(|n| &n.id == id) {
                let next_xy = if align_left { [val, n.xy[1]] } else { [n.xy[0], val] };
                if candidate.set_node_xy(id, next_xy) {
                    changed = true;
                }
            }
        }
        if changed {
            self.commit_candidate_edit(candidate, projects);
        }
    }

    fn duplicate_multi_selected(&mut self, projects: &Projects) {
        let ids: Vec<String> = self.canvas.multi_selected.iter().cloned().collect();
        if ids.is_empty() {
            return;
        }
        let mut candidate = self.current_project(projects);
        let mut new_ids = BTreeSet::new();
        for id in &ids {
            if let Ok(nid) = candidate.graph.duplicate_node(id, [36, 36]) {
                new_ids.insert(nid);
            }
        }
        if !new_ids.is_empty() {
            self.commit_candidate_edit(candidate, projects);
            self.canvas.multi_selected = new_ids;
        }
    }

    fn delete_multi_selected(&mut self, projects: &Projects) {
        let ids: Vec<String> = self.canvas.multi_selected.iter().cloned().collect();
        if ids.is_empty() {
            return;
        }
        let selected_now = self.selected_node_id().map(str::to_owned);
        let mut close_drawer = false;
        let mut removed_count = 0usize;
        let mut last_err = None;
        let mut candidate = self.current_project(projects);
        for id in &ids {
            match candidate.graph.remove_node(id) {
                Ok(_) => {
                    removed_count += 1;
                    if selected_now.as_deref() == Some(id.as_str()) {
                        close_drawer = true;
                    }
                }
                Err(err) => last_err = Some(err),
            }
        }
        if removed_count > 0 {
            self.commit_candidate_edit(candidate, projects);
            if close_drawer {
                self.selected_node = None;
                self.drawer = DetailDrawer::Closed;
            }
            self.canvas.multi_selected.clear();
            self.set_undo_toast(
                ReadoutTone::Info,
                tr!(ng::stage2::TOAST_NODES_DELETED, count = removed_count).to_string(),
            );
        } else if let Some(err) = last_err {
            self.show_edit_error(err);
        }
    }

    fn show_edit_error(&mut self, err: GraphEditError) {
        let (tone, message) = match err {
            GraphEditError::SelfConnection => {
                (ReadoutTone::Warning, ng::stage2::TOAST_SELF_CONNECT.to_string())
            }
            GraphEditError::CycleDetected => {
                (ReadoutTone::Warning, ng::stage2::TOAST_CYCLE_REJECTED.to_string())
            }
            GraphEditError::PrivateSourceToPublicSink { .. } => {
                (ReadoutTone::Warning, ng::stage2::TOAST_PRIVATE_TO_PUBLIC.to_string())
            }
            GraphEditError::SafetyGuardBypass(ref code) if code == "plugin_consent_required" => {
                (ReadoutTone::Warning, ng::stage2::PLUGIN_MISSING.to_string())
            }
            GraphEditError::SafetyGuardBypass(_) | GraphEditError::AutoFallbackForbidden => {
                (ReadoutTone::Warning, ng::stage2::TOAST_GUARD_BYPASS.to_string())
            }
            GraphEditError::CanonicalFileSourceMismatch { .. } => {
                (ReadoutTone::Warning, ng::stage2::TOAST_CANONICAL_FILE_SOURCE.to_string())
            }
            GraphEditError::SharedFileOutput => {
                (ReadoutTone::Warning, ng::stage2::TOAST_SHARED_FILE_OUTPUT.to_string())
            }
            GraphEditError::UpstreamUnavailable => {
                (ReadoutTone::Warning, ng::stage2::TOAST_UPSTREAM_UNAVAILABLE.to_string())
            }
            GraphEditError::SpliceAmbiguousInputs => {
                (ReadoutTone::Warning, ng::stage2::TOAST_SPLICE_AMBIGUOUS.to_string())
            }
            GraphEditError::UnknownNodeKind(_)
            | GraphEditError::MissingNode(_)
            | GraphEditError::UnknownPort { .. }
            | GraphEditError::IncompatiblePortTypes { .. } => {
                (ReadoutTone::Warning, ng::stage2::TOAST_GUARD_BYPASS.to_string())
            }
        };
        self.tell(GraphToast { tone, message, can_undo: false, undo_target: None });
    }

    /// Renames the currently open editable plan draft while recording undo history, advancing
    /// `edit_seq`, and invalidating any prior delete/rewire toast Undo so clicking the old toast
    /// Undo button can never revert the new workflow name.
    fn rename_current_plan(&mut self, new_name: String) {
        if let Some(draft) = self.drafts.get_mut(&self.current_plan_id)
            && draft.project.name != new_name
        {
            let prev = draft.project.clone();
            draft.project.name = new_name;
            draft.push_undo(prev);
            if self.toast.as_ref().is_some_and(|t| t.can_undo) {
                self.toast = None;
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
                    self.canvas.center(node, free.w.max(200.0), free.h.max(160.0));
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
            InspectorAction::ToggleNodeEnabled { id, on } => {
                self.toggle_node_with_consent(&id, Some(on), projects);
            }
            InspectorAction::Connect(id) => {
                // The panel would hide some of the nodes there are to connect to.
                self.close_inspector_keeping_selection();
                let project = self.current_project(projects);
                self.start_wire(&id, &project);
            }
            InspectorAction::DuplicateNode(id) => {
                self.ensure_editable_draft(projects);
                if let Some(draft) = self.drafts.get_mut(&self.current_plan_id) {
                    let prev = draft.project.clone();
                    match draft.project.graph.duplicate_node(&id, [36, 36]) {
                        Ok(new_id) => {
                            draft.push_undo(prev);
                            self.selected_node = Some(new_id.clone());
                            self.drawer = DetailDrawer::Node(new_id.clone());
                            self.canvas.roving_focus_id = Some(new_id);
                        }
                        Err(err) => self.show_edit_error(err),
                    }
                }
            }
            InspectorAction::DeleteNode(id) => {
                self.delete_node_in_draft(&id, projects);
            }
            InspectorAction::SetRouteOn { route, on } => {
                let mut candidate = self.current_project(projects);
                match candidate.set_route_enabled(route, on) {
                    Ok(true) => {
                        self.commit_candidate_edit(candidate, projects);
                        if on
                            && let Some(es) = self.pre_stop_snapshot.as_mut()
                        {
                            es.manual_overrides.insert(route.to_owned());
                        }
                    }
                    Ok(false) => {}
                    Err(GraphEditError::SafetyGuardBypass(code)) if code == "chatbox_consent_required" => {
                        self.toggle_node_with_consent("out.chatbox", Some(true), projects);
                        if let Some(pending) = &mut self.pending_consent {
                            pending.route = Some(route);
                        }
                    }
                    Err(err) => self.show_edit_error(err),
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
            InspectorAction::SetFileBit { source_index, bit, on } => {
                let mut candidate = self.current_project(projects);
                match candidate.set_file_output_enabled(source_index, bit, on) {
                    Ok(true) => {
                        self.commit_candidate_edit(candidate, projects);
                    }
                    Ok(false) => {}
                    Err(err) => self.show_edit_error(err),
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
            InspectorAction::OpenResources => self.sidebar.show_resources(),
            InspectorAction::Catalog => actions.push(NodeGraphAction::OpenSetting("models.catalog")),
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
        self.return_to_search = true;
        self.drawer = self.previous_drawer.take().unwrap_or(DetailDrawer::Closed);
    }

    /// A step that lands next to 100% lands on it, so steps back and forth do not drift from it.
    fn step_zoom(&mut self, factor: f32) {
        let zoom = self.canvas.camera.zoom * factor;
        self.set_zoom(if (zoom - 1.).abs() < 0.01 { 1. } else { zoom });
    }

    /// Zooms around the middle of the canvas.
    fn set_zoom(&mut self, zoom: f32) {
        let cx = self.canvas.viewport.w * 0.5;
        let cy = self.canvas.viewport.h * 0.5;
        self.canvas.camera.zoom_at(cx, cy, zoom);
        self.record_viewport_dirty();
    }

    /// The part of the canvas that `panel` leaves free.
    fn free_canvas(&self, right_drawer: bool, panel: Option<Rect>) -> Rect {
        let mut area = self.canvas.viewport;
        if let Some(panel) = panel {
            if right_drawer {
                area.w = panel.x - area.x;
            } else {
                area.h = panel.y - area.y;
            }
        }
        area
    }

    /// Lays out the view commands in the lower left corner of the canvas, which a panel at the right
    /// leaves where they are (decided on 2026-12-23). A panel at the bottom lifts them.
    fn view_tools(&self, theme: &SegalTheme, right_drawer: bool, panel: Option<Rect>) -> Option<ToolStrip> {
        let area = self.free_canvas(right_drawer, panel);
        let margin = if right_drawer { OVERLAY_RIGHT_MARGIN } else { OVERLAY_BOTTOM_MARGIN };
        ToolStrip::lower_left(theme, area, margin, &[3, 2, 1])
    }

    /// Draws the view commands in three groups: the zoom with its percentage between the two steps,
    /// where the camera goes, and a menu with how the canvas moves and what it shows. The zoom
    /// belongs to the camera alone: the strip reads it each frame and returns the same events as
    /// the keys do. Nothing acts while it is `blocked` by a dialog.
    fn show_view_tools(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        strip: ToolStrip,
        project: &Project,
        blocked: bool,
    ) -> Option<CanvasEvent> {
        let camera = self.canvas.camera;
        let mut command = None;
        strip.show(ui, theme, |ui, tools| {
            let largest = (camera.zoom >= ZOOM_MAX).then(|| ng::ZOOM_AT_MAX.to_string());
            if tools.repeat_command(ui, IconName::Plus, &ng::ZOOM_IN.to_string(), largest.as_deref()) {
                command = Some(CanvasEvent::ZoomIn);
            }
            let percent = format!("{}%", camera.zoom_percent());
            let reset = ng::RESET_ZOOM.to_string();
            if tools.value_command(ui, &percent, &format!("{percent} · {reset}"), &reset).clicked() {
                command = Some(CanvasEvent::ResetZoom);
            }
            let smallest = (camera.zoom <= ZOOM_MIN).then(|| ng::ZOOM_AT_MIN.to_string());
            if tools.repeat_command(ui, IconName::Minus, &ng::ZOOM_OUT.to_string(), smallest.as_deref()) {
                command = Some(CanvasEvent::ZoomOut);
            }
            strip.divider(ui, theme);
            if tools.command(ui, IconName::Expand, &ng::FIT_VIEW.to_string(), None).clicked() {
                command = Some(CanvasEvent::FitView);
            }
            let unselected = self.selected_node_id().is_none().then(|| ng::SELECT_FIRST.to_string());
            if tools.command(ui, IconName::Locate, &ng::CENTER_SELECTION.to_string(), unselected.as_deref()).clicked() {
                command = Some(CanvasEvent::CenterSelection);
            }
            strip.divider(ui, theme);
            let options = tools.command(ui, IconName::More, &ng::view::OPTIONS.to_string(), None);
            let (mut wheel, mut flow) = (false, false);
            let shown = ui.with_theme(theme.to_cpui_theme(), |ui| {
                ui.dropdown_menu(&options).side(Side::Right).align(Align::End).children(|ui| {
                    wheel = ui.menu_item(ng::view::WHEEL_ZOOMS.to_string()).checked(self.view_state.wheel_zoom).clicked();
                    // Reduced motion leaves nothing to switch: the item says why.
                    let reduced = theme.motion.reduced;
                    let label = if reduced { ng::view::FLOW_STILL } else { ng::view::FLOW };
                    flow = ui.menu_item(label.to_string()).checked(self.view_state.animate_edges && !reduced)
                        .disabled(reduced).clicked();
                })
            });
            self.canvas.menu_open |= shown.is_some();
            if wheel && !blocked {
                self.view_state.wheel_zoom = !self.view_state.wheel_zoom;
                self.view_state_dirty = true;
            }
            if flow && !blocked {
                self.view_state.animate_edges = !self.view_state.animate_edges;
                self.view_state_dirty = true;
            }
        });
        if blocked {
            return None;
        }
        if command == Some(CanvasEvent::FitView)
            && let Some(id) = self
                .selected_node_id()
                .or(self.canvas.roving_focus_id.as_deref())
                .or_else(|| project.graph.nodes.first().map(|n| n.id.as_str()))
                .map(str::to_owned)
        {
            self.canvas.request_focus_node(id);
        }
        command
    }

    /// Moves the camera until every node shows beside the open panel.
    fn fit_view(&mut self, project: &Project, right_drawer: bool) {
        let mut free = self.free_canvas(right_drawer, self.canvas.overlay_rect);
        if free.w.min(free.h) < 64. {
            // A panel over the whole canvas leaves no room to fit into.
            free = self.canvas.viewport;
        }
        let view = Rect::new(0., 0., free.w, free.h);
        self.canvas.glide_to(self.canvas.fitting(&project.graph.nodes, view));
        self.record_viewport_dirty();
    }

    fn center_on_selected(&mut self, project: &Project) {
        if let Some(id) = self.selected_node_id().map(str::to_owned)
            && let Some(node) = project.graph.nodes.iter().find(|n| n.id == id)
        {
            self.canvas.center(node, self.canvas.viewport.w, self.canvas.viewport.h);
            self.record_viewport_dirty();
        }
    }
}

pub(crate) fn feature_kinds(feature: crate::feature_switches::Feature) -> &'static [&'static str] {
    use crate::feature_switches::Feature::*;
    match feature {
        Translation => &["core.translate"],
        MicInput => &["core.mic"],
        Listening => &["core.speaker"],
        ChatReading => &["core.ocr"],
        Tts => &["core.tts", "core.tts.voicevox", "core.tts.irodori"],
        Rvc => &["core.rvc"],
    }
}

/// Computes the exact set of node IDs actively participating in a live runtime output directly
/// from the host-reported live flags in [`LiveAudienceSummary`] (never reverse-parsing shared
/// display labels). Unreported routes or idle sibling branches (such as typed chat when only mic
/// is live, or OCR when only speaker listening is live) are never marked live.
fn compute_live_node_ids(project: &Project, audience: &LiveAudienceSummary) -> BTreeSet<String> {
    let mut live = BTreeSet::new();

    if audience.manual_chat_live {
        live.extend(project.graph.nodes_between_kinds(&["core.chat"], &["core.chatbox"], true));
    }
    for node in &project.graph.nodes {
        if ((audience.talk_live && node.kind == "core.talk_ai")
            || (audience.mic_live && node.kind == "core.mic")
            || (audience.translation_live && node.kind == "core.translate"))
            && project.graph.node_is_enabled_in_graph(&node.id) {
            live.insert(node.id.clone());
        }
    }
    if audience.mic_live {
        live.extend(project.graph.nodes_between_kinds(&["core.mic"], &["core.asr"], true));
        if audience.mic_captions_live {
            live.extend(project.graph.nodes_between_kinds(&["core.mic"], &["core.caption"], true));
        }
    }
    if audience.mic_chatbox_live {
        live.extend(project.graph.nodes_between_kinds(&["core.mic"], &["core.chatbox"], true));
    }
    if audience.listening_live {
        live.extend(project.graph.nodes_between_kinds(&["core.speaker"], &["core.caption"], true));
    }
    if audience.ocr_live {
        live.extend(project.graph.nodes_between_kinds(&["core.ocr"], &["core.caption"], true));
    }

    const TTS_KINDS: &[&str] = &["core.tts", "core.tts.voicevox", "core.tts.irodori"];
    if audience.virtual_mic_live {
        if audience.tts_live {
            live.extend(project.graph.nodes_between_kinds(TTS_KINDS, &["core.output"], true));
        }
        if audience.rvc_live {
            live.extend(project.graph.nodes_between_kinds(&["core.rvc"], &["core.output"], true));
        }
    }
    if audience.local_speaker_live {
        // The canonical workflow has no dedicated local output card.
        for (id, running) in [("tts.self", audience.tts_live), ("rvc.self", audience.rvc_live)] {
            if running && project.graph.node_is_enabled_in_graph(id) {
                live.insert(id.to_owned());
            }
        }
        if audience.tts_live {
            live.extend(project.graph.nodes_between_kinds(TTS_KINDS, &["core.speaker_output"], true));
        }
        if audience.rvc_live {
            live.extend(project.graph.nodes_between_kinds(&["core.rvc"], &["core.speaker_output"], true));
        }
    }

    if audience.recording_files.is_some() {
        live.extend(project.graph.recording_nodes(&project.files));
    }

    // A path can pass through an idle processor, e.g. TTS through bypassed RVC.
    for node in &project.graph.nodes {
        if (node.kind == "core.translate" && (!catalog::translation_enabled(node, project) || (audience.mic_captions_live && !audience.translation_live)))
            || (node.kind == "core.rvc" && !audience.rvc_live)
            || (TTS_KINDS.contains(&node.kind.as_str()) && !audience.tts_live)
        {
            live.remove(&node.id);
        }
    }
    // Of the nodes of a kind one runs. One that is on with other settings does not.
    live.retain(|id| project.used_instead(id).is_none());
    live
}

/// Whether a node that runs is also what its card shows, although other changes are not saved yet.
/// The place, the width and the name of a card change nothing that runs.
fn runs_as_shown(id: &str, running: &Project, shown: &Project, config: &astarot_core::controller::messages::plan::free_graph::NodeConfigSummary) -> bool {
    let of = |project: &Project| {
        let node = project.graph.nodes.iter().find(|node| node.id == id)?;
        let mut settings = node.settings.clone();
        for layout in ["cardWidth", "name"] {
            settings.remove(layout);
        }
        Some((node.kind.clone(), settings, catalog::real_status_summary(node, project, config)))
    };
    of(running).is_some_and(|run| of(shown) == Some(run))
}

// Match the two panes without crowding the workflow rows at high text scales.
pub(crate) fn pane_inset(theme: &SegalTheme) -> f32 {
    (theme.spacing.small + theme.spacing.xsmall).min(16.)
}

/// The room the host leaves around the sidebar and what stands beside it.
pub(crate) const EDGE: f32 = 12.;
/// The room under the bottom bar, which has its own around its buttons.
pub(crate) const FOOT: f32 = 4.;

/// The width of the sidebar in a window `width` wide, while it is not folded.
fn sidebar_width(theme: &SegalTheme, width: f32) -> f32 {
    if width < RIGHT_DRAWER_BREAKPOINT {
        return 230.;
    }
    // Reserve the original 250 px of content, excluding the two insets.
    let base = 250. + 2. * pane_inset(theme);
    let available = (width * 0.25).max(base);
    // Make room for scaled row controls without crowding the canvas.
    (base * (theme.ui_scaling_percent as f32 / 100.).max(1.)).min(available)
}

fn has_mic_recognition(project: &Project) -> bool {
    !project.graph.nodes_between_kinds(&["core.mic"], &["core.asr"], false).is_empty()
}

// Whether switched-on nodes account for a microphone capture. The speech recognition page
// can start one while every node is off.
fn mic_recognition_on(project: &Project) -> bool {
    !project.graph.nodes_between_kinds(&["core.mic"], &["core.asr"], true).is_empty()
}

// The ASR page can capture independently of the graph. Never change
// saved switches or light up an inactive wire to represent that capture.
fn mark_independent_capture(project: &Project, cards: &mut [NodeMeta], audience: &LiveAudienceSummary) {
    let path = project.graph.nodes_between_kinds(&["core.mic"], &["core.asr"], false);
    let captions = project.graph.nodes_between_kinds(&["core.mic"], &["core.caption"], false);
    for card in cards {
        if path.contains(&card.id) && matches!(card.card_state, catalog::NodeCardState::SelfOff | catalog::NodeCardState::StoppedByWorkflow) {
            card.attention = Some(format!("{}  {}", ng::OUTSIDE_CAPTURE, card.summary));
            card.status_line = format!("{}  {}", ng::OUTSIDE_CAPTURE, card.status_line);
        } else if card.kind == "core.caption" && audience.mic_captions_live && captions.contains(&card.id)
            && matches!(card.card_state, catalog::NodeCardState::SelfOff | catalog::NodeCardState::StoppedByWorkflow) {
            card.attention = Some(ng::sidebar::CAPTIONS.to_string());
            card.status_line = format!("{}  {}", ng::sidebar::CAPTIONS, card.status_line);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use super::canvas::Camera;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Config, Environment, Platform as CorePlatform};
    use astarot_core::controller::messages::plan::node_values::{NodeValue, Saved};
    use cpui::{App, Context, Key, Offscreen};
    use cpui::accesskit::Role;

    pub(crate) fn sample_projects() -> Projects {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, MemoryStore::new());
        let default = Project::from_config(&config);
        let mut p1 = default.duplicate("Plan A".into());
        p1.id = 1;
        p1.revision = 1;
        let mut p2 = default.duplicate("Plan B".into());
        p2.id = 2;
        p2.revision = 1;
        Projects {
            default,
            active: None,
            saved: vec![p1, p2],
            forecast: Vec::new(),
            recording: false,
            saving: None,
            file_updates: Vec::new(),
            warning_ids: Vec::new(),
            incomplete: false,
            epoch: 0,
            problems: Vec::new(),
            setup: Vec::new(),
            preview: None,
            prepared: None,
            busy: false,
            stopping: false,
            last_stop: None,
            notice: None,
        }
    }

    #[test]
    fn an_unreadable_draft_can_be_reopened_from_the_list_without_overwriting_its_file() {
        let _lang = astarot_i18n::testing::use_language("en");
        struct Host(NodeGraphView, Projects);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let actions = self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::dark_studio(), projects: &self.1,
                    voice: &VoiceState::default(), voice_ready: true,
                    audience: &LiveAudienceSummary::default(), width: 1280., height: 720.,
                });
                assert!(!actions.iter().any(|a| matches!(a,
                    NodeGraphAction::SaveProject { .. } | NodeGraphAction::ApplyProject(_))));
            }
        }
        let mut host = Host(NodeGraphView::new(), sample_projects());
        host.0.switch_plan(1, &host.1);
        host.0.rename_current_plan("Local edit".into());
        host.1.saved.remove(0);
        host.0.switch_plan(2, &host.1);
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1280., 720., 1.).unwrap();
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        let tree = ctx.accessibility();
        let row = tree.nodes.iter().find_map(|(_, n)| {
            let label = n.label()?;
            (n.role() == Role::Button && label.contains("Local edit")
                && label.contains(&ng::STATE_DRAFT.to_string())
                && label.contains(&ng::sidebar::MISSING_SOURCE.to_string())).then(|| n.bounds()).flatten()
        }).expect("recoverable draft row");
        ctx.input.pointer = Some(((row.x0 + 12.) as f32, ((row.y0 + row.y1) / 2.) as f32));
        for (pressed, down, released) in [(false,false,false), (true,true,false), (false,false,true), (false,false,false)] {
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (pressed, down, released);
            let _ = ctx.frame(&mut target, &mut host);
        }
        assert_eq!(host.0.current_plan_id(), 1);
        assert_eq!(host.0.current_project(&host.1).name, "Local edit");
        // Right-click the orphaned row and rename its in-memory draft. The
        // missing file must still be protected from Save and Delete.
        let mut frames = |ctx: &mut Context, host: &mut Host| {
            for _ in 0..3 { let _ = ctx.frame(&mut target, host); }
        };
        ctx.input.secondary = true;
        frames(&mut ctx, &mut host);
        let menu = ctx.accessibility();
        let has_item = |label: String| menu.nodes.iter().any(|(_, n)|
            n.role() == Role::MenuItem && n.label() == Some(&label));
        assert!(has_item(ng::sidebar::RENAME.to_string()));
        assert!(!has_item(ng::sidebar::REMOVE.to_string()));
        ctx.input.push_key(Key::End);
        frames(&mut ctx, &mut host);
        ctx.input.push_key(Key::Enter);
        frames(&mut ctx, &mut host);
        for role in [Role::TextInput, Role::Button] {
            for _ in 0..5 {
                let tree = ctx.accessibility();
                if tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.role() == role
                    && n.label() == Some(&ng::sidebar::RENAME.to_string())) { break; }
                ctx.input.push_key(Key::Tab);
                frames(&mut ctx, &mut host);
            }
            if role == Role::TextInput {
                ctx.input.push_key(Key::SelectAll);
                frames(&mut ctx, &mut host);
                ctx.input.text = "Recovered".into();
            } else {
                ctx.input.push_key(Key::Enter);
            }
            frames(&mut ctx, &mut host);
        }
        assert_eq!(host.0.current_project(&host.1).name, "Recovered");
        assert!(!host.0.has_base(&host.1));
        assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Button
            && n.label() == Some(&flow_text::SAVE_PLAN.to_string()) && n.is_disabled()));
    }

    #[test]
    fn external_refresh_recovers_the_redo_branch_without_carrying_consent() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        let source = &mut projects.saved[0];
        for kind in ["core.talk_ai", "core.plugin"] {
            source.graph.add_node(kind, [0, 0]).unwrap();
        }
        for node in &mut source.graph.nodes {
            if matches!(node.kind.as_str(), "core.chatbox" | "core.talk_ai" | "core.plugin") {
                node.confirm_consent();
                node.settings.insert("enabled".into(), serde_json::json!(true));
            }
        }
        view.switch_plan(1, &projects);
        view.rename_current_plan("First".into());
        view.rename_current_plan("Last".into());
        assert!(view.undo_current() && view.undo_current());
        view.switch_plan(2, &projects);
        projects.saved[0].revision += 1;
        projects.saved[0].name = "External".into();
        view.ensure_draft(&projects);
        view.on_external_project_saved(projects.saved[0].clone());
        assert_eq!(view.current_plan_id(), 2);
        assert_eq!(view.drafts[&1].project, projects.saved[0]);
        assert!(view.drafts[&1].redo.is_empty());
        assert_eq!(view.unsaved_order.len(), 1);
        let id = view.unsaved_order[0];
        view.switch_plan(id, &projects);
        for name in ["Last", "First", "Plan A"] {
            let p = view.current_project(&projects);
            assert_eq!((p.id, p.revision, p.name.as_str()), (0, 0, name));
            for kind in ["core.chatbox", "core.talk_ai", "core.plugin"] {
                let node = p.graph.nodes.iter().find(|n| n.kind == kind).unwrap();
                assert!(!node.consent_confirmed());
                assert_eq!(node.explicit_enabled(), Some(false));
            }
            assert!(!p.routes.get("chat_chatbox").on);
            if name != "Plan A" { assert!(view.undo_current()); }
        }
        assert!(view.redo_current() && view.redo_current());
        assert_eq!(view.current_project(&projects).name, "Last");
    }

    #[test]
    fn external_refresh_moves_undo_only_edits_without_cloning_the_graph() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.switch_plan(1, &projects);
        view.rename_current_plan("Intermediate".into());
        view.rename_current_plan("Plan A".into());
        let old = &view.drafts[&1];
        assert!(!old.is_dirty() && old.redo.is_empty());
        let nodes = old.undo.last().unwrap().graph.nodes.as_ptr();
        projects.saved[0].revision += 1;
        view.ensure_draft(&projects);
        let id = view.unsaved_order[0];
        let copy = view.drafts.get_mut(&id).unwrap();
        assert!(copy.undo());
        assert_eq!(copy.project.name, "Intermediate");
        assert_eq!(copy.project.graph.nodes.as_ptr(), nodes);
        assert_eq!(view.drafts[&1].project, projects.saved[0]);
    }

    #[test]
    fn recovery_capacity_failure_keeps_redo_until_a_copy_can_be_created() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.switch_plan(1, &projects);
        view.rename_current_plan("Local".into());
        assert!(view.undo_current());
        projects.saved[0].revision += 1;
        view.next_unsaved_id = 1;
        view.on_external_project_saved(projects.saved[0].clone());
        assert!(view.drafts[&1].recovery_full);
        assert_eq!(view.drafts[&1].redo[0].name, "Local");
        assert_eq!(view.drafts[&1].project.revision, 1);
        view.next_unsaved_id = u64::MAX;
        view.on_external_project_saved(projects.saved[0].clone());
        assert!(!view.drafts[&1].recovery_full);
        view.rename_current_plan("Local".into());
        assert!(view.undo_current());
        projects.saved[0].revision += 1;
        view.ensure_draft(&projects);
        assert_eq!(view.unsaved_order.len(), 1);
        assert_eq!(view.drafts[&1].project, projects.saved[0]);
    }

    #[test]
    fn search_history_does_not_edit_the_open_workflow() {
        use cpui::{App, Context, Key, Offscreen};
        let _lang = astarot_i18n::testing::use_language("en");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.switch_plan(1, &projects);
        view.rename_current_plan("Edited".into());
        view.open_search();
        struct Host(NodeGraphView, Projects);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::dark_studio(),
                    projects: &self.1,
                    voice: &VoiceState::default(),
                    voice_ready: true,
                    audience: &LiveAudienceSummary::default(),
                    width: 1200.0,
                    height: 700.0,
                });
            }
        }
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        let mut host = Host(view, projects);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        ctx.input.text = "mic".into();
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.0.search.query, "mic");
        for (key, query) in [(Key::Undo, ""), (Key::Redo, "mic")] {
            ctx.input.push_key(key);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.0.current_project(&host.1).name, "Edited");
            assert_eq!(host.0.search.query, query);
        }
        // Tab away and return with Undo in the same input batch.
        ctx.input.push_key(Key::Tab);
        let _ = ctx.frame(&mut target, &mut host);
        let _ = ctx.frame(&mut target, &mut host);
        assert!(!host.0.search.editing_query());
        ctx.input.shift = true;
        ctx.input.push_key(Key::Tab);
        ctx.input.push_key(Key::Undo);
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.shift = false;
        assert!(host.0.search.editing_query());
        assert_eq!(host.0.current_project(&host.1).name, "Edited");
        assert_eq!(host.0.search.query, "");
        host.0.close_search();
        ctx.input.push_key(Key::Undo);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.0.current_project(&host.1).name, host.1.saved[0].name);
    }

    #[test]
    fn renamed_rows_distinguish_the_running_version() {
        let _lang = astarot_i18n::testing::use_language("en");
        struct Host(NodeGraphView, Projects);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::dark_studio(), projects: &self.1,
                    voice: &VoiceState::default(), voice_ready: true,
                    audience: &LiveAudienceSummary { mic_live: true, ..Default::default() },
                    width: 1280., height: 720.,
                });
            }
        }
        let mut host = Host(NodeGraphView::new(), sample_projects());
        host.1.active = Some(host.1.saved[0].clone());
        host.1.saved[0].revision += 1;
        host.1.saved[0].name = "New version".into();
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        let mut target = Offscreen::new(1280., 720., 1.).unwrap();
        for name in ["New version", "Draft version"] {
            if name == "Draft version" {
                host.0.switch_plan(1, &host.1);
                host.0.rename_current_plan(name.into());
            }
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            let tree = ctx.accessibility();
            assert!(tree.nodes.iter().any(|(_, n)| n.label().is_some_and(|label|
                label.contains(name) && label.contains(&ng::sidebar::DIFFERENT.to_string()))), "{name}");
        }
    }

    #[test]
    fn library_refresh_updates_clean_drafts_but_preserves_local_edits_and_missing_sources() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.switch_plan(1, &projects);
        projects.active = Some(projects.saved[0].clone());
        assert!(NodeGraphViewState::is_applied(&view.current_project(&projects), &projects));
        projects.saved[0].revision += 1;
        projects.saved[0].name = "External".into();
        view.template_dialog.open_dialog();
        view.template_dialog.name = "Keep my name".into();
        view.template_dialog.selected = WorkflowTemplate::Listening;
        view.selected_node = Some("in.mic".into());
        view.ensure_draft(&projects);
        assert!(view.template_dialog.open);
        assert_eq!(view.template_dialog.name, "Keep my name");
        assert_eq!(view.template_dialog.selected, WorkflowTemplate::Listening);
        assert!(view.selected_node.is_none());
        assert_eq!(view.current_project(&projects), projects.saved[0]);
        assert!(!NodeGraphViewState::is_applied(&view.current_project(&projects), &projects));
        assert!(!view.is_dirty(&projects));
        view.switch_plan(2, &projects);
        view.rename_current_plan("Local".into());
        let edited = view.current_project(&projects);
        projects.saved[0].revision += 1;
        projects.saved[1].revision += 1;
        view.ensure_draft(&projects);
        assert_eq!(view.drafts[&1].project, projects.saved[0]);
        assert_eq!(view.current_project(&projects), edited);
        let removed = projects.saved.pop().unwrap();
        view.switch_plan(1, &projects);
        assert_eq!(view.missing_draft_ids(&projects), [2]);
        view.switch_plan(2, &projects);
        assert!(view.is_dirty(&projects));
        assert!(!view.has_base(&projects));
        assert_eq!(view.current_project(&projects), edited);
        projects.saved.push(removed);
        view.ensure_draft(&projects);
        assert!(view.missing_draft_ids(&projects).is_empty());
        assert_eq!(view.current_project(&projects), edited);
        assert!(view.is_dirty(&projects));
    }

    #[test]
    fn external_save_and_multiple_unsaved_duplicates_never_drop_drafts_or_overwrite_default_camera() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.needs_initial_fit = false;
        view.canvas.camera.zoom = 1.0;
        view.canvas.camera.pan_x = 10.0;
        view.canvas.camera.pan_y = 20.0;
        view.record_viewport_dirty();
        assert_eq!(view.view_state.viewport_for(0).unwrap().pan, [10.0, 20.0]);

        // Duplicate Default -> Draft A; zoom/pan Draft A and edit node position.
        view.promote_default_to_draft(&projects);
        let draft_a = view.current_plan_id();
        assert!(is_unsaved_plan_id(draft_a));
        view.canvas.camera.zoom = 1.6;
        view.canvas.camera.pan_x = -333.0;
        view.record_viewport_dirty();
        // Default plan (0) viewport MUST remain untouched!
        assert_eq!(view.view_state.viewport_for(0).unwrap().zoom, 1.0);
        assert_eq!(view.view_state.viewport_for(0).unwrap().pan, [10.0, 20.0]);
        if let Some(d) = view.drafts.get_mut(&draft_a) {
            let prev = d.project.clone();
            d.project.set_node_xy("in.mic", [222, 111]);
            d.push_undo(prev);
        }

        // External save of Plan B from control panel MUST NOT delete Draft A.
        let mut ext_b = projects.saved[1].clone();
        ext_b.name = "Plan B External".into();
        view.on_external_project_saved(ext_b.clone());
        assert_eq!(view.current_plan_id(), draft_a);
        assert!(view.drafts.contains_key(&draft_a));
        assert_eq!(view.drafts[&draft_a].project.graph.coordinates()["in.mic"], [222, 111]);

        // Switch to Plan A (saved id=1), make a dirty graph edit, then receive an external save of Plan A:
        // dirty graph edits MUST stay intact!
        view.switch_plan(1, &projects);
        if let Some(d) = view.drafts.get_mut(&1) {
            d.project.name = "Graph Dirty Plan A".into();
        }
        let mut ext_a = projects.saved[0].clone();
        ext_a.name = "Panel Saved Plan A".into();
        view.on_external_project_saved(ext_a);
        assert_eq!(view.drafts[&1].base.as_ref(), Some(&projects.saved[0]));
        assert_eq!(view.drafts[&1].project.name, "Graph Dirty Plan A");

        // Duplicate Plan A -> Draft B: Draft A MUST remain intact with its own ID, history, and camera!
        view.promote_default_to_draft(&projects);
        let draft_b = view.current_plan_id();
        assert!(is_unsaved_plan_id(draft_b));
        assert_ne!(draft_a, draft_b);
        assert!(view.unsaved_order.contains(&draft_a));
        assert!(view.unsaved_order.contains(&draft_b));

        // Switch back to Draft A: edits, undo stack, and camera are restored.
        view.switch_plan(draft_a, &projects);
        assert_eq!(view.drafts[&draft_a].project.graph.coordinates()["in.mic"], [222, 111]);
        assert_eq!(view.drafts[&draft_a].undo.len(), 1);
        assert!((view.canvas.camera.zoom - 1.6).abs() < 1e-4);
        assert!((view.canvas.camera.pan_x - (-333.0)).abs() < 1e-4);

        // Saving Draft A transfers its camera to the newly assigned saved ID without disturbing Draft B.
        let mut saved_a = view.drafts[&draft_a].project.clone();
        saved_a.id = 9;
        saved_a.revision = 1;
        projects.saved.push(saved_a.clone());
        view.on_saved_project(draft_a, saved_a);
        assert_eq!(view.current_plan_id(), 9);
        assert!(!view.drafts.contains_key(&draft_a));
        assert!(view.drafts.contains_key(&draft_b));
        assert!((view.view_state.viewport_for(9).unwrap().zoom - 1.6).abs() < 1e-4);
        assert!((view.view_state.viewport_for(0).unwrap().zoom - 1.0).abs() < 1e-4);

        // Creating a template workflow allocates its own unsaved ID without clobbering Draft B or Default.
        view.create_workflow_from_template("FromTemplate".into(), WorkflowTemplate::CaptionOnly, &projects);
        let tpl_draft = view.current_plan_id();
        assert!(is_unsaved_plan_id(tpl_draft));
        assert_ne!(tpl_draft, draft_b);
        assert!(view.drafts.contains_key(&draft_b));
        assert!(view.unsaved_order.contains(&tpl_draft));
        assert!((view.view_state.viewport_for(0).unwrap().zoom - 1.0).abs() < 1e-4);
    }

    #[test]
    fn switching_to_unvisited_plan_defers_viewport_save_until_initial_fit() {
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.needs_initial_fit = false;
        view.canvas.camera.zoom = 1.9;
        view.canvas.camera.pan_x = -999.0;
        view.canvas.camera.pan_y = -888.0;

        // Switch to Plan B (id=2) which has NO saved viewport yet, while Fit View moves the camera.
        view.canvas.glide_to(Camera { zoom: 0.5, pan_x: 10.0, pan_y: 20.0 });
        view.switch_plan(2, &projects);
        assert!(!view.canvas.is_gliding(), "the move of the previous plan must not go on in Plan B");
        assert!(view.needs_initial_fit);
        assert_eq!(view.view_state.last_plan_id, 2);
        assert!(
            view.view_state.viewport_for(2).is_none(),
            "stale camera from previous plan must not be saved under Plan B before initial fit"
        );

        // Once viewport dimensions are known and show() runs initial fit, Plan B's fitted camera is saved.
        view.canvas.viewport = Rect::new(0.0, 0.0, 1200.0, 600.0);
        let theme = SegalTheme::dark_studio();
        let voice = VoiceState::default();
        let audience = LiveAudienceSummary::default();
        struct Host {
            view: NodeGraphView,
            projects: Projects,
            theme: SegalTheme,
            voice: VoiceState,
            audience: LiveAudienceSummary,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let cx = NodeGraphContext {
                    theme: &self.theme,
                    projects: &self.projects,
                    voice: &self.voice,
                    voice_ready: true,
                    audience: &self.audience,
                    width: 1200.0,
                    height: 700.0,
                };
                let _ = self.view.show(ui, &cx);
            }
        }
        let mut host = Host { view, projects, theme, voice, audience };
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        let _ = ctx.frame(&mut target, &mut host);
        let fitted = host.view.view_state.viewport_for(2).expect("fitted viewport persisted");
        assert!(fitted.pan[0] > -900.0, "saved viewport should be fitted, not stale -999: {fitted:?}");
    }

    #[test]
    fn fit_view_makes_room_for_the_settings_of_an_opened_card() {
        let project = sample_projects().default;
        let catalog = search::build_node_catalog(&project);
        let mut view = NodeGraphView::new();
        view.canvas.viewport = Rect::new(0.0, 0.0, 1200.0, 600.0);
        for node in ["in.mic", "rvc.self", "out.audio"] {
            view.settings.toggle_open(node);
        }
        view.canvas.taller = view.settings.heights(&catalog, &SegalTheme::dark_studio());
        // An opened card is taller by its rows, the others with settings by the bar that opens them.
        let bar = |node: &str| view.canvas.taller[node] == card_frame::DRAWER_BAR_HEIGHT;
        assert!(["in.mic", "rvc.self", "out.audio"].iter().all(|node| !bar(node)) && bar("tts.self"), "{:?}", view.canvas.taller);
        view.fit_view(&project, true);
        let cards = |canvas: &GraphCanvas| project.graph.nodes.iter().map(|node| {
            let (card, camera) = (canvas.card(node), canvas.resting_camera());
            (camera.graph_to_local(card.x, card.y).1, camera.graph_to_local(card.x, card.y + card.h).1)
        }).fold((f32::MAX, f32::MIN), |all, card| (all.0.min(card.0), all.1.max(card.1)));
        let (top, bottom) = cards(&view.canvas);
        assert!(top >= 0.0 && ((top + bottom) / 2.0 - 300.0).abs() < 0.1, "{top} to {bottom} of 600");
    }

    #[test]
    fn stop_all_works_during_file_busy_and_waits_for_core_confirmation_before_banner() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut projects = sample_projects();
        // File preparation sets `busy = true` while `stopping = false`.
        projects.busy = true;
        projects.stopping = false;
        let theme = SegalTheme::dark_studio();
        let voice = VoiceState::default();
        let audience = LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CHAT.to_string()],
            recording_files: None,
            ..LiveAudienceSummary::default()
        };
        struct Host {
            view: NodeGraphView,
            projects: Projects,
            theme: SegalTheme,
            voice: VoiceState,
            audience: LiveAudienceSummary,
            last_actions: Vec<NodeGraphAction>,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let cx = NodeGraphContext {
                    theme: &self.theme,
                    projects: &self.projects,
                    voice: &self.voice,
                    voice_ready: true,
                    audience: &self.audience,
                    width: 1200.0,
                    height: 700.0,
                };
                let actions = self.view.show(ui, &cx);
                // As the app does once the question before the stop is confirmed.
                if actions.contains(&NodeGraphAction::StopAll) {
                    self.view.begin_stop(&self.projects, &self.audience);
                }
                self.last_actions.extend(actions);
            }
        }
        let mut host = Host { view: NodeGraphView::new(), projects, theme, voice, audience, last_actions: Vec::new() };
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        // Click Stop All even while `projects.busy == true` (file op pending).
        let stop_box = ctx
            .accessibility()
            .nodes
            .iter()
            .find_map(|(_, n)| (n.role() == Role::Button && n.label()? == flow_text::STOP_ALL.to_string()).then(|| n.bounds()).flatten())
            .expect("Stop All button visible");
        let cx_pt = ((stop_box.x0 + stop_box.x1) * 0.5) as f32;
        let cy_pt = ((stop_box.y0 + stop_box.y1) * 0.5) as f32;
        ctx.input.pointer = Some((cx_pt, cy_pt));
        let _ = ctx.frame(&mut target, &mut host);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        let _ = ctx.frame(&mut target, &mut host);
        (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.released = false;

        assert!(host.last_actions.contains(&NodeGraphAction::StopAll), "Stop All must fire during file busy");
        assert!(host.view.stop_pending, "must enter stop_pending");
        assert!(!host.view.has_stop_receipt(), "must NOT claim emergency_stopped before core confirms");

        // Next frame while stopping is in flight and route is still active: stays pending and shows STOPPING.
        host.projects.stopping = true;
        host.projects.notice = Some(flow_text::STOPPING);
        let _ = ctx.frame(&mut target, &mut host);
        assert!(host.view.stop_pending);
        assert!(!host.view.has_stop_receipt());
        assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&flow_text::STOPPING.to_string()))));
        assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::EMERGENCY_STOPPED_BANNER.to_string()))));

        // Once core confirms STOPPED with all routes idle, emergency_stopped activates even if a
        // concurrent file operation overwrote `Projects::notice` with a file notice (e.g. IMPORTED)!
        host.projects.stopping = false;
        host.projects.busy = false;
        host.projects.last_stop = Some((1, true));
        host.projects.notice = Some(flow_text::FILE_ERROR);
        host.audience.active_routes.clear();
        let _ = ctx.frame(&mut target, &mut host);
        assert!(!host.view.stop_pending, "stop confirmation must not be shadowed by concurrent file_notice");
        assert!(host.view.has_stop_receipt());
        assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::EMERGENCY_STOPPED_BANNER.to_string()))));

        host.audience.manual_chat_live = true;
        host.view.begin_stop(&host.projects, &host.audience);
        host.projects.last_stop = Some((2, true));
        host.projects.notice = Some(flow_text::STOPPED);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
            let tree = ctx.accessibility();
            assert!(host.view.sidebar.unconfirmed);
            assert!(tree.nodes.iter().any(|(_, n)| n.label().is_some_and(|label|
                label.contains(&ng::sidebar::UNCONFIRMED.to_string()) || label.contains(&ng::sidebar::STOP_UNCONFIRMED.to_string())
            )));
            assert!(!tree.nodes.iter().any(|(_, n)| n.label() == Some(&flow_text::STOPPED.to_string())));
            assert!(!host.view.has_stop_receipt());
        }
    }

    #[test]
    fn retry_without_the_selected_file_cannot_replace_its_draft_with_the_default() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.switch_plan(1, &projects);
        view.rename_current_plan("Edited".into());
        let saved = projects.saved.remove(0);
        let edited = view.current_project(&projects);
        view.discard_current_draft(&projects);
        assert_eq!(view.current_project(&projects), edited);
        assert!(view.is_dirty(&projects));
        projects.saved.push(saved.clone());
        view.discard_current_draft(&projects);
        assert_eq!(view.current_project(&projects), saved);
    }

    #[test]
    fn discard_opens_confirmation_with_safe_cancel_focus_before_deleting_draft() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.promote_default_to_draft(&projects);
        let draft_id = view.current_plan_id();
        let theme = SegalTheme::dark_studio();
        let voice = VoiceState::default();
        let audience = LiveAudienceSummary::default();
        struct Host {
            view: NodeGraphView,
            projects: Projects,
            theme: SegalTheme,
            voice: VoiceState,
            audience: LiveAudienceSummary,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let cx = NodeGraphContext {
                    theme: &self.theme,
                    projects: &self.projects,
                    voice: &self.voice,
                    voice_ready: true,
                    audience: &self.audience,
                    width: 1200.0,
                    height: 700.0,
                };
                let _ = self.view.show(ui, &cx);
            }
        }
        let mut host = Host { view, projects, theme, voice, audience };
        let mut ctx = Context::new(SegalTheme::dark_studio().with_reduced_motion(true).to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }

        // The menu of the bottom bar has the way back, and it asks first.
        let press = |ctx: &mut Context, target: &mut Offscreen, host: &mut Host, name: String| {
            let at = ctx.accessibility().nodes.iter()
                .find_map(|(_, n)| (n.label()? == name).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("{name} is shown"));
            ctx.input.pointer = Some((((at.x0 + at.x1) * 0.5) as f32, ((at.y0 + at.y1) * 0.5) as f32));
            let _ = ctx.frame(target, host);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            let _ = ctx.frame(target, host);
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
            let _ = ctx.frame(target, host);
            ctx.input.released = false;
            for _ in 0..3 {
                let _ = ctx.frame(target, host);
            }
        };
        let discard = |ctx: &mut Context, target: &mut Offscreen, host: &mut Host| {
            press(ctx, target, host, ng::bar::MENU.to_string());
            press(ctx, target, host, flow_text::DISCARD.to_string());
        };
        discard(&mut ctx, &mut target, &mut host);
        assert_eq!(host.view.current_plan_id(), draft_id, "single click on Discard must ask confirmation first");

        // Pressing Enter while focused on safe cancel action keeps the draft!
        ctx.input.keys.push(Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.keys.clear();
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.view.current_plan_id(), draft_id, "Enter on safe initial focus must cancel discard");

        // Reopen Discard and confirm via Tab -> Enter -> Enter to actually discard.
        discard(&mut ctx, &mut target, &mut host);
        for key in [Key::Tab, Key::Enter, Key::Enter] {
            ctx.input.keys.push(key);
            let _ = ctx.frame(&mut target, &mut host);
            ctx.input.keys.clear();
        }
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.view.current_plan_id(), 0, "explicit confirmation discards unsaved draft");
        assert!(!host.view.drafts.contains_key(&draft_id));
    }

    #[test]
    fn failed_edit_does_not_create_draft_and_toast_undo_is_scoped_to_plan_and_edit_seq() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        assert_eq!(view.current_plan_id(), 0);
        assert!(view.drafts.is_empty());

        // 1. Connecting incompatible port types (audio -> text) on Default must NOT materialize a draft.
        view.connect_ports_in_draft("in.mic", "audio", "out.caption", "text", &projects);
        assert_eq!(view.current_plan_id(), 0, "failed connect must stay on default plan");
        assert!(view.drafts.is_empty(), "failed connect must not create an unsaved draft");

        // 2. Successful edit creates a draft and records edit_seq on toast; a subsequent edit invalidates toast undo.
        view.promote_default_to_draft(&projects);
        let draft_id = view.current_plan_id();
        let proj_before = view.current_project(&projects);
        view.apply_canvas_events(
            vec![CanvasEvent::CommitInlineRename { id: "in.mic".into(), new_name: "配信マイク".into() }],
            &proj_before,
            &projects,
            true,
            true,
            &mut Vec::new(),
        );
        let seq1 = view.drafts[&draft_id].edit_seq;
        view.toast = Some(GraphToast {
            message: "Renamed".into(),
            tone: ReadoutTone::Active,
            can_undo: true,
            undo_target: Some((draft_id, seq1)),
        });
        assert_eq!(view.toast.as_ref().and_then(|t| t.undo_target), Some((draft_id, seq1)));

        // Perform a second edit: edit_seq advances, so a stale toast Undo target must be ignored.
        let proj_mid = view.current_project(&projects);
        view.apply_canvas_events(
            vec![CanvasEvent::CommitInlineRename { id: "in.mic".into(), new_name: "予備マイク".into() }],
            &proj_mid,
            &projects,
            true,
            true,
            &mut Vec::new(),
        );
        let seq2 = view.drafts[&draft_id].edit_seq;
        assert_ne!(seq1, seq2);
        // Re-inject the stale toast target and verify Undo is ignored.
        view.toast = Some(GraphToast {
            message: "Stale".into(),
            tone: ReadoutTone::Active,
            can_undo: true,
            undo_target: Some((draft_id, seq1)),
        });
        if let Some(target) = view.toast.as_ref().and_then(|t| t.undo_target)
            && view.current_plan_id() == target.0
            && view.drafts.get(&target.0).is_some_and(|d| d.edit_seq == target.1)
        {
            view.undo_current();
        }
        let mic_name = view.drafts[&draft_id]
            .project
            .graph
            .nodes
            .iter()
            .find(|n| n.id == "in.mic")
            .and_then(|n| n.custom_name());
        assert_eq!(mic_name, Some("予備マイク"), "stale toast undo must not undo a newer edit");

        // Switching plan clears transient toast/workspace state.
        view.switch_plan(1, &projects);
        assert!(view.toast.is_none());
    }

    /// A device that a microphone node holds.
    fn microphone(name: &str) -> NodeValue {
        NodeValue::Capture(Saved { host: "PipeWire".into(), name: name.into(), id: format!("pipewire:{name}"), auto: false })
    }

    #[test]
    fn a_card_says_what_its_node_holds_and_which_of_two_nodes_runs() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut project = sample_projects().saved.remove(0);
        project.config_summary.populated = true;
        project.config_summary.mic_device = "Common".into();
        project.config_summary.auto_mic_select = false;
        let second = project.graph.duplicate_node("in.mic", [40, 40]).unwrap();
        project.graph.set_node_enabled(&second, true).unwrap();
        project.graph.set_node_enabled("in.mic", true).unwrap();
        let hold = |project: &mut Project, id: &str, value: NodeValue| {
            assert!(project.graph.nodes.iter_mut().find(|node| node.id == id).unwrap().set_own(&value));
        };
        let summary = |project: &Project, id: &str| {
            search::build_node_catalog(project).into_iter().find(|card| card.id == id).unwrap()
        };
        assert_eq!(summary(&project, "in.mic").summary, "Common");
        assert!(summary(&project, &second).replaced_by.is_none(), "both follow the common settings: one is as good as the other");

        hold(&mut project, "in.mic", microphone("Desk"));
        hold(&mut project, "rvc.self", NodeValue::Pitch(-4));
        hold(&mut project, "out.audio", NodeValue::Output { id: "b".into(), name: "Monitor".into() });
        assert_eq!(summary(&project, "in.mic").summary, "Desk");
        assert!(summary(&project, "rvc.self").summary.contains("-4"));
        assert_eq!(summary(&project, "out.audio").summary, "Monitor");
        // On the managed route the device waits, and the card names the route.
        project.config_summary.voice_routing = "managed".into();
        assert_ne!(summary(&project, "out.audio").summary, "Monitor");

        // Both are on, and only the first is wired.
        let (first, other) = (summary(&project, "in.mic"), summary(&project, &second));
        let told = tr!(ng::settings::USES_OTHER, name = format!("{:02} {}", first.number, first.title)).to_string();
        assert_eq!((first.replaced_by, other.attention), (None, Some(told.clone())));
        let audience = LiveAudienceSummary { mic_live: true, ..Default::default() };
        let live = compute_live_node_ids(&project, &audience);
        assert!(live.contains("in.mic") && !live.contains(&second));
        let cards = build_node_catalog_with_state(&project, &project.config_summary, false, &BTreeSet::new(), &live);
        let other = cards.iter().find(|card| card.id == second).unwrap();
        assert!(other.face(true).1.contains(&told), "{:?}", other.face(true));
        // A copy with nothing connected to it says that first, with what it holds.
        let copy = project.graph.duplicate_node("rvc.self", [40, 40]).unwrap();
        hold(&mut project, &copy, NodeValue::Pitch(7));
        project.graph.set_node_enabled(&copy, true).unwrap();
        let copy = summary(&project, &copy);
        assert!(copy.replaced_by.is_some() && copy.status_line.contains(&copy.summary), "{}", copy.status_line);
        // A microphone chosen by the default, where the common settings hold one.
        hold(&mut project, "in.mic", NodeValue::Capture(Saved { auto: true, ..Saved::default() }));
        assert_eq!(summary(&project, "in.mic").summary, ng::stage2::SUMMARY_AUTO_DEVICE.to_string());
        // None chosen: the card asks for it.
        hold(&mut project, "in.mic", microphone("NoDevice"));
        assert_eq!(summary(&project, "in.mic").attention, Some(ng::stage2::SUMMARY_DEVICE_UNSET.to_string()));
    }

    #[test]
    fn a_nodes_change_goes_to_the_workflow_it_was_made_in() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::default();
        let pitch = |view: &NodeGraphView, id: u64| {
            view.drafts[&id].project.graph.nodes.iter().find(|node| node.id == "rvc.self").unwrap().own_pitch()
        };
        let edit = |plan: u64, value: Option<NodeValue>| node_settings::NodeEdit { plan, node: "rvc.self".into(), value };
        view.switch_plan(1, &projects);
        view.switch_plan(2, &projects);
        view.settings.hold_edits([edit(1, Some(NodeValue::Pitch(3)))]);
        projects.busy = true;
        view.apply_node_edits(&projects);
        assert_eq!(pitch(&view, 1), None, "not while a workflow is saved or applied");
        projects.busy = false;
        view.apply_node_edits(&projects);
        assert_eq!((view.current_plan_id, pitch(&view, 1), pitch(&view, 2)), (2, Some(3), None));
        assert!(view.drafts[&1].is_dirty() && !view.drafts[&2].is_dirty());
        view.settings.hold_edits([edit(1, None)]);
        view.apply_node_edits(&projects);
        assert!(!view.drafts[&1].is_dirty(), "following the common settings again leaves nothing behind");

        // Two changes of the default workflow in one frame make one copy, which is then shown.
        view.switch_plan(0, &projects);
        view.settings.hold_edits([edit(0, Some(NodeValue::Pitch(3))), edit(0, Some(NodeValue::IndexRate(0.5)))]);
        view.apply_node_edits(&projects);
        let copy = view.current_plan_id;
        assert!(is_unsaved_plan_id(copy));
        assert_eq!((view.unsaved_order.as_slice(), pitch(&view, copy)), ([copy].as_slice(), Some(3)));
        assert_eq!(view.drafts[&copy].undo.len(), 2);
        // The user has gone on to another workflow: it stays the one shown.
        view.switch_plan(0, &projects);
        view.switch_plan(2, &projects);
        view.settings.hold_edits([edit(0, Some(NodeValue::Pitch(-3)))]);
        view.apply_node_edits(&projects);
        assert_eq!((view.current_plan_id, view.unsaved_order.len()), (2, 2));
        assert_eq!(pitch(&view, view.unsaved_order[1]), Some(-3));
        // A draft that was thrown away takes the change along.
        view.switch_plan(copy, &projects);
        view.discard_current_draft(&projects);
        view.settings.hold_edits([edit(copy, Some(NodeValue::Pitch(9)))]);
        view.apply_node_edits(&projects);
        assert_eq!((view.current_plan_id, view.unsaved_order.len()), (0, 1));
    }

    #[test]
    fn real_status_summary_preserves_translate_off_and_distinguishes_unset_device() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = sample_projects().default;
        project.config_summary.populated = true;
        project.config_summary.mic_device.clear();
        project.config_summary.auto_mic_select = false;
        let mic_node = project.graph.nodes.iter().find(|n| n.id == "in.mic").unwrap();
        let unset = catalog::real_status_summary(mic_node, &project, &project.config_summary);
        assert_eq!(unset, ng::stage2::SUMMARY_DEVICE_UNSET.to_string());

        project.config_summary.auto_mic_select = true;
        let auto_summary = catalog::real_status_summary(mic_node, &project, &project.config_summary);
        assert_eq!(auto_summary, ng::stage2::SUMMARY_AUTO_DEVICE.to_string());

        project.routes.get_mut("mic_chatbox").unwrap().translate = false;
        project.sync_graph();
        let tx_node = project.graph.nodes.iter().find(|n| n.id == "tx.mic").unwrap();
        let tx_summary = catalog::real_status_summary(tx_node, &project, &project.config_summary);
        assert_eq!(
            tx_summary,
            tr!(ng::summary::TRANSLATE_OFF, tab = project.tab.as_str()).to_string(),
            "translate off must preserve localized TRANSLATE_OFF"
        );
    }

    #[test]
    fn offline_stop_hides_restore_control_and_preserves_snapshot_across_live_resume() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.trigger_emergency_stop(&projects.default);
        assert!(view.has_stop_receipt());
        let captured = view
            .pre_stop_snapshot()
            .expect("emergency stop must capture pre-stop snapshot")
            .active_node_ids
            .clone();
        assert!(!captured.is_empty());

        struct Host {
            view: NodeGraphView,
            projects: Projects,
            theme: SegalTheme,
            voice: VoiceState,
            audience: LiveAudienceSummary,
        }
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let cx = NodeGraphContext {
                    theme: &self.theme,
                    projects: &self.projects,
                    voice: &self.voice,
                    voice_ready: true,
                    audience: &self.audience,
                    width: 1200.0,
                    height: 700.0,
                };
                let _ = self.view.show(ui, &cx);
            }
        }
        let mut host = Host {
            view,
            projects,
            theme: SegalTheme::dark_studio().with_reduced_motion(true),
            voice: VoiceState::default(),
            audience: LiveAudienceSummary::default(),
        };
        let mut ctx = cpui::Context::new(SegalTheme::dark_studio().with_reduced_motion(true).to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = cpui::Offscreen::new(1200.0, 700.0, 1.0).unwrap();

        // 1. While emergency-stopped: banner is visible, NO restore button/promise, NO fabricated safe mode status.
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let stopped_labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert!(stopped_labels.iter().any(|l| l.contains(&ng::EMERGENCY_STOPPED_BANNER.to_string())));
        assert!(
            !stopped_labels.iter().any(|l| l.contains("止める前に戻す") || l.contains("Restore before stop")),
            "stopped UI must not expose unwired restore control or promise"
        );
        assert!(
            !stopped_labels.iter().any(|l| l.contains(&ng::stage2::STATUS_PREFIX_SAFE_MODE.to_string())),
            "UI must not fabricate Safe Mode status"
        );
        assert!(host.view.toast_message().is_none());

        // 2. When a live route resumes externally: emergency_stopped clears, NO restore button
        //    appears, and pre_stop_snapshot STILL remains preserved!
        host.audience.active_routes = vec![ng::sidebar::CAPTIONS.to_string()];
        for _ in 0..2 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        assert!(!host.view.has_stop_receipt());
        assert_eq!(
            host.view.pre_stop_snapshot().map(|s| s.active_node_ids.as_slice()),
            Some(captured.as_slice()),
            "clearing emergency_stopped on live resume must NOT discard pre_stop_snapshot"
        );
        let resumed_labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert!(
            !resumed_labels.iter().any(|l| l.contains("止める前に戻す") || l.contains("Restore before stop")),
            "resumed UI must not expose unwired restore control"
        );
    }

    #[test]
    fn translation_alone_marks_only_enabled_translation_cards_live() {
        let mut project = sample_projects().default;
        project.routes.get_mut("speaker_caption").unwrap().translate = false;
        project.sync_graph();
        project.graph.set_node_enabled("tx.mic", false).unwrap();
        project.graph.set_node_enabled("tx.chat", true).unwrap();
        let audience = LiveAudienceSummary { translation_live: true, ..Default::default() };
        let live = compute_live_node_ids(&project, &audience);
        assert!(live.contains("tx.chat"));
        assert!(!live.contains("tx.mic"));
        assert!(!live.contains("tx.speaker"), "the route passes text through untranslated");
        let listening = LiveAudienceSummary { listening_live: true, ..audience.clone() };
        let path = compute_live_node_ids(&project, &listening);
        assert!(path.contains("out.caption") && !path.contains("tx.speaker"));
        let cards = build_node_catalog_with_state(&project, &project.config_summary, false, &BTreeSet::new(), &live);
        let state = |id: &str| cards.iter().find(|c| c.id == id).unwrap().card_state;
        assert_eq!(state("tx.chat"), catalog::NodeCardState::Running);
        assert_eq!(state("tx.mic"), catalog::NodeCardState::SelfOff);
        assert!(project.graph.nodes.iter().filter(|n| live.contains(&n.id)).all(|n| n.kind == "core.translate"));
    }

    #[test]
    fn stop_acknowledgement_checks_remaining_chat_and_keeps_failures_on_redraw() {
        let projects = sample_projects();
        for (ok, chat, unconfirmed) in [(true, true, true), (false, false, true), (true, false, false)] {
            let mut graph = NodeGraphView::new();
            let audience = LiveAudienceSummary { manual_chat_live: chat, ..Default::default() };
            graph.begin_stop(&projects, &audience);
            let result = Some((1, ok));
            graph.observe_stop(false, result, &audience);
            assert_eq!(graph.sidebar.unconfirmed, unconfirmed);
            assert_eq!(graph.has_stop_receipt(), !unconfirmed);
            assert!(!graph.stop_pending);
            graph.observe_stop(false, result, &LiveAudienceSummary::default());
            assert_eq!(graph.sidebar.unconfirmed, unconfirmed);
            assert_eq!(graph.has_stop_receipt(), !unconfirmed);
            graph.retire_stop_result();
            assert!(!graph.sidebar.unconfirmed);
            assert!(!graph.has_stop_receipt());
        }
    }

    #[test]
    fn phrase_only_stop_preserves_the_last_confirmed_nodes() {
        let projects = sample_projects();
        let mut graph = NodeGraphView::new();
        let idle = LiveAudienceSummary::default();
        graph.begin_stop(&projects, &LiveAudienceSummary { listening_live: true, ..Default::default() });
        graph.observe_stop(false, Some((1, true)), &idle);
        let phrase = LiveAudienceSummary { recording_phrase: true, ..Default::default() };
        graph.begin_stop(&projects, &phrase);
        assert!(graph.stop_pending);
        graph.observe_stop(false, Some((2, true)), &idle);
        assert!(graph.pre_stop_snapshot().unwrap().active_node_ids.iter().any(|id| id == "in.speaker"));
    }

    #[test]
    fn a_second_stop_during_manual_chat_keeps_the_original_switches() {
        let projects = sample_projects();
        let mut graph = NodeGraphView::new();
        let mut audience = LiveAudienceSummary {
            manual_chat_live: true, listening_live: true, ..Default::default()
        };
        graph.begin_stop(&projects, &audience);
        graph.observe_stop(false, Some((1, true)), &audience);
        assert!(graph.pre_stop_snapshot().unwrap().active_node_ids.iter().any(|id| id == "in.speaker"));
        audience.listening_live = false;
        graph.begin_stop(&projects, &audience);
        graph.observe_stop(false, Some((2, true)), &LiveAudienceSummary::default());
        assert!(graph.pre_stop_snapshot().unwrap().active_node_ids.iter().any(|id| id == "in.speaker"));
    }

    #[test]
    fn typed_chat_and_talk_are_driven_by_independent_host_flags() {
        let mut project = sample_projects().default;
        let talk = project.graph.add_node("core.talk_ai", [0, 0]).unwrap();
        assert!(matches!(
            project.graph.set_node_enabled(&talk, true),
            Err(GraphEditError::SafetyGuardBypass(reason)) if reason == "talk_ai_consent_required"
        ));
        project.graph.nodes.iter_mut().find(|node| node.id == talk).unwrap().confirm_consent();
        project.graph.set_node_enabled(&talk, true).unwrap();
        let typed = LiveAudienceSummary { manual_chat_live: true, ..Default::default() };
        let live = compute_live_node_ids(&project, &typed);
        assert!(live.contains("in.chat") && live.contains("tx.chat") && live.contains("out.chatbox"));
        assert!(!live.contains("tx.mic") && !live.contains(&talk));
        let ai = LiveAudienceSummary { talk_live: true, ..Default::default() };
        assert_eq!(compute_live_node_ids(&project, &ai), BTreeSet::from([talk]));
    }

    #[test]
    fn caption_cards_separate_host_capture_from_saved_switches() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = sample_projects().default;
        project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        let audience = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
        let mut cards = search::build_node_catalog(&project);
        mark_independent_capture(&project, &mut cards, &audience);
        assert!(compute_live_node_ids(&project, &audience).is_empty());
        for id in ["tpl.mic", "tpl.asr"] {
            let card = cards.iter().find(|c| c.id == id).unwrap();
            assert!(!card.enabled);
            assert!(card.face(true).1.starts_with(&ng::OUTSIDE_CAPTURE.to_string()));
        }
        for id in ["tpl.mic", "tpl.asr", "tpl.caption"] {
            project.graph.set_node_enabled(id, true).unwrap();
        }
        assert!(compute_live_node_ids(&project, &LiveAudienceSummary::default()).is_empty());
        assert_eq!(compute_live_node_ids(&project, &audience),
            BTreeSet::from(["tpl.mic".into(), "tpl.asr".into(), "tpl.caption".into()]));
    }

    #[test]
    fn live_node_isolation_separates_listening_and_ocr_and_keeps_idle_lanes_stopped() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        // 1. Listening live only: speaker -> caption nodes are live; OCR and idle voice/chatbox stay stopped.
        let listening_only = LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CAPTIONS.to_string()],
            listening_live: true,
            ocr_live: false,
            ..LiveAudienceSummary::default()
        };
        let live = compute_live_node_ids(&projects.default, &listening_only);
        assert!(live.contains("out.caption"));
        assert!(live.contains("in.speaker"));
        assert!(live.contains("asr.speaker"));
        assert!(live.contains("tx.speaker"));
        assert!(!live.contains("in.ocr"), "idle OCR must not be marked live when only listening runs");
        assert!(!live.contains("tx.ocr"), "idle OCR translate must not be marked live when only listening runs");
        assert!(!live.contains("tts.self"), "idle TTS must not be marked live when only captions run");
        assert!(!live.contains("rvc.self"), "idle RVC must not be marked live when only captions run");
        assert!(!live.contains("out.audio"), "idle virtual mic must not be marked live when only captions run");
        assert!(!live.contains("out.chatbox"), "idle chatbox must not be marked live when only captions run");

        // 2. OCR live only: OCR -> caption nodes are live; speaker listening stays stopped.
        let ocr_only = LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CAPTIONS.to_string()],
            listening_live: false,
            ocr_live: true,
            ..LiveAudienceSummary::default()
        };
        let ocr_live = compute_live_node_ids(&projects.default, &ocr_only);
        assert!(ocr_live.contains("out.caption"));
        assert!(ocr_live.contains("in.ocr"));
        assert!(ocr_live.contains("tx.ocr"));
        assert!(!ocr_live.contains("in.speaker"), "idle speaker must not be marked live when only OCR runs");

        // 3. Caption label without listening_live/ocr_live flags must NOT fabricate live state.
        let unknown_caption = LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CAPTIONS.to_string()],
            listening_live: false,
            ocr_live: false,
            ..LiveAudienceSummary::default()
        };
        let unknown_live = compute_live_node_ids(&projects.default, &unknown_caption);
        assert!(!unknown_live.contains("in.speaker"));
        assert!(!unknown_live.contains("in.ocr"));

        // 4. Thread 10 regression: mic-only chatbox live must NOT mark typed chat (`in.chat`/`tx.chat`)
        //    as live or include them in `pre_stop_snapshot`, even when both routes are ON.
        let mic_chatbox_only = LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CHAT.to_string()],
            mic_chatbox_live: true,
            ..LiveAudienceSummary::default()
        };
        let mic_live = compute_live_node_ids(&projects.default, &mic_chatbox_only);
        assert!(mic_live.contains("in.mic"));
        assert!(mic_live.contains("asr.mic"));
        assert!(mic_live.contains("tx.mic"));
        assert!(mic_live.contains("out.chatbox"));
        assert!(!mic_live.contains("in.chat"), "idle typed chat must not be marked live when only mic runs");
        assert!(!mic_live.contains("tx.chat"), "idle typed chat translate must not be marked live when only mic runs");
        let mic_snap = NodeGraphViewState::capture_stop_snapshot_for_audience(&projects.default, &mic_chatbox_only);
        assert!(!mic_snap.active_node_ids.iter().any(|id| id == "in.chat" || id == "tx.chat"));

        // 5. Thread 8 regression: when `audience.any_live()` is true (listening live) on a graph with
        //    no enabled speaker->caption path, `capture_stop_snapshot_for_audience` must store an
        //    empty active list rather than falling back to all enabled nodes.
        let mut no_speaker_plan = projects.default.clone();
        no_speaker_plan.graph.set_node_enabled("in.speaker", false).unwrap();
        no_speaker_plan.sync_runtime_from_graph();
        let empty_snap = NodeGraphViewState::capture_stop_snapshot_for_audience(&no_speaker_plan, &listening_only);
        assert!(
            empty_snap.active_node_ids.is_empty(),
            "live audience with empty live_ids must NOT fall back to all enabled nodes: {:?}",
            empty_snap.active_node_ids
        );
    }

    #[test]
    fn workflow_rename_after_delete_invalidates_delete_toast_undo_and_preserves_new_name() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.promote_default_to_draft(&projects);
        let draft_id = view.current_plan_id();
        let extra = view
            .drafts
            .get_mut(&draft_id)
            .unwrap()
            .project
            .graph
            .add_node("core.glossary", [520, 120])
            .unwrap();

        // 1. Delete node -> sets undoable toast targeting `(draft_id, seq_after_delete)`.
        view.delete_node_in_draft(&extra, &projects);
        assert!(view.toast.as_ref().is_some_and(|t| t.can_undo));
        let seq_after_delete = view.drafts[&draft_id].edit_seq;

        // 2. Rename workflow -> pushes undo, advances `edit_seq`, and invalidates the delete toast.
        view.rename_current_plan("配信用・改".into());
        assert_ne!(view.drafts[&draft_id].edit_seq, seq_after_delete);
        assert!(view.toast.is_none(), "rename must clear prior delete toast Undo");
        assert_eq!(view.drafts[&draft_id].project.name, "配信用・改");
    }

    #[test]
    fn reconnecting_an_unchanged_mic_wire_preserves_legacy_chatbox() {
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        let before = view.current_project(&projects);
        assert!(before.routes.get("mic_chatbox").on);
        view.connect_ports_in_draft("in.mic", "audio", "asr.mic", "audio", &projects);
        assert!(view.pending_consent.is_none());
        assert_eq!(view.current_project(&projects), before);
    }

    /// The graph page on the saved "Plan A", driven by the pointer and the keyboard. It opens the
    /// workflow and reads it back only through what the page does on every visit.
    struct EditStage {
        ctx: Context,
        target: Offscreen,
        page: EditPage,
    }

    struct EditPage {
        view: NodeGraphView,
        projects: Projects,
        width: f32,
    }

    impl App for EditPage {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.view.show(ui, &NodeGraphContext {
                theme: &SegalTheme::dark_studio(),
                projects: &self.projects,
                voice: &VoiceState::default(),
                voice_ready: true,
                audience: &LiveAudienceSummary::default(),
                width: self.width,
                height: 700.0,
            });
        }
    }

    impl EditStage {
        /// Opens "Plan A" as `prepare` leaves it, at a scale where all of it is in the window.
        fn open(prepare: impl FnOnce(&mut Project)) -> Self {
            let mut projects = sample_projects();
            prepare(&mut projects.saved[0]);
            projects.saved[0].sync_runtime_from_graph();
            let mut view = NodeGraphView::new();
            let camera = SavedViewport { zoom: 0.5, pan: [20.0, 20.0] };
            let mut visit = GraphViewState { last_plan_id: 1, ..Default::default() };
            visit.set_viewport(1, camera);
            view.restore_view_state(visit, &projects);
            let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
            ctx.set_window_focused(true);
            let target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
            let mut stage = Self { ctx, target, page: EditPage { view, projects, width: 1200.0 } };
            stage.frames(3);
            stage
        }

        fn frames(&mut self, count: usize) {
            for _ in 0..count {
                let _ = self.ctx.frame(&mut self.target, &mut self.page);
            }
        }

        fn plan(&self) -> Project {
            self.page.view.current_project(&self.page.projects)
        }

        fn toast(&self) -> Option<&str> {
            self.page.view.toast_message()
        }

        fn select(&mut self, ids: &[&str]) {
            self.page.view.canvas.multi_selected = ids.iter().map(|id| (*id).to_owned()).collect();
            self.frames(2);
        }

        fn selection(&self) -> Vec<&str> {
            self.page.view.canvas.multi_selected.iter().map(String::as_str).collect()
        }

        fn key(&mut self, key: Key) {
            self.ctx.input.push_key(key);
            self.frames(2);
        }

        fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
            self.ctx.input.pointer = Some(from);
            self.frames(1);
            (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
            self.frames(1);
            self.ctx.input.pressed = false;
            self.ctx.input.pointer = Some(to);
            self.frames(1);
            (self.ctx.input.down, self.ctx.input.released) = (false, true);
            self.frames(1);
            self.ctx.input.released = false;
            self.ctx.input.pointer = None;
            self.frames(2);
        }

        /// Presses a button of the selection's toolbox. The page has another one named
        /// "Duplicate", so the row that counts the selected nodes tells them apart.
        fn press_in_toolbox(&mut self, label: astarot_i18n::Key) {
            let count = tr!(ng::stage2::SELECTION_COUNT, count = self.selection().len()).to_string();
            let nodes = self.ctx.accessibility().nodes;
            let row = nodes.iter()
                .find(|(_, n)| n.value() == Some(&count) || n.label() == Some(&count))
                .and_then(|(_, n)| n.bounds()).expect("the toolbox");
            let button = nodes.iter()
                .filter(|(_, n)| n.role() == Role::Button && n.label() == Some(&label.to_string()))
                .filter_map(|(_, n)| n.bounds())
                .find(|b| b.y0 < row.y1 && row.y0 < b.y1)
                .unwrap_or_else(|| panic!("no {label} in the toolbox"));
            let at = (((button.x0 + button.x1) / 2.0) as f32, ((button.y0 + button.y1) / 2.0) as f32);
            self.drag(at, at);
        }

        /// Where a point of the graph shows in the window.
        fn on_screen(&self, (x, y): (f32, f32)) -> (f32, f32) {
            let canvas = &self.page.view.canvas;
            let (x, y) = canvas.camera.graph_to_local(x, y);
            (canvas.viewport.x + x, canvas.viewport.y + y)
        }
    }

    /// Lets the workflow send to the chatbox, as after its consent dialog.
    fn agree_to_chatbox(plan: &mut Project) {
        let chatbox = plan.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap();
        chatbox.confirm_consent();
        chatbox.settings.insert("enabled".into(), true.into());
    }

    /// `plan` without the nodes `ids` and every wire on them.
    fn without_nodes(plan: &Project, ids: &[&str]) -> Project {
        let mut left = plan.clone();
        left.graph.nodes.retain(|n| !ids.contains(&n.id.as_str()));
        left.graph.edges.retain(|e| !ids.contains(&e.from[0].as_str()) && !ids.contains(&e.to[0].as_str()));
        assert_eq!(left.graph.nodes.len(), plan.graph.nodes.len() - ids.len());
        left
    }

    #[test]
    fn aligning_a_selection_moves_only_its_nodes_along_one_axis_in_one_undo_step() {
        let _lang = astarot_i18n::testing::use_language("en");
        // Neither the leftmost nor the topmost node comes first or last in the selection.
        let start = [("asr.mic", [400, 300]), ("in.chat", [90, 260]), ("in.mic", [700, 40]), ("tx.mic", [500, 520])];
        let ids = start.map(|(id, _)| id);
        for (button, aligned) in [
            (ng::stage2::SELECTION_ALIGN_LEFT, [[90, 300], [90, 260], [90, 40], [90, 520]]),
            (ng::stage2::SELECTION_ALIGN_TOP, [[400, 40], [90, 40], [700, 40], [500, 40]]),
        ] {
            let mut stage = EditStage::open(|plan| {
                for (id, xy) in start {
                    assert!(plan.set_node_xy(id, xy));
                }
            });
            let before = stage.plan();
            stage.select(&ids);
            stage.press_in_toolbox(button);
            let mut expected = before.clone();
            for (id, xy) in ids.into_iter().zip(aligned) {
                expected.set_node_xy(id, xy);
            }
            assert_eq!(stage.plan(), expected, "{button}");
            assert_eq!(stage.selection(), ids);

            // They are in line already, so a second press leaves nothing to undo.
            stage.press_in_toolbox(button);
            assert_eq!(stage.plan(), expected, "{button}");
            stage.key(Key::Undo);
            assert_eq!(stage.plan(), before, "{button}");
        }
    }

    #[test]
    fn duplicating_a_selection_adds_copies_that_are_off_and_carry_no_consent_or_wires() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut stage = EditStage::open(|plan| {
            agree_to_chatbox(plan);
            assert_eq!(plan.graph.rename_node("asr.mic", "Main microphone"), Ok(true));
        });
        let before = stage.plan();
        assert!(before.routes.get("mic_chatbox").on);
        stage.select(&["asr.mic", "out.chatbox"]);
        stage.press_in_toolbox(ng::stage2::SELECTION_DUPLICATE);

        let after = stage.plan();
        let (kept, copies) = after.graph.nodes.split_at(before.graph.nodes.len());
        assert_eq!(kept, before.graph.nodes);
        assert_eq!(after.graph.edges, before.graph.edges);
        assert_eq!((&after.routes, after.files), (&before.routes, before.files));
        assert_eq!(copies.len(), 2);
        for (copy, source) in copies.iter().zip(["asr.mic", "out.chatbox"]) {
            let source = before.graph.nodes.iter().find(|n| n.id == source).unwrap();
            assert_eq!(copy.kind, source.kind);
            assert_eq!(copy.xy, [source.xy[0] + 36, source.xy[1] + 36]);
            assert_eq!(copy.custom_name(), source.custom_name());
            assert_eq!(copy.explicit_enabled(), Some(false));
            assert!(!copy.consent_confirmed());
            assert_eq!(copy.settings.get("guard"), source.settings.get("guard"));
        }
        // The copies are what is selected now, so the next drag or press works on them.
        assert_eq!(stage.selection(), [copies[0].id.as_str(), copies[1].id.as_str()]);
        stage.key(Key::Undo);
        assert_eq!(stage.plan(), before);
    }

    #[test]
    fn deleting_a_selection_takes_its_wires_and_switches_off_the_route_through_it() {
        let _lang = astarot_i18n::testing::use_language("en");
        let gone = ["asr.mic", "tx.mic"];
        // The details of a node that stays remain open. Those of a node that goes close.
        for (inspected, stays) in [("tx.mic", false), ("tx.chat", true)] {
            let mut stage = EditStage::open(agree_to_chatbox);
            let before = stage.plan();
            assert!(before.routes.get("mic_chatbox").on && before.routes.get("chat_chatbox").on);
            stage.page.view.selected_node = Some(inspected.into());
            stage.page.view.drawer = DetailDrawer::Node(inspected.into());
            stage.select(&gone);
            stage.press_in_toolbox(ng::stage2::SELECTION_DELETE);

            let mut expected = without_nodes(&before, &gone);
            expected.routes.get_mut("mic_chatbox").unwrap().on = false;
            assert_eq!(stage.plan(), expected);
            assert!(stage.selection().is_empty());
            assert_eq!(stage.toast(), Some("Removed 2 nodes."));
            assert!(stage.page.view.toast.as_ref().unwrap().can_undo);
            assert_eq!(stage.page.view.selected_node_id(), stays.then_some(inspected));
            assert_eq!(stage.page.view.drawer, if stays {
                DetailDrawer::Node(inspected.into())
            } else {
                DetailDrawer::Closed
            });
            stage.key(Key::Undo);
            assert_eq!(stage.plan(), before);
        }
    }

    #[test]
    fn deleting_a_selection_leaves_required_guards_in_place() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut stage = EditStage::open(|plan| {
            for node in &mut plan.graph.nodes {
                if matches!(node.id.as_str(), "tx.mic" | "tx.chat") {
                    node.settings.insert("requiredGuard".into(), true.into());
                }
            }
        });
        let before = stage.plan();
        stage.select(&["out.audio", "tx.mic"]);
        stage.press_in_toolbox(ng::stage2::SELECTION_DELETE);
        let expected = without_nodes(&before, &["out.audio"]);
        assert_eq!(stage.plan(), expected);
        let removed = tr!(ng::stage2::TOAST_NODES_DELETED, count = 1).to_string();
        assert_eq!(stage.toast(), Some(removed.as_str()));

        stage.select(&["tx.chat", "tx.mic"]);
        stage.press_in_toolbox(ng::stage2::SELECTION_DELETE);
        assert_eq!(stage.plan(), expected);
        assert_eq!(stage.toast(), Some(ng::stage2::TOAST_GUARD_BYPASS.to_string().as_str()));
        assert!(!stage.page.view.toast.as_ref().unwrap().can_undo);
        assert_eq!(stage.selection(), ["tx.chat", "tx.mic"]);
        // The refusal is no edit: one Undo goes back to before the first press.
        stage.key(Key::Undo);
        assert_eq!(stage.plan(), before);
    }

    #[test]
    fn the_delete_key_removes_the_nodes_a_marquee_selected_unless_editing_is_locked() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut stage = EditStage::open(|_| {});
        let before = stage.plan();
        assert!(before.routes.get("speaker_caption").on);
        let (from, to) = (stage.on_screen((8.0, 410.0)), stage.on_screen((500.0, 580.0)));
        stage.ctx.input.shift = true;
        stage.drag(from, to);
        stage.ctx.input.shift = false;
        assert_eq!(stage.selection(), ["asr.speaker", "in.speaker"]);

        stage.page.projects.busy = true;
        stage.key(Key::Delete);
        assert_eq!(stage.plan(), before);
        stage.page.projects.busy = false;
        stage.key(Key::Delete);
        let mut expected = without_nodes(&before, &["asr.speaker", "in.speaker"]);
        expected.routes.get_mut("speaker_caption").unwrap().on = false;
        assert_eq!(stage.plan(), expected);
    }

    #[test]
    fn deleting_a_wire_takes_only_that_wire_and_the_route_over_it() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut stage = EditStage::open(agree_to_chatbox);
        let before = stage.plan();
        let wire = EdgeKey {
            from_node: "tx.mic".into(),
            from_port: "text".into(),
            to_node: "out.chatbox".into(),
            to_port: "text".into(),
        };
        let end = |id: &str, dir| {
            let node = before.graph.nodes.iter().find(|n| n.id == id).unwrap();
            canvas::port_graph_position(node, dir, "text").unwrap()
        };
        let (from, to) = (end("tx.mic", PortDirection::Out), end("out.chatbox", PortDirection::In));
        let middle = stage.on_screen(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0));
        stage.drag(middle, middle);
        assert_eq!(stage.page.view.canvas.selected_edge.as_ref(), Some(&wire));
        stage.key(Key::Delete);

        let mut expected = before.clone();
        expected.graph.edges.retain(|e| EdgeKey::from_edge(e) != wire);
        assert_eq!(expected.graph.edges.len(), before.graph.edges.len() - 1);
        expected.routes.get_mut("mic_chatbox").unwrap().on = false;
        assert_eq!(stage.plan(), expected);
        assert_eq!(stage.toast(), Some("Removed connection."));
        assert!(stage.page.view.toast.as_ref().unwrap().can_undo);

        // A wire that is gone already is no edit, so one Undo still brings it back.
        let EditPage { view, projects, .. } = &mut stage.page;
        view.toast = None;
        view.delete_edge_in_draft(&wire, projects);
        assert!(view.toast.is_none());
        stage.key(Key::Undo);
        assert_eq!(stage.plan(), before);
    }

    #[test]
    fn a_node_added_in_a_narrow_window_goes_below_the_lowest_one() {
        for (lowest, below) in [(1000, 1168), (49_990, 50_000)] {
            let mut stage = EditStage::open(|plan| assert!(plan.set_node_xy("in.ocr", [380, lowest])));
            let before = stage.plan();
            stage.page.width = 420.0;
            stage.frames(2);
            let vertical_mode = stage.page.view.metrics.vertical_mode;
            assert!(vertical_mode);
            stage.page.view.apply_add_dialog_action(
                AddDialogAction::ChooseKind { kind: "core.glossary".into(), mode: AddDialogMode::Palette },
                &stage.page.projects,
                vertical_mode,
                true,
            );
            let after = stage.plan();
            let (added, kept) = after.graph.nodes.split_last().unwrap();
            assert_eq!(kept, before.graph.nodes);
            assert_eq!((added.kind.as_str(), added.xy), ("core.glossary", [40, below]));
            // There is no canvas to place it on, so no placement waits for a click.
            assert_eq!(stage.page.view.canvas.placing_kind, None);
        }
    }

    #[test]
    fn centering_the_selected_node_moves_the_camera_and_not_the_workflow() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut stage = EditStage::open(|_| {});
        let before = stage.plan();
        let camera = stage.page.view.canvas.camera;
        let press = |stage: &mut EditStage| {
            let nodes = stage.ctx.accessibility().nodes;
            let button = nodes.iter()
                .find(|(_, n)| n.role() == Role::Button && n.label() == Some(&ng::CENTER_SELECTION.to_string()))
                .and_then(|(_, n)| n.bounds()).expect("the Center button");
            let at = (((button.x0 + button.x1) / 2.0) as f32, ((button.y0 + button.y1) / 2.0) as f32);
            stage.drag(at, at);
        };
        press(&mut stage);
        assert_eq!(stage.page.view.canvas.camera, camera, "nothing is selected");

        stage.page.view.selected_node = Some("out.audio".into());
        stage.page.view.settings.toggle_open("out.audio");
        stage.frames(1);
        press(&mut stage);
        let node = before.graph.nodes.iter().find(|n| n.id == "out.audio").unwrap();
        let canvas = &stage.page.view.canvas;
        // The card is too small to read at 50%, so it also comes up to 100%.
        assert_eq!(canvas.camera.zoom, 1.0);
        // The rows of its opened settings are part of the card, so its middle lies lower than while
        // only the bar that opens them is there.
        let card = canvas.card(node);
        let closed = canvas::node_card_size(&node.kind).1 + card_frame::DRAWER_BAR_HEIGHT;
        assert!(card.h > closed, "{card:?} for {closed} px while closed");
        let (left, top) = canvas.camera.graph_to_local(card.x, card.y);
        let middle = (left + card.w / 2.0, top + card.h / 2.0);
        let expected = (canvas.viewport.w / 2.0, canvas.viewport.h / 2.0);
        assert!((middle.0 - expected.0).abs() < 1.0 && (middle.1 - expected.1).abs() < 1.0, "{middle:?} for {expected:?}");
        let kept = stage.page.view.view_state.viewport_for(1).unwrap();
        assert_eq!((kept.zoom, kept.pan), (canvas.camera.zoom, [canvas.camera.pan_x, canvas.camera.pan_y]));
        assert_eq!(stage.plan(), before);
    }

    #[test]
    fn tts_does_not_mark_stopped_rvc_live() {
        let project = sample_projects().default;
        let audience = LiveAudienceSummary { tts_live: true, virtual_mic_live: true, ..Default::default() };
        let ids = compute_live_node_ids(&project, &audience);
        assert!(ids.contains("tts.self") && ids.contains("out.audio"));
        assert!(!ids.contains("rvc.self"));
    }

    #[test]
    fn local_tts_does_not_need_a_virtual_microphone() {
        let project = sample_projects().default;
        let audience = LiveAudienceSummary { tts_live: true, local_speaker_live: true, ..Default::default() };
        let ids = compute_live_node_ids(&project, &audience);
        assert!(ids.contains("tts.self"));
        assert!(!ids.contains("out.audio") && !ids.contains("rvc.self"));
    }

    #[test]
    fn live_recording_uses_file_paths_even_without_chatbox_or_input_edges() {
        use astarot_core::controller::messages::plan::files;
        let mut project = sample_projects().default;
        project.routes.get_mut("mic_chatbox").unwrap().on = false;
        project.files[0] = files::SRT;
        project.sync_graph();
        let audience = LiveAudienceSummary { recording_files: Some(1), ..Default::default() };
        let ids = compute_live_node_ids(&project, &audience);
        for id in ["in.mic", "asr.mic", "tx.mic", "out.file.mic.srt"] {
            assert!(ids.contains(id), "{id}: {ids:?}");
        }
        assert!(!ids.contains("out.chatbox"));
        project.graph = WorkflowTemplate::Empty.build_graph("1");
        project.sync_graph();
        let snap = NodeGraphViewState::capture_stop_snapshot_for_audience(&project, &audience);
        assert_eq!(snap.active_node_ids, ["out.file.mic.srt"]);
    }

    #[test]
    fn adding_a_plugin_as_the_first_edit_does_not_copy_chatbox_permission() {
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        assert!(projects.default.routes.get("chat_chatbox").on);
        view.place_and_connect_link_release("core.plugin", &catalog::LinkReleaseFilter {
            from_node: "in.chat".into(),
            from_port: "text".into(),
            dragged_from: PortDirection::Out,
            port_kind: astarot_core::controller::messages::plan::free_graph::PortKind::Text,
            drop_graph_xy: [120, 400],
        }, &projects);
        let draft = view.current_project(&projects);
        assert!(!draft.graph.node_is_enabled_in_graph(view.selected_node_id().unwrap()));
        assert!(!draft.routes.get("chat_chatbox").on);
        assert!(!draft.graph.node_is_enabled_in_graph("out.chatbox"));
    }

    #[test]
    fn plugin_link_release_and_inspector_cannot_enable_an_unregistered_node() {
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.promote_default_to_draft(&projects);
        let filter = catalog::LinkReleaseFilter {
            from_node: "in.chat".into(),
            from_port: "text".into(),
            dragged_from: PortDirection::Out,
            port_kind: astarot_core::controller::messages::plan::free_graph::PortKind::Text,
            drop_graph_xy: [120, 400],
        };
        view.place_and_connect_link_release("core.plugin", &filter, &projects);
        let id = view.selected_node_id().unwrap().to_owned();
        let graph = view.current_project(&projects).graph;
        assert!(graph.edges.iter().any(|e| e.from[0] == "in.chat" && e.to[0] == id));
        assert!(!graph.node_is_enabled_in_graph(&id));
        view.apply_inspector_action(
            InspectorAction::ToggleNodeEnabled { id: id.clone(), on: true },
            &projects,
            &mut Vec::new(),
        );
        assert!(view.pending_consent.is_none());
        assert!(!view.current_project(&projects).graph.node_is_enabled_in_graph(&id));
    }

    #[test]
    fn link_release_into_a_new_draft_keeps_both_chatboxes_off() {
        use astarot_core::controller::messages::plan::free_graph::PortKind;
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        assert!(projects.default.routes.get("chat_chatbox").on);
        view.place_and_connect_link_release("core.chatbox", &catalog::LinkReleaseFilter {
            from_node: "in.chat".into(),
            from_port: "text".into(),
            dragged_from: PortDirection::Out,
            port_kind: PortKind::Text,
            drop_graph_xy: [800, 400],
        }, &projects);
        let plan = view.current_project(&projects);
        let id = view.selected_node_id().unwrap();
        assert!(plan.graph.edges.iter().any(|e| e.from[0] == "in.chat" && e.to[0] == id));
        assert!(!plan.graph.node_is_enabled_in_graph(id));
        assert!(!plan.graph.node_is_enabled_in_graph("out.chatbox"));
        assert!(!plan.routes.get("chat_chatbox").on);
    }

    #[test]
    fn duplicate_chatbox_explains_consent_and_waits_for_approval() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.promote_default_to_draft(&projects);
        let card = |view: &NodeGraphView| {
            search::build_node_catalog(&view.current_project(&projects))
                .into_iter().find(|n| n.id == "out.chatbox").unwrap()
        };
        assert_eq!(card(&view).status_line, "オフ ・ オンにするには同意が必要です");
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert_eq!(view.pending_consent.as_ref().unwrap().checks, [false; 3]);
        view.apply_consent_action(ConsentAction::Cancelled, &projects);
        assert!(!card(&view).enabled);
        assert!(!view.current_project(&projects).routes.get("mic_chatbox").on);
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert!(view.pending_consent.is_some());
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        assert!(card(&view).enabled);
        assert!(view.current_project(&projects).routes.get("mic_chatbox").on);
    }

    #[test]
    fn first_inspector_approval_does_not_restore_the_default_mic_route() {
        let mut projects = sample_projects();
        projects.default.routes.get_mut("chat_chatbox").unwrap().on = false;
        projects.default.sync_graph();
        assert!(projects.default.routes.get("mic_chatbox").on);
        let mut view = NodeGraphView::new();
        view.apply_inspector_action(
            InspectorAction::SetRouteOn { route: "chat_chatbox", on: true },
            &projects,
            &mut Vec::new(),
        );
        assert_eq!(view.pending_consent.as_ref().unwrap().route, Some("chat_chatbox"));
        assert_eq!(view.current_project(&projects), projects.default);
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        let draft = view.current_project(&projects);
        assert_ne!(view.current_plan_id(), 0);
        assert!(draft.routes.get("chat_chatbox").on);
        assert!(!draft.routes.get("mic_chatbox").on);
        assert!(draft.is_runtime_in_sync_with_graph());
    }

    #[test]
    fn inspector_chatbox_route_requires_consent_before_enabling_its_edges() {
        let mut projects = sample_projects();
        projects.default.routes.get_mut("chat_chatbox").unwrap().on = false;
        projects.default.sync_graph();
        let mut view = NodeGraphView::new();
        view.promote_default_to_draft(&projects);
        view.apply_inspector_action(
            InspectorAction::SetRouteOn { route: "chat_chatbox", on: true },
            &projects,
            &mut Vec::new(),
        );
        assert!(!view.current_project(&projects).routes.get("chat_chatbox").on);
        assert!(view.pending_consent.is_some());
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        assert!(view.current_project(&projects).routes.get("chat_chatbox").on);
    }

    #[test]
    fn wiring_chatbox_prompts_and_cancelling_keeps_the_route_off() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut projects = sample_projects();
        for id in ["chat_chatbox", "mic_chatbox"] {
            projects.default.routes.get_mut(id).unwrap().on = false;
        }
        projects.default.sync_graph();
        let mut view = NodeGraphView::new();
        view.connect_ports_in_draft("in.chat", "text", "out.chatbox", "text", &projects);
        let pending = view.pending_consent.as_ref().expect("wiring must prompt for consent");
        assert_eq!(pending.node_id, "out.chatbox");
        assert_eq!(pending.checks, [false; 3]);
        struct Host(NodeGraphView, Projects);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::dark_studio(),
                    projects: &self.1,
                    voice: &VoiceState::default(),
                    voice_ready: true,
                    audience: &LiveAudienceSummary::default(),
                    width: 420.0,
                    height: 700.0,
                });
            }
        }
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(420.0, 700.0, 1.0).unwrap();
        let mut host = Host(view, projects);
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let tree = ctx.accessibility();
        for text in [
            ng::stage2::CONSENT_CHATBOX_C1,
            ng::stage2::CONSENT_CHATBOX_C2,
            ng::stage2::CONSENT_CHATBOX_C3,
            ng::stage2::CONSENT_CANCEL,
        ] {
            assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some(text.to_string().as_str())), "{text}");
        }
        assert!(tree.nodes.iter().any(|(_, n)| {
            n.label() == Some(ng::stage2::CONSENT_CONFIRM.to_string().as_str()) && n.is_disabled()
        }));
        ctx.input.keys.push(Key::Escape);
        let _ = ctx.frame(&mut target, &mut host);
        let Host(mut view, projects) = host;
        assert!(view.pending_consent.is_none());
        assert!(!view.current_project(&projects).routes.get("chat_chatbox").on);
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert!(view.pending_consent.is_some());
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        assert!(view.current_project(&projects).routes.get("chat_chatbox").on);
    }

    #[test]
    fn toggling_node_off_on_undo_redo_and_chatbox_consent_and_streaming_srt_stay_in_sync() {
        use astarot_core::controller::messages::plan::files;
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut projects = sample_projects();
        projects.default.routes.get_mut("mic_chatbox").unwrap().on = true;
        projects.default.routes.get_mut("chat_chatbox").unwrap().on = false;
        projects.default.files[0] |= files::SRT;
        projects.default.sync_graph();

        let mut view = NodeGraphView::new();
        view.promote_default_to_draft(&projects);
        let draft_id = view.current_plan_id();
        assert!(!view.drafts[&draft_id].project.routes.get("mic_chatbox").on);
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert!(view.pending_consent.is_some());
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        assert!(view.drafts[&draft_id].project.routes.get("mic_chatbox").on);
        assert!(!view.drafts[&draft_id].project.routes.get("chat_chatbox").on);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, files::SRT);

        // 1. Thread 2 + Thread 7 regression:
        //    in.mic OFF -> in.mic ON keeps out.file.mic.srt card & bit; Undo -> in.mic ON still restores both
        //    while keeping originally-off chat_chatbox OFF.
        view.toggle_node_with_consent("in.mic", Some(false), &projects);
        assert!(!view.drafts[&draft_id].project.routes.get("mic_chatbox").on);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, 0);
        assert!(view.drafts[&draft_id].project.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        view.toggle_node_with_consent("in.mic", Some(true), &projects);
        assert!(view.drafts[&draft_id].project.routes.get("mic_chatbox").on);
        assert!(!view.drafts[&draft_id].project.routes.get("chat_chatbox").on);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, files::SRT);
        assert!(view.drafts[&draft_id].project.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        assert!(view.undo_current());
        assert!(!view.drafts[&draft_id].project.routes.get("mic_chatbox").on);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, 0);
        view.toggle_node_with_consent("in.mic", Some(true), &projects);
        assert!(view.drafts[&draft_id].project.routes.get("mic_chatbox").on);
        assert!(!view.drafts[&draft_id].project.routes.get("chat_chatbox").on);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, files::SRT);

        // File card OFF -> ON -> Undo -> ON also restores SRT bit cleanly.
        view.toggle_node_with_consent("out.file.mic.srt", Some(false), &projects);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, 0);
        view.toggle_node_with_consent("out.file.mic.srt", Some(true), &projects);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, files::SRT);
        assert!(view.undo_current());
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, 0);
        view.toggle_node_with_consent("out.file.mic.srt", Some(true), &projects);
        assert_eq!(view.drafts[&draft_id].project.files[0] & files::SRT, files::SRT);

        // 2. Thread 8b regression:
        //    Canonical out.chatbox OFF -> ON triggers consent dialog; approving consent restores
        //    previously-ON mic_chatbox while keeping originally-OFF chat_chatbox OFF.
        view.toggle_node_with_consent("out.chatbox", Some(false), &projects);
        // A new consent version invalidates the earlier decision.
        view.drafts.get_mut(&draft_id).unwrap().project.graph.nodes.iter_mut()
            .find(|n| n.id == "out.chatbox").unwrap().settings.remove("consentVersion");
        assert!(!view.drafts[&draft_id].project.routes.get("mic_chatbox").on);
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert!(view.pending_consent.is_some(), "unconfirmed canonical chatbox must require consent");
        assert!(!view.drafts[&draft_id].project.routes.get("mic_chatbox").on, "must stay off before approval");
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        assert!(view.drafts[&draft_id].project.routes.get("mic_chatbox").on, "consent approval must restore mic_chatbox");
        assert!(!view.drafts[&draft_id].project.routes.get("chat_chatbox").on, "originally-off chat_chatbox must stay off");

        // 3. Thread 8a regression (UI path):
        //    Streaming template starts all OFF (`files == [0; 4]`); enabling tpl.mic..tpl.srt sets files[0] |= SRT.
        view.create_workflow_from_template("Streaming".into(), WorkflowTemplate::Streaming, &projects);
        let tpl_id = view.current_plan_id();
        assert_eq!(view.drafts[&tpl_id].project.files, [0; 4]);
        for id in ["tpl.mic", "tpl.asr", "tpl.tx", "tpl.srt"] {
            view.toggle_node_with_consent(id, Some(true), &projects);
        }
        assert_eq!(view.drafts[&tpl_id].project.files[0] & files::SRT, files::SRT);
    }

    #[test]
    fn stop_snapshot_captures_active_live_nodes_only_and_second_stop_all_preserves_original_snapshot() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let audience = LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CAPTIONS.to_string()],
            listening_live: true,
            ocr_live: false,
            ..LiveAudienceSummary::default()
        };
        let snap = NodeGraphViewState::capture_stop_snapshot_for_audience(&projects.default, &audience);
        assert!(snap.active_node_ids.iter().any(|id| id == "out.caption"));
        assert!(snap.active_node_ids.iter().any(|id| id == "in.speaker"));
        assert!(!snap.active_node_ids.iter().any(|id| id == "in.ocr"), "idle OCR must not enter snapshot");
        assert!(!snap.active_node_ids.iter().any(|id| id == "out.audio"));

        // Thread 6 regression: clicking Stop All a second time while already stopped and idle must
        // still send StopAll to the host, while preserving the original live-only pre_stop_snapshot.
        struct Host {
            view: NodeGraphView,
            projects: Projects,
            theme: SegalTheme,
            voice: VoiceState,
            audience: LiveAudienceSummary,
            last_actions: Vec<NodeGraphAction>,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let cx = NodeGraphContext {
                    theme: &self.theme,
                    projects: &self.projects,
                    voice: &self.voice,
                    voice_ready: true,
                    audience: &self.audience,
                    width: 1200.0,
                    height: 700.0,
                };
                let actions = self.view.show(ui, &cx);
                // As the app does once the question before the stop is confirmed.
                if actions.contains(&NodeGraphAction::StopAll) {
                    self.view.begin_stop(&self.projects, &self.audience);
                }
                self.last_actions.extend(actions);
            }
        }
        let mut host = Host {
            view: NodeGraphView::new(),
            projects,
            theme: SegalTheme::dark_studio().with_reduced_motion(true),
            voice: VoiceState::default(),
            audience,
            last_actions: Vec::new(),
        };
        let mut ctx = Context::new(SegalTheme::dark_studio().with_reduced_motion(true).to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        let click_stop = |ctx: &mut Context, target: &mut Offscreen, host: &mut Host| {
            for _ in 0..2 {
                let _ = ctx.frame(target, host);
            }
            let stop_box = ctx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| {
                    (n.role() == Role::Button && n.label()? == flow_text::STOP_ALL.to_string())
                        .then(|| n.bounds())
                        .flatten()
                })
                .expect("Stop All button visible");
            let x = ((stop_box.x0 + stop_box.x1) * 0.5) as f32;
            let y = ((stop_box.y0 + stop_box.y1) * 0.5) as f32;
            ctx.input.pointer = Some((x, y));
            let _ = ctx.frame(target, host);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            let _ = ctx.frame(target, host);
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
            let _ = ctx.frame(target, host);
            ctx.input.released = false;
        };

        // First Stop All while listening is live.
        click_stop(&mut ctx, &mut target, &mut host);
        assert!(host.last_actions.contains(&NodeGraphAction::StopAll));
        host.projects.stopping = false;
        host.projects.last_stop = Some((1, true));
        host.audience = LiveAudienceSummary::default();
        let _ = ctx.frame(&mut target, &mut host);
        assert!(host.view.has_stop_receipt());
        let first_snapshot = host
            .view
            .pre_stop_snapshot()
            .expect("first stop must capture live snapshot")
            .active_node_ids
            .clone();
        assert_eq!(first_snapshot, snap.active_node_ids);

        // Second Stop All while already stopped and nothing live.
        host.last_actions.clear();
        click_stop(&mut ctx, &mut target, &mut host);
        assert!(host.last_actions.contains(&NodeGraphAction::StopAll), "second Stop All must still send StopAll");
        host.projects.stopping = false;
        host.projects.last_stop = Some((2, true));
        let _ = ctx.frame(&mut target, &mut host);
        assert!(host.view.has_stop_receipt());
        assert_eq!(
            host.view.pre_stop_snapshot().map(|s| s.active_node_ids.as_slice()),
            Some(first_snapshot.as_slice()),
            "second Stop All while idle must preserve original pre_stop_snapshot"
        );

        // A new live session stops. A repeat click arrives after it goes idle but before the ack.
        host.audience.ocr_live = true;
        click_stop(&mut ctx, &mut target, &mut host);
        host.audience = LiveAudienceSummary::default();
        click_stop(&mut ctx, &mut target, &mut host);
        host.projects.last_stop = Some((3, true));
        let _ = ctx.frame(&mut target, &mut host);
        let ids = &host.view.pre_stop_snapshot().unwrap().active_node_ids;
        assert!(ids.iter().any(|id| id == "in.ocr"), "{ids:?}");
        assert!(!ids.iter().any(|id| id == "in.speaker"));

        // Resume, stop normally, then press Stop All again while already idle.
        host.audience.listening_live = true;
        let _ = ctx.frame(&mut target, &mut host);
        assert!(!host.view.has_stop_receipt());
        host.audience = LiveAudienceSummary::default();
        host.last_actions.clear();
        click_stop(&mut ctx, &mut target, &mut host);
        assert!(host.last_actions.contains(&NodeGraphAction::StopAll));
        host.projects.last_stop = Some((4, true));
        let _ = ctx.frame(&mut target, &mut host);
        assert!(host.view.pre_stop_snapshot().unwrap().active_node_ids.iter().any(|id| id == "in.ocr"));
    }
}
