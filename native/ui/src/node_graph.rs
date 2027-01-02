//! Graph-first settings workspace (Stage 2: variable-height 3-tier cards, per-port wiring,
//! Add Node & Link Release dialogs, keyboard 2-step wiring, safety boundary enforcement,
//! marquee multi-selection, and Emergency Stop state + snapshot preservation).

pub mod canvas;
pub mod card_frame;
pub mod catalog;
mod edit_session;
mod guide;
mod idle;
pub mod inspector;
mod leave;
mod list_heading;
mod list_tools;
mod list_width;
mod log_page;
mod log_times;
pub mod node_models;
pub mod node_settings;
mod bar_notices;
mod plugin;
mod rail;
mod resources;
pub(crate) mod run_line;
pub(crate) mod run_state;
pub mod search;
mod save_files;
mod share;
mod sidebar;
mod lights;
mod trimasel;
mod workflow_island;
mod workflow_name;
mod workflow_preset;
#[cfg(test)]
mod ground_tests;

use std::collections::BTreeSet;
use std::time::Instant;

use astarot_core::controller::messages::plan::{Project, runtimes, workflow::{StartPrompt, StartChoice}};
use astarot_core::controller::messages::plan::free_graph::{
    ConnectOutcome, GraphEditError, PortKind, WorkflowTemplate, default_xy, ports_for_kind,
    ports_for_node, ports_for_plugin_role,
    requires_consent_kind,
};
use astarot_core::controller::messages::plan::view_state::{GraphViewState, SavedViewport, ZOOM_MAX, ZOOM_MIN};
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::voice_ui;
use astarot_i18n::tr;
use cpui::{Align, Font, FontWeight, IconName, Key, Place, Rect, Side, Sizing, Ui};
use segal_cpui::{
    ReadoutTone, SegalTheme, ToolStrip, danger_theme, island_command, status_readout, text_link_if, tool_island,
};

use crate::areas::Area;
use crate::io_flow::{FileAction, Projects};
use crate::settings_frame::PageId;
use crate::tab_stops::TabStops;
use crate::voice_controls::VoiceState;
use crate::way_out::cause;

use self::canvas::{CanvasEvent, EdgeKey, GraphCanvas, VERTICAL_BREAKPOINT, ZOOM_STEP};
use self::card_frame::PortDirection;
use self::catalog::{
    AddDialogAction, AddDialogMode, AddNodeDialog, ConsentAction, PendingConsent, PluginNodeChoice, TemplateDialog,
    TemplateDialogAction, display_kind_name, plugin_node_display_name, show_consent_dialog,
};
use self::edit_session::{EditSession, Reload, SavedFile};
use self::guide::Guide;
pub use self::edit_session::is_unsaved_plan_id;
use self::inspector::{InspectorAction, show_inspector};
use self::leave::Leaving;
use self::node_settings::{CardSettings, NodeSettings};
pub(crate) use self::rail::paint_workflows;
pub(crate) use self::lights::paint_io_icon;
pub(crate) use self::sidebar::{mute_button, route_enabled};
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

/// How high the line is that says that everything is stopped, at 100%.
const STOPPED_LINE: f32 = 32.0;

/// Confirmation dialog ID for discarding unsaved graph edits (`DESIGN.md`).
const DISCARD_DIALOG: &str = "node-graph-discard-confirm";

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
    pub avatar_link_live: bool,
    pub mic_level: Option<f32>,
    pub speaker_level: Option<f32>,
    pub budget_holds: Vec<crate::feature_switches::Feature>,
    /// The features whose switch is off, with what they miss.
    pub off: Vec<(crate::feature_switches::Feature, Option<crate::feature_switches::Block>)>,
    /// Whether the settings show captions nowhere.
    pub captions_off: bool,
    /// Whether the settings send nothing to VRChat.
    pub chatbox_off: bool,
    /// The features on their way to run.
    pub starting: Vec<crate::feature_switches::Feature>,
    /// The features that were started and do not run, with why.
    pub failed: Vec<(crate::feature_switches::Feature, String)>,
    /// Whether speaker listening (`core.running_features()[2]`) is actively feeding captions.
    pub listening_live: bool,
    /// Display name of the target application while per-app speaker capture is waiting for it to start.
    pub speaker_app_waiting: Option<String>,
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
            || self.avatar_link_live
            || self.listening_live
            || self.ocr_live
            || self.tts_live
            || self.rvc_live
            || self.virtual_mic_live
            || self.local_speaker_live
    }
}

/// The inputs and outputs of the workflow, for the main window's bottom bar.
#[derive(Clone, Copy)]
pub struct BarIo<'a> {
    pub ready: bool,
    pub switches: &'a [crate::feature_switches::SwitchView],
    pub explained: Option<crate::feature_switches::Feature>,
    pub switch_refusal: Option<&'a crate::panel::PanelRefusal>,
    pub chat: Option<crate::panel::ChatView<'a>>,
    pub caption_overlay: Option<bool>,
    pub waiting_for_logs: bool,
    /// The settings page currently open in the main window, if any, so the bar avoids pointing to it.
    pub current_page: Option<PageId>,
}

/// Inputs passed to [`NodeGraphView::show`] each frame.
pub struct NodeGraphContext<'a> {
    pub theme: &'a SegalTheme,
    pub projects: &'a Projects,
    pub voice: &'a VoiceState,
    pub voice_ready: bool,
    pub audience: &'a LiveAudienceSummary,
    pub io: Option<BarIo<'a>>,
    pub width: f32,
    pub height: f32,
}

/// Actions requested by [`NodeGraphView`] for its host (`SettingsApp`) to execute.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeGraphAction {
    ReloadWorkflows,
    Collapse(bool),
    AutoWidth,
    /// The width of the open sidebar at 100%, or 0 for the one it has by itself.
    SidebarWidth(i64),
    SetupCard(bool),
    Checklist,
    OpenSetting(&'static str),
    OpenControlPanel,
    Reorder(Vec<u64>),
    DeleteWorkflow(Box<Project>),
    UndoDelete,
    StartWorkflow(u64, Box<Project>, Option<(Box<StartPrompt>, StartChoice)>),
    OpenCommonSettings(Option<PageId>),
    /// The dialogs opened by the sidebar.
    OpenSettings(Option<PageId>),
    OpenModelDialog,
    OpenResourceDialog,
    OpenHotkeyList,
    /// The leave guard allowed the navigation and its target was found.
    NodeOpened,
    SaveProject { draft_id: u64, project: Box<Project> },
    /// Brings a workflow in from a file, or writes one to a file.
    Files(FileAction),
    ApplyProject(Box<Project>),
    /// Arm inline Stop all confirmation.
    StopAll,
    /// Confirm the armed inline Stop all button.
    ConfirmStopAll,
    /// Confirm the armed inline Quit button.
    ConfirmQuit,
    RestorePrevious,
    ToggleMute,
    /// A feature icon in the bottom bar was pressed: on, off, or, while blocked, to say why.
    ToggleFeature(crate::feature_switches::Feature),
    /// Turn the caption overlay on or off from the bottom bar.
    ToggleCaptionOverlay,
    /// Turn sending to VRChat on or off from the bottom bar. Never sent before consent.
    ToggleChat,
    /// Open "Saving to files" from the bottom bar.
    OpenFiles,
    /// Trigger one explicit single-shot capture for a consented `core.screen_region` node.
    TriggerScreenRegionOnce(String),
    OpenFocusedText(u64, String),
    /// Open this workflow on the graph (e.g. from a chatbox consent reason while in Settings).
    OpenInGraph(u64),
    /// Hide the blocked or refused reason shown for a bottom bar icon.
    DismissIoReason,
    PersistViewState(Box<GraphViewState>),
    /// Ends the app. Returned once the user has decided about unsaved edits ([`NodeGraphViewState::may_leave`]).
    Quit,
    /// As [`Self::Quit`], and starts it again.
    Restart,
    /// The user went back to the edits instead of restarting.
    RestartPutOff,
}

/// Dismissible workspace toast with an optional Undo action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphToast {
    pub tone: ReadoutTone,
    pub message: String,
    pub can_undo: bool,
    /// `(plan_id, edit_seq)` this toast's Undo button belongs to so switching plans or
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
    /// The settings or the routes are no longer those of what was stopped: the way back does not
    /// hold, until the change is undone.
    pub changed: bool,
    pub pending: bool,
    pub message: String,
    pub held: BTreeSet<String>,
    pub guarded: Vec<String>,
    pub restorable: Vec<String>,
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
    /// The open workflow and its edits, or `None` for the default, which no edit changes.
    session: Option<EditSession>,
    /// Counts the workflows opened, so that a late answer never lands in another one.
    visit: u64,
    /// The step out of the open workflow that waits for what becomes of its edits.
    leaving: Option<leave::Question>,
    restart_put_off: bool,
    /// Where and when a button of that question was pressed.
    answered: Option<(Instant, Rect)>,
    /// Persisted revisit state (`lastPlanId`, per-plan camera, `wheel_zoom`).
    view_state: GraphViewState,
    view_state_loaded: bool,
    needs_initial_fit: bool,
    /// Only the startup visit without a saved camera follows initial window growth.
    startup_fit: Option<(f32, f32)>,
    view_state_dirty: bool,
    view_state_save_failed: bool,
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
    /// The stop `Projects::last_stop` told when `StopAll` was requested.
    stop_pending_after: u64,
    /// The last stop whose end was taken.
    told_stop: Option<u64>,
    /// The last successful stop shown in the UI. Never gates a start.
    confirmed_stop: Option<u64>,
    pub(crate) recovery: RecoveryDisplay,
    /// Where the words of a stop stand over the graph.
    /// What floats over the canvas: the tools of a selection, and the words of a step under way.
    floating: [Option<Rect>; 2],
    pub metrics: GraphLayoutMetrics,
    /// Add Node / Link Release modal dialog.
    pub add_dialog: AddNodeDialog,
    /// Registered plugin node chosen from [`Self::add_dialog`] while desktop placement mode is active.
    placing_plugin: Option<PluginNodeChoice>,
    /// New Workflow from Template modal dialog (5 bundled templates + Empty workflow).
    pub template_dialog: TemplateDialog,
    /// The controls Tab goes round among while one of those two dialogs is open.
    dialog_stops: TabStops,
    /// First-time confirmation modal for consent-requiring nodes.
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
            session: None,
            visit: 0,
            leaving: None,
            restart_put_off: false,
            answered: None,
            view_state: GraphViewState::default(),
            view_state_loaded: false,
            needs_initial_fit: true,
            startup_fit: Some((0., 0.)),
            view_state_dirty: false,
            view_state_save_failed: false,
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
            told_stop: None,
            confirmed_stop: None,
            recovery: RecoveryDisplay::default(),
            floating: [None; 2],
            metrics: GraphLayoutMetrics::default(),
            add_dialog: AddNodeDialog::default(),
            placing_plugin: None,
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
    /// Whether one of the dialogs that the graph draws itself is open. CPUI does not know these.
    pub(crate) fn own_dialog_open(&self) -> bool {
        self.pending_consent.is_some() || self.add_dialog.is_open() || self.template_dialog.open
    }

    /// True while any node-graph modal (custom overlay or CPUI dialog, excluding Stop All / Quit)
    /// is open. Model-download / proposal dialogs are checked directly via live CPUI dialog state
    /// in `SettingsApp::has_page_dialog_open` rather than the pre-render `models.dialog_open`
    /// snapshot.
    pub(crate) fn any_dialog_open(&self, ui: &Ui<'_>) -> bool {
        self.own_dialog_open()
            || ui.is_dialog_open(DISCARD_DIALOG)
            || self.workflow_dialog_open()
            || self.leaving.is_some()
    }


    /// Loads persisted revisit state (`lastPlanId`, zoom, pan, wheel mode) once on entry.
    pub fn restore_view_state(&mut self, state: GraphViewState, projects: &Projects) {
        if self.view_state_loaded {
            return;
        }
        self.view_state_loaded = true;
        self.settings.wiring_hint.seen = state.wiring_hint_seen;
        self.sidebar.log.bubble_view = state.log_bubble_view;
        self.view_state = state;
        let target_id = projects.saved.iter().find(|p| p.id == self.view_state.last_plan_id)
            .or_else(|| projects.saved.first().filter(|_| projects.default_deleted))
            .map_or(0, |p| p.id);
        self.begin_visit(Self::saved_session(target_id, projects));
        if let Some(vp) = self.view_state.viewport_for(target_id) {
            self.canvas.show_kept_view(vp);
            self.needs_initial_fit = false;
        } else {
            self.needs_initial_fit = true;
            self.startup_fit = Some((0., 0.));
        }
    }

    /// Called by the host after a save this graph workspace asked for (`draft_id`) succeeds.
    pub fn on_saved_project(&mut self, draft_id: u64, saved: Project) {
        if self.current_plan_id() != draft_id {
            return;
        }
        let saved_id = saved.id;
        self.settings.plan_renumbered(draft_id, saved_id);
        self.session = Some(EditSession::open(saved));
        self.retire_undo_toast();
        self.view_state.last_plan_id = saved_id;
        // The first save is also the first time the camera of a new workflow can be kept. One
        // that was never drawn is still to be fitted.
        if !self.needs_initial_fit {
            let vp = self.current_viewport();
            self.view_state.set_viewport(saved_id, vp);
        }
        self.view_state_dirty = true;
    }

    /// Called by the host when an import adds to the library. The new workflow opens, unless the
    /// open one has edits: those are not asked about for it.
    pub fn on_imported_project(&mut self, saved: &Project) {
        self.sidebar.tools.show_all();
        if self.has_unsaved_edits() || self.settings.has_draft() {
            self.show_workflow_row(saved.id);
        } else {
            self.open_workflow(saved.id);
        }
    }

    /// Takes the library's version of the open workflow, unless it has edits. A name still being
    /// typed is one, or none once it is given up.
    fn follow_library(&mut self, projects: &Projects) {
        if self.is_renaming() {
            return;
        }
        let id = self.current_plan_id();
        self.follow_saved(projects.saved.iter().find(|p| p.id == id));
    }

    fn follow_saved(&mut self, saved: Option<&Project>) {
        let Some(session) = &mut self.session else { return };
        let reload = session.follow(saved);
        if reload == Reload::No {
            return;
        }
        self.reset_graph_state();
        // Undo would bring back the version that was replaced, so it went too. Say so.
        if reload == Reload::TakenWithoutHistory {
            self.tell(GraphToast {
                tone: ReadoutTone::Info,
                message: ng::RELOADED.to_string(),
                can_undo: false,
                undo_target: None,
            });
        }
    }

    /// The open workflow's ID: `0` for the default, `u64::MAX` for one no file holds yet.
    pub fn current_plan_id(&self) -> u64 {
        self.session.as_ref().map_or(0, EditSession::id)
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

    /// The stop that is still told here, confirmed or not.
    pub(crate) fn told_stop(&self) -> Option<u64> {
        self.told_stop.filter(|_| self.sidebar.unconfirmed || self.confirmed_stop.is_some())
    }

    pub(crate) fn retire_stop_result(&mut self) {
        self.sidebar.unconfirmed = false;
        self.confirmed_stop = None;
        self.say_stopped(false);
    }

    /// The stop that was waited for has nothing to tell: a later start or stop from elsewhere took
    /// its place.
    pub(crate) fn stop_overtaken(&mut self) {
        self.stop_pending = false;
        self.pending_stop_snapshot = None;
        self.retire_stop_result();
    }

    pub(crate) fn observe_stop(&mut self, stopping: bool, result: Option<(u64, bool)>, audience: &LiveAudienceSummary) {
        let any_live = audience.any_live();
        if self.stop_pending {
            if !stopping
                && let Some((seq, ok)) = result
                && seq > self.stop_pending_after
            {
                self.stop_pending = false;
                self.told_stop = Some(seq);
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

    /// The open workflow with its edits.
    pub fn current_project(&self, projects: &Projects) -> Project {
        self.session.as_ref().map_or_else(|| projects.default.clone(), |session| session.project.clone())
    }

    /// A session on the saved workflow `id`, or `None` for the default. The default also stands
    /// in for a file that is gone: it never shows under another workflow's ID.
    fn saved_session(id: u64, projects: &Projects) -> Option<EditSession> {
        projects.saved.iter().find(|p| p.id == id).cloned().map(EditSession::open)
    }

    fn begin_visit(&mut self, session: Option<EditSession>) {
        self.settings.begin_visit();
        self.show_session(session);
    }

    /// Goes on in a copy of the open workflow, which takes its place.
    fn begin_copy(&mut self, copy: EditSession) {
        self.settings.begin_copy();
        self.show_session(Some(copy));
    }

    fn show_session(&mut self, session: Option<EditSession>) {
        self.startup_fit = None;
        self.visit = self.visit.wrapping_add(1);
        self.session = session;
        self.retire_undo_toast();
    }

    fn is_applied(project: &Project, projects: &Projects) -> bool {
        // A library refresh can replace the open workflow while the previous revision keeps running.
        projects.active.as_ref().unwrap_or(&projects.default) == project
    }

    /// Whether the open workflow holds anything its file does not.
    fn has_unsaved_edits(&self) -> bool {
        self.session.as_ref().is_some_and(EditSession::has_unsaved_edits)
    }

    fn file_missing(&self) -> bool {
        self.session.as_ref().is_some_and(EditSession::is_missing)
    }

    /// Why the open workflow cannot be saved now.
    fn save_refusal(&self, ui: &Ui<'_>, unlocked: bool) -> Option<astarot_i18n::Key> {
        let session = self.session.as_ref()?;
        if !unlocked {
            Some(ng::WAIT_OPERATION)
        } else if session.file() == Some(SavedFile::Missing) {
            Some(ng::RELOAD_MISSING)
        } else if session.file() == Some(SavedFile::Changed) {
            Some(ng::CHANGED_ELSEWHERE)
        } else if !session.project.unresolved.is_empty() {
            Some(ng::STATE_READ_ONLY)
        } else if session.project.name.trim().is_empty() {
            Some(ng::NAME_FIRST)
        } else if !ui.input().preedit.is_empty() {
            Some(ng::FINISH_INPUT)
        } else {
            None
        }
    }

    fn current_viewport(&self) -> SavedViewport {
        self.canvas.view_to_keep()
    }

    /// A failed write leaves the in-memory position ahead of the file. Let the
    /// next viewport event retry it, without starting a repaint loop on errors.
    pub(crate) fn observe_view_state_save(&mut self, result: std::io::Result<()>) {
        self.view_state_save_failed = result.is_err();
    }

    fn record_viewport_dirty(&mut self) {
        // The camera of a new workflow is kept from its first save on.
        let id = self.current_plan_id();
        if is_unsaved_plan_id(id) {
            return;
        }
        let vp = self.current_viewport();
        // A drag can visit the same camera in several layout passes. Keep any other
        // pending view changes, but only ask to save a given position once.
        if !self.view_state_save_failed && self.view_state.last_plan_id == id && self.view_state.viewport_for(id) == Some(vp) {
            return;
        }
        self.view_state.last_plan_id = id;
        self.view_state.set_viewport(id, vp);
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
        self.canvas.placing_label = None;
        self.placing_plugin = None;
        self.canvas.keyboard_wire = None;
        self.canvas.inline_rename = None;
        self.canvas.multi_selected.clear();
        self.add_dialog.close();
        self.pending_consent = None;
        self.toast = None;
    }

    fn set_undo_toast(&mut self, tone: ReadoutTone, message: String) {
        let target = self.session.as_ref().map(|session| (session.id(), session.edit_seq()));
        self.tell(GraphToast { tone, message, can_undo: target.is_some(), undo_target: target });
    }

    /// Sets the armed inline confirmation state shown on the bottom bar's right-end button.
    pub(crate) fn set_armed_confirm(&mut self, armed: Option<crate::settings::stop_question::ArmedConfirm>, refocus_stop: bool) {
        if armed.as_ref().is_none_or(|a| a.kind != crate::settings::stop_question::ArmedKind::StopAll) {
            self.sidebar.confirming_row = None;
        }
        self.sidebar.armed_confirm = armed;
        self.sidebar.refocus_stop |= refocus_stop;
    }

    /// Takes the Undo button off a notice whose step is no longer in the history.
    fn retire_undo_toast(&mut self) {
        if let Some(toast) = &mut self.toast {
            toast.can_undo = false;
            toast.undo_target = None;
        }
    }

    /// Opens a saved workflow or the default (`0`) in place of the open one, whose edits go.
    fn open_plan(&mut self, plan_id: u64, projects: &Projects) {
        if self.current_plan_id() == plan_id {
            return;
        }
        self.begin_visit(Self::saved_session(plan_id, projects));
        self.reset_transient_workspace_state();
        let opened = self.current_plan_id();
        if let Some(vp) = self.view_state.viewport_for(opened) {
            self.canvas.show_kept_view(vp);
            self.needs_initial_fit = false;
        } else {
            // Defer recording the new plan's viewport until its initial Fit View finishes.
            self.needs_initial_fit = true;
        }
        self.view_state.last_plan_id = opened;
        self.view_state_dirty = true;
    }

    /// Puts the open workflow back to what its file holds. A new one, or one whose file is gone,
    /// gives way to the default or, if deleted, the first saved workflow.
    fn discard_edits(&mut self, projects: &Projects) {
        let Some(saved) = Self::saved_session(self.current_plan_id(), projects) else {
            let fallback = projects.saved.first().filter(|_| projects.default_deleted);
            self.open_plan(fallback.map_or(0, |p| p.id), projects);
            return;
        };
        let lost = self.selected_node.as_ref().is_some_and(|id| !saved.project.graph.nodes.iter().any(|n| &n.id == id));
        self.session = Some(saved);
        self.settings.forget_changes();
        self.retire_undo_toast();
        if lost {
            self.selected_node = None;
            if matches!(self.drawer, DetailDrawer::Node(_)) {
                self.drawer = DetailDrawer::Closed;
            }
        }
    }

    /// Opens a copy of `source` as a new workflow, under the same camera.
    fn open_copy(&mut self, source: &Project, projects: &Projects) {
        self.begin_visit(Some(EditSession::new(Self::copy_of(source, projects))));
    }

    fn copy_of(source: &Project, projects: &Projects) -> Project {
        let base_name = if source.name.is_empty() {
            ng::sidebar::DEFAULT_NAME.to_string()
        } else {
            source.name.clone()
        };
        source.duplicate(workflow_name::of_copy(&base_name, &projects.saved))
    }

    /// The default cannot be edited: its first edit goes to a copy.
    fn ensure_editable(&mut self, projects: &Projects) {
        if self.session.is_none() {
            self.show_session(Some(EditSession::copy_for_an_edit(Self::copy_of(&projects.default, projects))));
            self.settings.plan_copied(0, self.current_plan_id());
        }
    }

    /// Gives the nodes what their settings were changed to. A change made in the default goes to
    /// a copy of it like any other edit.
    fn apply_node_edits(&mut self, projects: &Projects) {
        if projects.busy {
            return;
        }
        while let Some(edit) = self.settings.next_edit() {
            if edit.plan != self.current_plan_id() {
                continue;
            }
            let mut candidate = self.current_project(projects);
            let node = candidate.graph.nodes.iter_mut().find(|node| node.id == edit.node);
            let changed = node.is_some_and(|node| match &edit.value {
                Some(value) => node.set_own(value),
                None => node.clear_own(),
            });
            if changed {
                self.commit_candidate_edit(candidate, projects);
            }
        }
    }

    fn undo_current(&mut self) -> bool {
        let undone = self.session.as_mut().is_some_and(EditSession::undo);
        if undone && self.toast.as_ref().is_some_and(|toast| toast.can_undo) {
            self.toast = None;
        }
        undone
    }

    fn redo_current(&mut self) -> bool {
        self.session.as_mut().is_some_and(EditSession::redo)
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
        self.show_workspace(ui, cx, false)
    }

    pub(crate) fn show_workspace(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, defer_leave: bool) -> Vec<NodeGraphAction> {
        let mut actions = Vec::new();
        let theme = cx.theme;
        self.leave_settings();
        self.follow_library(cx.projects);
        self.finish_typing_before_leaving(cx.projects);
        let any_live = cx.audience.any_live();
        self.observe_stop(cx.projects.stopping, cx.projects.last_stop, cx.audience);

        // Switching widths follow app width directly (< 960 narrow, < 680 compact).
        let vertical_mode = cx.width <= VERTICAL_BREAKPOINT;
        self.measure_sidebar(ui, cx.projects);
        let compact = self.sidebar_folds(theme, &ui.theme(), cx.width, cx.height);
        let right_drawer = cx.width >= RIGHT_DRAWER_BREAKPOINT;
        let drawer_open = !matches!(self.drawer, DetailDrawer::Closed);

        // Escape priority order (Dialog -> Placement/InlineRename/KeyboardWire -> Panel/Selection)
        // plus Ctrl+Z / Ctrl+Shift+Z Undo/Redo when not editing text.
        let discard_open = ui.is_dialog_open(crate::settings::SIDEBAR_DIALOG) || ui.is_dialog_open(DISCARD_DIALOG) || self.workflow_dialog_open() || self.leaving.is_some()
            || self.models.dialog_open;
        let modal_open = self.own_dialog_open();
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
        self.settings.show_plan(self.current_plan_id());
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
            } else if !self.canvas.input_blocked && self.canvas.inline_rename.is_none() && self.session.is_some()
            {
                // Tab or a click can move focus to a query in this same input batch.
                defer_history = matches!(self.drawer, DetailDrawer::Search) || self.sidebar.tools.searches() || typed_before;
                if !defer_history {
                    self.graph_history_keys(ui);
                }
            }
        }

        let project_snapshot = self.current_project(cx.projects);
        let config_summary = &cx.projects.default.config_summary;
        let is_editable_copy = self.session.is_some() && project_snapshot.unresolved.is_empty();
        // What is typed into a node's setting is a change to save as well.
        let dirty = self.has_unsaved_edits() || (self.session.is_some() && self.settings.has_draft());
        let active_plan_id = cx.projects.active.as_ref().map_or(0, |p| p.id);
        let displayed_is_active = !is_unsaved_plan_id(self.current_plan_id())
            && !dirty && Self::is_applied(&project_snapshot, cx.projects);
        let running = cx.projects.active.as_ref().unwrap_or(&cx.projects.default);
        let mut live_nodes = BTreeSet::new();
        if any_live && !self.stop_pending && !cx.projects.stopping && running.id == self.current_plan_id() {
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
                if card.kind == "core.speaker"
                    && let Some(app) = &cx.audience.speaker_app_waiting
                {
                    let waiting = astarot_i18n::tr!(ng::settings::SPEAKER_APP_WAITING, app = app.as_str()).to_string();
                    card.waiting = Some(waiting.clone());
                    card.status_line = catalog::format_card_status_line(&card.kind, card.card_state, &waiting);
                }
            } else if displayed_is_active {
                card.show_start(cx.audience);
            }
        }
        // A workflow that is off has nothing to explain. While a switch is on its way, the next
        // answer tells more.
        let on = (any_live && !cx.audience.only_chat_or_phrase())
            || self.sidebar.running.as_ref().is_some_and(|project| project.id == active_plan_id);
        if displayed_is_active && on && !self.stop_pending && !cx.projects.stopping && !cx.projects.busy {
            idle::explain(&project_snapshot, &mut catalog, cx.audience, cx.voice.muted());
        }
        let unlocked = !cx.projects.busy;
        let can_edit_graph =
            project_snapshot.unresolved.is_empty() && unlocked && !modal_open && !discard_open;

        self.canvas.taller = self.settings.heights(&catalog, theme);
        if self.canvas.is_gliding() {
            let now = ui.input().time.unwrap_or_else(Instant::now);
            let skip_glide = theme.motion.reduced || !ui.theme().motion_enabled(cpui::MotionEffect::Scroll);
            if self.canvas.advance_glide(now, skip_glide) {
                ui.request_repaint();
            } else {
                self.record_viewport_dirty();
            }
        }

        let input = ui.input();
        if input.down || input.secondary || input.scroll != 0. || input.scroll_x != 0. || !input.keys.is_empty() || self.canvas.is_gliding() {
            self.startup_fit = None;
        }
        // Use the measured canvas on the frame after resize. Fitting to the
        // window here would include the sidebar and the workflow toolbar.
        let view = self.canvas.viewport;
        if let Some((w, h)) = self.startup_fit
            && view.w > 1. && view.h > 1. && (view.w > w || view.h > h)
        {
            self.needs_initial_fit = true;
            self.startup_fit = Some((view.w, view.h));
        }
        // Initial Fit View once viewport dimensions are known.
        if self.needs_initial_fit && self.canvas.viewport.w > 1.0 && self.canvas.viewport.h > 1.0 {
            self.canvas.camera = self.canvas.fitting(&project_snapshot.graph.nodes, self.fit_area(right_drawer));
            self.needs_initial_fit = false;
            self.record_viewport_dirty();
        }

        let mut add_dialog_action = None;
        let mut template_dialog_action = None;
        let mut consent_action = None;

        let blocked = modal_open || discard_open;
        let full = cx;
        let workspace = NodeGraphContext { height: (cx.height - sidebar::bar_height(theme)).max(1.), ..*cx };
        let cx = &workspace;
        segal_cpui::view!(ui, theme, {
            <col class="size-full bg-rail">
                {
                ui.stack().fill().max_h(cx.height).children(|ui| {
                    segal_cpui::view!(ui, theme, {
                        <row class="size-full items-start gap-sm">
                            {
                                self.render_sidebar(ui, cx, compact, blocked, &mut actions);
                                if self.sidebar_page(ui, cx, compact, blocked, &mut actions) {
                                    return;
                                }
                                // The graph runs to the edges of its pane. Only what stands in rows keeps clear of them.
                                // The line around the graph takes its room from the space that is left there.
                                let inset = if cx.height < 380. { theme.spacing.xsmall }
                                    else if vertical_mode { theme.spacing.small }
                                    else { pane_inset(theme) };
                                let inset = inset - GRAPH_LINE;
                                ui.column()
                                .fill()
                                .bg(graph_ground(theme)).rounded(theme.radii.group)
                                .border(GRAPH_LINE, graph_border(theme)).p(GRAPH_LINE)
                                .children(|ui| {
                                    // In a shallow window, let the open drawer own the workspace.
                                    // Escape or Close restores the same toolbar and edits.
                                    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
                                    let shallow = cx.height < 282. * scale;
                                    let focus_drawer = drawer_open && project_snapshot.unresolved.is_empty()
                                        && (shallow || (!right_drawer && cx.height < 432. * scale));
                                    let preset_editing = workflow_preset::Editing { can_edit: can_edit_graph, makes_copy: self.current_plan_id() == 0 };
                                    let (mut preset_field, mut workflow_menu) = (None, None);
                                    // With the graph in rows, or in a shallow window, the tools of a selection and the words
                                    // of a step under way stand in rows too.
                                    let floats = !vertical_mode && !shallow;
                                    // A long name in the rows makes the pane wider than a narrow window. The tools go to
                                    // another line there.
                                    let beside = self.width_beside_sidebar(theme, &ui.theme(), full.width, full.height) - 2. * GRAPH_LINE;
                                    if !focus_drawer {
                                        ui.column().w_fill().max_w(beside).px(inset).pt(inset).pb(theme.spacing.xsmall).gap(theme.spacing.xsmall).children(|ui| {
                                        let mut controls = |ui: &mut Ui<'_>| {
                                            ui.flow().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
                                                let fit = Self::tools_fit(ui, theme, beside - 2. * inset, workflow_preset::NUMBER_WIDTH * scale);
                                                workflow_menu = self.workflow_island(ui, cx, fit.name, blocked, &mut actions);
                                                self.render_canvas_toolbar(ui, theme, &project_snapshot, unlocked, blocked, fit.add_labelled);
                                                preset_field = Some(workflow_preset::show_field(ui, theme, &project_snapshot, preset_editing));
                                            });
                                            if shallow && self.shows_stopped(cx) {
                                                self.stopped_line(ui, cx, blocked, &mut actions);
                                            }
                                        };
                                        if shallow {
                                            // One line leaves space for the canvas. Tab and the wheel bring the next into view.
                                            ui.scroll().w_fill().h(48. * scale).gap(theme.spacing.small).children(controls);
                                        } else {
                                            controls(ui);
                                        }
                                        if !floats {
                                            self.selection_tools(ui, theme, cx.projects, blocked);
                                        }
                                        });
                                    }
                                    // It keeps its place under the tools, and the cards keep theirs in the window.
                                    let stopped = !shallow && !focus_drawer && self.shows_stopped(cx);
                                    self.canvas.begin_lower(if stopped { STOPPED_LINE * scale } else { 0. });
                                    if stopped {
                                        self.stopped_line(ui, cx, blocked, &mut actions);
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
                                    let [selection, guide] = std::mem::take(&mut self.floating);
                                    self.canvas.notice_rects = [self.sidebar.notice_rect, self.sidebar.io_more_rect, self.sidebar.said.rect, selection, guide, self.answered_place(ui)];
                                    let show_tools = !vertical_mode && project_snapshot.unresolved.is_empty();
                                    self.canvas.tools_rect = show_tools
                                        .then(|| self.view_tools(theme, right_drawer, panel_rect))
                                        .flatten()
                                        .map(|strip| strip.rect());

                                    if !project_snapshot.unresolved.is_empty() {
                                        let kinds = project_snapshot.unresolved.join(", ");
                                        ui.column().fill().center().px(inset).pb(inset).children(|ui| ui.column()
                                            .w_fill().max_w(480.)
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
                                                    &ng::MISSING_KINDS.to_string(),
                                                );
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="font-mono w-full text-secondary">{&kinds}</text>
                                                });
                                                if ui.button(tr!(ng::CHECK_PLUGINS)).small().outline().disabled(blocked).response().clicked() && !blocked {
                                                    actions.push(NodeGraphAction::OpenCommonSettings(Some(PageId::Plugins)));
                                                }
                                                let back_btn = ui
                                                    .button(tr!(ng::SWITCH_DEFAULT))
                                                    .small()
                                                    .primary()
                                                    .disabled(blocked)
                                                    .response();
                                                if back_btn.clicked() && !blocked {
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
                                            segal_cpui::view!(ui, theme, {
                                                <col class="size-full">
                                                    {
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
                                                                can_edit: is_editable_copy && unlocked && !blocked,
                                                                unlocked: unlocked && !blocked,
                                                            },
                                                        ));
                                                    }
                                                </col>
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
                                                self.show_view_tools(ui, theme, strip, &project_snapshot, modal_open || discard_open, can_edit_graph)
                                        {
                                            canvas_events.push(command);
                                        }

                                        // They lie over the graph, which stays where it is while they come and go.
                                        if floats && !focus_drawer {
                                            let free = self.free_canvas(right_drawer, active_overlay);
                                            if self.canvas.multi_selected.len() >= 2 {
                                                let (_, tools) = ui.overlay(Place::At(free.x + inset, free.y + theme.spacing.xsmall))
                                                    .w((free.w - 2. * inset).max(120.))
                                                    .children_with_response(|ui| self.selection_tools(ui, theme, cx.projects, blocked));
                                                self.floating[0] = Some(tools.rect());
                                            }
                                            if let Some(guide) = self.guide(&project_snapshot, &catalog) {
                                                // In the middle, and clear of the view commands in the corner. Where
                                                // those leave too little there, in the middle of what is beside them.
                                                let beside = strip.map_or(inset, |strip| strip.rect().x + strip.rect().w - free.x + theme.spacing.small);
                                                let middle = free.w - 2. * beside;
                                                let widths = guide.widths(ui, theme);
                                                let room = if middle >= widths.stacked { middle } else { (free.w - beside - inset).max(120.) };
                                                let foot = Rect::new(free.x + beside, free.y + free.h - OVERLAY_BOTTOM_MARGIN + 4., room, 0.);
                                                let (ended, place) = ui.overlay(Place::Anchored { anchor: foot, side: Side::Top, align: Align::Center })
                                                    .children_with_response(|ui| guide.show(ui, theme, room, widths));
                                                self.floating[1] = Some(place.rect());
                                                if ended {
                                                    self.end_step();
                                                }
                                            }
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
                                                                    catalog: &catalog,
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
                                        self.canvas.show_hint(ui, theme);
                                        if project_snapshot.graph.nodes.is_empty() && !self.canvas.input_blocked && self.toast.is_none() && floats && !focus_drawer {
                                            let free = self.free_canvas(right_drawer, active_overlay);
                                            const EMPTY_CARD_RADIUS: f32 = 14.;
                                            let width = (free.w - inset * 2.).min(360.);
                                            if width >= 235. && free.h >= 210. {
                                                ui.overlay(Place::At(free.x + (free.w - width) / 2., free.y + (free.h - 200.) / 2.))
                                                    .w(width).bg(theme.palette.rail).rounded(EMPTY_CARD_RADIUS).border(1., theme.palette.border)
                                                    .children(|ui| {
                                                        segal_cpui::view!(ui, theme, {
                                                            <col class="w-full items-center p-lg gap-sm">
                                                                {
                                                                    ui.icon(IconName::Plus).size(24).text_color(theme.palette.primary);
                                                                    segal_cpui::view!(ui, theme, {
                                                                        <heading class="text-subheading">{tr!(ng::EMPTY_TITLE)}</heading>
                                                                    });
                                                                    if ui.button(tr!(ng::EMPTY_ADD)).icon(IconName::Plus).primary().small().disabled(!can_edit_graph).response().clicked() && can_edit_graph {
                                                                        self.add_dialog.open(AddDialogMode::Palette);
                                                                    }
                                                                    if ui.button(tr!(ng::EMPTY_TEMPLATE)).outline().small().disabled(blocked).response().clicked() && !blocked {
                                                                        self.template_dialog.open_dialog();
                                                                    }
                                                                    segal_cpui::view!(ui, theme, {
                                                                        <text class="text-secondary text-description">{tr!(ng::EMPTY_DOUBLE)}</text>
                                                                    });
                                                                }
                                                            </col>
                                                        });
                                                    });
                                            }
                                        }
                                    }

                                    if let Some(more) = workflow_menu {
                                        self.workflow_menu(ui, cx, &more, modal_open || discard_open, &mut actions);
                                    }
                                    if let Some(field) = preset_field.filter(|_| preset_editing.can_edit) {
                                        let (open, chosen) = workflow_preset::show_menu(ui, &project_snapshot, &cx.projects.default, preset_editing, &field);
                                        self.preset_menu_open |= open;
                                        if let Some(choice) = chosen {
                                            self.choose_in_preset_menu(&choice, cx.projects);
                                        }
                                    }

                                    if defer_history && !self.search.editing_query() && !self.sidebar.tools.typing() && !self.settings.typing() {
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

                                    if !floats && !focus_drawer && let Some(guide) = self.guide(&project_snapshot, &catalog) {
                                        let room = (self.canvas.viewport.w - 2. * inset).max(120.);
                                        let widths = guide.widths(ui, theme);
                                        let ended = ui.row().w_fill().px(inset).py(theme.spacing.xsmall).justify_center().children(|ui| guide.show(ui, theme, room, widths));
                                        if ended {
                                            self.end_step();
                                        }
                                    }

                                    if return_to_default {
                                        self.ask_to_leave(Leaving::Open(0));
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
                            }
                        </row>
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
                                    self.add_dialog.services_run = project_snapshot.config_summary.services_run;
                                    self.add_dialog.irodori_cpu_runs = project_snapshot.config_summary.irodori_cpu_runs;
                                    self.add_dialog.plugins = self.plugins.cached_entries();
                                    add_dialog_action = self.add_dialog.show(ui, theme, &mut self.dialog_stops, (cx.width, cx.height));
                                }
                                if self.template_dialog.open {
                                    template_dialog_action = self.template_dialog.show(ui, theme, &mut self.dialog_stops, |name| {
                                        workflow_name::is_taken(name, &cx.projects.saved, self.session.as_ref(), None)
                                    });
                                }
                                if let Some(pending) = self.pending_consent.as_mut() {
                                    consent_action = show_consent_dialog(ui, theme, &mut self.dialog_stops, pending);
                                }
                            });
                    }
                });

                // Keep the canvas still while the dialog owns the only live Stop and Mute controls.
                let stop = if ui.is_dialog_open(crate::settings::SIDEBAR_DIALOG) {
                    ui.row().w_fill().h(sidebar::bar_height(theme)).children(|_| {});
                    None
                } else {
                    self.status_bar(ui, full, true, modal_open || discard_open, &mut actions)
                };
                // A dialog of the graph keeps Tab among its own controls and Stop, which works over it.
                if modal_open && !discard_open {
                    if let Some(stop) = &stop {
                        self.dialog_stops.add(stop);
                    }
                    self.dialog_stops.end_apart(ui);
                } else {
                    self.dialog_stops = TabStops::new().closed();
                }
                }
            </col>
        });
        self.workflow_dialog(ui, cx, &mut actions);
        if let Some(action) = add_dialog_action {
            self.apply_add_dialog_action(
                action,
                cx.projects,
                vertical_mode,
                unlocked && project_snapshot.unresolved.is_empty(),
            );
        }
        if let Some(action) = template_dialog_action {
            self.apply_template_dialog_action(action);
        }
        if let Some(action) = consent_action {
            self.apply_consent_action(action, cx.projects);
        }

        // Confirmation dialog before discarding unsaved edits (DESIGN.md: safe initial focus).
        if ui.is_dialog_open(DISCARD_DIALOG) {
            if unlocked && dirty && !self.file_missing() {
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
                    self.discard_edits(cx.projects);
                }
            } else {
                ui.close_dialog(DISCARD_DIALOG);
            }
        }

        // Settings draws the leave prompt after its own dialog.
        if !defer_leave {
            self.settle_leaving(ui, cx, unlocked, &mut actions);
        }

        if self.settings.wiring_hint.seen && !self.view_state.wiring_hint_seen {
            self.view_state.wiring_hint_seen = true;
            self.view_state_dirty = true;
        }
        if self.sidebar.log.bubble_view != self.view_state.log_bubble_view {
            self.view_state.log_bubble_view = self.sidebar.log.bubble_view;
            self.view_state_dirty = true;
        }
        if std::mem::take(&mut self.view_state_dirty) {
            actions.push(NodeGraphAction::PersistViewState(Box::new(self.view_state.clone())));
        }
        actions
    }

    fn choose_in_preset_menu(&mut self, choice: &workflow_preset::Choice, projects: &Projects) {
        let mut candidate = self.current_project(projects);
        match choice {
            workflow_preset::Choice::Preset(tab) => (*tab).clone_into(&mut candidate.tab),
            workflow_preset::Choice::CurrentLanguages => candidate.take_languages_of(&projects.default),
        }
        candidate.sync_graph();
        self.commit_candidate_edit(candidate, projects);
    }

    /// Whether the graph says that everything is stopped, with the way back.
    fn shows_stopped(&self, cx: &NodeGraphContext<'_>) -> bool {
        let live = cx.audience.any_live();
        // With something running again and no way back, there is nothing left to say.
        let offered = self.recovery.available && !(live && self.recovery.changed);
        !self.stopping(cx) && (offered || (self.recovery.pending && !live))
    }

    /// Says in one line that a stop holds, and leads back to what ran before it. Where that way is
    /// gone, the line says why and leads to the switches.
    fn stopped_line(&self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        let t = cx.theme;
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let live = cx.audience.any_live();
        let changed = self.recovery.available && self.recovery.changed;
        let title = if self.recovery.pending { ng::RESTORE_PENDING } else if live { ng::RESTORE_OFFER } else { ng::ALL_STOPPED }.to_string();
        // Why the way back failed comes before what the stop did.
        let failed = !self.recovery.message.is_empty();
        let all = if failed { self.recovery.message.clone() } else if changed { ng::RESTORE_CHANGED.to_string() } else if live || self.recovery.pending { String::new() } else { ng::ALL_STOPPED_DETAIL.to_string() };
        let size = t.typography.description.max(12.);
        ui.row().w_fill().h(STOPPED_LINE * scale).px(t.spacing.medium).gap(10.).items_center().bg(t.palette.surface)
            .children(|ui| {
                ui.icon(IconName::Stop).size(14).text_color(t.palette.state_warning);
                ui.text(&title).text_size(size).font_weight(FontWeight::SEMIBOLD).aria_role(cpui::accesskit::Role::Status)
                    .aria_label(&title).aria_description(&all).truncate().layout_priority(2.0);
                if !changed && !self.recovery.pending {
                    let recovery = &self.recovery;
                    let wide = ui.available_width() > 900. * scale;
                    for (targets, title, tone) in [
                        (&recovery.restorable, ng::RESTORABLE, ReadoutTone::Info),
                        (&recovery.guarded, ng::HELD_COUNT, ReadoutTone::Warning),
                    ] {
                        if targets.is_empty() { continue; }
                        let names = targets.join(" · ");
                        let label = title.message().arg("count", targets.len()).to_string();
                        let shown = if wide && targets.len() <= 2 { format!("{label} · {names}") } else { label };
                        let (_, badge) = ui.row().items_center().gap(4.).children_with_response(|ui| {
                            if title == ng::HELD_COUNT {
                                ui.icon(IconName::Lock).size(14).text_color(t.palette.state_warning);
                            }
                            segal_cpui::components::state_chip(ui, t, &shown, tone);
                        });
                        segal_cpui::tooltip(ui, t, &badge, &names);
                    }
                }
                // The room for the words is known from the frame before.
                ui.stack().w_fill().min_w(0.).children(|ui| {
                    if all.is_empty() {
                        return;
                    }
                    let shown = cause(&all);
                    let room = ui.canvas(Sizing::FILL, 1.).paint(|_| {}).rect().w;
                    let cut = shown.len() < all.len() || room > 0. && ui.font_system().measure(Font::ui(size), shown) > room;
                    let text = ui.text(shown).text_size(size).truncate()
                        .text_color(if failed { t.palette.state_warning } else { t.palette.secondary_text });
                    let text_resp = if failed || changed {
                        text.aria_role(cpui::accesskit::Role::Status).aria_label(&all).response()
                    } else {
                        text.response()
                    };
                    if cut && !blocked {
                        segal_cpui::tooltip(ui, t, &text_resp, &all);
                    }
                });
                if changed {
                    if text_link_if(ui, t, &tr!(astarot_i18n::keys::cpui::first_run::OPEN_CONTROL_PANEL).to_string(), Some(&all), !blocked).clicked() && !blocked {
                        actions.push(NodeGraphAction::OpenControlPanel);
                    }
                } else if self.recovery.available
                    && text_link_if(ui, t, &tr!(ng::RESTORE_PREVIOUS).to_string(), None, !cx.projects.busy && !blocked).clicked()
                    && !blocked
                {
                    actions.push(NodeGraphAction::RestorePrevious);
                }
            });
    }

    /// The tools beside the open workflow: adding a node stands alone, and what goes with the edits
    /// made so far shares one island. `labelled` is whether the first has room for its words.
    fn render_canvas_toolbar(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, project: &Project, unlocked: bool, blocked: bool, labelled: bool) {
        let can_undo = self.session.as_ref().is_some_and(EditSession::can_undo);
        let can_redo = self.session.as_ref().is_some_and(EditSession::can_redo);
        let can_add = unlocked && project.unresolved.is_empty();
        segal_cpui::view!(ui, theme, {
            <row class="items-center gap-sm">
                {
                    let locked = ng::EDIT_LOCKED.to_string();
                    let add = ui.row().disabled(blocked).children(|ui| {
                        island_command(ui, theme, IconName::Plus, &ng::stage2::ADD_NODE.to_string(), labelled, (!blocked && !can_add).then_some(locked.as_str()))
                    });
                    if project.id == 0 && can_add && !blocked {
                        segal_cpui::tooltip(ui, theme, &add, ng::workflow_preset::MAKES_COPY.to_string()).side(Side::Bottom);
                    }
                    if add.clicked() && can_add && !blocked {
                        self.add_dialog.open(AddDialogMode::Palette);
                    }
                    tool_island(ui, theme, |ui, tools| {
                        tools.lock(blocked);
                        if tools.command(ui, IconName::Undo, &ng::UNDO.to_string(), (!can_undo).then_some(&ng::NO_UNDO.to_string())).clicked() && can_undo && !blocked {
                            self.undo_current();
                        }
                        if tools.command(ui, IconName::Redo, &ng::REDO.to_string(), (!can_redo).then_some(&ng::NO_REDO.to_string())).clicked() && can_redo && !blocked {
                            self.redo_current();
                        }
                        let mut search_open = matches!(self.drawer, DetailDrawer::Search);
                        let search_btn = tools.toggle(ui, theme, IconName::Search, &ng::SEARCH_LIST.to_string(), &mut search_open);
                        if !blocked && std::mem::take(&mut self.return_to_search) {
                            ui.focus(&search_btn);
                        }
                        if search_btn.changed() && !blocked {
                            if search_open {
                                self.open_search();
                            } else {
                                self.close_search();
                            }
                        }
                    });
                }
            </row>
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

    /// What a step under way says at the foot of the canvas: placing a node, or connecting one with
    /// the keyboard.
    fn guide(&self, project: &Project, catalog: &[NodeMeta]) -> Option<Guide> {
        if let Some(kind) = &self.canvas.placing_kind {
            let label = self
                .canvas
                .placing_label
                .clone()
                .unwrap_or_else(|| display_kind_name(kind));
            return Some(Guide {
                words: tr!(ng::stage2::PLACEMENT_BANNER, kind = label).to_string(),
                more: Some(ng::stage2::PLACEMENT_CLICK.to_string()),
                keys: vec![(&["Shift"], ng::stage2::FREE_MOVE)],
            });
        }
        let wire = self.canvas.keyboard_wire.as_ref()?;
        let end = |id: &str, direction: PortDirection, port: Option<(&str, PortKind)>| {
            let title = catalog.iter().find(|meta| meta.id == id).map_or(id, |meta| meta.title.as_str());
            let node = project.graph.nodes.iter().find(|node| node.id == id);
            match (node, port) {
                (Some(node), Some((port, kind))) => format!("{title}: {}", catalog::port_display_label(&node.kind, direction, port, kind)),
                _ => title.to_owned(),
            }
        };
        let target = wire.current();
        // The output is named where the node has more than one.
        let several = project.graph.nodes.iter().find(|node| node.id == wire.from_node).is_some_and(|node| ports_for_node(node).1.len() > 1);
        let from = end(&wire.from_node, PortDirection::Out, target.filter(|_| several).map(|to| (to.from_port.as_str(), to.port_kind)));
        let to = target.map_or_else(String::new, |to| end(&to.to_node, PortDirection::In, Some((to.to_port.as_str(), to.port_kind))));
        let (current, total) = (wire.candidate_index + 1, wire.candidates.len());
        let mode_note = target.and_then(|to| {
            match canvas::classify_wire_preview(
                &project.graph,
                &wire.from_node,
                &to.from_port,
                &to.to_node,
                &to.to_port,
            ) {
                canvas::WirePreviewMode::Add => Some(ng::multi_input::WIRE_GUIDE_ADD.to_string()),
                canvas::WirePreviewMode::Replace => Some(ng::multi_input::WIRE_GUIDE_REPLACE.to_string()),
                canvas::WirePreviewMode::AlreadyConnected => Some(ng::multi_input::WIRE_ALREADY_CONNECTED.to_string()),
                canvas::WirePreviewMode::Connect => None,
            }
        });
        let place = (total > 1).then(|| tr!(ng::stage2::KEYBOARD_WIRE_PLACE, current = current, total = total).to_string());
        let more = match (place, mode_note) {
            (Some(p), Some(m)) => Some(format!("{p} · {m}")),
            (Some(p), None) => Some(p),
            (None, Some(m)) => Some(m),
            (None, None) => None,
        };
        Some(Guide {
            words: tr!(ng::stage2::KEYBOARD_WIRE_BANNER, from = from, to = to).to_string(),
            more,
            keys: [
                (total > 1).then_some((&["←", "→"][..], ng::stage2::KEYBOARD_WIRE_SWITCH)),
                Some((&["Enter"][..], ng::stage2::KEYBOARD_WIRE_CONNECT)),
            ].into_iter().flatten().collect(),
        })
    }

    /// Ends the step the guide is about, as Escape does.
    fn end_step(&mut self) {
        if self.canvas.placing_kind.take().is_none() {
            self.canvas.keyboard_wire = None;
        } else {
            self.canvas.placing_label = None;
            self.placing_plugin = None;
        }
    }

    /// The commands for several selected nodes at once.
    fn selection_tools(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, projects: &Projects, blocked: bool) {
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
                .disabled(blocked)
                .children(|ui| {
                    ui.text(tr!(ng::stage2::SELECTION_COUNT, count = count))
                        .text_size(theme.typography.description)
                        .font_weight(FontWeight::SEMIBOLD);
                    if ui.button(tr!(ng::stage2::SELECTION_ALIGN_LEFT)).small().outline().clicked() && !blocked {
                        align_left = true;
                    }
                    if ui.button(tr!(ng::stage2::SELECTION_ALIGN_TOP)).small().outline().clicked() && !blocked {
                        align_top = true;
                    }
                    if ui.button(tr!(ng::stage2::SELECTION_DUPLICATE)).small().outline().clicked() && !blocked {
                        dup_multi = true;
                    }
                    if ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
                        ui.button(tr!(ng::stage2::SELECTION_DELETE)).small().outline().clicked()
                    }) && !blocked
                    {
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
                    self.ensure_editable(projects);
                    if let Some(draft) = self.session.as_mut() {
                        draft.push_undo(draft.project.clone());
                        if let Some(node) = draft.project.graph.nodes.iter_mut().find(|n| n.id == id) { node.set_card_width(width); }
                    }
                }
                CanvasEvent::BeginNodeMove { id } => {
                    if !can_edit_graph {
                        continue;
                    }
                    // Dragging selects the node without opening a closed panel; if already open, switches content.
                    self.selected_node = Some(id.clone());
                    if matches!(self.drawer, DetailDrawer::Node(_)) {
                        self.drawer = DetailDrawer::Node(id.clone());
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
                    self.ensure_editable(projects);
                    if let Some(draft) = self.session.as_mut() {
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
                    if kind == "core.plugin"
                        && let Some(choice) = self.placing_plugin.take()
                    {
                        self.place_new_plugin_node(&choice, xy, projects);
                    } else {
                        self.placing_plugin = None;
                        self.place_new_node(&kind, xy, projects);
                    }
                }
                CanvasEvent::CancelPlacement => {
                    self.canvas.placing_kind = None;
                    self.canvas.placing_label = None;
                    self.placing_plugin = None;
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
                CanvasEvent::ResetZoom => {
                    let area = self.fit_area(right_drawer);
                    let camera = self.canvas.at_actual_size(&project.graph.nodes, area);
                    self.canvas.stop_glide();
                    self.canvas.camera = camera;
                    self.record_viewport_dirty();
                }
                CanvasEvent::Arrange => {
                    if can_edit_graph {
                        self.arrange(projects, right_drawer);
                    }
                }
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
                            self.canvas.placing_label = None;
                            self.placing_plugin = None;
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
            AddDialogAction::ChoosePlugin { choice, mode } => {
                self.add_dialog.close();
                if !can_edit {
                    return;
                }
                match mode {
                    AddDialogMode::Palette => {
                        if vertical_mode {
                            let xy = self.default_vertical_placement_xy(projects);
                            self.place_new_plugin_node(&choice, xy, projects);
                        } else {
                            let label = plugin_node_display_name(
                                &choice.entry.manifest,
                                choice.declared_node.as_deref(),
                            );
                            self.canvas.placing_kind = Some("core.plugin".to_owned());
                            self.canvas.placing_label = Some(label);
                            self.placing_plugin = Some(choice);
                        }
                    }
                    AddDialogMode::DirectPlace(xy) => {
                        self.place_new_plugin_node(&choice, xy, projects);
                    }
                    AddDialogMode::LinkRelease(filter) => {
                        self.place_and_connect_plugin_link_release(&choice, &filter, projects);
                    }
                }
            }
        }
    }

    fn apply_template_dialog_action(&mut self, action: TemplateDialogAction) {
        self.template_dialog.close();
        if let TemplateDialogAction::Create { name, template } = action {
            self.ask_to_leave(Leaving::Create { name, template });
        }
    }

    /// Opens a new workflow, saved nowhere yet, in place of the open one, from one of the 5 bundled templates (or empty canvas).
    /// Template nodes start on. Creating the draft grants no consent.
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
        self.begin_visit(Some(EditSession::new(copy)));
        self.reset_transient_workspace_state();
        self.needs_initial_fit = true;
    }

    fn apply_consent_action(&mut self, action: ConsentAction, projects: &Projects) {
        let Some(pending) = self.pending_consent.take() else { return };
        if let ConsentAction::Approved { node_id } = action
            && node_id == pending.node_id
        {
            // Approve against the copy so a first edit cannot restore other default routes.
            self.ensure_editable(projects);
            let mut candidate = self.current_project(projects);
            if let Some(plugin) = pending.plugin {
                self.allow_plugin(&node_id, plugin, projects);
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
        self.ensure_editable(projects);
        if let Some(draft) = self.session.as_mut() {
            let prev = draft.project.clone();
            match draft.project.graph.add_node(kind, xy) {
                Ok(new_id) => {
                    draft.project.sync_runtime_from_graph();
                    draft.push_undo(prev);
                    self.show_placed(new_id);
                    self.canvas.selected_edge = None;
                }
                Err(err) => self.show_edit_error(err),
            }
        }
    }

    fn place_new_plugin_node(&mut self, choice: &PluginNodeChoice, xy: [i32; 2], projects: &Projects) {
        self.ensure_editable(projects);
        if let Some(draft) = self.session.as_mut() {
            let prev = draft.project.clone();
            match draft.project.graph.add_node("core.plugin", xy) {
                Ok(new_id) => {
                    if choice
                        .entry
                        .bind_node(&mut draft.project, &new_id, choice.declared_node.as_deref())
                        .is_err()
                    {
                        draft.project = prev;
                        self.plugin_warning(ng::stage2::PLUGIN_INVALID.to_string());
                        return;
                    }
                    draft.project.sync_runtime_from_graph();
                    draft.push_undo(prev);
                    self.show_placed(new_id);
                    self.canvas.selected_edge = None;
                }
                Err(err) => self.show_edit_error(err),
            }
        }
    }

    /// Selects the node `id`, which was placed just now. The detail panel does not open by itself:
    /// it would cover the node and those to connect it to. Open, it follows the selection.
    fn show_placed(&mut self, id: String) {
        if matches!(self.drawer, DetailDrawer::Node(_)) {
            self.drawer = DetailDrawer::Node(id.clone());
        }
        self.selected_node = Some(id.clone());
        self.canvas.roving_focus_id = Some(id);
    }

    /// Single commit point for every graph edit: derives runtime `routes` and `files` purely from
    /// `candidate.graph` via [`Project::sync_runtime_from_graph`] and records undo history.
    fn commit_candidate_edit(&mut self, mut candidate: Project, projects: &Projects) {
        // The first edit was prepared against the default plan. Apply the same consent
        // reset as the copy it will replace, including for edits unrelated to Chatbox.
        if self.session.is_none() {
            candidate = candidate.duplicate(String::new());
        }
        candidate.sync_runtime_from_graph();
        self.ensure_editable(projects);
        if let Some(draft) = self.session.as_mut() {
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
        // explicit OFF. Cancellation keeps the wire safely off.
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
        self.place_and_connect_link_release_inner(kind, None, filter, projects);
    }

    fn place_and_connect_plugin_link_release(
        &mut self,
        choice: &PluginNodeChoice,
        filter: &catalog::LinkReleaseFilter,
        projects: &Projects,
    ) {
        self.place_and_connect_link_release_inner("core.plugin", Some(choice), filter, projects);
    }

    fn place_and_connect_link_release_inner(
        &mut self,
        kind: &str,
        plugin: Option<&PluginNodeChoice>,
        filter: &catalog::LinkReleaseFilter,
        projects: &Projects,
    ) {
        let (in_ports, out_ports) = if let Some(choice) = plugin {
            let role = choice
                .declared_node
                .as_deref()
                .and_then(|id| choice.entry.manifest.declared_node(id))
                .and_then(|n| n.plugin_role());
            ports_for_plugin_role(role)
        } else {
            ports_for_kind(kind)
        };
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
        if let Some(choice) = plugin
            && choice
                .entry
                .bind_node(&mut candidate, &new_id, choice.declared_node.as_deref())
                .is_err()
        {
            self.plugin_warning(ng::stage2::PLUGIN_INVALID.to_string());
            return;
        }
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
                self.show_placed(new_id);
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
            if node.kind != "core.plugin" && !node.consent_confirmed() {
                let node_name = node
                    .custom_name()
                    .map(str::to_owned)
                    .unwrap_or_else(|| display_kind_name(&node.kind));
                let plan_name = if snap.name.is_empty() {
                    ng::sidebar::DEFAULT_NAME.to_string()
                } else {
                    snap.name.clone()
                };
                self.pending_consent = Some(PendingConsent {
                    plugin: None,
                    node_id: node.id,
                    route: None,
                    node_kind: node.kind,
                    node_name,
                    plan_name,
                    checks: Vec::new(),
                });
                return;
            }
        }

        let mut candidate = snap;
        let switched = if target_on && node.kind == "core.plugin" {
            if !self.turn_plugin_on(&mut candidate, node_id) {
                return;
            }
            Ok(true)
        } else {
            candidate.graph.set_node_enabled(node_id, target_on)
        };
        match switched {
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

    // Place sources first. Keep the project order within a column, including disconnected
    // nodes. Any cycle left after the last complete layer goes into a single final column.
    fn arrange(&mut self, projects: &Projects, right_drawer: bool) {
        let mut project = self.current_project(projects);
        let mut remaining: std::collections::HashSet<_> = project.graph.nodes.iter().map(|n| n.id.clone()).collect();
        let mut x = 40;
        let mut changed = false;
        while !remaining.is_empty() {
            let blocked: std::collections::HashSet<_> = project.graph.edges.iter()
                .filter(|e| remaining.contains(&e.from[0])).map(|e| &e.to[0]).collect();
            let cycle = remaining.iter().all(|id| blocked.contains(id));
            let mut y = 40;
            let mut width = 0;
            for node in &mut project.graph.nodes {
                if (!cycle && blocked.contains(&node.id)) || !remaining.remove(&node.id) {
                    continue;
                }
                let card = self.canvas.card(node);
                if x > 50_000 || y > 50_000 {
                    return;
                }
                changed |= node.xy != [x, y];
                node.xy = [x, y];
                width = width.max(card.w.ceil() as i32);
                y += card.h.ceil() as i32 + 32;
            }
            x += width + 80;
        }
        self.fit_view(&project, right_drawer);
        if changed {
            self.commit_candidate_edit(project, projects);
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

    /// The browser did not open for `url`: says so with the address.
    pub(crate) fn say_link_failed(&mut self, url: &str) {
        let message = [astarot_i18n::keys::model_downloads::LINK_ERROR.to_string(), url.to_owned()].join("\n");
        self.tell(GraphToast { tone: ReadoutTone::Failed, message, can_undo: false, undo_target: None });
    }

    /// Renames the open workflow while recording undo history, advancing
    /// `edit_seq`, and invalidating any prior delete/rewire toast Undo so clicking the old toast
    /// Undo button can never revert the new workflow name.
    fn rename_current_plan(&mut self, new_name: String) {
        if let Some(draft) = self.session.as_mut()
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

    /// Shows the node in the open workflow. What runs can be older than the workflow, where the
    /// node may be gone.
    fn show_node(&mut self, node: String, cx: &NodeGraphContext<'_>) -> bool {
        let project = self.current_project(cx.projects);
        if project.graph.nodes.iter().any(|each| each.id == node) {
            self.apply_search_action(SearchAction::JumpToNode(node), &project, cx.width >= RIGHT_DRAWER_BREAKPOINT);
            true
        } else {
            false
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
            InspectorAction::DuplicateToEdit => self.ask_to_leave(Leaving::Duplicate(None)),
            InspectorAction::ToggleNodeEnabled { id, on } => {
                self.toggle_node_with_consent(&id, Some(on), projects);
            }
            InspectorAction::Connect(id) => {
                // The panel would hide some of the nodes there are to connect to.
                self.close_inspector_keeping_selection();
                let project = self.current_project(projects);
                self.start_wire(&id, &project);
            }
            InspectorAction::SelectNode(id) => {
                let project = self.current_project(projects);
                if let Some(node) = project.graph.nodes.iter().find(|n| n.id == id) {
                    self.selected_node = Some(id.clone());
                    self.drawer = DetailDrawer::Node(id.clone());
                    self.canvas.roving_focus_id = Some(id);
                    self.canvas.selected_edge = None;
                    self.focus_inspector_next = true;
                    let w = self.canvas.viewport.w.max(200.0);
                    let h = self.canvas.viewport.h.max(160.0);
                    self.canvas.center(node, w, h);
                    self.record_viewport_dirty();
                }
            }
            InspectorAction::DisconnectEdge(edge_key) => {
                self.delete_edge_in_draft(&edge_key, projects);
            }
            InspectorAction::DuplicateNode(id) => {
                self.ensure_editable(projects);
                if let Some(draft) = self.session.as_mut() {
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
            InspectorAction::AvatarPhrase { slot, text } => {
                let mut candidate = self.current_project(projects);
                candidate.graph.set_avatar_phrase(slot, text);
                self.commit_candidate_edit(candidate, projects);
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
                if let Some(draft) = self.session.as_mut() {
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
                if let Some(draft) = self.session.as_mut() {
                    let prev = draft.project.clone();
                    if draft.project.set_node_xy(&id, default_xy(&id)) {
                        draft.push_undo(prev);
                    }
                }
            }
            InspectorAction::OpenResources => self.sidebar.show_resources(),
            InspectorAction::OpenSetting(id) => actions.push(NodeGraphAction::OpenSetting(id)),
            InspectorAction::OpenControlPanel => actions.push(NodeGraphAction::OpenControlPanel),
            InspectorAction::OpenFiles => self.ask_for_files(),
            InspectorAction::Catalog => actions.push(NodeGraphAction::OpenSetting("models.catalog")),
            InspectorAction::OpenCommonSettingsPage(page) => {
                actions.push(NodeGraphAction::OpenCommonSettings(Some(page)));
            }
            InspectorAction::ApplyDelayPreset {
                caption_node_id,
                caption_delay_ms,
                audio_delay_ms,
                ensure_audio_delay_node,
            } => {
                use astarot_core::controller::messages::plan::free_graph::{AUDIO_DELAY_KIND, CAPTION_DELAY_KIND};
                use astarot_core::controller::messages::plan::node_values::NodeValue;

                let mut candidate = self.current_project(projects);
                let mut changed = false;
                let mut anchor_xy = [400, 260];
                if let Some(cap) = candidate
                    .graph
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == caption_node_id && n.kind == CAPTION_DELAY_KIND)
                {
                    anchor_xy = cap.xy;
                    changed |= cap.set_own(&NodeValue::CaptionDelayMs(caption_delay_ms));
                }
                let mut has_audio_delay = false;
                for audio in candidate.graph.nodes.iter_mut().filter(|n| n.kind == AUDIO_DELAY_KIND) {
                    has_audio_delay = true;
                    changed |= audio.set_own(&NodeValue::AudioDelayMs(audio_delay_ms));
                }
                if !has_audio_delay && ensure_audio_delay_node && audio_delay_ms > 0 {
                    let place = [anchor_xy[0], anchor_xy[1] + 150];
                    if let Ok(new_id) = candidate.graph.add_node(AUDIO_DELAY_KIND, place) {
                        if let Some(audio) = candidate.graph.nodes.iter_mut().find(|n| n.id == new_id) {
                            audio.set_own(&NodeValue::AudioDelayMs(audio_delay_ms));
                        }
                        changed = true;
                    }
                }
                if changed {
                    self.commit_candidate_edit(candidate, projects);
                }
            }
            InspectorAction::SetScreenRegionBounds { node_id, x, y, w, h } => {
                use astarot_core::controller::messages::plan::free_graph::SCREEN_REGION_KIND;
                use astarot_core::controller::messages::plan::node_values::NodeValue;

                let mut candidate = self.current_project(projects);
                let mut changed = false;
                if let Some(node) = candidate
                    .graph
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == node_id && n.kind == SCREEN_REGION_KIND)
                {
                    changed |= node.set_own(&NodeValue::RegionX(x));
                    changed |= node.set_own(&NodeValue::RegionY(y));
                    changed |= node.set_own(&NodeValue::RegionW(w));
                    changed |= node.set_own(&NodeValue::RegionH(h));
                }
                if changed {
                    self.commit_candidate_edit(candidate, projects);
                }
            }
            InspectorAction::RequestScreenRegionConsent(id) => {
                self.toggle_node_with_consent(&id, Some(true), projects);
            }
            InspectorAction::RevokeScreenRegionConsent(id) => {
                let mut candidate = self.current_project(projects);
                if let Some(node) = candidate.graph.nodes.iter_mut().find(|n| n.id == id) {
                    node.revoke_consent();
                    self.commit_candidate_edit(candidate, projects);
                }
            }
            InspectorAction::OpenFocusedText(project, id) => {
                actions.push(NodeGraphAction::OpenFocusedText(project, id));
            }
            InspectorAction::TriggerScreenRegionOnce(id) => {
                actions.push(NodeGraphAction::TriggerScreenRegionOnce(id));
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
        can_edit_graph: bool,
    ) -> Option<CanvasEvent> {
        let camera = self.canvas.camera;
        let mut command = None;
        strip.show(ui, theme, |ui, tools| {
            tools.lock(blocked);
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
            if blocked {
                return;
            }
            let (mut wheel, mut flow) = (false, false);
            let shown = ui.with_theme(theme.to_cpui_theme(), |ui| {
                ui.dropdown_menu(&options).side(Side::Right).align(Align::End).children(|ui| {
                    let arrange = ui.menu_item(ng::view::ARRANGE.to_string());
                    let arrange = if !can_edit_graph {
                        arrange.description(ng::EDIT_LOCKED).disabled(true)
                    } else if project.id == 0 {
                        arrange.description(ng::workflow_preset::MAKES_COPY)
                    } else {
                        arrange
                    };
                    if arrange.clicked() {
                        command = Some(CanvasEvent::Arrange);
                    }
                    wheel = ui.menu_item(ng::view::WHEEL_ZOOMS.to_string()).checked(self.view_state.wheel_zoom).clicked();
                    // Reduced motion leaves nothing to switch: the item says why.
                    let reduced = theme.motion.reduced;
                    let label = if reduced { ng::view::FLOW_STILL } else { ng::view::FLOW };
                    let item = ui.menu_item(label.to_string()).checked(self.view_state.animate_edges && !reduced);
                    flow = if reduced { item.description(ng::sidebar::MOTION_OFF).disabled(true) } else { item }.clicked();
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

    /// Where the whole graph is shown, in viewport-local coordinates: beside the open panel and
    /// the view commands.
    fn fit_area(&self, right_drawer: bool) -> Rect {
        let mut free = self.free_canvas(right_drawer, self.canvas.overlay_rect);
        if free.w.min(free.h) < canvas::FIT_LEAST {
            // A panel over the whole canvas leaves no room to fit into.
            free = self.canvas.viewport;
        }
        self.canvas.beside_tools(Rect::new(0., 0., free.w, free.h))
    }

    /// Moves the camera until every node shows beside what stands over the canvas.
    fn fit_view(&mut self, project: &Project, right_drawer: bool) {
        self.canvas.glide_to(self.canvas.fitting(&project.graph.nodes, self.fit_area(right_drawer)));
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
        Tts => runtimes::SPEECH_KINDS,
        Rvc => &["core.rvc"],
    }
}

/// Whether `project` has a node of these kinds that is on. The default workflow is what the
/// settings are, so all of its nodes count.
pub(crate) fn uses(project: &Project, kinds: &[&str]) -> bool {
    project.graph.nodes.iter()
        .any(|node| kinds.contains(&node.kind.as_str()) && (project.id == 0 || project.graph.node_is_enabled_in_graph(&node.id)))
}

/// The inputs whose sound `project` turns into text: turning it on starts them. An input counts
/// when a switched-on path leads from its node into a speech recognition node.
pub(crate) fn recorded_inputs(project: &Project) -> Vec<crate::feature_switches::Feature> {
    use crate::feature_switches::Feature;
    [Feature::MicInput, Feature::Listening].into_iter()
        .filter(|input| !project.graph.nodes_between_kinds(feature_kinds(*input), runtimes::RECOGNITION_KINDS, true).is_empty())
        .collect()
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
            || (audience.avatar_link_live && node.kind == "core.avatar_link" && node.consent_confirmed())
            || (audience.mic_live && node.kind == "core.mic")
            || (audience.translation_live && node.kind == "core.translate"))
            && project.graph.node_is_enabled_in_graph(&node.id) {
            live.insert(node.id.clone());
        }
    }
    if audience.mic_live {
        live.extend(project.graph.nodes_between_kinds(&["core.mic"], runtimes::RECOGNITION_KINDS, true));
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

    if audience.virtual_mic_live {
        if audience.tts_live {
            live.extend(project.graph.nodes_between_kinds(runtimes::SPEECH_KINDS, &["core.output"], true));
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
            live.extend(project.graph.nodes_between_kinds(runtimes::SPEECH_KINDS, &["core.speaker_output"], true));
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
            || (runtimes::is_speech(&node.kind) && !audience.tts_live)
            || (node.kind == "core.caption" && audience.captions_off)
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

/// The outermost neutral surface keeps the graph distinct from the surrounding rail.
fn graph_ground(theme: &SegalTheme) -> cpui::Color {
    theme.palette.graph_ground()
}

fn graph_border(theme: &SegalTheme) -> cpui::Color {
    if theme.palette.is_light() { theme.palette.field_border } else { theme.palette.border }
}

/// The line around the graph.
const GRAPH_LINE: f32 = 1.;

/// The room the host leaves around the sidebar and what stands beside it.
pub(crate) const EDGE: f32 = 12.;
/// The room under the bottom bar, which has its own around its buttons.
pub(crate) const FOOT: f32 = 4.;

fn has_mic_recognition(project: &Project) -> bool {
    !project.graph.nodes_between_kinds(&["core.mic"], runtimes::RECOGNITION_KINDS, false).is_empty()
}

// Whether switched-on nodes account for a microphone capture. The speech recognition page
// can start one while every node is off.
fn mic_recognition_on(project: &Project) -> bool {
    !project.graph.nodes_between_kinds(&["core.mic"], runtimes::RECOGNITION_KINDS, true).is_empty()
}

// The ASR page can capture independently of the graph. Never change
// saved switches or light up an inactive wire to represent that capture.
fn mark_independent_capture(project: &Project, cards: &mut [NodeMeta], audience: &LiveAudienceSummary) {
    // Once a switched-on mic->recognition path accounts for capture, off sibling paths stay off
    // instead of claiming capture outside the nodes (#2531).
    let path = if mic_recognition_on(project) {
        BTreeSet::new()
    } else {
        project.graph.nodes_between_kinds(&["core.mic"], runtimes::RECOGNITION_KINDS, false)
    };
    let captions = if !project.graph.nodes_between_kinds(&["core.mic"], &["core.caption"], true).is_empty() {
        BTreeSet::new()
    } else {
        project.graph.nodes_between_kinds(&["core.mic"], &["core.caption"], false)
    };
    for card in cards {
        if path.contains(&card.id) && matches!(card.card_state, catalog::NodeCardState::SelfOff | catalog::NodeCardState::StoppedByWorkflow) {
            card.attention = Some(ng::OUTSIDE_CAPTURE.to_string());
            card.way = None;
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

    impl NodeGraphViewState {
        fn edits(&self) -> &EditSession {
            self.session.as_ref().expect("a workflow is open")
        }

        fn duplicate_open(&mut self, projects: &Projects) {
            self.open_copy(&self.current_project(projects), projects);
        }
    }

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
            default_deleted: false,
            default,
            active: None,
            local_stands_in: false,
            saved: vec![p1, p2],
            recording: false,
            saving: None,
            file_updates: Vec::new(),
            file_finished: None,
            share_failed: false,
            saving_notice: None,
            warning_ids: Vec::new(),
            incomplete: false,
            epoch: 0,
            problems: Vec::new(),
            file_problems: Vec::new(),
            preview: None,
            prepared: None,
            busy: false,
            stopping: false,
            last_stop: None,
            notice: None,
        }
    }

    #[test]
    fn search_history_does_not_edit_the_open_workflow() {
        use cpui::{App, Context, Key, Offscreen};
        let _lang = astarot_i18n::testing::use_language("en");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.open_plan(1, &projects);
        view.rename_current_plan("Edited".into());
        view.open_search();
        struct Host(NodeGraphView, Projects);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::lilac(),
                    projects: &self.1,
                    voice: &VoiceState::default(),
                    voice_ready: true,
                    audience: &LiveAudienceSummary::default(),
                    io: None,
                    width: 1200.0,
                    height: 700.0,
                });
            }
        }
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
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
                    theme: &SegalTheme::lilac(), projects: &self.1,
                    voice: &VoiceState::default(), voice_ready: true,
                    audience: &LiveAudienceSummary { mic_live: true, ..Default::default() },
                    io: None,
                    width: 1280., height: 720.,
                });
            }
        }
        let mut host = Host(NodeGraphView::new(), sample_projects());
        host.1.active = Some(host.1.saved[0].clone());
        host.1.saved[0].revision += 1;
        host.1.saved[0].name = "New version".into();
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        let mut target = Offscreen::new(1280., 720., 1.).unwrap();
        for name in ["New version", "Draft version"] {
            if name == "Draft version" {
                host.0.open_plan(1, &host.1);
                host.0.rename_current_plan(name.into());
            }
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            let tree = ctx.accessibility();
            assert!(tree.nodes.iter().any(|(_, n)| n.label().is_some_and(|label|
                label.contains(name) && label.contains(&ng::sidebar::DIFFERENT.to_string()))), "{name}");
        }
    }

    #[test]
    fn a_newer_file_replaces_the_open_workflow_only_while_it_has_no_edits() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.open_plan(1, &projects);
        projects.active = Some(projects.saved[0].clone());
        assert!(NodeGraphViewState::is_applied(&view.current_project(&projects), &projects));
        projects.saved[0].revision += 1;
        projects.saved[0].name = "External".into();
        view.template_dialog.open_dialog();
        view.template_dialog.name = "Keep my name".into();
        view.template_dialog.selected = WorkflowTemplate::Listening;
        view.selected_node = Some("in.mic".into());
        view.follow_library(&projects);
        assert!(view.template_dialog.open);
        assert_eq!(view.template_dialog.name, "Keep my name");
        assert_eq!(view.template_dialog.selected, WorkflowTemplate::Listening);
        assert!(view.selected_node.is_none());
        assert!(view.toast.is_none(), "nothing the user did was lost");
        assert_eq!(view.current_project(&projects), projects.saved[0]);
        assert!(!NodeGraphViewState::is_applied(&view.current_project(&projects), &projects));
        assert!(!view.has_unsaved_edits());

        // A name changed and changed back leaves the workflow unedited: its history goes with a notice.
        let name = projects.saved[0].name.clone();
        view.rename_current_plan("Local".into());
        view.rename_current_plan(name);
        assert!(view.edits().can_undo() && !view.has_unsaved_edits());
        projects.saved[0].revision += 1;
        view.follow_library(&projects);
        assert_eq!(view.current_project(&projects), projects.saved[0]);
        assert_eq!(view.toast_message(), Some(ng::RELOADED.to_string().as_str()));
        assert!(!view.undo_current(), "it belonged to the version before");
        assert!(!view.has_unsaved_edits(), "no copy of it waits anywhere");

        view.rename_current_plan("Local".into());
        let edited = view.current_project(&projects);
        projects.saved[0].revision += 1;
        projects.saved[0].name = "External again".into();
        view.follow_library(&projects);
        assert_eq!(view.current_project(&projects), edited);
        assert_eq!(view.edits().file(), Some(SavedFile::Changed));
        let removed = projects.saved.remove(0);
        view.follow_library(&projects);
        assert_eq!(view.current_project(&projects), edited);
        assert!(view.has_unsaved_edits() && view.file_missing());
        projects.saved.push(removed);
        view.follow_library(&projects);
        assert_eq!(view.current_project(&projects), edited);
        assert_eq!(view.edits().file(), Some(SavedFile::Changed));

        view.discard_edits(&projects);
        assert_eq!(view.current_project(&projects).name, "External again");
        assert_eq!(view.edits().file(), Some(SavedFile::Same));
    }

    #[test]
    fn keeping_the_same_view_twice_only_asks_for_one_write() {
        let mut view = NodeGraphView::new();
        view.record_viewport_dirty();
        assert!(std::mem::take(&mut view.view_state_dirty));
        view.record_viewport_dirty();
        assert!(!view.view_state_dirty);

        view.canvas.camera.pan_x += 1.;
        view.record_viewport_dirty();
        assert!(std::mem::take(&mut view.view_state_dirty));
        assert_eq!(view.view_state.viewport_for(0), Some(view.current_viewport()));

        // Another workflow can have the same camera. The last opened one still matters.
        view.view_state.last_plan_id = 1;
        view.record_viewport_dirty();
        assert!(view.view_state_dirty);
        assert_eq!(view.view_state.last_plan_id, 0);
    }

    #[test]
    fn a_new_workflow_keeps_its_camera_from_its_first_save_and_never_touches_the_others() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.needs_initial_fit = false;
        view.canvas.camera.zoom = 1.0;
        view.canvas.camera.pan_x = 10.0;
        view.canvas.camera.pan_y = 20.0;
        view.record_viewport_dirty();
        assert_eq!(view.view_state.viewport_for(0).unwrap().pan, [10.0, 20.0]);

        view.duplicate_open(&projects);
        let copy = view.current_plan_id();
        assert!(is_unsaved_plan_id(copy));
        view.canvas.camera.zoom = 1.6;
        view.canvas.camera.pan_x = -333.0;
        view.record_viewport_dirty();
        assert_eq!(view.view_state.viewport_for(0).unwrap().zoom, 1.0);
        assert_eq!(view.view_state.viewport_for(0).unwrap().pan, [10.0, 20.0]);
        assert_eq!(view.view_state.last_plan_id, 0, "no file holds the copy, so the next run cannot open it");
        let mut moved = view.current_project(&projects);
        moved.set_node_xy("in.mic", [222, 111]);
        view.commit_candidate_edit(moved, &projects);

        // An imported workflow opens by itself, but not over edits that no file holds.
        let mut imported = projects.saved[1].clone();
        imported.id = 3;
        projects.saved.push(imported.clone());
        view.on_imported_project(&imported);
        view.follow_library(&projects);
        assert!(view.leaving.is_none());
        assert_eq!(view.current_plan_id(), copy);
        assert_eq!(view.edits().project.graph.coordinates()["in.mic"], [222, 111]);

        let mut saved = view.current_project(&projects);
        saved.id = 9;
        saved.revision = 1;
        projects.saved.push(saved.clone());
        view.on_saved_project(7, saved.clone());
        assert_eq!(view.current_plan_id(), copy, "an answer about another workflow changes nothing");
        view.on_saved_project(copy, saved);
        assert_eq!(view.current_plan_id(), 9);
        assert!(!view.has_unsaved_edits() && !view.edits().can_undo());
        assert_eq!(view.view_state.last_plan_id, 9);
        assert!((view.view_state.viewport_for(9).unwrap().zoom - 1.6).abs() < 1e-4);
        assert!((view.view_state.viewport_for(0).unwrap().zoom - 1.0).abs() < 1e-4);

        // A template that was never drawn has no camera to keep: it is fitted once it is.
        view.create_workflow_from_template("FromTemplate".into(), WorkflowTemplate::CaptionOnly, &projects);
        assert!(is_unsaved_plan_id(view.current_plan_id()) && view.needs_initial_fit);
        let mut saved = view.current_project(&projects);
        saved.id = 10;
        view.on_saved_project(copy, saved);
        assert_eq!(view.view_state.viewport_for(10), None);
        assert!(view.needs_initial_fit);
    }

    #[test]
    fn undo_steps_end_with_the_workflow_and_with_the_page() {
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        let edit_and_undo = |view: &mut NodeGraphView| {
            view.delete_node_in_draft("in.mic", &projects);
            assert!(view.toast.as_ref().unwrap().can_undo);
            assert!(view.undo_current());
            assert!(view.edits().can_redo() && !view.has_unsaved_edits());
        };
        view.open_plan(1, &projects);
        edit_and_undo(&mut view);
        view.open_plan(2, &projects);
        view.open_plan(1, &projects);
        assert!(!view.redo_current() && !view.undo_current());

        edit_and_undo(&mut view);
        view.selected_node = Some("in.speaker".into());
        assert!(view.may_leave(NodeGraphAction::OpenCommonSettings(None)), "nothing is unsaved");
        assert!(!view.redo_current() && !view.undo_current());
        assert_eq!(view.selected_node_id(), Some("in.speaker"), "the place on the page stays");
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
        view.open_plan(2, &projects);
        assert!(!view.canvas.is_gliding(), "the move of the previous plan must not go on in Plan B");
        assert!(view.needs_initial_fit);
        assert_eq!(view.view_state.last_plan_id, 2);
        assert!(
            view.view_state.viewport_for(2).is_none(),
            "stale camera from previous plan must not be saved under Plan B before initial fit"
        );

        // Once viewport dimensions are known and show() runs initial fit, Plan B's fitted camera is saved.
        view.canvas.viewport = Rect::new(0.0, 0.0, 1200.0, 600.0);
        let theme = SegalTheme::lilac();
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
                    io: None,
                    width: 1200.0,
                    height: 700.0,
                };
                let _ = self.view.show(ui, &cx);
            }
        }
        let mut host = Host { view, projects, theme, voice, audience };
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        let _ = ctx.frame(&mut target, &mut host);
        let fitted = host.view.view_state.viewport_for(2).expect("fitted viewport persisted");
        assert!(fitted.pan[0] > -900.0, "saved viewport should be fitted, not stale -999: {fitted:?}");
    }

    #[test]
    fn startup_resize_only_follows_an_unsaved_initial_view() {
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.restore_view_state(GraphViewState::default(), &projects);
        assert!(view.startup_fit.is_some());
        view.begin_visit(super::NodeGraphViewState::saved_session(1, &projects));
        assert!(view.startup_fit.is_none());

        let mut saved = GraphViewState::default();
        saved.set_viewport(0, SavedViewport { zoom: 0.75, pan: [18., 42.] });
        let mut view = NodeGraphView::new();
        view.restore_view_state(saved, &projects);
        assert!(view.startup_fit.is_none());
        assert!(!view.needs_initial_fit);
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
        view.canvas.taller = view.settings.heights(&catalog, &SegalTheme::lilac());
        // An opened card is taller by its rows, and the others stay as they are.
        let mut taller: Vec<&str> = view.canvas.taller.keys().map(String::as_str).collect();
        taller.sort_unstable();
        assert_eq!(taller, ["in.mic", "out.audio", "rvc.self"]);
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
        let theme = SegalTheme::lilac();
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
                    io: None,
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
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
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
    fn a_discard_question_closes_without_an_answer_when_the_file_goes() {
        let _lang = astarot_i18n::testing::use_language("en");
        struct Host(NodeGraphView, Projects, bool);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if std::mem::take(&mut self.2) { ui.open_dialog(DISCARD_DIALOG); }
                self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::lilac(), projects: &self.1,
                    voice: &VoiceState::default(), voice_ready: true,
                    audience: &LiveAudienceSummary::default(), io: None, width: 1280., height: 720.,
                });
            }
        }
        let mut host = Host(NodeGraphView::new(), sample_projects(), true);
        host.0.open_plan(1, &host.1);
        host.0.rename_current_plan("Edited".into());
        let question = astarot_i18n::keys::cpui::safeguard::DISCARD.to_string();
        let mut ctx = Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1280., 720., 1.).unwrap();
        for gone in [false, true] {
            if gone { host.1.saved.remove(0); }
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            assert_eq!(ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&question)), !gone);
            assert_eq!(host.0.current_project(&host.1).name, "Edited");
        }
    }

    #[test]
    fn discard_opens_confirmation_with_safe_cancel_focus_before_deleting_draft() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.duplicate_open(&projects);
        let draft_id = view.current_plan_id();
        let theme = SegalTheme::lilac();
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
                    io: None,
                    width: 1200.0,
                    height: 700.0,
                };
                let _ = self.view.show(ui, &cx);
            }
        }
        let mut host = Host { view, projects, theme, voice, audience };
        let mut ctx = Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }

        // The menu of the open workflow has the way back, and it asks first.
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
        assert!(host.view.session.is_none());
    }

    #[test]
    fn failed_edit_does_not_create_draft_and_toast_undo_is_scoped_to_plan_and_edit_seq() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        assert_eq!(view.current_plan_id(), 0);
        assert!(view.session.is_none());

        // 1. Connecting incompatible port types (audio -> text) on Default must NOT materialize a draft.
        view.connect_ports_in_draft("in.mic", "audio", "out.caption", "text", &projects);
        assert_eq!(view.current_plan_id(), 0, "failed connect must stay on default plan");
        assert!(view.session.is_none(), "failed connect must not open a new workflow");

        // 2. Successful edit creates a draft and records edit_seq on toast; a subsequent edit invalidates toast undo.
        view.duplicate_open(&projects);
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
        let seq1 = view.edits().edit_seq();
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
        let seq2 = view.edits().edit_seq();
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
            && view.edits().edit_seq() == target.1
        {
            view.undo_current();
        }
        let mic_name = view.edits()
            .project
            .graph
            .nodes
            .iter()
            .find(|n| n.id == "in.mic")
            .and_then(|n| n.custom_name());
        assert_eq!(mic_name, Some("予備マイク"), "stale toast undo must not undo a newer edit");

        // Switching plan clears transient toast/workspace state.
        view.open_plan(1, &projects);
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
        assert_eq!(other.face(), (segal_cpui::ItemMark::Attention, told));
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
    fn a_nodes_change_is_an_edit_of_the_open_workflow_only() {
        let mut projects = sample_projects();
        let mut view = NodeGraphView::default();
        let pitch = |view: &NodeGraphView, projects: &Projects| {
            view.current_project(projects).graph.nodes.iter().find(|node| node.id == "rvc.self").unwrap().own_pitch()
        };
        let edit = |plan: u64, value: Option<NodeValue>| node_settings::NodeEdit { plan, node: "rvc.self".into(), value };
        view.open_plan(1, &projects);
        view.settings.hold_edits([edit(1, Some(NodeValue::Pitch(3)))]);
        projects.busy = true;
        view.apply_node_edits(&projects);
        assert_eq!(pitch(&view, &projects), None, "not while a workflow is saved or applied");
        assert!(view.has_unsaved_changes(), "leaving would lose it all the same");
        projects.busy = false;
        view.apply_node_edits(&projects);
        assert_eq!(pitch(&view, &projects), Some(3));
        assert!(view.has_unsaved_edits() && view.edits().can_undo());
        view.settings.hold_edits([edit(1, None), edit(2, Some(NodeValue::Pitch(5)))]);
        view.apply_node_edits(&projects);
        assert!(!view.has_unsaved_changes(), "following the common settings again leaves nothing behind");

        // Discarding takes a change that still waits, and so does opening another workflow.
        for leave in [|view: &mut NodeGraphView, projects: &Projects| view.discard_edits(projects),
            |view: &mut NodeGraphView, projects: &Projects| view.open_plan(2, projects)] {
            let id = view.current_plan_id();
            view.settings.hold_edits([edit(id, Some(NodeValue::Pitch(9)))]);
            leave(&mut view, &projects);
            let open = view.current_plan_id();
            view.settings.show_plan(open);
            view.apply_node_edits(&projects);
            assert!(pitch(&view, &projects).is_none() && !view.has_unsaved_changes());
        }
    }

    #[test]
    fn a_nodes_change_of_the_default_opens_one_copy_that_keeps_its_cards_open() {
        let projects = sample_projects();
        let mut view = NodeGraphView::default();
        let own = |view: &NodeGraphView| {
            let project = view.current_project(&projects);
            let node = project.graph.nodes.iter().find(|node| node.id == "rvc.self").unwrap();
            (node.own_pitch(), node.own_index_rate())
        };
        let edit = |plan: u64, value: NodeValue| node_settings::NodeEdit { plan, node: "rvc.self".into(), value: Some(value) };
        view.settings.toggle_open("rvc.self");
        // Two changes in one frame go to one copy.
        view.settings.hold_edits([edit(0, NodeValue::Pitch(3)), edit(0, NodeValue::IndexRate(0.5))]);
        view.apply_node_edits(&projects);
        assert!(is_unsaved_plan_id(view.current_plan_id()) && view.settings.is_open("rvc.self"));
        assert_eq!(own(&view), (Some(3), Some(0.5)));
        assert!(view.undo_current() && own(&view) == (Some(3), None));
        assert!(view.undo_current() && own(&view) == (None, None));
        assert!(!view.undo_current() && !view.has_unsaved_changes(), "nothing of the user's is left in the copy");

        // The first save gives it a number. A change made while it was saved is one of it still.
        view.settings.hold_edits([edit(u64::MAX, NodeValue::Pitch(4))]);
        let mut saved = view.current_project(&projects);
        (saved.id, saved.revision) = (9, 1);
        view.on_saved_project(u64::MAX, saved);
        assert!(view.settings.is_open("rvc.self"));
        view.apply_node_edits(&projects);
        assert_eq!((view.current_plan_id(), own(&view).0), (9, Some(4)));

        // Another new workflow is not the one before: its cards are closed, and nothing is changed.
        view.open_copy(&projects.default, &projects);
        view.settings.toggle_open("rvc.self");
        view.settings.hold_edits([edit(u64::MAX, NodeValue::Pitch(9))]);
        view.open_copy(&projects.default, &projects);
        let open = view.current_plan_id();
        view.settings.show_plan(open);
        view.apply_node_edits(&projects);
        assert!(!view.settings.is_open("rvc.self"));
        assert_eq!(own(&view), (None, None));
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
        project.routes.get_mut("chat_chatbox").unwrap().translate = false;
        project.sync_graph();
        let tx_node = project.graph.nodes.iter().find(|n| n.id == "tx.send").unwrap();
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
                    io: None,
                    width: 1200.0,
                    height: 700.0,
                };
                let _ = self.view.show(ui, &cx);
            }
        }
        let mut host = Host {
            view,
            projects,
            theme: SegalTheme::lilac().with_reduced_motion(true),
            voice: VoiceState::default(),
            audience: LiveAudienceSummary::default(),
        };
        let mut ctx = cpui::Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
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
    fn a_workflow_records_what_its_switched_on_paths_turn_into_text() {
        use crate::feature_switches::Feature::{Listening, MicInput};
        let project = |template: WorkflowTemplate, off: &[&str]| {
            let mut project = sample_projects().saved.remove(0);
            project.graph = template.build_graph("1");
            for node in &mut project.graph.nodes {
                node.settings.insert("enabled".into(), (!off.contains(&node.kind.as_str())).into());
            }
            project
        };
        assert_eq!(recorded_inputs(&project(WorkflowTemplate::CaptionOnly, &[])), [MicInput]);
        assert_eq!(recorded_inputs(&project(WorkflowTemplate::Listening, &[])), [Listening]);
        // What takes the text may be off: the switch of the input shows that nothing receives it.
        assert_eq!(recorded_inputs(&project(WorkflowTemplate::CaptionOnly, &["core.translate", "core.caption"])), [MicInput]);
        for off in ["core.mic", "core.asr"] {
            assert_eq!(recorded_inputs(&project(WorkflowTemplate::CaptionOnly, &[off])), [], "{off}");
        }
        // Talk AI has a start and a consent of its own.
        assert_eq!(recorded_inputs(&project(WorkflowTemplate::TalkAi, &[])), []);
        assert_eq!(recorded_inputs(&project(WorkflowTemplate::Empty, &[])), []);
        let mut cut = project(WorkflowTemplate::CaptionOnly, &[]);
        cut.graph.edges.retain(|edge| edge.from[0] != "tpl.mic");
        assert_eq!(recorded_inputs(&cut), []);
    }

    #[test]
    fn editing_an_avatar_phrase_is_undoable_and_does_not_enable_the_link() {
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.duplicate_open(&projects);
        view.place_new_node("core.avatar_link", [120, 400], &projects);
        let id = view.selected_node_id().unwrap().to_owned();
        view.apply_inspector_action(InspectorAction::AvatarPhrase { slot: 2, text: "test".into() }, &projects, &mut Vec::new());
        let graph = view.current_project(&projects).graph;
        assert_eq!(graph.avatar_phrases()[1], "test");
        assert!(!graph.node_is_enabled_in_graph(&id));
        assert!(view.undo_current());
        assert!(view.current_project(&projects).graph.avatar_phrases().is_empty());
    }

    #[test]
    fn avatar_link_needs_consent_and_no_wire_to_show_as_running() {
        let mut project = sample_projects().default;
        let id = project.graph.add_node("core.avatar_link", [20, 30]).unwrap();
        let audience = LiveAudienceSummary { avatar_link_live: true, ..Default::default() };
        assert!(audience.any_live());
        assert!(compute_live_node_ids(&project, &audience).is_empty());
        let pending = catalog::PendingConsent {
            node_id: id.clone(), node_kind: "core.avatar_link".into(),
            node_name: String::new(), plan_name: String::new(), route: None,
            plugin: None, checks: vec![true; 2],
        };
        assert!(pending.approve(&mut project).unwrap());
        assert!(!project.graph.node_has_missing_input(&id));
        assert_eq!(compute_live_node_ids(&project, &audience), BTreeSet::from([id]));
        assert!(compute_live_node_ids(&project, &LiveAudienceSummary::default()).is_empty());
    }

    #[test]
    fn translation_alone_marks_only_enabled_translation_cards_live() {
        let mut project = sample_projects().default;
        project.routes.get_mut("speaker_caption").unwrap().translate = false;
        project.routes.get_mut("ocr_caption").unwrap().translate = false;
        project.sync_graph();
        let extra = project.graph.add_node("core.translate", [728, 280]).unwrap();
        project.graph.connect_ports("in.chat", "text", &extra, "text").unwrap();
        project.graph.set_node_enabled("tx.send", false).unwrap();
        project.graph.set_node_enabled(&extra, true).unwrap();
        let audience = LiveAudienceSummary { translation_live: true, ..Default::default() };
        let live = compute_live_node_ids(&project, &audience);
        assert!(live.contains(&extra));
        assert!(!live.contains("tx.send"));
        assert!(!live.contains("tx.receive"), "the route passes text through untranslated");
        let listening = LiveAudienceSummary { listening_live: true, ..audience.clone() };
        let path = compute_live_node_ids(&project, &listening);
        assert!(path.contains("out.caption") && !path.contains("tx.receive"));
        let cards = build_node_catalog_with_state(&project, &project.config_summary, false, &BTreeSet::new(), &live);
        let state = |id: &str| cards.iter().find(|c| c.id == id).unwrap().card_state;
        assert_eq!(state(&extra), catalog::NodeCardState::Running);
        assert_eq!(state("tx.send"), catalog::NodeCardState::SelfOff);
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
        assert!(live.contains("in.chat") && live.contains("tx.send") && live.contains("out.chatbox"));
        assert!(!live.contains("in.mic") && !live.contains("asr.mic") && !live.contains(&talk));
        let ai = LiveAudienceSummary { talk_live: true, ..Default::default() };
        assert_eq!(compute_live_node_ids(&project, &ai), BTreeSet::from([talk]));
    }

    #[test]
    fn caption_cards_separate_host_capture_from_saved_switches() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = sample_projects().default;
        project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        let audience = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
        for node in &mut project.graph.nodes {
            node.settings.insert("enabled".into(), false.into());
        }
        let mut cards = search::build_node_catalog(&project);
        mark_independent_capture(&project, &mut cards, &audience);
        assert!(compute_live_node_ids(&project, &audience).is_empty());
        for id in ["tpl.mic", "tpl.asr"] {
            let card = cards.iter().find(|c| c.id == id).unwrap();
            assert!(!card.enabled);
            assert_eq!(card.face(), (segal_cpui::ItemMark::Attention, ng::OUTSIDE_CAPTURE.to_string()));
        }
        for id in ["tpl.mic", "tpl.asr", "tpl.caption"] {
            project.graph.set_node_enabled(id, true).unwrap();
        }
        assert!(compute_live_node_ids(&project, &LiveAudienceSummary::default()).is_empty());
        assert_eq!(compute_live_node_ids(&project, &audience),
            BTreeSet::from(["tpl.mic".into(), "tpl.asr".into(), "tpl.caption".into()]));
    }

    #[test]
    fn off_mic_recognition_path_stays_off_when_another_path_accounts_for_capture() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = sample_projects().default;
        project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        let mic2 = project.graph.add_node("core.mic", [60, 260]).unwrap();
        let asr2 = project.graph.add_node("core.asr", [340, 260]).unwrap();
        let cap2 = project.graph.add_node("core.caption", [620, 260]).unwrap();
        project.graph.connect_ports(&mic2, "audio", &asr2, "audio").unwrap();
        project.graph.connect_ports(&asr2, "text", &cap2, "text").unwrap();
        // Path 1 is on and accounts for capture and captions; path 2 stays off.
        for id in ["tpl.mic", "tpl.asr", "tpl.caption"] {
            project.graph.set_node_enabled(id, true).unwrap();
        }
        for id in [mic2.as_str(), asr2.as_str(), cap2.as_str()] {
            project.graph.set_node_enabled(id, false).unwrap();
        }
        let audience = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
        let live = compute_live_node_ids(&project, &audience);
        let mut cards = search::build_node_catalog_with_state(&project, &project.config_summary, false, &BTreeSet::new(), &live);
        mark_independent_capture(&project, &mut cards, &audience);
        assert!(mic_recognition_on(&project));
        assert_eq!(run_state::capture_detail(&project, &audience, live.len()), "収音中  3/7 ノードが動作中");
        for id in [mic2.as_str(), asr2.as_str(), cap2.as_str()] {
            let card = cards.iter().find(|c| c.id == id).unwrap();
            assert_eq!(card.card_state, catalog::NodeCardState::SelfOff, "{id}");
            assert_eq!(card.attention, None, "{id} must not claim capture outside the nodes");
            assert!(!card.status_line.contains(&ng::OUTSIDE_CAPTURE.to_string()), "{id}: {}", card.status_line);
        }
        // When only path 1's mic->asr is on and its caption is off, mic capture is accounted for
        // while independent captions are still noted on caption nodes.
        project.graph.set_node_enabled("tpl.caption", false).unwrap();
        let live = compute_live_node_ids(&project, &audience);
        let mut cards = search::build_node_catalog_with_state(&project, &project.config_summary, false, &BTreeSet::new(), &live);
        mark_independent_capture(&project, &mut cards, &audience);
        for id in [mic2.as_str(), asr2.as_str()] {
            let card = cards.iter().find(|c| c.id == id).unwrap();
            assert_eq!(card.attention, None, "{id}");
        }
        let cap1 = cards.iter().find(|c| c.id == "tpl.caption").unwrap();
        assert_eq!(cap1.attention, Some(ng::sidebar::CAPTIONS.to_string()));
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
        assert!(live.contains("tx.receive"));
        assert!(!live.contains("in.ocr"), "idle OCR must not be marked live when only listening runs");
        assert!(!live.contains("tx.send"), "idle outgoing translate must not be marked live when only listening runs");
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
        assert!(ocr_live.contains("tx.receive"));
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

        // 4. Thread 10 regression: mic-only chatbox live must NOT mark typed chat (`in.chat`)
        //    as live or include it in `pre_stop_snapshot`, even when both routes are ON.
        let mic_chatbox_only = LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CHAT.to_string()],
            mic_chatbox_live: true,
            ..LiveAudienceSummary::default()
        };
        let mic_live = compute_live_node_ids(&projects.default, &mic_chatbox_only);
        assert!(mic_live.contains("in.mic"));
        assert!(mic_live.contains("asr.mic"));
        assert!(mic_live.contains("tx.send"));
        assert!(mic_live.contains("out.chatbox"));
        assert!(!mic_live.contains("in.chat"), "idle typed chat must not be marked live when only mic runs");
        let mic_snap = NodeGraphViewState::capture_stop_snapshot_for_audience(&projects.default, &mic_chatbox_only);
        assert!(!mic_snap.active_node_ids.iter().any(|id| id == "in.chat"));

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
        view.duplicate_open(&projects);
        let extra = view
            .session
            .as_mut()
            .unwrap()
            .project
            .graph
            .add_node("core.glossary", [520, 120])
            .unwrap();

        // 1. Delete node -> sets undoable toast targeting `seq_after_delete`.
        view.delete_node_in_draft(&extra, &projects);
        assert!(view.toast.as_ref().is_some_and(|t| t.can_undo));
        let seq_after_delete = view.edits().edit_seq();

        // 2. Rename workflow -> pushes undo, advances `edit_seq`, and invalidates the delete toast.
        view.rename_current_plan("配信用・改".into());
        assert_ne!(view.edits().edit_seq(), seq_after_delete);
        assert!(view.toast.is_none(), "rename must clear prior delete toast Undo");
        assert_eq!(view.edits().project.name, "配信用・改");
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
                theme: &SegalTheme::lilac(),
                projects: &self.projects,
                voice: &VoiceState::default(),
                voice_ready: true,
                audience: &LiveAudienceSummary::default(),
                io: None,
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
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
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
    fn enter_does_not_place_a_node_over_the_bottom_card_at_the_limit() {
        let mut stage = EditStage::open(|plan| assert!(plan.set_node_xy("in.mic", [40, 50_000])));
        let before = stage.plan();
        stage.page.view.canvas.placing_kind = Some("core.translate".to_owned());
        stage.key(Key::Enter);
        assert_eq!(stage.page.view.canvas.placing_kind.as_deref(), Some("core.translate"));
        assert_eq!(stage.plan(), before);
        stage.key(Key::Escape);
        assert!(stage.page.view.canvas.placing_kind.is_none());
    }

    #[test]
    fn f2_edits_the_focused_node_and_escape_keeps_its_name() {
        for width in [1200.0, 540.0] {
            let mut stage = EditStage::open(|_| {});
            stage.page.width = width;
            let before = stage.plan();
            stage.page.view.canvas.request_focus_node("in.mic".into());
            stage.frames(4);
            stage.key(Key::F2);
            stage.frames(2);
            let rename = stage.page.view.canvas.inline_rename.as_mut().expect("name field");
            assert_eq!(rename.node_id, "in.mic");
            rename.text = "changed".to_owned();
            stage.key(Key::Escape);
            assert!(stage.page.view.canvas.inline_rename.is_none());
            assert_eq!(stage.plan(), before);
        }
    }

    #[test]
    fn arranging_is_stable_and_one_undo_restores_every_node() {
        let mut stage = EditStage::open(|_| {});
        let before = stage.plan();
        stage.page.view.arrange(&stage.page.projects, false);
        let after = stage.plan();
        assert_ne!(after, before);
        assert_eq!(after.graph.edges, before.graph.edges);
        for (i, n) in after.graph.nodes.iter().enumerate() {
            let a = stage.page.view.canvas.card(n);
            for other in &after.graph.nodes[i+1..] {
                let b = stage.page.view.canvas.card(other);
                assert!(a.x+a.w <= b.x || b.x+b.w <= a.x || a.y+a.h <= b.y || b.y+b.h <= a.y);
            }
        }
        stage.page.view.arrange(&stage.page.projects, false);
        assert_eq!(stage.plan(), after);
        stage.key(Key::Undo);
        assert_eq!(stage.plan(), before);
    }

    #[test]
    fn aligning_a_selection_moves_only_its_nodes_along_one_axis_in_one_undo_step() {
        let _lang = astarot_i18n::testing::use_language("en");
        // Neither the leftmost nor the topmost node comes first or last in the selection.
        let start = [("asr.mic", [400, 300]), ("in.chat", [90, 260]), ("in.mic", [700, 40]), ("tx.send", [500, 520])];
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
        let gone = ["in.mic", "asr.mic"];
        // The details of a node that stays remain open. Those of a node that goes close.
        for (inspected, stays) in [("asr.mic", false), ("tx.send", true)] {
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
                if matches!(node.id.as_str(), "tx.send" | "tx.receive") {
                    node.settings.insert("requiredGuard".into(), true.into());
                }
            }
        });
        let before = stage.plan();
        stage.select(&["out.audio", "tx.send"]);
        stage.press_in_toolbox(ng::stage2::SELECTION_DELETE);
        let expected = without_nodes(&before, &["out.audio"]);
        assert_eq!(stage.plan(), expected);
        let removed = tr!(ng::stage2::TOAST_NODES_DELETED, count = 1).to_string();
        assert_eq!(stage.toast(), Some(removed.as_str()));

        stage.select(&["tx.receive", "tx.send"]);
        stage.press_in_toolbox(ng::stage2::SELECTION_DELETE);
        assert_eq!(stage.plan(), expected);
        assert_eq!(stage.toast(), Some(ng::stage2::TOAST_GUARD_BYPASS.to_string().as_str()));
        assert!(!stage.page.view.toast.as_ref().unwrap().can_undo);
        assert_eq!(stage.selection(), ["tx.receive", "tx.send"]);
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
            from_node: "asr.mic".into(),
            from_port: "text".into(),
            to_node: "tx.send".into(),
            to_port: "text".into(),
        };
        let end = |id: &str, dir| {
            let node = before.graph.nodes.iter().find(|n| n.id == id).unwrap();
            canvas::port_graph_position(node, dir, "text").unwrap()
        };
        let (from, to) = (end("asr.mic", PortDirection::Out), end("tx.send", PortDirection::In));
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
        // it is closed.
        let card = canvas.card(node);
        let closed = canvas::node_card_size(&node.kind).1;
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
        for id in ["in.mic", "asr.mic", "tx.send", "out.file.mic.srt"] {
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
        view.duplicate_open(&projects);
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
    fn template_chatbox_waits_for_first_approval_even_when_enabled() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.create_workflow_from_template("Speech".into(), WorkflowTemplate::CaptionAndSpeech, &projects);
        let confirmed = |view: &NodeGraphView| view.current_project(&projects).graph.nodes.iter()
            .find(|node| node.id == "tpl.chatbox").unwrap().consent_confirmed();
        assert!(!confirmed(&view));
        view.toggle_node_with_consent("tpl.chatbox", Some(true), &projects);
        assert!(!view.pending_consent.as_ref().unwrap().checks.contains(&true));
        view.apply_consent_action(ConsentAction::Cancelled, &projects);
        assert!(!confirmed(&view));
        view.toggle_node_with_consent("tpl.chatbox", Some(true), &projects);
        view.apply_consent_action(ConsentAction::Approved { node_id: "tpl.chatbox".into() }, &projects);
        assert!(confirmed(&view));
    }

    #[test]
    fn duplicate_chatbox_explains_consent_and_waits_for_approval() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = sample_projects();
        let mut view = NodeGraphView::new();
        view.duplicate_open(&projects);
        let card = |view: &NodeGraphView| {
            search::build_node_catalog(&view.current_project(&projects))
                .into_iter().find(|n| n.id == "out.chatbox").unwrap()
        };
        assert_eq!(card(&view).status_line, "オフ ・ オンにするには同意が必要です");
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert!(!view.pending_consent.as_ref().unwrap().checks.contains(&true));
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
        view.duplicate_open(&projects);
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
        assert!(!pending.checks.contains(&true));
        struct Host(NodeGraphView, Projects);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &NodeGraphContext {
                    theme: &SegalTheme::lilac(),
                    projects: &self.1,
                    voice: &VoiceState::default(),
                    voice_ready: true,
                    audience: &LiveAudienceSummary::default(),
                    io: None,
                    width: 420.0,
                    height: 700.0,
                });
            }
        }
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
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
        view.duplicate_open(&projects);
        assert!(!view.edits().project.routes.get("mic_chatbox").on);
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert!(view.pending_consent.is_some());
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        assert!(view.edits().project.routes.get("mic_chatbox").on);
        assert!(!view.edits().project.routes.get("chat_chatbox").on);
        assert_eq!(view.edits().project.files[0] & files::SRT, files::SRT);

        // 1. Thread 2 + Thread 7 regression:
        //    in.mic OFF -> in.mic ON keeps out.file.mic.srt card & bit; Undo -> in.mic ON still restores both
        //    while keeping originally-off chat_chatbox OFF.
        view.toggle_node_with_consent("in.mic", Some(false), &projects);
        assert!(!view.edits().project.routes.get("mic_chatbox").on);
        assert_eq!(view.edits().project.files[0] & files::SRT, 0);
        assert!(view.edits().project.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        view.toggle_node_with_consent("in.mic", Some(true), &projects);
        assert!(view.edits().project.routes.get("mic_chatbox").on);
        assert!(!view.edits().project.routes.get("chat_chatbox").on);
        assert_eq!(view.edits().project.files[0] & files::SRT, files::SRT);
        assert!(view.edits().project.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        assert!(view.undo_current());
        assert!(!view.edits().project.routes.get("mic_chatbox").on);
        assert_eq!(view.edits().project.files[0] & files::SRT, 0);
        view.toggle_node_with_consent("in.mic", Some(true), &projects);
        assert!(view.edits().project.routes.get("mic_chatbox").on);
        assert!(!view.edits().project.routes.get("chat_chatbox").on);
        assert_eq!(view.edits().project.files[0] & files::SRT, files::SRT);

        // File card OFF -> ON -> Undo -> ON also restores SRT bit cleanly.
        view.toggle_node_with_consent("out.file.mic.srt", Some(false), &projects);
        assert_eq!(view.edits().project.files[0] & files::SRT, 0);
        view.toggle_node_with_consent("out.file.mic.srt", Some(true), &projects);
        assert_eq!(view.edits().project.files[0] & files::SRT, files::SRT);
        assert!(view.undo_current());
        assert_eq!(view.edits().project.files[0] & files::SRT, 0);
        view.toggle_node_with_consent("out.file.mic.srt", Some(true), &projects);
        assert_eq!(view.edits().project.files[0] & files::SRT, files::SRT);

        // 2. Thread 8b regression:
        //    Canonical out.chatbox OFF -> ON triggers consent dialog; approving consent restores
        //    previously-ON mic_chatbox while keeping originally-OFF chat_chatbox OFF.
        view.toggle_node_with_consent("out.chatbox", Some(false), &projects);
        // A new consent version invalidates the earlier decision.
        view.session.as_mut().unwrap().project.graph.nodes.iter_mut()
            .find(|n| n.id == "out.chatbox").unwrap().settings.remove("consentVersion");
        assert!(!view.edits().project.routes.get("mic_chatbox").on);
        view.toggle_node_with_consent("out.chatbox", Some(true), &projects);
        assert!(view.pending_consent.is_some(), "unconfirmed canonical chatbox must require consent");
        assert!(!view.edits().project.routes.get("mic_chatbox").on, "must stay off before approval");
        view.apply_consent_action(ConsentAction::Approved { node_id: "out.chatbox".into() }, &projects);
        assert!(view.edits().project.routes.get("mic_chatbox").on, "consent approval must restore mic_chatbox");
        assert!(!view.edits().project.routes.get("chat_chatbox").on, "originally-off chat_chatbox must stay off");

        // 3. Thread 8a regression (UI path):
        //    Streaming starts with its SRT output enabled.
        view.create_workflow_from_template("Streaming".into(), WorkflowTemplate::Streaming, &projects);
        assert_eq!(view.edits().project.files[0] & files::SRT, files::SRT);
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
                    io: None,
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
            theme: SegalTheme::lilac().with_reduced_motion(true),
            voice: VoiceState::default(),
            audience,
            last_actions: Vec::new(),
        };
        let mut ctx = Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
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

    #[test]
    fn delay_pairing_preset_updates_caption_and_adds_unwired_audio_delay_with_undo() {
        use astarot_core::controller::messages::plan::free_graph::{AUDIO_DELAY_KIND, CAPTION_DELAY_KIND};

        let mut projects = sample_projects();
        let cap_id = projects.default.graph.add_node(CAPTION_DELAY_KIND, [300, 220]).unwrap();
        let edges_before = projects.default.graph.edges.clone();

        let mut view = NodeGraphView::new();
        view.duplicate_open(&projects);

        // Apply captions-first preset (+300 ms audio): sets caption delay to 0 and adds an unwired audio_delay node.
        view.apply_inspector_action(
            InspectorAction::ApplyDelayPreset {
                caption_node_id: cap_id.clone(),
                caption_delay_ms: 0,
                audio_delay_ms: 300,
                ensure_audio_delay_node: true,
            },
            &projects,
            &mut Vec::new(),
        );
        let draft = view.session.as_ref().expect("draft created");
        assert_eq!(
            draft.project.graph.nodes.iter().find(|n| n.id == cap_id).unwrap().caption_delay_ms(),
            0
        );
        let audio_nodes: Vec<_> = draft.project.graph.nodes.iter().filter(|n| n.kind == AUDIO_DELAY_KIND).collect();
        assert_eq!(audio_nodes.len(), 1);
        assert_eq!(audio_nodes[0].audio_delay_ms(), 300);
        // Never auto-wire audio routes on preset apply.
        assert_eq!(draft.project.graph.edges, edges_before);

        // Applying a caption-only preset (500 ms / 0 ms) updates both existing nodes without duplicating audio_delay.
        view.apply_inspector_action(
            InspectorAction::ApplyDelayPreset {
                caption_node_id: cap_id.clone(),
                caption_delay_ms: 500,
                audio_delay_ms: 0,
                ensure_audio_delay_node: false,
            },
            &projects,
            &mut Vec::new(),
        );
        let draft = view.session.as_ref().expect("draft");
        assert_eq!(
            draft.project.graph.nodes.iter().find(|n| n.id == cap_id).unwrap().caption_delay_ms(),
            500
        );
        let audio_nodes: Vec<_> = draft.project.graph.nodes.iter().filter(|n| n.kind == AUDIO_DELAY_KIND).collect();
        assert_eq!(audio_nodes.len(), 1);
        assert_eq!(audio_nodes[0].audio_delay_ms(), 0);

        // Undo restores the previous preset cleanly.
        let draft = view.session.as_mut().expect("draft");
        assert!(draft.undo());
        assert_eq!(
            draft.project.graph.nodes.iter().find(|n| n.id == cap_id).unwrap().caption_delay_ms(),
            0
        );
        assert_eq!(
            draft.project.graph.nodes.iter().find(|n| n.kind == AUDIO_DELAY_KIND).unwrap().audio_delay_ms(),
            300
        );
    }
}
