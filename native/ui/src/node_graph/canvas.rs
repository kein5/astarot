//! CPUI 0.4.0 node graph canvas: a grid of dots, viewport-culled typed cubic Bezier edges
//! with exact per-port endpoints, variable-height 3-tier cards (`card_frame`), pointer drag
//! wiring with magnetic snap & Link Release, placement mode, inline rename, keyboard 2-step
//! wiring, marquee multi-selection, roving `tab_stop` (Report C §3), and <= 620px vertical layout.

mod snap;

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::{
    FreeGraph, GraphEdge, GraphNode, PortKind, ports_for_kind, ports_for_node,
};
use astarot_core::controller::messages::plan::view_state::{PAN_LIMIT, SavedViewport, ZOOM_FIT_MIN, ZOOM_MAX, ZOOM_MIN};
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{
    Color, CursorIcon, FontWeight, Key, LineCap, Path, Rect, Response, Sizing, StrokeStyle, Ui,
};
use segal_cpui::{ItemMark, SegalTheme};

use super::card_frame::{
    CARD_WIDTH, CardFeedback, CardHitZone, CardFrameSpec, CardPortSpec, CardSettingsLayout,
    CARD_FOOT_HEIGHT, CARD_HEADER_HEIGHT, PORT_OVERHANG, PORT_RADIUS, PORT_RADIUS_COMPATIBLE, PortDirection, PortVisualState, TITLE_W, TITLE_X, TITLE_Y,
    card_drawer_handle, card_height, card_settings_top, card_status_way,
    hit_test_at, paint_compact_card_frame, paint_compact_ghost_card, port_center_at,
};
use super::catalog::{
    LinkReleaseFilter, NodeCardState, display_kind_name, kind_visual, port_display_label,
    port_kind_color,
};
use super::inspector::InspectorAction;
use super::node_settings::{CardSettings, RowsUse};
use super::search::{NodeLane, NodeMeta};

/// Share of the free canvas that Fit View fills, as in ComfyUI.
const FIT_SHARE: f32 = 0.75;
/// The share it fills before it goes under [`ZOOM_MIN`].
const FIT_SHARE_MOST: f32 = 0.94;
/// The least room it fits the graph into beside what stands over the canvas.
pub(super) const FIT_LEAST: f32 = 64.0;

/// The smallest a card is drawn: CPUI scales nothing further down. Under this zoom only the places of
/// the cards draw together.
const CARD_ZOOM_MIN: f32 = 0.05;

/// Smallest side of the area Fit View frames, in graph px, so that one node keeps some space around it.
const FIT_MIN_SPAN: f32 = 300.0;

/// How long Fit View takes to move the camera.
const GLIDE: Duration = Duration::from_millis(350);

/// Factor of one step of the zoom commands and keys, as in ComfyUI.
pub const ZOOM_STEP: f32 = 1.1;

/// Width at or below which the graph switches to vertical stacked lanes (Report C §2: 620px).
pub const VERTICAL_BREAKPOINT: f32 = 620.0;

/// Level-of-detail threshold below which port text is omitted for legibility
/// and CPU rasterization budget (re-calibrated for variable-height 284 px cards on 50-node / 80-edge bench).
pub const LOD_DETAIL_THRESHOLD: f32 = 0.55;
/// How long a second press belongs to the one before it, and how far from it, in px of the window.
const SECOND_PRESS: Duration = Duration::from_millis(500);
const SHIELD: f32 = 24.0;

/// Magnetic snap radius (graph px) when releasing a dragged wire near a compatible port.
pub const WIRE_SNAP_RADIUS: f32 = 44.0;

/// Continuous dash travel speed (logical px/s) for flowing active edges (matches prior 2.5 px / 80 ms).
pub const FLOW_SPEED_PX_PER_SEC: f32 = 31.25;

/// Margin around the viewport in screen px for culling off-screen edges and nodes.
const CULL_MARGIN: f32 = 140.0;

/// Safety clamp well below CPUI render's 8_000_000 px vector path limit.
const MAX_SAFE_PATH_COORD: f32 = 100_000.0;

const NODE_KEYS: [Key; 10] = [
    Key::F2,
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Enter,
    Key::Space,
    Key::Escape,
    Key::Delete,
    Key::Backspace,
];

/// Unique identity of one directed edge `[from_node, from_port] -> [to_node, to_port]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EdgeKey {
    pub from_node: String,
    pub from_port: String,
    pub to_node: String,
    pub to_port: String,
}

impl EdgeKey {
    pub fn from_edge(edge: &GraphEdge) -> Self {
        Self {
            from_node: edge.from[0].clone(),
            from_port: edge.from[1].clone(),
            to_node: edge.to[0].clone(),
            to_port: edge.to[1].clone(),
        }
    }
}

/// Returns the variable logical `(width, height)` of a node card for `kind`.
/// Default width is 284 px; height depends strictly on port row count.
pub fn node_card_size(kind: &str) -> (f32, f32) {
    let (in_ports, out_ports) = ports_for_kind(kind);
    (CARD_WIDTH, card_height(in_ports.len(), out_ports.len()))
}

/// The card of `node` in graph space, `taller` px higher for its settings.
fn card_rect(node: &GraphNode, taller: f32) -> Rect {
    let (in_ports, out_ports) = ports_for_node(node);
    let height = card_height(in_ports.len(), out_ports.len()) + taller;
    Rect::new(node.xy[0] as f32, node.xy[1] as f32, node.card_width() as f32, height)
}

/// Returns the exact graph-space center `(gx, gy)` of port `(dir, port_id)` on `node`.
pub fn port_graph_position(node: &GraphNode, dir: PortDirection, port_id: &str) -> Option<(f32, f32)> {
    let (in_ports, out_ports) = ports_for_node(node);
    let ports = match dir {
        PortDirection::In => in_ports,
        PortDirection::Out => out_ports,
    };
    let index = ports.iter().position(|p| p.id == port_id)?;
    let (lx, ly) = port_center_at(node.card_width() as f32, dir, index);
    Some((node.xy[0] as f32 + lx, node.xy[1] as f32 + ly))
}

/// Snaps a graph coordinate to a 10 px placement grid.
pub fn snap_10(v: f32) -> i32 {
    ((v / 10.0).round() * 10.0) as i32
}

/// Camera transform in viewport-local logical pixels: `screen = origin + pan + graph * zoom`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { zoom: 1.0, pan_x: 24.0, pan_y: 24.0 }
    }
}

impl Camera {
    /// At least 1%, which stands for all a large graph is shown smaller at.
    pub fn zoom_percent(self) -> i32 {
        (self.zoom * 100.0).round().max(1.0) as i32
    }

    pub fn graph_to_local(self, gx: f32, gy: f32) -> (f32, f32) {
        (self.pan_x + gx * self.zoom, self.pan_y + gy * self.zoom)
    }

    pub fn local_to_graph(self, lx: f32, ly: f32) -> (f32, f32) {
        ((lx - self.pan_x) / self.zoom, (ly - self.pan_y) / self.zoom)
    }

    /// Zooms around a viewport-local point `(lx, ly)`, keeping that graph point fixed on screen.
    pub fn zoom_at(&mut self, lx: f32, ly: f32, new_zoom: f32) {
        // From a graph that Fit View shows smaller than that, the way back is as even as any.
        let clamped = new_zoom.clamp(ZOOM_MIN.min(self.zoom), ZOOM_MAX);
        if (clamped - self.zoom).abs() < f32::EPSILON {
            return;
        }
        let (gx, gy) = self.local_to_graph(lx, ly);
        self.zoom = clamped;
        self.pan_x = (lx - gx * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan_y = (ly - gy * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
    }

    /// Fits all variable-height nodes inside `(viewport_w, viewport_h)`.
    pub fn fit_nodes(&mut self, nodes: &[GraphNode], viewport_w: f32, viewport_h: f32) {
        *self = Self::fitting(nodes, Rect::new(0.0, 0.0, viewport_w, viewport_h));
    }

    /// The camera that shows all variable-height nodes in the middle of `view`, the part of the
    /// viewport no panel covers, in viewport-local coordinates.
    pub fn fitting(nodes: &[GraphNode], view: Rect) -> Self {
        Self::framing_cards(nodes.iter().map(|node| card_rect(node, 0.0)), view, None)
    }

    /// Center the card bounds at the requested zoom, or fit the whole graph when none is given.
    fn framing_cards(cards: impl ExactSizeIterator<Item = Rect>, view: Rect, fixed_zoom: Option<f32>) -> Self {
        if cards.len() == 0 || view.w <= 1.0 || view.h <= 1.0 {
            return Self::default();
        }
        let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        // Where the last card begins, and the largest card.
        let (mut last, mut size) = (high, [0.0_f32; 2]);
        for card in cards {
            for (axis, (at, length)) in [(card.x, card.w), (card.y, card.h)].into_iter().enumerate() {
                low[axis] = low[axis].min(at);
                high[axis] = high[axis].max(at + length);
                last[axis] = last[axis].max(at);
                size[axis] = size[axis].max(length);
            }
        }
        let room = [view.w, view.h];
        let fill = |share: f32| {
            let along = |axis: usize| share * room[axis] / (high[axis] - low[axis]).max(FIT_MIN_SPAN);
            along(0).min(along(1))
        };
        let middle = (view.x + view.w * 0.5, view.y + view.h * 0.5);
        // Reset uses the actual bounds, before Fit compensates for the minimum drawn card size.
        let zoom = fixed_zoom.unwrap_or_else(|| fill(FIT_SHARE).min(ZOOM_MAX).max(fill(FIT_SHARE_MOST).min(ZOOM_MIN)));
        if zoom >= CARD_ZOOM_MIN {
            return Self::looking_at(((low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5), zoom, middle);
        }
        // The cards keep their size from here on, and what is left is for the way between them.
        let drawn = size.map(|length| length * CARD_ZOOM_MIN);
        let along = |axis: usize| (FIT_SHARE_MOST * room[axis] - drawn[axis]).max(0.0) / (last[axis] - low[axis]).max(1.0);
        let zoom = along(0).min(along(1)).clamp(ZOOM_FIT_MIN, CARD_ZOOM_MIN);
        let corner = (middle.0 - drawn[0] * 0.5, middle.1 - drawn[1] * 0.5);
        Self::looking_at(((low[0] + last[0]) * 0.5, (low[1] + last[1]) * 0.5), zoom, corner)
    }

    /// The camera that shows the graph point `at` in the viewport-local place `local`.
    fn looking_at(at: (f32, f32), zoom: f32, local: (f32, f32)) -> Self {
        Self {
            zoom,
            pan_x: (local.0 - at.0 * zoom).clamp(-PAN_LIMIT, PAN_LIMIT),
            pan_y: (local.1 - at.1 * zoom).clamp(-PAN_LIMIT, PAN_LIMIT),
        }
    }

    /// The camera at `t` (0 to 1) of the way to `to`. The zoom changes at an even pace for the
    /// eye, and the graph point at `middle` moves in a straight line.
    fn toward(self, to: Self, t: f32, middle: (f32, f32)) -> Self {
        let (a, b) = (self.local_to_graph(middle.0, middle.1), to.local_to_graph(middle.0, middle.1));
        let at = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        Self::looking_at(at, self.zoom * (to.zoom / self.zoom).powf(t), middle)
    }

    /// Centers the camera on `node` using its variable card height. When `ensure_readable` is true
    /// and zoom is below 80%, restores zoom to 100% (Report C §2).
    pub fn center_on(&mut self, node: &GraphNode, viewport_w: f32, viewport_h: f32, ensure_readable: bool) {
        self.center_on_card(card_rect(node, 0.0), viewport_w, viewport_h, ensure_readable);
    }

    fn center_on_card(&mut self, card: Rect, viewport_w: f32, viewport_h: f32, ensure_readable: bool) {
        if ensure_readable && self.zoom < 0.80 {
            self.zoom = 1.0;
        }
        let cx = card.x + card.w * 0.5;
        let cy = card.y + card.h * 0.5;
        self.pan_x = (viewport_w * 0.5 - cx * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan_y = (viewport_h * 0.5 - cy * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
    }

    /// Pans by the minimum delta needed so `node` is unobstructed inside `visible_local`
    /// (in viewport-local coordinates). Leaves the camera untouched if already visible.
    pub fn reveal_node_in_bounds(&mut self, node: &GraphNode, visible_local: Rect) -> bool {
        self.reveal_card(card_rect(node, 0.0), visible_local)
    }

    fn reveal_card(&mut self, card: Rect, visible_local: Rect) -> bool {
        if visible_local.w <= 1.0 || visible_local.h <= 1.0 {
            return false;
        }
        let (x0, y0) = self.graph_to_local(card.x, card.y);
        let x1 = x0 + card.w * self.zoom;
        let y1 = y0 + card.h * self.zoom;
        let pad_x = 24.0_f32.min((visible_local.w - (x1 - x0)).max(0.0) * 0.5);
        let pad_y = 24.0_f32.min((visible_local.h - (y1 - y0)).max(0.0) * 0.5);
        let min_x = visible_local.x + pad_x;
        let max_x = visible_local.x + visible_local.w - pad_x;
        let min_y = visible_local.y + pad_y;
        let max_y = visible_local.y + visible_local.h - pad_y;

        let mut dx = 0.0_f32;
        if x0 < min_x {
            dx = min_x - x0;
        } else if x1 > max_x {
            dx = max_x - x1;
        }
        let mut dy = 0.0_f32;
        if y0 < min_y {
            dy = min_y - y0;
        } else if y1 > max_y {
            dy = max_y - y1;
        }
        if dx.abs() < 0.5 && dy.abs() < 0.5 {
            return false;
        }
        let prev_x = self.pan_x;
        let prev_y = self.pan_y;
        self.pan_x = (self.pan_x + dx).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan_y = (self.pan_y + dy).clamp(-PAN_LIMIT, PAN_LIMIT);
        (self.pan_x - prev_x).abs() >= 0.5 || (self.pan_y - prev_y).abs() >= 0.5
    }
}

/// Active pointer wire-drag state (exported so tests & screenshots can inspect or stage it).
#[derive(Debug, Clone, PartialEq)]
pub struct WireDragState {
    pub from_node: String,
    pub from_port: String,
    pub from_dir: PortDirection,
    pub port_kind: PortKind,
    pub current_graph: (f32, f32),
}

/// A single compatible `(from_port -> to_node:to_port)` candidate in keyboard wiring mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardWireCandidate {
    pub from_port: String,
    pub port_kind: PortKind,
    pub to_node: String,
    pub to_port: String,
}

/// Active keyboard 2-step wiring session: cycles compatible `(output port -> target input port)` pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardWireState {
    pub from_node: String,
    pub candidates: Vec<KeyboardWireCandidate>,
    pub candidate_index: usize,
    /// True right after starting from a toolbar click until keyboard focus lands on the canvas/node.
    pub focus_armed: bool,
}

impl KeyboardWireState {
    pub fn current(&self) -> Option<&KeyboardWireCandidate> {
        self.candidates.get(self.candidate_index)
    }
}

/// Active inline card-name edit overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineRenameState {
    pub node_id: String,
    pub original: String,
    pub text: String,
    pub needs_focus: bool,
    pub was_focused: bool,
}

/// Active pointer drag gesture on the canvas.
#[derive(Debug, Clone)]
enum DragGesture {
    Resize { id: String, origin: f32, start: i32, width: i32 },
    Pan {
        start_pointer: (f32, f32),
        start_pan: (f32, f32),
        moved: bool,
        middle: bool,
    },
    Node {
        id: String,
        start_pointer: (f32, f32),
        start_xy: [i32; 2],
        hit_title: bool,
        preview: Option<[i32; 2]>,
    },
    /// A press on a card's switch, which changes when the click completes. `Response::pressed`
    /// stays true while the button is held, and a frame can build the canvas more than once.
    Switch { id: String },
    Wire(WireDragState),
    CancelledWire,
    Marquee {
        start_local: (f32, f32),
        current_local: (f32, f32),
    },
}

/// Events produced by the canvas widget in a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum CanvasEvent {
    ResizeNode { id: String, width: i32 },
    SelectNode { id: String, focus_inspector: bool },
    ClearSelection,
    CloseDrawer,
    FocusNode(String),
    BeginNodeMove { id: String },
    CommitNodeMove { id: String, from_xy: [i32; 2], to_xy: [i32; 2] },
    ToggleNode { id: String },
    CommitInlineRename { id: String, new_name: String },
    ConnectPorts {
        from_node: String,
        from_port: String,
        to_node: String,
        to_port: String,
    },
    LinkRelease(LinkReleaseFilter),
    DeleteEdge(EdgeKey),
    DeleteNode(String),
    DeleteMultiSelected,
    PlaceNodeAt { kind: String, xy: [i32; 2] },
    CancelPlacement,
    EmptyDoubleClick { xy: [i32; 2] },
    StartKeyboardWire(String),
    CameraChanged,
    /// A setting of the workflow changed on a card: the same edit as in the detail panel.
    Setting(InspectorAction),
    OpenSearch,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    FitView,
    Arrange,
    CenterSelection,
}

/// A move of the camera to another view. Whatever else moves the camera, or a press on the canvas, ends it.
#[derive(Debug, Clone, Copy)]
struct Glide {
    from: Camera,
    to: Camera,
    /// When the first frame of the move was drawn.
    start: Option<Instant>,
    /// Where the move has put the camera.
    shown: Camera,
}

/// Interactive state of the graph canvas.
/// What releasing an active wire drag or confirming keyboard wiring will do at the target port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WirePreviewMode {
    /// Target input port has no existing edge.
    Connect,
    /// Target is a multi-input port that already has at least one edge (existing edges stay).
    Add,
    /// Target is a single-input port that already has an edge (existing edge will be replaced).
    Replace,
    /// Identical edge already exists.
    AlreadyConnected,
}

/// Resolved snap target and add/replace preview state during pointer drag or keyboard wiring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WirePreviewTarget {
    pub from_node: String,
    pub from_port: String,
    pub to_node: String,
    pub to_port: String,
    pub mode: WirePreviewMode,
}

/// Classifies what connecting `(from_node, from_port) -> (to_node, to_port)` will do on `graph`.
pub(super) fn classify_wire_preview(
    graph: &FreeGraph,
    from_node: &str,
    from_port: &str,
    to_node: &str,
    to_port: &str,
) -> WirePreviewMode {
    if graph.edges.iter().any(|e| {
        e.from[0] == from_node && e.from[1] == from_port && e.to[0] == to_node && e.to[1] == to_port
    }) {
        return WirePreviewMode::AlreadyConnected;
    }
    let has_existing = graph
        .edges
        .iter()
        .any(|e| e.to[0] == to_node && e.to[1] == to_port);
    if !has_existing {
        return WirePreviewMode::Connect;
    }
    let allows_multi = graph
        .nodes
        .iter()
        .find(|n| n.id == to_node)
        .and_then(|n| ports_for_node(n).0.iter().find(|p| p.id == to_port))
        .is_some_and(|p| p.allows_multiple_inputs());
    if allows_multi {
        WirePreviewMode::Add
    } else {
        WirePreviewMode::Replace
    }
}

#[derive(Debug, Default)]
pub struct GraphCanvas {
    pub(crate) background: crate::theme_background::Background,
    pub camera: Camera,
    /// How far under the tools the canvas begins: a line may stand between them.
    lower_by: f32,
    glide: Option<Glide>,
    pub viewport: Rect,
    /// Window-space rectangle currently covered by an overlaid detail or search panel.
    /// Pointer events inside this rectangle belong to the overlay and never pan/zoom the canvas.
    pub overlay_rect: Option<Rect>,
    /// What stands over the graph and is not a part of it: the notifications, the overflow of the
    /// bottom bar's icons, the tools of a selection and the words of a step under way.
    pub(super) notice_rects: [Option<Rect>; 6],
    /// Window-space rectangle of the view commands floating over the canvas. A press or the end of
    /// a wire there never reaches the graph under them. The wheel and a pinch zoom as beside them.
    pub(super) tools_rect: Option<Rect>,
    pub(super) input_blocked: bool,
    /// The menu of the open workflow or of the view commands is open over the canvas, as of the last frame.
    pub(super) menu_open: bool,
    /// How much taller the settings make each opened card, by the id of its node.
    pub(super) taller: HashMap<String, f32>,
    /// Where in the window, and when, a press last opened or closed the settings of a card.
    handle_pressed: Option<((f32, f32), Duration)>,
    drag: Option<DragGesture>,
    /// Node that should receive CPUI keyboard focus on the next frame.
    pending_focus: Option<String>,
    /// True when the background canvas should receive focus (after edge or marquee selection).
    pending_canvas_focus: bool,
    /// Last node focused or navigated to, used as the single roving Tab stop.
    pub roving_focus_id: Option<String>,
    /// That node as it was drawn last: where F6 brings the keyboard into the graph.
    pub(super) entry: Option<Response>,
    /// The words of the card under the pointer or with the keyboard, for [`Self::show_hint`].
    hint: Option<(Response, String)>,
    /// Currently selected edge (shows thick stroke + red × midpoint button).
    pub selected_edge: Option<EdgeKey>,
    /// Edge currently hovered by the pointer (highlighted at 3.6px while sibling wires dim).
    pub hovered_edge: Option<EdgeKey>,
    /// Active drag or keyboard wire preview target and add/replace classification.
    pub wire_preview: Option<WirePreviewTarget>,
    /// Active placement mode kind (`Some("core.asr")` -> crosshair + translucent ghost card).
    pub placing_kind: Option<String>,
    /// Custom display title for placement mode (used by registered plugin nodes).
    pub placing_label: Option<String>,
    /// Active inline rename overlay on a card's title.
    pub inline_rename: Option<InlineRenameState>,
    /// Active keyboard 2-step wiring session.
    pub keyboard_wire: Option<KeyboardWireState>,
    /// Multi-selected node IDs (via Shift + marquee drag).
    pub multi_selected: BTreeSet<String>,
    /// Whether active edges animate their dash flow (defaults to true; can be toggled in benchmarks).
    pub animate_active_edges: bool,
    /// Optional forced wire-drag preview (used by visual tests to capture mid-wiring state deterministically).
    pub preview_wire_override: Option<WireDragState>,
}

impl GraphCanvas {
    pub fn new() -> Self {
        Self {
            animate_active_edges: true,
            ..Self::default()
        }
    }

    pub fn card(&self, node: &GraphNode) -> Rect {
        card_rect(node, self.taller.get(&node.id).copied().unwrap_or(0.0))
    }

    /// The camera that shows every card in `view`, with the settings of the opened ones.
    pub fn fitting(&self, nodes: &[GraphNode], view: Rect) -> Camera {
        Camera::framing_cards(nodes.iter().map(|node| self.card(node)), view, None)
    }

    pub(super) fn at_actual_size(&self, nodes: &[GraphNode], view: Rect) -> Camera {
        Camera::framing_cards(nodes.iter().map(|node| self.card(node)), view, Some(1.))
    }

    /// The part of `free` that the view commands leave to the graph, `free` being what a panel
    /// leaves of the viewport. Both are in viewport-local coordinates.
    pub(super) fn beside_tools(&self, free: Rect) -> Rect {
        let Some(tools) = self.tools_rect else { return free };
        let (right, top) = (tools.x + tools.w - self.viewport.x, tools.y - self.viewport.y);
        // They stand in a column at the left, or lie in a row at the foot.
        let beside = if tools.h > tools.w {
            Rect { x: right, w: free.x + free.w - right, ..free }
        } else {
            Rect { h: top - free.y, ..free }
        };
        // A small canvas is better used whole.
        if beside.w.min(beside.h) < FIT_LEAST { free } else { beside }
    }

    /// Centers the card of `node` at a readable zoom in `(w, h)`.
    pub(super) fn center(&mut self, node: &GraphNode, w: f32, h: f32) {
        self.camera.center_on_card(self.card(node), w, h, true);
    }

    /// Moves the view as little as shows the card of `node` in `visible`. Answers whether it moved.
    pub(super) fn reveal(&mut self, node: &GraphNode, visible: Rect) -> bool {
        self.camera.reveal_card(self.card(node), visible)
    }

    pub fn request_focus_node(&mut self, id: String) {
        self.roving_focus_id = Some(id.clone());
        self.pending_focus = Some(id);
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// Moves the camera to `to` over the next frames. [`Self::camera`] stays the only view.
    /// Lets the canvas begin `by` under the tools. What it shows keeps its place in the window.
    pub(super) fn begin_lower(&mut self, by: f32) {
        let up = by - std::mem::replace(&mut self.lower_by, by);
        if up == 0.0 {
            return;
        }
        self.camera.pan_y -= up;
        if let Some(glide) = &mut self.glide {
            for camera in [&mut glide.from, &mut glide.to, &mut glide.shown] {
                camera.pan_y -= up;
            }
        }
        if let Some(DragGesture::Pan { start_pan, .. }) = &mut self.drag {
            start_pan.1 -= up;
        }
    }

    /// The view of a workflow as it is kept: as if the canvas began right under the tools.
    pub(super) fn view_to_keep(&self) -> SavedViewport {
        let camera = self.resting_camera();
        SavedViewport { zoom: camera.zoom, pan: [camera.pan_x, camera.pan_y + self.lower_by] }
    }

    pub(super) fn show_kept_view(&mut self, view: SavedViewport) {
        self.camera = Camera { zoom: view.zoom, pan_x: view.pan[0], pan_y: view.pan[1] - self.lower_by };
    }

    pub(super) fn glide_to(&mut self, to: Camera) {
        self.glide = Some(Glide { from: self.camera, to, start: None, shown: self.camera });
    }

    pub(super) fn is_gliding(&self) -> bool {
        self.glide.is_some()
    }

    /// Leaves the camera where it is. Returns whether it was on its way somewhere.
    pub(super) fn stop_glide(&mut self) -> bool {
        self.glide.take().is_some()
    }

    /// Moves the camera on. Returns whether the move goes on after this frame.
    pub(super) fn advance_glide(&mut self, now: Instant, reduced_motion: bool) -> bool {
        let Some(mut glide) = self.glide.take().filter(|g| g.shown == self.camera && self.drag.is_none()) else {
            return false;
        };
        let start = *glide.start.get_or_insert(now);
        let t = now.saturating_duration_since(start).as_secs_f32() / GLIDE.as_secs_f32();
        if reduced_motion || t >= 1.0 {
            self.camera = glide.to;
            return false;
        }
        let eased = cpui::Easing::EaseInOut.at(t);
        self.camera = glide.from.toward(glide.to, eased, (self.viewport.w * 0.5, self.viewport.h * 0.5));
        glide.shown = self.camera;
        self.glide = Some(glide);
        true
    }

    /// The view to remember: where the camera is, or where it is going.
    pub(super) fn resting_camera(&self) -> Camera {
        self.glide.filter(|g| g.shown == self.camera).map_or(self.camera, |g| g.to)
    }

    pub fn active_wire(&self) -> Option<&WireDragState> {
        if let Some(DragGesture::Wire(w)) = &self.drag {
            return Some(w);
        }
        self.preview_wire_override.as_ref()
    }

    /// Starts a keyboard 2-step wiring session from `from_node`'s output ports (supporting nodes
    /// with multiple outputs such as `core.talk_ai`'s audio + text ports).
    /// Returns `false` if `from_node` has no output port or no compatible input port exists.
    pub fn start_keyboard_wire(&mut self, from_node_id: &str, project: &Project) -> bool {
        let Some(from_node) = project.graph.nodes.iter().find(|n| n.id == from_node_id) else {
            return false;
        };
        let (_, out_ports) = ports_for_node(from_node);
        if out_ports.is_empty() {
            return false;
        }
        let order = project.graph.logical_order();
        let mut candidates = Vec::new();
        for out_port in out_ports {
            for id in &order {
                if id == from_node_id || project.graph.is_reachable(id, from_node_id) {
                    continue;
                }
                if let Some(target) = project.graph.nodes.iter().find(|n| &n.id == id) {
                    let (in_ports, _) = ports_for_node(target);
                    for inp in in_ports {
                        if inp.kind == out_port.kind {
                            candidates.push(KeyboardWireCandidate {
                                from_port: out_port.id.to_owned(),
                                port_kind: out_port.kind,
                                to_node: target.id.clone(),
                                to_port: inp.id.to_owned(),
                            });
                        }
                    }
                }
            }
        }
        if candidates.is_empty() {
            return false;
        }
        self.keyboard_wire = Some(KeyboardWireState {
            from_node: from_node_id.to_owned(),
            candidates,
            candidate_index: 0,
            focus_armed: true,
        });
        self.request_focus_node(from_node_id.to_owned());
        true
    }

    /// Handles keyboard input for active 2-step keyboard wiring when the canvas/node owns focus.
    /// Returns `true` when keyboard wiring consumed the input on this frame.
    fn handle_keyboard_wire_input(
        &mut self,
        ui: &mut Ui<'_>,
        can_edit_graph: bool,
        canvas_focused: bool,
        events: &mut Vec<CanvasEvent>,
    ) -> bool {
        if self.keyboard_wire.is_none() || !ui.input().preedit.is_empty() {
            return false;
        }
        if !can_edit_graph {
            // A modal or lock took over: cancel keyboard wiring without stealing modal keys.
            self.keyboard_wire = None;
            return false;
        }
        if canvas_focused {
            if let Some(kw) = self.keyboard_wire.as_mut() {
                kw.focus_armed = false;
            }
        } else {
            // Focus is elsewhere (e.g. plan name field or toolbar): cancel once focus handoff passed
            // and never steal keys from another focused widget.
            let armed = self.keyboard_wire.as_ref().is_some_and(|kw| kw.focus_armed);
            if !armed {
                self.keyboard_wire = None;
            }
            return false;
        }
        if ui.take_key(Key::Escape) {
            self.keyboard_wire = None;
            return true;
        }
        if ui.take_key(Key::Right) || ui.take_key(Key::Down) || ui.take_key(Key::Tab) {
            if let Some(kw) = self.keyboard_wire.as_mut()
                && !kw.candidates.is_empty()
            {
                kw.candidate_index = (kw.candidate_index + 1) % kw.candidates.len();
            }
            return true;
        }
        if ui.take_key(Key::Left) || ui.take_key(Key::Up) {
            if let Some(kw) = self.keyboard_wire.as_mut()
                && !kw.candidates.is_empty()
            {
                kw.candidate_index = if kw.candidate_index == 0 {
                    kw.candidates.len() - 1
                } else {
                    kw.candidate_index - 1
                };
            }
            return true;
        }
        if ui.take_key(Key::Enter) || ui.take_key(Key::Space) {
            if let Some(kw) = self.keyboard_wire.take()
                && let Some(cand) = kw.candidates.get(kw.candidate_index)
            {
                events.push(CanvasEvent::ConnectPorts {
                    from_node: kw.from_node,
                    from_port: cand.from_port.clone(),
                    to_node: cand.to_node.clone(),
                    to_port: cand.to_port.clone(),
                });
            }
            return true;
        }
        false
    }

    fn over_panel(&self, (x, y): (f32, f32)) -> bool {
        self.notice_rects.into_iter().chain([self.overlay_rect]).flatten().any(|r| r.contains(x, y))
    }

    /// The view after this wheel step or pinch. The view commands pass both to the canvas.
    fn scrolled_view(&self, ui: &mut Ui<'_>, background: &Response, wheel_zoom: bool) -> Option<Camera> {
        let viewport = background.rect();
        let pinch = ui.pinch_on(background).or_else(|| {
            let mut pinch = ui.input().pinch.filter(|p| self.tools_rect.is_some_and(|r| r.contains(p.center.0, p.center.1)))?;
            pinch.center = (pinch.center.0 - viewport.x, pinch.center.1 - viewport.y);
            Some(pinch)
        });
        let input = ui.input();
        if self.input_blocked || input.pointer.is_some_and(|at| self.over_panel(at)) {
            return None;
        }
        let mut next = self.camera;
        if let Some(pinch) = pinch {
            next.zoom_at(pinch.center.0, pinch.center.1, next.zoom * pinch.factor);
        }
        if let Some((x, y)) = input.pointer
            && viewport.contains(x, y)
            && (input.scroll.abs() > f32::EPSILON || input.scroll_x.abs() > f32::EPSILON)
        {
            if wheel_zoom || input.command {
                let factor = (-input.scroll / 240.0).clamp(-0.5, 0.5).exp();
                next.zoom_at(x - viewport.x, y - viewport.y, next.zoom * factor);
            } else {
                next.pan_x = (next.pan_x - input.scroll_x).clamp(-PAN_LIMIT, PAN_LIMIT);
                next.pan_y = (next.pan_y - input.scroll).clamp(-PAN_LIMIT, PAN_LIMIT);
            }
        }
        (next != self.camera).then_some(next)
    }

    /// Renders either the full 2D zoom/pan canvas or the <= 620px vertical lane view.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        project: &Project,
        catalog: &[NodeMeta],
        selected_id: Option<&str>,
        wheel_zoom: bool,
        can_edit_graph: bool,
        vertical_mode: bool,
        wires_still: bool,
        mut settings: CardSettings<'_>,
    ) -> Vec<CanvasEvent> {
        let mut events = Vec::new();
        self.entry = None;
        self.hint = None;
        // Ensure roving Tab stop always points to an existing node.
        if self
            .roving_focus_id
            .as_deref()
            .is_none_or(|id| !catalog.iter().any(|m| m.id == id))
        {
            self.roving_focus_id = selected_id
                .map(str::to_owned)
                .or_else(|| catalog.first().map(|m| m.id.clone()));
        }
        // Clear stale selected / hovered edge if removed.
        if let Some(sel) = &self.selected_edge {
            let exists = project.graph.edges.iter().any(|e| EdgeKey::from_edge(e) == *sel);
            if !exists {
                self.selected_edge = None;
            }
        }
        if let Some(hov) = &self.hovered_edge {
            let exists = project.graph.edges.iter().any(|e| EdgeKey::from_edge(e) == *hov);
            if !exists {
                self.hovered_edge = None;
            }
        }

        if vertical_mode {
            // Finalize any active wide-mode drag and clear wide-only placement
            // overlays so shrinking the window never strands banners or blocks Undo/Redo.
            if let Some(DragGesture::Node { id, start_xy, preview: Some(to_xy), .. }) = self.drag.take()
                && can_edit_graph
            {
                events.push(CanvasEvent::CommitNodeMove { id, from_xy: start_xy, to_xy });
            }
            if self.placing_kind.take().is_some() {
                self.placing_label = None;
                events.push(CanvasEvent::CancelPlacement);
            }
            if self.inline_rename.as_ref().is_some_and(|edit| !catalog.iter().any(|n| n.id == edit.node_id)) {
                self.inline_rename = None;
            }
            self.show_vertical(ui, theme, project, catalog, selected_id, can_edit_graph, &mut events);
            return events;
        }

        // Resolve this frame's pointer before building either cards or wire endpoints.
        // Only the node being moved or resized needs a copy. Release commits one edit.
        let camera = self.camera;
        let viewport = self.viewport;
        let snap_at = |raw, size, except: Option<&str>| {
            let others = project.graph.nodes.iter()
                .filter(|n| Some(n.id.as_str()) != except)
                .map(|n| self.card(n))
                .filter(|r| {
                    let (x, y) = camera.graph_to_local(r.x, r.y);
                    x < viewport.w && y < viewport.h && x + r.w * camera.zoom > 0. && y + r.h * camera.zoom > 0.
                });
            snap::position(raw, size, others, camera.zoom, ui.input().shift)
        };
        let mut position = None;
        let mut moving = None;
        if let Some((px, py)) = ui.input().pointer
            && let Some(kind) = &self.placing_kind
            && viewport.contains(px, py)
        {
            let raw = camera.local_to_graph(px - viewport.x, py - viewport.y);
            position = Some(snap_at(raw, node_card_size(kind), None));
        } else if let Some(DragGesture::Node { id, start_pointer, start_xy, preview, .. }) = &self.drag
            && can_edit_graph && !self.input_blocked
            && let Some(node) = project.graph.nodes.iter().find(|n| &n.id == id)
        {
            if let Some((px, py)) = ui.input().pointer {
                let (dx, dy) = (px - start_pointer.0, py - start_pointer.1);
                if preview.is_some() || dx.hypot(dy) > 4. {
                    let card = self.card(node);
                    let raw = (start_xy[0] as f32 + dx / camera.zoom, start_xy[1] as f32 + dy / camera.zoom);
                    position = Some(snap_at(raw, (card.w, card.h), Some(id)));
                }
            }
            if let Some(xy) = position.map(|p| p.xy).or(*preview) {
                let mut shown = node.clone();
                shown.xy = xy;
                moving = Some(shown);
            }
        }
        let mut nodes_by_id: HashMap<&str, &GraphNode> =
            project.graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut resized;
        if let Some(DragGesture::Resize { id, width, .. }) = &self.drag
            && let Some(node) = nodes_by_id.get_mut(id.as_str())
        {
            resized = (**node).clone();
            resized.set_card_width(*width);
            *node = &resized;
        } else if let Some(node) = &moving {
            nodes_by_id.insert(&node.id, node);
        }
        let meta_by_id: HashMap<&str, &NodeMeta> =
            catalog.iter().map(|m| (m.id.as_str(), m)).collect();

        let palette = theme.palette;
        // Cancel before computing the preview, even if Escape and release share a frame.
        if matches!(self.drag, Some(DragGesture::Wire(_))) && ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
            self.drag = Some(DragGesture::CancelledWire);
        }
        let active_wire = self.active_wire().cloned();
        let kb_wire = self.keyboard_wire.clone();
        let placing_kind = self.placing_kind.clone();
        let placing_label = self.placing_label.clone();

        // Resolve live add/replace preview target while dragging a wire or using keyboard wiring.
        let wire_covers = [self.notice_rects.as_slice(), &[self.overlay_rect, self.tools_rect]].concat();
        let wire_preview = if let Some(w) = &active_wire {
            find_nearest_compatible_port_visible(
                &nodes_by_id,
                w,
                WIRE_SNAP_RADIUS,
                camera,
                self.viewport,
                &wire_covers,
            )
            .map(|(target_node, target_port)| {
                let (from_node, from_port, to_node, to_port) = match w.from_dir {
                    PortDirection::Out => (w.from_node.clone(), w.from_port.clone(), target_node, target_port),
                    PortDirection::In => (target_node, target_port, w.from_node.clone(), w.from_port.clone()),
                };
                let mode = classify_wire_preview(&project.graph, &from_node, &from_port, &to_node, &to_port);
                WirePreviewTarget { from_node, from_port, to_node, to_port, mode }
            })
        } else if let Some(kw) = &kb_wire {
            kw.current().map(|cand| {
                let mode = classify_wire_preview(
                    &project.graph,
                    &kw.from_node,
                    &cand.from_port,
                    &cand.to_node,
                    &cand.to_port,
                );
                WirePreviewTarget {
                    from_node: kw.from_node.clone(),
                    from_port: cand.from_port.clone(),
                    to_node: cand.to_node.clone(),
                    to_port: cand.to_port.clone(),
                    mode,
                }
            })
        } else {
            None
        };
        self.wire_preview = wire_preview.clone();

        // Compute fanned edge geometry, hover/selection highlighting, sibling dimming, and replace preview.
        let edges_snapshot = build_painted_edges(
            &project.graph.edges,
            &nodes_by_id,
            &meta_by_id,
            selected_id,
            self.selected_edge.as_ref(),
            self.hovered_edge.as_ref(),
            wire_preview.as_ref(),
            wires_still,
            theme,
        );
        let animate_edges = self.animate_active_edges && theme.motion.continuous_enabled(ui);
        let any_flowing = animate_edges
            && !wires_still
            && edges_snapshot.iter().any(|e| e.flowing);
        let dash_phase = if any_flowing {
            ui.request_repaint();
            (ui.elapsed().as_secs_f32() * FLOW_SPEED_PX_PER_SEC) % 16.0
        } else {
            0.0
        };

        let marquee_rect = match &self.drag {
            Some(DragGesture::Marquee { start_local, current_local }) => {
                let x = start_local.0.min(current_local.0);
                let y = start_local.1.min(current_local.1);
                let w = (current_local.0 - start_local.0).abs();
                let h = (current_local.1 - start_local.1).abs();
                Some(Rect::new(x, y, w, h))
            }
            _ => None,
        };

        // Precompute temporary wire endpoints (from pointer drag or keyboard 2-step wiring)
        // plus optional add/replace badge near the snapped target port.
        let temp_wire_preview: Option<((f32, f32), (f32, f32), Color, Option<(WirePreviewMode, (f32, f32))>)> =
            if let Some(w) = &active_wire {
                nodes_by_id
                    .get(w.from_node.as_str())
                    .and_then(|n| port_graph_position(n, w.from_dir, &w.from_port))
                    .map(|start| {
                        let color = port_kind_color(w.port_kind, theme);
                        let snapped_end = wire_preview.as_ref().and_then(|tp| match w.from_dir {
                            PortDirection::Out => nodes_by_id
                                .get(tp.to_node.as_str())
                                .and_then(|n| port_graph_position(n, PortDirection::In, &tp.to_port)),
                            PortDirection::In => nodes_by_id
                                .get(tp.from_node.as_str())
                                .and_then(|n| port_graph_position(n, PortDirection::Out, &tp.from_port)),
                        });
                        let end = snapped_end.unwrap_or(w.current_graph);
                        let badge = wire_preview.as_ref().and_then(|tp| {
                            (!matches!(tp.mode, WirePreviewMode::Connect)).then_some((tp.mode, end))
                        });
                        match w.from_dir {
                            PortDirection::Out => (start, end, color, badge),
                            PortDirection::In => (end, start, color, badge),
                        }
                    })
            } else if let Some(kw) = &kb_wire {
                kw.candidates.get(kw.candidate_index).and_then(|cand| {
                    let start = nodes_by_id
                        .get(kw.from_node.as_str())
                        .and_then(|n| port_graph_position(n, PortDirection::Out, &cand.from_port))?;
                    let end = nodes_by_id
                        .get(cand.to_node.as_str())
                        .and_then(|n| port_graph_position(n, PortDirection::In, &cand.to_port))?;
                    let badge = wire_preview.as_ref().and_then(|tp| {
                        (!matches!(tp.mode, WirePreviewMode::Connect)).then_some((tp.mode, end))
                    });
                    Some((start, end, port_kind_color(cand.port_kind, theme), badge))
                })
            } else {
                None
            };

        let badge_layout = wire_preview.as_ref().filter(|tp| tp.mode != WirePreviewMode::Connect).and_then(|tp| {
            let anchor = if active_wire.as_ref().is_some_and(|w| w.from_dir == PortDirection::In) { &tp.from_node } else { &tp.to_node };
            let local = |node: &GraphNode| {
                let r = self.card(node);
                let (x, y) = camera.graph_to_local(r.x, r.y);
                Rect::new(x, y, r.w * camera.zoom, r.h * camera.zoom)
            };
            let card = local(nodes_by_id.get(anchor.as_str())?);
            let name = &meta_by_id.get(anchor.as_str())?.title;
            let mut occupied: Vec<_> = project.graph.nodes.iter().map(local).collect();
            occupied.extend(wire_covers.iter().flatten().map(|r| Rect::new(r.x - self.viewport.x, r.y - self.viewport.y, r.w, r.h)));
            let drawer = self.overlay_rect.map(|r| Rect::new(r.x - self.viewport.x, r.y - self.viewport.y, r.w, r.h));
            Some(BadgeLayout { card, occupied, drawer, name })
        });
        let ghost_preview = placing_kind.as_ref().and_then(|kind| {
            let [gx, gy] = position?.xy;
            let (lx, ly) = camera.graph_to_local(gx as f32, gy as f32);
            let (glyph, color) = kind_visual(kind, theme);
            let (in_p, out_p) = ports_for_kind(kind);
            let label = placing_label
                .clone()
                .unwrap_or_else(|| ghost_name(ui, card_name_size(theme, camera.zoom), kind));
            Some((lx, ly, label, glyph, color, in_p.len(), out_p.len()))
        });
        let mut ghost_theme = *theme;
        ghost_theme.typography.subheading = card_name_size(theme, camera.zoom);

        let (_, outer_resp) = ui
            .stack()
            .fill()
            .overflow_hidden()
            .bg(super::graph_ground(theme))
            .rounded(theme.radii.group)
            .children_with_response(|ui| {
                self.background.paint(ui, self.viewport, super::graph_ground(theme));
                // Layer 1: Background grid + viewport-culled cubic Bezier edges + temporary wire + marquee.
                const CANVAS_KEYS: [Key; 10] = [
    Key::F2,
                    Key::Delete,
                    Key::Backspace,
                    Key::Escape,
                    Key::Enter,
                    Key::Space,
                    Key::Up,
                    Key::Down,
                    Key::Left,
                    Key::Right,
                ];
                let canvas_needs_keys = self.selected_edge.is_some()
                    || !self.multi_selected.is_empty()
                    || self.keyboard_wire.is_some()
                    || self.pending_canvas_focus;
                let mut bg_canvas = ui
                    .canvas(Sizing::FILL, Sizing::FILL)
                    .track_pointer()
                    .aria_label(tr!(ng::CANVAS_LABEL));
                if canvas_needs_keys {
                    bg_canvas = bg_canvas.keys(&CANVAS_KEYS);
                }
                // CPUI may draw only once for a wheel step, including one it routes as a pinch.
                // Resolve it before painting the grid, wires and cards. A menu or a list over a
                // card needs the hit test below before we know whether the canvas gets the wheel.
                let bg_resp = bg_canvas.paint(|_| {});
                let mut pending_view = self.scrolled_view(ui, &bg_resp, wheel_zoom);
                if let Some(next) = pending_view
                    && (bg_resp.hovered() || !(settings.state.any_open() || self.menu_open))
                    && self.placing_kind.is_none() && self.keyboard_wire.is_none() && self.drag.is_none()
                    && !ui.input().pressed && !ui.input().middle_pressed
                {
                    self.camera = next;
                    events.push(CanvasEvent::CameraChanged);
                    pending_view = None;
                }
                let camera = self.camera;
                let wallpaper = self.background.visible();

                // Keep the large grid canvas unchanged while moving a card. Otherwise
                // one moving endpoint invalidates all the pixels under every other card.
                let follows = |edge: &PaintedEdge| moving.as_ref().is_some_and(|n| {
                    edge.key.from_node == n.id || edge.key.to_node == n.id
                });
                ui.canvas(Sizing::FILL, Sizing::FILL).pointer_events_none().paint(|p| {
                    let (vw, vh) = p.size();
                    paint_dot_grid(p, vw, vh, camera, palette.border);
                    for pe in edges_snapshot.iter().filter(|e| !follows(e) && !e.selected && !e.hovered)
                        .chain(edges_snapshot.iter().filter(|e| !follows(e) && e.hovered && !e.selected))
                        .chain(edges_snapshot.iter().filter(|e| !follows(e) && e.selected))
                    {
                        paint_edge(p, pe, camera, vw, vh, dash_phase, animate_edges, wallpaper, palette.state_failed, palette.state_warning);
                    }
                });
                if moving.is_some() {
                    for edge in edges_snapshot.iter().filter(|e| follows(e)) {
                        if let Some(area) = edge_bounds(edge, camera, viewport) {
                            let local = Camera { pan_x: camera.pan_x - area.x, pan_y: camera.pan_y - area.y, ..camera };
                            ui.stack().absolute().left(area.x).top(area.y).w(area.w).h(area.h).children(|ui| {
                                ui.canvas(area.w, area.h).pointer_events_none().paint(|p| {
                                    paint_edge(p, edge, local, area.w, area.h, dash_phase, animate_edges, wallpaper, palette.state_failed, palette.state_warning);
                                });
                            });
                        }
                    }
                }
                if self.pending_canvas_focus {
                    ui.focus(&bg_resp);
                    self.pending_canvas_focus = false;
                }

                // Layer 2: CPUI 0.4.0 subtree scale/translate container hosting individual
                // variable-height 3-tier focusable node widgets (Decision 366 Q5).
                let vw = self.viewport.w.max(bg_resp.rect().w);
                let vh = self.viewport.h.max(bg_resp.rect().h);

                let mut node_resps: Vec<(String, Response)> = Vec::with_capacity(catalog.len());
                // An opened card reaches over the cards below it, so it is drawn after them.
                let mut cards: Vec<&NodeMeta> = catalog.iter().collect();
                if settings.state.any_open() {
                    cards.sort_by_key(|meta| settings.state.drawn_last(&meta.id));
                }
                let mut used = RowsUse::default();

                ui.stack()
                    .fill()
                    .overflow_hidden()
                    .scale(camera.zoom.max(CARD_ZOOM_MIN))
                    .translate(camera.pan_x, camera.pan_y)
                    .children(|ui| {
                        for meta in cards {
                            let Some(node) = nodes_by_id.get(meta.id.as_str()).copied() else {
                                continue;
                            };
                            let is_selected = selected_id == Some(meta.id.as_str());
                            let is_multi = self.multi_selected.contains(&meta.id);
                            let is_roving = self.roving_focus_id.as_deref() == Some(meta.id.as_str());
                            let is_pending_focus = self.pending_focus.as_deref() == Some(meta.id.as_str());
                            let card = self.card(node);

                            // Viewport culling using exact variable card height.
                            if vw > 1.0 && vh > 1.0 && !is_selected && !is_roving && !is_pending_focus {
                                let (lx, ly) = camera.graph_to_local(card.x, card.y);
                                let sw = card.w * camera.zoom;
                                let sh = card.h * camera.zoom;
                                if lx + sw < -CULL_MARGIN
                                    || ly + sh < -CULL_MARGIN
                                    || lx > vw + CULL_MARGIN
                                    || ly > vh + CULL_MARGIN
                                {
                                    continue;
                                }
                            }

                            let mut actions = Vec::new();
                            let (resp, rows, toggled) = ui.key(("ng-node", meta.id.as_str()), |ui| {
                                render_node_widget(
                                    ui,
                                    theme,
                                    project,
                                    node,
                                    meta,
                                    catalog,
                                    &mut settings,
                                    &mut actions,
                                    &mut self.hint,
                                    is_selected,
                                    is_multi,
                                    is_roving,
                                    camera.zoom,
                                    active_wire.as_ref(),
                                    kb_wire.as_ref(),
                                    wire_preview.as_ref(),
                                )
                            });
                            if is_pending_focus {
                                ui.focus(&resp);
                                self.pending_focus = None;
                            }
                            if is_roving {
                                self.entry = Some(resp);
                            }
                            events.extend(actions.into_iter().map(CanvasEvent::Setting));
                            used.hovered |= rows.hovered;
                            if rows.focused {
                                self.roving_focus_id = Some(meta.id.clone());
                            }
                            if rows.leave {
                                self.request_focus_node(meta.id.clone());
                            }
                            if rows.all {
                                self.multi_selected.clear();
                                events.push(CanvasEvent::SelectNode { id: meta.id.clone(), focus_inspector: true });
                            }
                            if toggled {
                                self.roving_focus_id = Some(meta.id.clone());
                                self.handle_pressed = ui.input().pointer.filter(|_| !rows.keyed).map(|at| (at, ui.elapsed()));
                                let opened = settings.state.toggle_open(&meta.id);
                                self.taller = settings.state.heights(catalog, theme);
                                // A pointer press leaves the view alone. For keyboard entry, pan
                                // alone cannot reveal both ends of a card taller than the canvas.
                                if opened && rows.keyed {
                                    let height = self.card(node).h;
                                    if vh > 1.0 && height * camera.zoom > vh {
                                        self.camera.zoom_at(vw * 0.5, vh * 0.5, vh / height);
                                        events.push(CanvasEvent::CameraChanged);
                                    }
                                    events.push(CanvasEvent::FocusNode(meta.id.clone()));
                                }
                                ui.request_repaint();
                            }
                            node_resps.push((meta.id.clone(), resp));
                        }
                    });

                // Layer 2.5: Foreground overlay for active wire drag, placement ghost card,
                // and marquee box so dragged wires are NEVER hidden beneath node cards.
                let mut over_preview = false;
                if temp_wire_preview.is_some() || position.is_some() || marquee_rect.is_some() {
                    let badge_theme = *theme;
                    if let Some((lx, ly, ref title, glyph, color, in_c, out_c)) = ghost_preview {
                        let pad = 8.;
                        let w = CARD_WIDTH * camera.zoom + 2. * pad;
                        let h = card_height(in_c, out_c) * camera.zoom + 2. * pad;
                        ui.stack().absolute().left(lx - pad).top(ly - pad).w(w).h(h).children(|ui| {
                            ui.canvas(w, h).pointer_events_none().paint(|p| {
                                let size = camera.zoom * if camera.zoom >= LOD_DETAIL_THRESHOLD { 1.1 } else { 1.5 };
                                paint_compact_ghost_card(
                                    p,
                                    &ghost_theme,
                                    (pad, pad),
                                    camera.zoom,
                                    title,
                                    |p, center, color| super::card_frame::draw_kind_icon_zoomed(p, glyph, center, size, color),
                                    color,
                                    in_c,
                                    out_c,
                                );
                            });
                        });
                    }
                    if let Some(pos) = position {
                        pos.paint(ui, camera, viewport, palette.primary);
                    }
                    // The preview covers the canvas, including any open settings. Track
                    // motion here and count its hover as canvas input, not a popup.
                    let snap_from = wire_preview.is_some() || active_wire.as_ref().is_some_and(|w| w.from_dir == PortDirection::Out);
                    let snap_to = wire_preview.is_some() || active_wire.as_ref().is_some_and(|w| w.from_dir == PortDirection::In);
                    let overlay = ui.canvas(Sizing::FILL, Sizing::FILL).track_pointer().paint(|p| {
                        if let Some((from_g, to_g, color, badge)) = temp_wire_preview {
                            // The overlay sits above the ports. Stop at their rims, leaving the free end at the pointer.
                            let mut from = from_g;
                            let mut to = to_g;
                            if snap_from { from.0 += PORT_RADIUS_COMPATIBLE; }
                            if snap_to { to.0 -= PORT_RADIUS_COMPATIBLE; }
                            paint_temp_wire(p, from, to, color, camera);
                            if let (Some((mode, at_g)), Some(layout)) = (badge, &badge_layout) {
                                let (x, _) = camera.graph_to_local(at_g.0, at_g.1);
                                paint_wire_preview_badge(p, &badge_theme, mode, x, layout);
                            }
                        }
                        if let Some(mr) = marquee_rect {
                            p.rect(mr, palette.primary.alpha(0.14));
                            let mut border = Path::new();
                            border
                                .move_to(mr.x, mr.y)
                                .line_to(mr.x + mr.w, mr.y)
                                .line_to(mr.x + mr.w, mr.y + mr.h)
                                .line_to(mr.x, mr.y + mr.h)
                                .close();
                            p.stroke_path(&border, StrokeStyle::new(1.2), palette.primary.alpha(0.8));
                        }
                    });
                    over_preview = overlay.hovered();
                }

                self.shield_from_second_press(ui);

                // Layer 3: Inline rename text_input overlay positioned over the edited card's title.
                self.render_inline_rename(ui, &nodes_by_id, can_edit_graph, &mut events);

                // The list of a field, and a menu, open over the graph. What is done there is not for
                // the graph.
                let menu_open = std::mem::take(&mut self.menu_open);
                let covered = (settings.state.any_open() || menu_open) && self.drag.is_none() && self.inline_rename.is_none()
                    && !(over_preview || used.hovered || bg_resp.hovered() || node_resps.iter().any(|(_, resp)| resp.hovered()));
                self.handle_interactions(
                    ui,
                    covered,
                    position.map(|p| p.xy),
                    &bg_resp,
                    &node_resps,
                    &nodes_by_id,
                    &edges_snapshot,
                    catalog,
                    selected_id,
                    pending_view,
                    can_edit_graph,
                    &mut events,
                );
            });

        self.viewport = outer_resp.rect();
        events
    }

    /// The handle of the settings goes down and up with them. A second press at once was meant for it,
    /// and not for what has come to stand in its place: a field, or the canvas, where two presses add
    /// a node.
    fn shield_from_second_press(&mut self, ui: &mut Ui<'_>) {
        let Some(((x, y), at)) = self.handle_pressed else {
            return;
        };
        let Some(left) = SECOND_PRESS.checked_sub(ui.elapsed().saturating_sub(at)).filter(|left| !left.is_zero()) else {
            self.handle_pressed = None;
            return;
        };
        let (left_edge, top) = (x - self.viewport.x - SHIELD * 0.5, y - self.viewport.y - SHIELD * 0.5);
        ui.column().absolute().left(left_edge).top(top).children(|ui| {
            ui.canvas(SHIELD, SHIELD).paint(|_| {});
        });
        ui.request_repaint_after(left);
    }

    fn render_inline_rename(
        &mut self,
        ui: &mut Ui<'_>,
        nodes_by_id: &HashMap<&str, &GraphNode>,
        can_edit_graph: bool,
        events: &mut Vec<CanvasEvent>,
    ) {
        let Some(rename) = self.inline_rename.as_mut() else {
            return;
        };
        let Some(node) = nodes_by_id.get(rename.node_id.as_str()) else {
            self.inline_rename = None;
            return;
        };
        let (lx, ly) = self
            .camera
            .graph_to_local(node.xy[0] as f32 + TITLE_X, node.xy[1] as f32 + TITLE_Y);
        let w = ((TITLE_W + node.card_width() as f32 - CARD_WIDTH) * self.camera.zoom).max(110.0);
        ui.column().absolute().left(lx).top(ly).w(w).children(|ui| {
            self.rename_field(ui, can_edit_graph, events);
        });
    }

    fn rename_field(&mut self, ui: &mut Ui<'_>, can_edit_graph: bool, events: &mut Vec<CanvasEvent>) {
        let Some(rename) = self.inline_rename.as_mut() else { return };
        let mut commit = false;
        // The text input can lose focus on Escape. Catch it before that looks like a commit.
        let cancel = rename.was_focused && ui.input().preedit.is_empty() && ui.input().keys.contains(&Key::Escape);
        let resp = ui
            .text_input(&mut rename.text)
            .w_fill()
            .aria_label(tr!(ng::stage2::INLINE_RENAME_ARIA))
            .response();
        if rename.needs_focus {
            ui.focus(&resp);
            rename.needs_focus = false;
        }
        if resp.focused() {
            rename.was_focused = true;
        } else if rename.was_focused {
            commit = true;
        }
        if resp.submitted() && ui.input().preedit.is_empty() {
            commit = true;
        }

        if cancel {
            self.inline_rename = None;
        } else if commit {
            if let Some(done) = self.inline_rename.take()
                && can_edit_graph
            {
                let trimmed = done.text.trim();
                if !trimmed.is_empty() && trimmed != done.original {
                    events.push(CanvasEvent::CommitInlineRename {
                        id: done.node_id,
                        new_name: trimmed.to_owned(),
                    });
                }
            }
        }
    }

    /// <= 620px vertical list/flow layout keeping stable node IDs without mutating saved `xy`.
    #[allow(clippy::too_many_arguments)]
    fn show_vertical(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        project: &Project,
        catalog: &[NodeMeta],
        selected_id: Option<&str>,
        can_edit_graph: bool,
        events: &mut Vec<CanvasEvent>,
    ) {
        let lanes = [
            (NodeLane::Outgoing, ng::LANE_OUTGOING),
            (NodeLane::Incoming, ng::LANE_INCOMING),
            (NodeLane::Files, ng::LANE_FILES),
        ];
        let kw_target = self.keyboard_wire.as_ref().and_then(|kw| {
            let cand = kw.current()?;
            let node = project.graph.nodes.iter().find(|n| n.id == cand.to_node)?;
            let port_label = super::catalog::port_display_label(
                &node.kind,
                PortDirection::In,
                &cand.to_port,
                cand.port_kind,
            );
            Some((cand.to_node.clone(), port_label))
        });
        let mut row_resps: Vec<(String, Response)> = Vec::with_capacity(catalog.len());
        let area = ui
            .column()
            .fill()
            .bg(super::graph_ground(theme))
            .rounded(theme.radii.control)
            .children(|ui| {
                ui.scroll()
                    .fill()
                    .px(theme.spacing.small - super::GRAPH_LINE)
                    .py(theme.spacing.small)
                    .children_with_response(|ui| {
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-sm">
                                {
                            for (lane, heading_key) in lanes {
                                let lane_nodes: Vec<&NodeMeta> = catalog.iter().filter(|m| m.lane == lane).collect();
                                if lane_nodes.is_empty() {
                                    continue;
                                }
                                ui.text(heading_key.to_string())
                                    .text_size(theme.typography.description)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.palette.secondary_text);
                                for meta in lane_nodes {
                                    let is_selected = selected_id == Some(meta.id.as_str());
                                    let is_roving = self.roving_focus_id.as_deref() == Some(meta.id.as_str());
                                    let kw_port = kw_target
                                        .as_ref()
                                        .and_then(|(tid, plabel)| (tid == &meta.id).then_some(plabel.as_str()));
                                    let sep = astarot_i18n::keys::io_flow::LIST_SEPARATOR.to_string();
                                    let incoming_names: Vec<&str> = project
                                        .graph
                                        .edges
                                        .iter()
                                        .filter(|e| e.to[0] == meta.id)
                                        .filter_map(|e| catalog.iter().find(|m| m.id == e.from[0]).map(|m| m.title.as_str()))
                                        .collect();
                                    let incoming_text = (!incoming_names.is_empty()).then(|| {
                                        tr!(ng::multi_input::VERTICAL_INPUTS, list = incoming_names.join(&sep)).to_string()
                                    });
                                    let base_aria = node_aria_label(meta, is_selected);
                                    let mut aria = if let Some(plabel) = kw_port {
                                        format!("{base_aria} · → {plabel}")
                                    } else {
                                        base_aria
                                    };
                                    if let Some(inc) = &incoming_text {
                                        aria = format!("{aria}\n{inc}");
                                    }
                                    let short_status = &meta.status_line;
                                    let label = if let Some(plabel) = kw_port {
                                        format!("{:02}  {} · → {} · {}", meta.number, meta.title, plabel, short_status)
                                    } else {
                                        format!("{:02}  {} · {}", meta.number, meta.title, short_status)
                                    };
                                    let resp = ui.key(("ng-vnode", meta.id.as_str()), |ui| {
                                        let resp = ui.button(&label)
                                            .small()
                                            .when(is_selected || kw_port.is_some(), |b| b.primary())
                                            .when(!is_selected && kw_port.is_none(), |b| b.outline())
                                            .w_fill()
                                            .tab_stop(is_roving)
                                            .aria_label(&aria)
                                            .response();
                                        segal_cpui::tooltip(ui, theme, &resp, &aria);
                                        if let Some(inc) = &incoming_text {
                                            ui.text(inc)
                                                .w_fill()
                                                .ml(theme.spacing.small)
                                                .text_size(theme.typography.description)
                                                .text_color(theme.palette.description_text)
                                                .truncate();
                                        }
                                        resp
                                    });
                                    if self.inline_rename.as_ref().is_some_and(|edit| edit.node_id == meta.id) {
                                        self.rename_field(ui, can_edit_graph, events);
                                    }
                                    if self.pending_focus.as_deref() == Some(meta.id.as_str()) {
                                        ui.focus(&resp);
                                        self.pending_focus = None;
                                    }
                                    if is_roving {
                                        self.entry = Some(resp);
                                    }
                                    if resp.clicked() {
                                        self.roving_focus_id = Some(meta.id.clone());
                                        events.push(CanvasEvent::SelectNode {
                                            id: meta.id.clone(),
                                            focus_inspector: false,
                                        });
                                    }
                                    row_resps.push((meta.id.clone(), resp));
                                }
                            }
                                }
                            </col>
                        });
                    })
                    .1
            });
        let any_row_focused = row_resps.iter().any(|(_, r)| r.focused());
        let kw_consumed = self.handle_keyboard_wire_input(ui, can_edit_graph, any_row_focused, events);
        if !kw_consumed && ui.input().preedit.is_empty() {
            for (id, resp) in &row_resps {
                if resp.focused() {
                    self.handle_node_keyboard(ui, None, id, catalog, can_edit_graph, events);
                    if ui.input().text.contains('/') {
                        events.push(CanvasEvent::OpenSearch);
                    }
                }
            }
        }
        self.viewport = area.rect();
    }

    /// Whether the pointer, `at` in the window, is where a card is taken hold of: on its header, but
    /// for the switch and the edge that changes its width.
    fn over_name(&self, at: (f32, f32), node_resps: &[(String, Response)], nodes_by_id: &HashMap<&str, &GraphNode>) -> bool {
        let Some(node) = node_resps.iter().find(|(_, resp)| resp.hovered()).and_then(|(id, _)| nodes_by_id.get(id.as_str())) else {
            return false;
        };
        let (gx, gy) = self.camera.local_to_graph(at.0 - self.viewport.x, at.1 - self.viewport.y);
        let (x, y) = (gx - node.xy[0] as f32, gy - node.xy[1] as f32);
        let width = node.card_width() as f32;
        (0.0..width - 9.0).contains(&x) && (0.0..CARD_HEADER_HEIGHT).contains(&y)
            && matches!(hit_test_at(width, x, y, 0, 0), CardHitZone::Title | CardHitZone::Body)
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_interactions(
        &mut self,
        ui: &mut Ui<'_>,
        covered: bool,
        position: Option<[i32; 2]>,
        bg_resp: &Response,
        node_resps: &[(String, Response)],
        nodes_by_id: &HashMap<&str, &GraphNode>,
        edges_snapshot: &[PaintedEdge],
        catalog: &[NodeMeta],
        selected_id: Option<&str>,
        pending_view: Option<Camera>,
        can_edit_graph: bool,
        events: &mut Vec<CanvasEvent>,
    ) {
        let viewport = bg_resp.rect();
        if viewport.w > 0.0 && viewport.h > 0.0 {
            self.viewport = viewport;
        }
        if self.input_blocked {
            self.drag = None;
            return;
        }
        let pointer = ui.input().pointer;
        let pointer_over_panel = covered || pointer.is_some_and(|at| self.over_panel(at));
        let tools_rect = self.tools_rect;
        let over_tools = |(x, y): (f32, f32)| tools_rect.is_some_and(|r| r.contains(x, y));
        let pointer_over_overlay = pointer_over_panel || pointer.is_some_and(over_tools);
        // The view commands take presses but, unlike a panel, leave the wheel to the canvas.
        let wheel_in_viewport =
            !pointer_over_panel && pointer.is_some_and(|(x, y)| viewport.contains(x, y));
        let pointer_in_viewport =
            !pointer_over_overlay && pointer.is_some_and(|(x, y)| viewport.contains(x, y));

        // Taking hold of the canvas ends a move of the camera, also where the press or the wheel
        // changes nothing else, such as a node's switch or the wheel at the largest zoom.
        let input = ui.input();
        let pressed = pointer_in_viewport && (input.pressed || input.middle_pressed);
        let scrolled = input.scroll != 0.0 || input.scroll_x != 0.0 || input.pinch.is_some();
        if (pressed || wheel_in_viewport && scrolled) && self.stop_glide() {
            events.push(CanvasEvent::CameraChanged);
        }

        // Update hovered edge for single-wire highlight & sibling dimming.
        let any_node_hovered = node_resps.iter().any(|(_, r)| r.hovered());
        if pointer_in_viewport && self.drag.is_none() && self.placing_kind.is_none() && !any_node_hovered
            && let Some((px, py)) = pointer
        {
            let next = hit_test_edges(edges_snapshot, self.camera, px - viewport.x, py - viewport.y);
            if self.hovered_edge != next {
                self.hovered_edge = next;
                ui.request_repaint();
            }
        } else if self.hovered_edge.take().is_some() {
            ui.request_repaint();
        }

        // Cursor feedback for placement mode and active drag gestures.
        if pointer_in_viewport {
            if self.placing_kind.is_some() {
                ui.set_cursor(CursorIcon::Crosshair);
            } else if matches!(self.drag, Some(DragGesture::Pan { .. } | DragGesture::Node { preview: Some(_), .. })) {
                ui.set_cursor(CursorIcon::Grabbing);
            } else if self.drag.is_none() && can_edit_graph && pointer.is_some_and(|at| self.over_name(at, node_resps, nodes_by_id)) {
                ui.set_cursor(CursorIcon::Grab);
            } else if self.drag.is_none() && self.hovered_edge.is_some() {
                ui.set_cursor(CursorIcon::Pointer);
            }
        }

        if let Some(DragGesture::Resize { id, origin, start, width }) = &mut self.drag {
            if !can_edit_graph || ui.take_key(Key::Escape) || ui.input().secondary {
                self.drag = None;
            } else {
                let next = pointer.map_or(*width, |(x, _)| {
                    (*start + ((x - *origin) / self.camera.zoom).round() as i32)
                        .clamp(GraphNode::MIN_WIDTH, GraphNode::MAX_WIDTH)
                });
                if ui.input().down {
                    if *width == next {
                        return;
                    }
                    *width = next;
                } else {
                    if next != *start {
                        events.push(CanvasEvent::ResizeNode { id: id.clone(), width: next });
                    }
                    self.drag = None;
                }
            }
            ui.request_repaint();
            return;
        }

        // 0. Placement mode click / right-click cancel / Escape cancel.
        if let Some(kind) = self.placing_kind.clone() {
            if ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
                self.placing_kind = None;
                self.placing_label = None;
                events.push(CanvasEvent::CancelPlacement);
                return;
            }
            if can_edit_graph && ui.input().preedit.is_empty() && ui.take_key(Key::Enter) {
                let bottom = nodes_by_id.values().map(|node| {
                    let card = self.card(node);
                    (card.y + card.h).ceil() as i32
                }).max().unwrap_or(40);
                // Never clamp onto a card at the coordinate limit. Leave placement active
                // so the user can choose another position or cancel it.
                if bottom <= 49_960 {
                    self.placing_kind = None;
                    self.placing_label = None;
                    events.push(CanvasEvent::PlaceNodeAt { kind, xy: [40, bottom + 40] });
                }
                return;
            }
            if pointer_in_viewport && ui.input().secondary {
                self.placing_kind = None;
                self.placing_label = None;
                events.push(CanvasEvent::CancelPlacement);
                return;
            }
            if can_edit_graph
                && pointer_in_viewport
                && ui.input().pressed
                && let Some(xy) = position
            {
                self.placing_kind = None;
                self.placing_label = None;
                events.push(CanvasEvent::PlaceNodeAt { kind, xy });
                return;
            }
            return;
        }

        // 0.5. Keyboard 2-step wiring owns keys ONLY when the canvas or a node has focus.
        let canvas_focused = bg_resp.focused() || node_resps.iter().any(|(_, r)| r.focused());
        if self.handle_keyboard_wire_input(ui, can_edit_graph, canvas_focused, events) {
            return;
        }

        // A menu, field or another gesture had first refusal of the wheel or pinch.
        if !pointer_over_panel && let Some(next) = pending_view {
            self.camera = next;
            events.push(CanvasEvent::CameraChanged);
            ui.request_repaint();
        }

        // 3. Keyboard navigation & Delete on focused node or selected edge.
        if self.inline_rename.is_none() && ui.input().preedit.is_empty() {
            let mut any_node_focused = false;
            for (id, resp) in node_resps {
                if resp.focused() {
                    any_node_focused = true;
                    self.roving_focus_id = Some(id.clone());
                    if can_edit_graph && ui.input().shift && let Some(node) = nodes_by_id.get(id.as_str()) {
                        let width = if ui.take_key(Key::Left) { Some(node.card_width() - 20) }
                            else if ui.take_key(Key::Right) { Some(node.card_width() + 20) }
                            else if ui.take_key(Key::Down) { Some(GraphNode::DEFAULT_WIDTH) } else { None };
                        if let Some(width) = width {
                            events.push(CanvasEvent::ResizeNode {id:id.clone(), width});
                            return;
                        }
                    }
                    self.handle_node_keyboard(ui, Some(resp), id, catalog, can_edit_graph, events);
                    self.handle_canvas_shortcuts(ui, selected_id, events);
                }
            }
            if !any_node_focused && bg_resp.focused() {
                self.handle_canvas_shortcuts(ui, selected_id, events);
            }
            let delete_owned_by_canvas = can_edit_graph && !any_node_focused && bg_resp.focused();
            if delete_owned_by_canvas
                && self.selected_edge.is_some()
                && (ui.take_key(Key::Delete) || ui.take_key(Key::Backspace))
            {
                if let Some(edge_key) = self.selected_edge.take() {
                    events.push(CanvasEvent::DeleteEdge(edge_key));
                }
            } else if delete_owned_by_canvas
                && !self.multi_selected.is_empty()
                && (ui.take_key(Key::Delete) || ui.take_key(Key::Backspace))
            {
                events.push(CanvasEvent::DeleteMultiSelected);
            }
        }

        // 3.5. Empty-canvas double-click opens Add Node dialog for immediate placement.
        if can_edit_graph
            && !pointer_over_overlay
            && self.drag.is_none()
            && self.inline_rename.is_none()
            && bg_resp.double_clicked()
            && let Some((px, py)) = pointer
        {
            let (gx, gy) = self.camera.local_to_graph(px - viewport.x, py - viewport.y);
            events.push(CanvasEvent::EmptyDoubleClick {
                xy: [snap_10(gx), snap_10(gy)],
            });
            return;
        }

        // 4. Start drag gestures:
        //    (a) Middle-button pan ALWAYS works anywhere in viewport — even over a node card!
        //    (b) Selected edge red × button click deletes edge immediately.
        //    (c) Node card press -> hit-test Port / Toggle / Title / Body.
        //    (d) Edge press -> selects edge & closes inspector.
        //    (e) Shift + empty press -> Marquee box multi-selection.
        //    (f) Empty press -> Pan.
        let mut handled_press = false;
        if self.drag.is_none() && pointer_in_viewport && ui.input().middle_pressed
            && let Some(ptr) = pointer
        {
            handled_press = true;
            self.drag = Some(DragGesture::Pan {
                start_pointer: ptr,
                start_pan: (self.camera.pan_x, self.camera.pan_y),
                moved: false,
                middle: true,
            });
        }

        // Check selected edge midpoint red × button before node/background presses.
        if !handled_press
            && can_edit_graph
            && !pointer_over_overlay
            && self.drag.is_none()
            && pointer_in_viewport
            && ui.input().pressed
            && let Some((px, py)) = pointer
            && let Some(sel_edge) = &self.selected_edge
        {
            let lx = px - viewport.x;
            let ly = py - viewport.y;
            if let Some(pe) = edges_snapshot.iter().find(|e| e.key == *sel_edge) {
                let (mx, my) = edge_midpoint_local(pe, self.camera);
                if (lx - mx).hypot(ly - my) <= 14.0 {
                    handled_press = true;
                    let key = sel_edge.clone();
                    self.selected_edge = None;
                    events.push(CanvasEvent::DeleteEdge(key));
                }
            }
        }

        if !handled_press && self.drag.is_none() && !pointer_over_overlay {
            for (id, resp) in node_resps {
                // A short click can arrive in one frame, with no held frame to start a drag.
                let tap = ui.input().pressed && ui.input().released && resp.clicked();
                if (resp.pressed() || tap)
                    && let Some(ptr) = pointer
                    && let Some(node) = nodes_by_id.get(id.as_str())
                {
                    let (gx, gy) = self.camera.local_to_graph(ptr.0 - viewport.x, ptr.1 - viewport.y);
                    let card_x = gx - node.xy[0] as f32;
                    let card_y = gy - node.xy[1] as f32;
                    let (in_ports, out_ports) = ports_for_node(node);
                    let start = node.card_width();
                    let zone = hit_test_at(start as f32, card_x, card_y, in_ports.len(), out_ports.len());
                    if tap && (!can_edit_graph || zone != CardHitZone::Toggle) {
                        continue;
                    }
                    handled_press = true;
                    self.selected_edge = None;
                    self.roving_focus_id = Some(id.clone());
                    if can_edit_graph && (card_x - start as f32).abs() <= 9. && !matches!(zone, CardHitZone::Port { .. }) {
                        self.drag = Some(DragGesture::Resize { id: id.clone(), origin: ptr.0, start, width: start });
                        return;
                    }
                    match zone {
                        CardHitZone::Port { dir, index } if can_edit_graph => {
                            let port_spec = match dir {
                                PortDirection::In => &in_ports[index],
                                PortDirection::Out => &out_ports[index],
                            };
                            self.drag = Some(DragGesture::Wire(WireDragState {
                                from_node: id.clone(),
                                from_port: port_spec.id.to_owned(),
                                from_dir: dir,
                                port_kind: port_spec.kind,
                                current_graph: (gx, gy),
                            }));
                        }
                        CardHitZone::Toggle if can_edit_graph => {
                            self.drag = Some(DragGesture::Switch { id: id.clone() });
                        }
                        CardHitZone::Title => {
                            self.drag = Some(DragGesture::Node {
                                id: id.clone(),
                                start_pointer: ptr,
                                start_xy: node.xy,
                                hit_title: true,
                                preview: None,
                            });
                        }
                        CardHitZone::Resize
                        | CardHitZone::Body
                        | CardHitZone::Port { .. }
                        | CardHitZone::Toggle => {
                            self.drag = Some(DragGesture::Node {
                                id: id.clone(),
                                start_pointer: ptr,
                                start_xy: node.xy,
                                hit_title: false,
                                preview: None,
                            });
                        }
                    }
                    break;
                }
            }
        }
        if !handled_press && self.drag.is_none() && !pointer_over_overlay && bg_resp.pressed()
            && let Some(ptr) = pointer
        {
            let lx = ptr.0 - viewport.x;
            let ly = ptr.1 - viewport.y;
            if let Some(hit_edge) = hit_test_edges(edges_snapshot, self.camera, lx, ly) {
                self.selected_edge = Some(hit_edge);
                self.multi_selected.clear();
                self.pending_canvas_focus = true;
                ui.focus(bg_resp);
                events.push(CanvasEvent::ClearSelection);
            } else if ui.input().shift {
                self.selected_edge = None;
                self.drag = Some(DragGesture::Marquee {
                    start_local: (lx, ly),
                    current_local: (lx, ly),
                });
            } else {
                self.drag = Some(DragGesture::Pan {
                    start_pointer: ptr,
                    start_pan: (self.camera.pan_x, self.camera.pan_y),
                    moved: false,
                    middle: false,
                });
            }
        }

        // 5. Continue or finish active drag gesture.
        if let Some(gesture) = self.drag.clone() {
            match gesture {
                DragGesture::CancelledWire => {
                    // CPUI keeps the source pressed until release. Do not start another gesture.
                    if !ui.input().down {
                        self.drag = None;
                    }
                    return;
                }
                DragGesture::Resize { .. } => return,
                DragGesture::Pan { start_pointer, start_pan, mut moved, middle } => {
                    let still_down = if middle { ui.input().middle_down } else { ui.input().down };
                    if let Some(ptr) = pointer {
                        let dx = ptr.0 - start_pointer.0;
                        let dy = ptr.1 - start_pointer.1;
                        if dx.hypot(dy) > 3.0 {
                            moved = true;
                        }
                        // The last movement can arrive together with the button release.
                        let released = if middle { ui.input().middle_released } else { ui.input().released };
                        if moved && (still_down || released) && !ui.input().cancel {
                            self.camera.pan_x = (start_pan.0 + dx).clamp(-PAN_LIMIT, PAN_LIMIT);
                            self.camera.pan_y = (start_pan.1 + dy).clamp(-PAN_LIMIT, PAN_LIMIT);
                            events.push(CanvasEvent::CameraChanged);
                        }
                    }
                    if still_down {
                        self.drag = Some(DragGesture::Pan { start_pointer, start_pan, moved, middle });
                    } else {
                        self.drag = None;
                        if !middle && !moved {
                            self.selected_edge = None;
                            self.multi_selected.clear();
                            events.push(CanvasEvent::ClearSelection);
                        }
                    }
                }
                DragGesture::Node { id, start_pointer, start_xy, hit_title, preview } => {
                    let target = position.or(preview);
                    if ui.input().down {
                        if preview.is_none() && target.is_some() {
                            events.push(CanvasEvent::BeginNodeMove { id: id.clone() });
                        }
                        self.drag = Some(DragGesture::Node { id, start_pointer, start_xy, hit_title, preview: target });
                    } else {
                        self.drag = None;
                        if let Some(target_xy) = target {
                            events.push(CanvasEvent::CommitNodeMove {
                                id,
                                from_xy: start_xy,
                                to_xy: target_xy,
                            });
                        } else if hit_title && can_edit_graph {
                            let current_title = catalog
                                .iter()
                                .find(|m| m.id == id)
                                .map(|m| m.title.clone())
                                .unwrap_or_default();
                            self.begin_rename(id, current_title);
                        } else {
                            self.multi_selected.clear();
                            events.push(CanvasEvent::SelectNode { id, focus_inspector: false });
                        }
                    }
                }
                DragGesture::Switch { id } => {
                    if !ui.input().down {
                        self.drag = None;
                        let clicked = node_resps.iter().any(|(node, resp)| *node == id && resp.clicked());
                        let on_switch = pointer.zip(nodes_by_id.get(id.as_str())).is_some_and(|((px, py), node)| {
                            let (gx, gy) = self.camera.local_to_graph(px - viewport.x, py - viewport.y);
                            let (card_x, card_y) = (gx - node.xy[0] as f32, gy - node.xy[1] as f32);
                            let (in_ports, out_ports) = ports_for_node(node);
                            hit_test_at(node.card_width() as f32, card_x, card_y, in_ports.len(), out_ports.len()) == CardHitZone::Toggle
                        });
                        if clicked && on_switch {
                            events.push(CanvasEvent::ToggleNode { id });
                        }
                    }
                }
                DragGesture::Wire(mut wire) => {
                    let still_down = ui.input().down;
                    if let Some((px, py)) = pointer {
                        wire.current_graph = self.camera.local_to_graph(px - viewport.x, py - viewport.y);
                    }
                    if still_down {
                        self.drag = Some(DragGesture::Wire(wire));
                    } else {
                        self.drag = None;
                        // Releasing while locked, over the overlay drawer, or outside the viewport
                        // cancels the wire preview instead of committing or triggering Link Release.
                        if can_edit_graph && pointer_in_viewport {
                            // Find nearest visible compatible port within magnetic snap radius
                            // (excluding ports outside the viewport or under what floats over it).
                            if let Some((target_node, target_port)) = find_nearest_compatible_port_visible(
                                nodes_by_id,
                                &wire,
                                WIRE_SNAP_RADIUS,
                                self.camera,
                                viewport,
                                &[self.notice_rects.as_slice(), &[self.overlay_rect, self.tools_rect]].concat(),
                            ) {
                                let (from_node, from_port, to_node, to_port) = match wire.from_dir {
                                    PortDirection::Out => (wire.from_node, wire.from_port, target_node, target_port),
                                    PortDirection::In => (target_node, target_port, wire.from_node, wire.from_port),
                                };
                                events.push(CanvasEvent::ConnectPorts {
                                    from_node,
                                    from_port,
                                    to_node,
                                    to_port,
                                });
                            } else {
                                // Link Release: dropped onto empty space inside the unobstructed canvas!
                                events.push(CanvasEvent::LinkRelease(LinkReleaseFilter {
                                    from_node: wire.from_node,
                                    from_port: wire.from_port,
                                    dragged_from: wire.from_dir,
                                    port_kind: wire.port_kind,
                                    drop_graph_xy: [
                                        snap_10(wire.current_graph.0),
                                        snap_10(wire.current_graph.1),
                                    ],
                                }));
                            }
                        }
                    }
                }
                DragGesture::Marquee { start_local, mut current_local } => {
                    let still_down = ui.input().down;
                    if let Some((px, py)) = pointer {
                        current_local = (px - viewport.x, py - viewport.y);
                    }
                    let rx0 = start_local.0.min(current_local.0);
                    let ry0 = start_local.1.min(current_local.1);
                    let rx1 = start_local.0.max(current_local.0);
                    let ry1 = start_local.1.max(current_local.1);
                    if still_down {
                        self.drag = Some(DragGesture::Marquee { start_local, current_local });
                    } else {
                        self.drag = None;
                        self.multi_selected.clear();
                        for node in nodes_by_id.values() {
                            let card = self.card(node);
                            let (nx0, ny0) = self.camera.graph_to_local(card.x, card.y);
                            let nx1 = nx0 + card.w * self.camera.zoom;
                            let ny1 = ny0 + card.h * self.camera.zoom;
                            if nx1 >= rx0 && nx0 <= rx1 && ny1 >= ry0 && ny0 <= ry1 {
                                self.multi_selected.insert(node.id.clone());
                            }
                        }
                        if !self.multi_selected.is_empty() {
                            self.pending_canvas_focus = true;
                            ui.focus(bg_resp);
                        }
                    }
                }
            }
        }
    }

    fn begin_rename(&mut self, node_id: String, text: String) {
        self.inline_rename = Some(InlineRenameState {
            node_id, original: text.clone(), text, needs_focus: true, was_focused: false,
        });
    }

    fn handle_node_keyboard(
        &mut self,
        ui: &mut Ui<'_>,
        canvas_resp: Option<&Response>,
        current_id: &str,
        catalog: &[NodeMeta],
        can_edit_graph: bool,
        events: &mut Vec<CanvasEvent>,
    ) {
        let Some(pos) = catalog.iter().position(|m| m.id == current_id) else {
            return;
        };
        let pressed = |ui: &mut Ui<'_>, key: Key| -> bool {
            if let Some(resp) = canvas_resp {
                ui.key_pressed_on(resp, key)
            } else {
                ui.take_key(key)
            }
        };
        if can_edit_graph && pressed(ui, Key::F2) {
            self.begin_rename(current_id.to_owned(), catalog[pos].title.clone());
        } else if pressed(ui, Key::Right) || pressed(ui, Key::Down) {
            if pos + 1 < catalog.len() {
                let next_id = catalog[pos + 1].id.clone();
                self.request_focus_node(next_id.clone());
                events.push(CanvasEvent::FocusNode(next_id));
            }
        } else if pressed(ui, Key::Left) || pressed(ui, Key::Up) {
            if pos > 0 {
                let prev_id = catalog[pos - 1].id.clone();
                self.request_focus_node(prev_id.clone());
                events.push(CanvasEvent::FocusNode(prev_id));
            }
        } else if pressed(ui, Key::Enter) || pressed(ui, Key::Space) {
            events.push(CanvasEvent::SelectNode {
                id: current_id.to_owned(),
                focus_inspector: true,
            });
        } else if can_edit_graph && (pressed(ui, Key::Delete) || pressed(ui, Key::Backspace)) {
            events.push(CanvasEvent::DeleteNode(current_id.to_owned()));
        } else if pressed(ui, Key::Escape) {
            events.push(CanvasEvent::CloseDrawer);
        }
    }

    /// Shows the words of the card in use. After the view commands and what else floats over the
    /// graph: what is declared later lies on top.
    pub(super) fn show_hint(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        if let Some((card, words)) = self.hint.take() {
            segal_cpui::tooltip(ui, theme, &card, words);
        }
    }

    fn handle_canvas_shortcuts(&self, ui: &mut Ui<'_>, selected_id: Option<&str>, events: &mut Vec<CanvasEvent>) {
        // Check character shortcuts (+, -, 0, /, ., c) without stealing IME input.
        let text = ui.input().text.clone();
        if text.contains('/') {
            events.push(CanvasEvent::OpenSearch);
        } else if text.contains('+') || text.contains('=') {
            events.push(CanvasEvent::ZoomIn);
        } else if text.contains('-') {
            events.push(CanvasEvent::ZoomOut);
        } else if text.contains('0') {
            events.push(CanvasEvent::FitView);
        } else if text.contains('.') && selected_id.is_some() {
            events.push(CanvasEvent::CenterSelection);
        } else if (text.contains('c') || text.contains('C'))
            && let Some(id) = selected_id.or(self.roving_focus_id.as_deref())
        {
            events.push(CanvasEvent::StartKeyboardWire(id.to_owned()));
        }
    }
}

/// Finds the nearest visible compatible target port within `max_radius` (graph px),
/// skipping candidates outside `viewport` or under one of `covers`.
fn find_nearest_compatible_port_visible(
    nodes_by_id: &HashMap<&str, &GraphNode>,
    wire: &WireDragState,
    max_radius: f32,
    camera: Camera,
    viewport: Rect,
    covers: &[Option<Rect>],
) -> Option<(String, String)> {
    let target_dir = match wire.from_dir {
        PortDirection::Out => PortDirection::In,
        PortDirection::In => PortDirection::Out,
    };
    let mut best: Option<(f32, String, String)> = None;
    for node in nodes_by_id.values() {
        if node.id == wire.from_node {
            continue;
        }
        let (in_ports, out_ports) = ports_for_node(node);
        let ports = match target_dir {
            PortDirection::In => in_ports,
            PortDirection::Out => out_ports,
        };
        for (idx, p) in ports.iter().enumerate() {
            if p.kind != wire.port_kind {
                continue;
            }
            let (lx, ly) = port_center_at(node.card_width() as f32, target_dir, idx);
            let gx = node.xy[0] as f32 + lx;
            let gy = node.xy[1] as f32 + ly;
            let (vx, vy) = camera.graph_to_local(gx, gy);
            let wx = viewport.x + vx;
            let wy = viewport.y + vy;
            if !viewport.contains(wx, wy)
                || covers.iter().flatten().any(|cover| cover.contains(wx, wy))
            {
                continue;
            }
            let dist = (wire.current_graph.0 - gx).hypot(wire.current_graph.1 - gy);
            if dist <= max_radius && best.as_ref().is_none_or(|(bd, ..)| dist < *bd) {
                best = Some((dist, node.id.clone(), p.id.to_owned()));
            }
        }
    }
    best.map(|(_, nid, pid)| (nid, pid))
}

/// Accessible label carrying number, name, destination, status line, confirm requirement, and selection.
pub fn node_aria_label(meta: &NodeMeta, selected: bool) -> String {
    let sel = if selected { ng::STATUS_SELECTED } else { ng::STATUS_NOT_SELECTED };
    let state_desc = if meta.needs_confirm && !meta.confirmed {
        format!("{} ({})", meta.status_line, ng::stage2::STATUS_CONFIRM_ARIA)
    } else {
        meta.status_line.clone()
    };
    tr!(
        ng::NODE_ARIA,
        number = format!("{:02}", meta.number),
        name = meta.title.as_str(),
        destination = meta.destination.as_str(),
        state = state_desc,
        selected = sel.to_string()
    )
    .to_string()
}

/// Draws the card of a node as its own focusable CPUI widget inside the transformed graph
/// container, and its settings while it is open. Answers the response of the card, how its settings
/// were used, and whether the handle that opens and closes them was pressed.
/// How large a card writes its name at `zoom`. Drawn small, it is larger than the rest of the card.
fn card_name_size(theme: &SegalTheme, zoom: f32) -> f32 {
    if zoom < LOD_DETAIL_THRESHOLD { theme.typography.subheading.max((10. / zoom).min(30.)) } else { theme.typography.subheading }
}

/// The name a new card of `kind` will have: a short one where the full one has no room.
fn ghost_name(ui: &Ui<'_>, name_size: f32, kind: &str) -> String {
    let font = cpui::Font::ui(name_size).weight(cpui::FontWeight::SEMIBOLD);
    fitting_name(display_kind_name(kind), super::catalog::shorter_card_names(kind), |name| ui.font_system().measure(font, name) <= TITLE_W)
}

/// The first of a card's names that fits, or else its last one.
fn fitting_name(full: String, shorter: Vec<String>, fits: impl Fn(&str) -> bool) -> String {
    let mut name = full;
    for shorter in shorter {
        if fits(&name) {
            break;
        }
        name = shorter;
    }
    name
}

#[allow(clippy::too_many_arguments)]
fn render_node_widget(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    project: &Project,
    node: &GraphNode,
    meta: &NodeMeta,
    catalog: &[NodeMeta],
    settings: &mut CardSettings<'_>,
    actions: &mut Vec<InspectorAction>,
    hint: &mut Option<(Response, String)>,
    selected: bool,
    multi_selected: bool,
    roving_tab_stop: bool,
    zoom: f32,
    active_wire: Option<&WireDragState>,
    kb_wire: Option<&KeyboardWireState>,
    preview: Option<&WirePreviewTarget>,
) -> (Response, RowsUse, bool) {
    let width = node.card_width() as f32;
    let aria = node_aria_label(meta, selected);
    let (in_specs, out_specs) = ports_for_node(node);
    let card_h = card_height(in_specs.len(), out_specs.len());
    let (icon_glyph, icon_color) = kind_visual(&node.kind, theme);

    let build_port_visual = |dir: PortDirection, port_id: &str, pkind: PortKind| -> PortVisualState {
        if let Some(kw) = kb_wire
            && let Some(cand) = kw.current()
        {
            if dir == PortDirection::In && cand.to_node == node.id && cand.to_port == port_id {
                return PortVisualState::KeyboardTarget;
            }
            if dir == PortDirection::In && node.id != kw.from_node && pkind == cand.port_kind {
                return PortVisualState::Compatible;
            }
            if dir == PortDirection::Out && node.id == kw.from_node && port_id == cand.from_port {
                return PortVisualState::Compatible;
            }
            return PortVisualState::Incompatible;
        }
        if let Some(w) = active_wire {
            let is_origin = w.from_node == node.id && w.from_dir == dir && w.from_port == port_id;
            if is_origin {
                return PortVisualState::Compatible;
            }
            if preview.is_some_and(|target| match dir {
                PortDirection::In => target.to_node == node.id && target.to_port == port_id,
                PortDirection::Out => target.from_node == node.id && target.from_port == port_id,
            }) {
                return PortVisualState::KeyboardTarget;
            }
            let opposite_dir = w.from_dir != dir;
            if node.id != w.from_node && opposite_dir && pkind == w.port_kind {
                return PortVisualState::Compatible;
            }
            return PortVisualState::Incompatible;
        }
        PortVisualState::Normal
    };

    let in_owned: Vec<(String, String, Color, PortVisualState, bool)> = in_specs
        .iter()
        .map(|p| {
            (
                p.id.to_owned(),
                port_display_label(&node.kind, PortDirection::In, p.id, p.kind),
                port_kind_color(p.kind, theme),
                build_port_visual(PortDirection::In, p.id, p.kind),
                p.allows_multiple_inputs(),
            )
        })
        .collect();
    let out_owned: Vec<(String, String, Color, PortVisualState, bool)> = out_specs
        .iter()
        .map(|p| {
            (
                p.id.to_owned(),
                port_display_label(&node.kind, PortDirection::Out, p.id, p.kind),
                port_kind_color(p.kind, theme),
                build_port_visual(PortDirection::Out, p.id, p.kind),
                false,
            )
        })
        .collect();

    let ports = if node.kind == "core.translate" {
        ng::multi_input::TEXT_IN_OUT.to_string()
    } else {
        in_owned.iter().chain(&out_owned).map(|port| port.1.as_str()).collect::<Vec<_>>().join(", ")
    };
    let aria = if ports.is_empty() { aria } else { format!("{aria}\n{ports}") };
    let title = meta.title.clone();
    let shorter = if node.custom_name().is_none() { super::catalog::shorter_card_names(&node.kind) } else { Vec::new() };
    let level = meta.level;
    let fields = settings.state.fields(meta);
    let has_settings = !fields.is_empty();
    let open = has_settings && settings.state.is_open(&meta.id);
    // The settings take a moment to open and to close. Where the cards stand, and what a fit shows,
    // goes by their full height at once.
    let grown = ui.animate_with("card-drawer", f32::from(open), theme.motion.normal_motion());
    let rows = if grown > 0.0 { settings.state.of(meta, project, settings.can_edit, settings.unlocked) } else { Vec::new() };
    let layout = CardSettingsLayout::new(theme);
    let problem = if open { settings.state.first_problem(&rows) } else { None };
    let show_detail = zoom >= LOD_DETAIL_THRESHOLD;
    let (mark, status_line) = match &problem {
        Some(problem) => (ItemMark::Attention, problem.clone()),
        None => meta.face(),
    };
    let way = meta.leads().filter(|_| problem.is_none() && !status_line.is_empty());
    let toggle_on = meta.enabled;
    let turn = segal_cpui::mark_turn(ui, theme, mark);
    let feedback = CardFeedback::sample(ui, selected, toggle_on);
    let confirmed = meta.needs_confirm.then_some(meta.confirmed);
    let mut theme_copy = *theme;
    // Keep the status line readable as port labels appear at 55%.
    let size = theme.typography.description.max((10. / zoom).min(20.));
    theme_copy.typography.description = size;
    // Keep names legible at Fit without changing the card or its hit targets.
    theme_copy.typography.subheading = card_name_size(theme, zoom);

    let settings_full = layout.height(&fields);
    let settings_h = settings_full * grown;
    let settings_top = card_settings_top(in_specs.len(), out_specs.len());
    let full_h = card_h + settings_h;
    let mut result = None;
    let mut used = RowsUse::default();
    let mut toggled = false;
    // The place goes on with the zoom where the card no longer does.
    let nearer = zoom / zoom.max(CARD_ZOOM_MIN);
    ui.stack()
        .absolute()
        .left(node.xy[0] as f32 * nearer - PORT_OVERHANG)
        .top(node.xy[1] as f32 * nearer)
        .children(|ui| {
            let pointer = ui.pointer().filter(|_| active_wire.is_none() && kb_wire.is_none());
            let mut canvas = ui
                .canvas(width + 2. * PORT_OVERHANG, full_h)
                .track_pointer()
                .aria_role(Role::Button)
                .aria_label(&aria)
                .rounded(theme.radii.control);
            // Roving Tabindex: only the active node registers as focusable/Tab stop,
            // so Tab crosses the entire graph in one stop while Arrow keys move node-by-node.
            if roving_tab_stop {
                canvas = canvas.keys(&NODE_KEYS);
            }
            // Words that lead somewhere are a button of their own, over the card.
            let foot = if way.is_some() { String::new() } else { status_line.clone() };
            let resp = canvas.paint(move |p| {
                let hovered = p.response().hovered();
                let focused = p.response().focused();
                let mut in_ports: Vec<CardPortSpec<'_>> = in_owned
                    .iter()
                    .map(|(id, label, color, state, multi)| CardPortSpec {
                        id: id.as_str(),
                        label: label.as_str(),
                        color: *color,
                        state: *state,
                        multi: *multi,
                    })
                    .collect();
                let mut out_ports: Vec<CardPortSpec<'_>> = out_owned
                    .iter()
                    .map(|(id, label, color, state, multi)| CardPortSpec {
                        id: id.as_str(),
                        label: label.as_str(),
                        color: *color,
                        state: *state,
                        multi: *multi,
                    })
                    .collect();

                if let Some((x, y)) = pointer.filter(|_| hovered) {
                    let rect = p.response().rect();
                    let scale = zoom.max(CARD_ZOOM_MIN);
                    let x = (x - rect.x) / scale - PORT_OVERHANG;
                    let y = (y - rect.y) / scale;
                    if let CardHitZone::Port { dir, index } = hit_test_at(width, x, y, in_ports.len(), out_ports.len()) {
                        let ports = if dir == PortDirection::In { &mut in_ports } else { &mut out_ports };
                        ports[index].state = PortVisualState::Compatible;
                    }
                }

                let font = cpui::Font::ui(theme_copy.typography.subheading).weight(cpui::FontWeight::SEMIBOLD);
                let label = fitting_name(title, shorter, |name| p.measure(font, name) <= TITLE_W + width - CARD_WIDTH);
                let spec = CardFrameSpec {
                    width,
                    title: &label,
                    icon_color,
                    confirmed: confirmed.filter(|_| show_detail),
                    toggle_on,
                    // What has to be put right stays as clear as what runs.
                    inactive_dimmed: mark == ItemMark::Off,
                    resize_active: false,
                    selected,
                    multi_selected,
                    hovered,
                    focused,
                    show_detail,
                    mark,
                    turn,
                    status_text: &foot,
                    level_meter: level,
                    in_ports: &in_ports,
                    out_ports: &out_ports,
                    settings: has_settings.then_some(settings_h),
                };
                // Drawn small, the glyph fills the header, so that the kind can still be told.
                let glyph = if show_detail { 1.1 } else { 1.5 };
                paint_compact_card_frame(p, &theme_copy, &spec, feedback, |p, center, color| {
                    super::card_frame::draw_kind_icon_zoomed(p, icon_glyph, center, glyph, color);
                });
                let right = PORT_OVERHANG + width;
                // Keep the resize grip at the hit target, rather than beside every selected switch.
                if !hovered && !focused {
                    p.rect(Rect::new(right - 5., 7., 3., 26.), theme_copy.palette.rail);
                }
                if !show_detail {
                    let diameter = (4. / zoom.max(CARD_ZOOM_MIN)).clamp(10., 16.);
                    let x = right - if toggle_on { 22. } else { 36. };
                    let half = diameter * 0.5;
                    p.rounded(Rect::new(x - half, CARD_HEADER_HEIGHT * 0.5 - half, diameter, diameter),
                        half, if toggle_on { theme_copy.palette.on_primary } else { theme_copy.palette.secondary_text });
                    if confirmed == Some(false) {
                        p.rounded(Rect::new(PORT_OVERHANG + 39., 4., 10., 10.), 5., theme_copy.palette.state_warning);
                    }
                }
            });
            if active_wire.is_none() && !resp.pressed() && (resp.focused() || resp.hovered()) {
                let rect = resp.rect();
                let on_edge = ui.input().pointer.is_some_and(|(x, y)| {
                    let x = (x - rect.x) / zoom.max(CARD_ZOOM_MIN) - PORT_OVERHANG;
                    let y = (y - rect.y) / zoom.max(CARD_ZOOM_MIN);
                    (x - width).abs() <= 9.0 && !matches!(hit_test_at(width, x, y, in_specs.len(), out_specs.len()), CardHitZone::Port { .. })
                });
                let mut tip = aria.strip_prefix(&format!("{:02} ", meta.number)).unwrap_or(&aria).to_owned();
                if (resp.hovered() && on_edge) || (resp.focused() && !resp.hovered()) {
                    tip = format!("{tip}\n{}", ng::RESIZE_HINT);
                }
                let shared_peers = super::catalog::shared_server_peers(project, catalog, &meta.id);
                if !shared_peers.is_empty() {
                    let sep = astarot_i18n::keys::io_flow::LIST_SEPARATOR.to_string();
                    let shared = tr!(ng::multi_input::SHARED_SERVER_WITH, names = shared_peers.join(&sep)).to_string();
                    tip = format!("{tip}\n{shared}");
                }
                *hint = Some((resp, tip));
            }
            result = Some(resp);
            // There with and without words that lead somewhere: what follows keeps its state.
            ui.column().absolute().left(PORT_OVERHANG).top(full_h - CARD_FOOT_HEIGHT).children(|ui| {
                let Some(way) = way else { return };
                let detail = meta.idle.as_ref().map_or(&status_line, |idle| &idle.detail);
                let label = super::idle::way_label(way).unwrap_or_default();
                let name = format!("{label} · {}\n{detail}", meta.title);
                let (words, pressed) = card_status_way(ui, &theme_copy, width, has_settings, mark, &status_line, &name, show_detail, roving_tab_stop);
                if pressed {
                    actions.push(way.clone());
                }
                used.hovered = words.hovered();
                used.focused = words.focused();
                if active_wire.is_none() && !words.pressed() && (words.hovered() || words.focused()) {
                    segal_cpui::tooltip(ui, &theme_copy, &words, format!("{detail}\n{label}"));
                }
            });
            if has_settings {
                let name = if open { ng::settings::HIDE } else { ng::settings::SHOW };
                let name = name.message().arg("name", meta.title.as_str()).to_string();
                // Declared before the settings, so that Tab goes from the handle into what it opened.
                ui.column().absolute().left(PORT_OVERHANG).top(full_h - CARD_FOOT_HEIGHT).children(|ui| {
                    let (handle, pressed) = card_drawer_handle(ui, &theme_copy, width, grown, &name, show_detail, roving_tab_stop);
                    toggled = pressed;
                    used.keyed = pressed && !handle.clicked();
                    used.hovered |= handle.hovered();
                    used.focused |= handle.focused();
                    if active_wire.is_none() && !handle.pressed() && (handle.hovered() || handle.focused()) {
                        *hint = Some((handle, name.clone()));
                    }
                });
            }
            if grown > 0.0 {
                let area = ui.stack().absolute().left(PORT_OVERHANG).top(settings_top).w(width).h(settings_h);
                // Settings on their way out take nothing more.
                area.overflow_hidden().disabled(!open).children(|ui| {
                    ui.column().w(width).h(settings_full).pl(CardSettingsLayout::INSET).pt(CardSettingsLayout::TOP_PAD).children(|ui| {
                        ui.with_theme(layout.field_theme(ui.theme()), |ui| {
                            let seen = settings.state.show_on_card(ui, theme, meta, layout, width, &rows, roving_tab_stop && open, actions);
                            used.hovered |= seen.hovered;
                            used.focused |= seen.focused;
                            used.leave = seen.leave;
                            used.all = seen.all;
                        });
                    });
                });
            }
        });
    let response = result.expect("node widget rendered");
    CardFeedback::observe_hover(ui, response.hovered() || used.hovered);
    (response, used, toggled)
}

/// Precomputed edge geometry in graph space using exact per-port positions and curvature fan.
struct PaintedEdge {
    key: EdgeKey,
    from: (f32, f32),
    to: (f32, f32),
    /// Outgoing control-point Y fan offset (graph px; spreads diverging output branches).
    out_fan: f32,
    /// Incoming control-point Y fan offset (graph px; spreads converging multi-input wires).
    in_fan: f32,
    color: Color,
    flowing: bool,
    selected: bool,
    hovered: bool,
    highlighted: bool,
    will_replace: bool,
}

#[allow(clippy::too_many_arguments)]
fn build_painted_edges(
    edges: &[GraphEdge],
    nodes: &HashMap<&str, &GraphNode>,
    metas: &HashMap<&str, &NodeMeta>,
    selected_node: Option<&str>,
    selected_edge: Option<&EdgeKey>,
    hovered_edge: Option<&EdgeKey>,
    wire_preview: Option<&WirePreviewTarget>,
    wires_still: bool,
    theme: &SegalTheme,
) -> Vec<PaintedEdge> {
    let active_edge = selected_edge.or(hovered_edge);
    let mut built: Vec<PaintedEdge> = edges
        .iter()
        .filter_map(|edge| {
            let from_node = nodes.get(edge.from[0].as_str())?;
            let to_node = nodes.get(edge.to[0].as_str())?;
            let (_, out_ports) = ports_for_node(from_node);
            let kind = out_ports
                .iter()
                .find(|p| p.id == edge.from[1])
                .map_or(PortKind::Text, |p| p.kind);

            let from_pos = port_graph_position(from_node, PortDirection::Out, &edge.from[1])?;
            let to_pos = port_graph_position(to_node, PortDirection::In, &edge.to[1])?;

            let from_running = metas
                .get(from_node.id.as_str())
                .is_some_and(|m| m.card_state == NodeCardState::Running);
            let to_running = metas
                .get(to_node.id.as_str())
                .is_some_and(|m| m.card_state == NodeCardState::Running);
            let flowing = !wires_still && edge.is_enabled() && from_running && to_running;

            let key = EdgeKey::from_edge(edge);
            let is_selected_edge = selected_edge.is_some_and(|se| *se == key);
            let is_hovered_edge = hovered_edge.is_some_and(|he| *he == key);
            let is_active = is_selected_edge || is_hovered_edge;
            let highlighted = is_active
                || selected_node.is_some_and(|sel| sel == from_node.id || sel == to_node.id);
            let will_replace = wire_preview.is_some_and(|tp| {
                tp.mode == WirePreviewMode::Replace
                    && tp.to_node == edge.to[0]
                    && tp.to_port == edge.to[1]
            });

            let base_color = port_kind_color(kind, theme);
            let mut color = if is_active {
                base_color
            } else if !flowing {
                base_color.alpha(if theme.palette.is_light() { 0.9 } else { 0.28 })
            } else if highlighted {
                base_color
            } else {
                base_color.alpha(if theme.palette.is_light() { 0.95 } else { 0.84 })
            };
            // Slightly dim sibling/other wires whenever one specific wire is hovered or selected.
            if active_edge.is_some() && !is_active && !will_replace {
                color = color.alpha(0.45);
            }

            Some(PaintedEdge {
                key,
                from: from_pos,
                to: to_pos,
                out_fan: 0.0,
                in_fan: 0.0,
                color,
                flowing,
                selected: is_selected_edge,
                hovered: is_hovered_edge,
                highlighted,
                will_replace,
            })
        })
        .collect();

    // Keep arrivals inside the circular socket even for a thick selected wire
    // and fan their arrival Bezier control points so 3+ wires remain distinct and individually clickable.
    let mut by_in_port: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let mut by_out_port: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (idx, edge) in built.iter().enumerate() {
        by_in_port
            .entry((edge.key.to_node.clone(), edge.key.to_port.clone()))
            .or_default()
            .push(idx);
        by_out_port
            .entry((edge.key.from_node.clone(), edge.key.from_port.clone()))
            .or_default()
            .push(idx);
    }
    for indices in by_in_port.values_mut() {
        if indices.len() < 2 {
            continue;
        }
        indices.sort_by(|&a, &b| {
            built[a]
                .from
                .1
                .total_cmp(&built[b].from.1)
                .then_with(|| built[a].from.0.total_cmp(&built[b].from.0))
                .then_with(|| built[a].key.from_node.cmp(&built[b].key.from_node))
                .then_with(|| built[a].key.from_port.cmp(&built[b].key.from_port))
        });
        let count = indices.len() as f32;
        let spacing = 3.5_f32.min((PORT_RADIUS - 2.) * 2. / (count - 1.));
        for (pos, &idx) in indices.iter().enumerate() {
            let slot = pos as f32 - (count - 1.0) * 0.5;
            built[idx].to.1 += slot * spacing;
            built[idx].in_fan = (slot * 24.0).clamp(-64.0, 64.0);
        }
    }
    for indices in by_out_port.values_mut() {
        if indices.len() < 2 {
            continue;
        }
        indices.sort_by(|&a, &b| {
            built[a]
                .to
                .1
                .total_cmp(&built[b].to.1)
                .then_with(|| built[a].to.0.total_cmp(&built[b].to.0))
                .then_with(|| built[a].key.to_node.cmp(&built[b].key.to_node))
                .then_with(|| built[a].key.to_port.cmp(&built[b].key.to_port))
        });
        let count = indices.len() as f32;
        for (pos, &idx) in indices.iter().enumerate() {
            let slot = pos as f32 - (count - 1.0) * 0.5;
            built[idx].out_fan = (slot * 16.0).clamp(-48.0, 48.0);
        }
    }
    built
}

fn bezier_controls(x0: f32, y0: f32, x1: f32, y1: f32, zoom: f32) -> ((f32, f32), (f32, f32)) {
    bezier_controls_fanned(x0, y0, x1, y1, 0.0, 0.0, zoom)
}

fn bezier_controls_fanned(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    out_fan: f32,
    in_fan: f32,
    zoom: f32,
) -> ((f32, f32), (f32, f32)) {
    let dx = ((x1 - x0).abs() * 0.45).max(44.0 * zoom);
    ((x0 + dx, y0 + out_fan * zoom), (x1 - dx, y1 + in_fan * zoom))
}

fn eval_cubic(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    let uuu = uu * u;
    let ttt = tt * t;
    let x = uuu * p0.0 + 3.0 * uu * t * p1.0 + 3.0 * u * tt * p2.0 + ttt * p3.0;
    let y = uuu * p0.1 + 3.0 * uu * t * p1.1 + 3.0 * u * tt * p2.1 + ttt * p3.1;
    (x, y)
}

fn edge_midpoint_local(edge: &PaintedEdge, camera: Camera) -> (f32, f32) {
    let p0 = camera.graph_to_local(edge.from.0, edge.from.1);
    let p3 = camera.graph_to_local(edge.to.0, edge.to.1);
    let (p1, p2) = bezier_controls_fanned(p0.0, p0.1, p3.0, p3.1, edge.out_fan, edge.in_fan, camera.zoom);
    eval_cubic(p0, p1, p2, p3, 0.5)
}

fn point_to_segment_distance(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f32::EPSILON {
        return (px - a.0).hypot(py - a.1);
    }
    let t = (((px - a.0) * dx + (py - a.1) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a.0 + t * dx;
    let proj_y = a.1 + t * dy;
    (px - proj_x).hypot(py - proj_y)
}

fn hit_test_edges(edges: &[PaintedEdge], camera: Camera, lx: f32, ly: f32) -> Option<EdgeKey> {
    const HIT_DIST: f32 = 10.0;
    const MAX_ERROR: f32 = 0.5;
    let mut best: Option<(f32, EdgeKey)> = None;
    for edge in edges {
        let p0 = camera.graph_to_local(edge.from.0, edge.from.1);
        let p3 = camera.graph_to_local(edge.to.0, edge.to.1);
        let (p1, p2) = bezier_controls_fanned(p0.0, p0.1, p3.0, p3.1, edge.out_fan, edge.in_fan, camera.zoom);
        let mut min_d = f32::INFINITY;
        let mut prev = p0;
        // A chord over 1/n has error <= max |B''| / (8 n²). The cubic's
        // second derivative is linear, so the endpoint norms bound it in screen pixels.
        let second = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
            6.0 * (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1)
        };
        let bound = second(p0, p1, p2).max(second(p1, p2, p3));
        let samples = (bound / (8.0 * MAX_ERROR)).sqrt().ceil().max(1.0) as usize;
        for step in 1..=samples {
            let t = step as f32 / samples as f32;
            let cur = eval_cubic(p0, p1, p2, p3, t);
            min_d = min_d.min(point_to_segment_distance(lx, ly, prev, cur));
            prev = cur;
        }
        if min_d <= HIT_DIST && best.as_ref().is_none_or(|(bd, _)| min_d < *bd) {
            best = Some((min_d, edge.key.clone()));
        }
    }
    best.map(|(_, k)| k)
}

/// Base spacing of the dotted grid and its magnetic marks.
const GRID_SPACING: f32 = 20.;
/// Closer than this on the screen every second dot is left out. This also bounds how many there are.
const GRID_CLOSEST: f32 = 15.;

/// Where the marks of the grid stand on a canvas this large, and whether each is a cross.
fn grid_points(vw: f32, vh: f32, camera: Camera) -> impl Iterator<Item = (f32, f32, bool)> {
    let mut step = GRID_SPACING * camera.zoom.max(ZOOM_FIT_MIN);
    while step < GRID_CLOSEST {
        step *= 2.;
    }
    let along = move |pan: f32, length: f32| (-pan / step).floor() as i64..=((length - pan) / step).floor() as i64;
    along(camera.pan_y, vh).flat_map(move |row| {
        along(camera.pan_x, vw).map(move |col| {
            (camera.pan_x + col as f32 * step, camera.pan_y + row as f32 * step, row % 5 == 0 && col % 5 == 0)
        })
    })
}

/// Dots over the whole canvas at every zoom, with a small cross in place of every fifth.
fn paint_dot_grid(p: &mut cpui::Painter<'_>, vw: f32, vh: f32, camera: Camera, color: Color) {
    let dot = color.alpha(0.55);
    for (x, y, cross) in grid_points(vw, vh, camera) {
        if cross {
            p.rect(Rect::new(x - 3., y - 0.5, 6., 1.), color);
            p.rect(Rect::new(x - 0.5, y - 3., 1., 6.), color);
        } else {
            p.rect(Rect::new(x - 0.75, y - 0.75, 1.5, 1.5), dot);
        }
    }
}

/// A cubic stays inside its control points' bounds. Include the selection handle
/// and clip to the viewport before allocating a drawing area for a moving wire.
fn edge_bounds(edge: &PaintedEdge, camera: Camera, view: Rect) -> Option<Rect> {
    let (x, y) = camera.graph_to_local(edge.from.0, edge.from.1);
    let (u, v) = camera.graph_to_local(edge.to.0, edge.to.1);
    let ((a, b), (c, d)) = bezier_controls_fanned(x, y, u, v, edge.out_fan, edge.in_fan, camera.zoom);
    let left = (x.min(u).min(a).min(c) - 12.).floor().max(0.);
    let top = (y.min(v).min(b).min(d) - 12.).floor().max(0.);
    let right = (x.max(u).max(a).max(c) + 12.).ceil().min(view.w);
    let bottom = (y.max(v).max(b).max(d) + 12.).ceil().min(view.h);
    (right > left && bottom > top).then(|| Rect::new(left, top, right - left, bottom - top))
}

#[allow(clippy::too_many_arguments)]
fn paint_edge(
    p: &mut cpui::Painter<'_>,
    edge: &PaintedEdge,
    camera: Camera,
    vw: f32,
    vh: f32,
    dash_phase: f32,
    animate_edges: bool,
    wallpaper: bool,
    danger_color: Color,
    warning_color: Color,
) {
    let (x0, y0) = camera.graph_to_local(edge.from.0, edge.from.1);
    let (x1, y1) = camera.graph_to_local(edge.to.0, edge.to.1);

    let min_x = x0.min(x1);
    let max_x = x0.max(x1);
    let min_y = y0.min(y1);
    let max_y = y0.max(y1);
    let fan_pad = edge.in_fan.abs().max(edge.out_fan.abs()) * camera.zoom;
    if max_x < -CULL_MARGIN
        || min_x > vw + CULL_MARGIN
        || max_y + fan_pad < -CULL_MARGIN
        || min_y - fan_pad > vh + CULL_MARGIN
    {
        return;
    }

    let clamp = |v: f32| v.clamp(-MAX_SAFE_PATH_COORD, MAX_SAFE_PATH_COORD);
    let (x0, y0, x1, y1) = (clamp(x0), clamp(y0), clamp(x1), clamp(y1));
    let ((cx0, cy0), (cx1, cy1)) =
        bezier_controls_fanned(x0, y0, x1, y1, edge.out_fan, edge.in_fan, camera.zoom);
    let mut path = Path::new();
    path.move_to(x0, y0)
        .cubic_to(clamp(cx0), clamp(cy0), clamp(cx1), clamp(cy1), x1, y1);

    let width = if edge.selected || edge.hovered {
        (3.6 * camera.zoom).clamp(2.4, 4.6)
    } else if edge.highlighted {
        (2.6 * camera.zoom).clamp(1.8, 3.6)
    } else {
        (2.0 * camera.zoom).clamp(1.3, 3.0)
    };

    if wallpaper {
        p.stroke_path(&path, StrokeStyle::new(width + 2.5).cap(LineCap::Round), Color::hex(0x10131c).alpha(0.78));
    }
    if edge.will_replace {
        // Foreshadow replacement of an existing single-input wire with a dashed warning stroke.
        let scale = camera.zoom.clamp(0.5, 1.5);
        let dashes = [5.0 * scale, 5.0 * scale];
        p.stroke_path(
            &path,
            StrokeStyle::new((2.6 * camera.zoom).clamp(1.8, 3.6))
                .cap(LineCap::Round)
                .dash(&dashes, 0.0),
            warning_color.alpha(0.85),
        );
    } else if animate_edges && edge.flowing && !edge.selected && !edge.hovered && camera.zoom >= LOD_DETAIL_THRESHOLD {
        // Single flowing dashed Bezier stroke (only when flowing animation is enabled).
        let scale = camera.zoom.clamp(0.5, 1.5);
        let dashes = [9.0 * scale, 5.0 * scale];
        p.stroke_path(
            &path,
            StrokeStyle::new(width).cap(LineCap::Round).dash(&dashes, -dash_phase * scale),
            edge.color,
        );
    } else {
        p.stroke_path(&path, StrokeStyle::new(width).cap(LineCap::Round), edge.color);
    }

    // Selected edge shows red × delete handle at midpoint (t = 0.5).
    if edge.selected {
        let (mx, my) = eval_cubic((x0, y0), (cx0, cy0), (cx1, cy1), (x1, y1), 0.5);
        let r = 10.5;
        p.rounded(Rect::new(mx - r, my - r, r * 2.0, r * 2.0), r, danger_color);
        let mut x_path = Path::new();
        x_path
            .move_to(mx - 4.0, my - 4.0)
            .line_to(mx + 4.0, my + 4.0)
            .move_to(mx + 4.0, my - 4.0)
            .line_to(mx - 4.0, my + 4.0);
        p.stroke_path(
            &x_path,
            StrokeStyle::new(1.8).cap(LineCap::Round),
            Color::hex(0xffffff),
        );
    }
}

fn paint_temp_wire(
    p: &mut cpui::Painter<'_>,
    from_g: (f32, f32),
    to_g: (f32, f32),
    color: Color,
    camera: Camera,
) {
    let (x0, y0) = camera.graph_to_local(from_g.0, from_g.1);
    let (x1, y1) = camera.graph_to_local(to_g.0, to_g.1);
    let ((cx0, cy0), (cx1, cy1)) = bezier_controls(x0, y0, x1, y1, camera.zoom);
    let mut path = Path::new();
    path.move_to(x0, y0).cubic_to(cx0, cy0, cx1, cy1, x1, y1);
    let scale = camera.zoom.clamp(0.6, 1.5);
    let dashes = [7.0 * scale, 5.0 * scale];
    p.stroke_path(
        &path,
        StrokeStyle::new((2.4 * camera.zoom).clamp(1.6, 3.4))
            .cap(LineCap::Round)
            .dash(&dashes, 0.0),
        color,
    );
}

/// Try the space above and below the card before falling back to the foot of the canvas.
fn badge_position(port_x: f32, card: Rect, occupied: &[Rect], (vw, vh): (f32, f32), (w, h): (f32, f32)) -> Option<(f32, f32)> {
    if vw < w + 12.0 {
        return None;
    }
    let x = (port_x - w * 0.5).clamp(6.0, vw - w - 6.0);
    [card.y - h - 8.0, card.y + card.h + 8.0].into_iter().find_map(|y| {
        let clear = y >= 6.0 && y + h <= vh - 6.0 && occupied.iter().all(|r| {
            x + w + 4.0 <= r.x || r.x + r.w + 4.0 <= x || y + h + 4.0 <= r.y || r.y + r.h + 4.0 <= y
        });
        clear.then_some((x, y))
    })
}

struct BadgeLayout<'a> {
    card: Rect,
    occupied: Vec<Rect>,
    drawer: Option<Rect>,
    name: &'a str,
}

/// The drawer covers the bottom or right of the canvas. Keep the footer in the
/// larger of the two remaining strips, including when shortening the title.
fn badge_footer((w, h): (f32, f32), drawer: Option<Rect>) -> (f32, f32) {
    let Some(panel) = drawer else { return (w, h) };
    if panel.x * h > panel.y * w {
        (panel.x.clamp(0., w), h)
    } else {
        (w, panel.y.clamp(0., h))
    }
}

fn paint_wire_preview_badge(
    p: &mut cpui::Painter<'_>,
    theme: &SegalTheme,
    mode: WirePreviewMode,
    port_x: f32,
    layout: &BadgeLayout<'_>,
) {
    let (label, accent) = match mode {
        WirePreviewMode::Add => (ng::multi_input::WIRE_ADD_BADGE.to_string(), theme.palette.primary),
        WirePreviewMode::Replace => (ng::multi_input::WIRE_REPLACE_BADGE.to_string(), theme.palette.state_warning),
        WirePreviewMode::AlreadyConnected => (ng::multi_input::WIRE_ALREADY_CONNECTED.to_string(), theme.palette.secondary_text),
        WirePreviewMode::Connect => return,
    };

    let font = cpui::Font::ui(theme.typography.description.clamp(11.0, 14.0)).weight(FontWeight::SEMIBOLD);
    let pad_x = 8.0;
    let (vw, vh) = p.size();
    let pill_h = (font.size + 8.0).ceil();
    let width = p.measure(font, &label).ceil() + pad_x * 2.0;
    let (label, x, y, pill_w) = if let Some((x, y)) = badge_position(port_x, layout.card, &layout.occupied, (vw, vh), (width, pill_h)) {
        (label, x, y, width)
    } else {
        let (vw, vh) = badge_footer((vw, vh), layout.drawer);
        let room = (vw - width - 28.0).max(0.0);
        let title = segal_cpui::middle_ellipsis(layout.name, room, |s| p.measure(font, s));
        let words = format!("{title}  {label}");
        let width = p.measure(font, &words).ceil() + pad_x * 2.0;
        (words, ((vw - width) * 0.5).max(0.0), (vh - pill_h - 8.0).max(0.0), width)
    };
    let r = pill_h * 0.5;
    p.rounded(Rect::new(x - 1.0, y - 1.0, pill_w + 2.0, pill_h + 2.0), r + 1.0, accent.alpha(0.85));
    p.rounded(Rect::new(x, y, pill_w, pill_h), r, theme.palette.surface_elevated);
    p.text(font, (x + pad_x, y + (pill_h - font.size * 1.25) * 0.5), &label, theme.palette.text);
}

#[cfg(test)]
mod tests {
    use super::super::node_settings::NodeSettings;
    use super::*;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Config, Environment, Platform as CorePlatform};
    use astarot_core::controller::messages::plan::view_state::SavedViewport;
    use cpui::{App, Context, Offscreen};

    #[test]
    fn the_grid_covers_the_canvas_at_every_zoom_and_cards_can_line_up_with_it() {
        let (w, h) = (1920., 1080.);
        for zoom in [ZOOM_MIN, 0.3, 0.53, 0.74, 0.75, 1., 1.5, ZOOM_MAX] {
            let camera = Camera { zoom, pan_x: -137.5, pan_y: 64.25 };
            let points: Vec<_> = grid_points(w, h, camera).collect();
            // Close to every edge there is one, and there are never more than the closest spacing gives.
            let far = (2. * GRID_CLOSEST).max(GRID_SPACING * zoom);
            for (from, to, at) in [
                (0., w, points.iter().map(|p| p.0).collect::<Vec<_>>()),
                (0., h, points.iter().map(|p| p.1).collect()),
            ] {
                assert!(at.iter().any(|&v| v <= from + far) && at.iter().any(|&v| v >= to - far && v <= to), "{zoom}");
            }
            assert!(points.len() as f32 <= (w / GRID_CLOSEST + 2.) * (h / GRID_CLOSEST + 2.), "{zoom}: {}", points.len());
            for &(x, y, cross) in &points {
                let (gx, gy) = ((x - camera.pan_x) / zoom, (y - camera.pan_y) / zoom);
                // On the steps cards are placed at, and a cross at each hundred when all are drawn.
                for v in [gx, gy] {
                    assert!((v / GRID_SPACING - (v / GRID_SPACING).round()).abs() < 0.02, "{zoom}: {v}");
                }
                if GRID_SPACING * zoom >= GRID_CLOSEST {
                    let hundred = |v: f32| (v / 100. - (v / 100.).round()).abs() < 0.004;
                    assert_eq!(cross, hundred(gx) && hundred(gy), "{zoom}: {gx}, {gy}");
                }
            }
            assert!(points.iter().any(|p| p.2), "{zoom}");
        }
    }

    fn sample_project() -> Project {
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
        Project::from_config(&config)
    }

    #[test]
    fn reveal_node_reaches_max_coordinate_at_max_zoom_and_persists_pan() {
        let mut cam = Camera { zoom: ZOOM_MAX, pan_x: 0.0, pan_y: 0.0 };
        let node = GraphNode {
            id: "far".into(),
            kind: "core.mic".into(),
            version: 1,
            xy: [50_000, 50_000],
            settings: std::collections::BTreeMap::new(),
        };
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        assert!(cam.reveal_node_in_bounds(&node, bounds));
        let card = card_rect(&node, 0.0);
        let (nw, nh) = (card.w, card.h);
        let (x0, y0) = cam.graph_to_local(50_000.0, 50_000.0);
        assert!(x0 >= 0.0 && x0 + nw * cam.zoom <= 800.0 + 1.0, "far node x0={x0} outside viewport");
        assert!(y0 >= 0.0 && y0 + nh * cam.zoom <= 600.0 + 1.0, "far node y0={y0} outside viewport");
        // Persisting through SavedViewport::sanitized keeps the same pan without clipping to ±50_000.
        let saved = SavedViewport { zoom: cam.zoom, pan: [cam.pan_x, cam.pan_y] }.sanitized().unwrap();
        assert!((saved.pan[0] - cam.pan_x).abs() < 0.5);
        assert!((saved.pan[1] - cam.pan_y).abs() < 0.5);
    }

    #[test]
    fn plugin_audio_ports_follow_the_bound_node() {
        let mut n = node("voice", [0, 0]);
        n.kind = "core.plugin".into();
        n.settings.insert("pluginRole".into(), serde_json::json!("audio.recognize"));
        assert!(port_graph_position(&n, PortDirection::In, "audio").is_some());
        assert!(port_graph_position(&n, PortDirection::In, "text").is_none());
        assert!(port_graph_position(&n, PortDirection::Out, "text").is_some());
    }

    fn node(id: &str, xy: [i32; 2]) -> GraphNode {
        GraphNode { id: id.into(), kind: "core.mic".into(), version: 1, xy, settings: std::collections::BTreeMap::new() }
    }

    /// The screen area of `nodes` in viewport-local coordinates: left, top, right and bottom.
    fn shown_area(camera: Camera, nodes: &[GraphNode]) -> [f32; 4] {
        nodes.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], n| {
            let card = card_rect(n, 0.0);
            let (x, y) = camera.graph_to_local(card.x, card.y);
            [l.min(x), t.min(y), r.max(x + card.w * camera.zoom), b.max(y + card.h * camera.zoom)]
        })
    }

    #[test]
    fn a_card_with_less_room_drops_the_feature_from_its_name_and_never_the_runtime() {
        let _language = astarot_i18n::testing::use_language("ja");
        let name = |kind: &str, letters: usize| {
            fitting_name(display_kind_name(kind), super::super::catalog::shorter_card_names(kind), |name| name.chars().count() <= letters)
        };
        for (kind, full, middle, least) in [
            ("core.asr.speechcpp", "ASR（speech.cpp）", "speech.cpp", "speech.cpp"),
            ("core.asr.custom", "ASR（カスタムWhisperサーバー）", "ASR（カスタム）", "カスタム"),
            ("core.tts.voicevox_core", "TTS（VOICEVOX）", "VOICEVOX", "VOICEVOX"),
            ("core.chatbox", "VRChatチャット送信", "VRC送信", "VRC送信"),
            ("core.mic", "マイク", "マイク", "マイク"),
        ] {
            assert_eq!([name(kind, 99), name(kind, 9), name(kind, 1)], [full, middle, least], "{kind}");
        }
    }

    #[test]
    fn fit_shows_every_node_in_the_middle_three_quarters_of_the_free_canvas() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.1, "{a} is not {b}");
        // The nodes fill three quarters of the free width, then of the free height.
        for (nodes, axis) in [
            (vec![node("a", [-300, 40]), node("b", [1500, 240])], 0),
            (vec![node("a", [100, -500]), node("b", [160, 900])], 1),
        ] {
            for view in [Rect::new(0., 0., 1000., 600.), Rect::new(0., 0., 588., 600.), Rect::new(0., 0., 700., 260.)] {
                let camera = Camera::fitting(&nodes, view);
                let [l, t, r, b] = shown_area(camera, &nodes);
                near((l + r) / 2., view.w / 2.);
                near((t + b) / 2., view.h / 2.);
                let share = [(r - l) / view.w, (b - t) / view.h];
                if camera.zoom > ZOOM_MIN {
                    near(share[axis], 0.75);
                    assert!(share[1 - axis] <= 0.75, "{share:?}");
                } else {
                    // At the smallest zoom of the user's they take more of the room, and then get smaller.
                    assert!((0.75..=0.941).contains(&share[axis]) && share[1 - axis] <= 0.94, "{share:?}");
                    assert!(camera.zoom == ZOOM_MIN || share[axis] > 0.939, "{} {share:?}", camera.zoom);
                }
            }
        }
        // One node grows no further than the space around it allows, and never past the largest zoom.
        let one = [node("a", [900, 700])];
        near(Camera::fitting(&one, Rect::new(0., 0., 480., 400.)).zoom, 1.);
        near(Camera::fitting(&one, Rect::new(0., 0., 2000., 1600.)).zoom, ZOOM_MAX);
        assert_eq!(Camera::fitting(&[], Rect::new(0., 0., 800., 600.)), Camera::default());
        assert_eq!(Camera::fitting(&one, Rect::new(0., 0., 1., 600.)), Camera::default());
    }

    #[test]
    fn resetting_a_widely_spaced_graph_centers_the_middle_card_at_actual_size() {
        let nodes = [node("a", [-50000, 0]), node("b", [0, 0]), node("c", [50000, 0])];
        let view = Rect::new(60., 10., 800., 600.);
        let canvas = GraphCanvas::default();
        assert!(canvas.fitting(&nodes, view).zoom < CARD_ZOOM_MIN);
        let camera = canvas.at_actual_size(&nodes, view);
        let card = canvas.card(&nodes[1]);
        assert_eq!(camera.zoom, 1.);
        assert_eq!(camera.graph_to_local(card.x + card.w * 0.5, card.y + card.h * 0.5), (460., 310.));
    }

    #[test]
    fn fit_shows_every_card_whole_however_large_the_graph_and_small_the_canvas() {
        // As the canvas draws them: no smaller than 5%, each at its place.
        let drawn = |camera: Camera, node: &GraphNode| {
            let (card, zoom) = (card_rect(node, 0.0), camera.zoom.max(0.05));
            let (x, y) = camera.graph_to_local(card.x, card.y);
            [x, y, x + card.w * zoom, y + card.h * zoom]
        };
        // Places without a pattern, the same in every run.
        let mut seed = 7_u32;
        let mut place = |reach: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as i32 % (2 * reach + 1) - reach
        };
        let mut smallest = 1.0_f32;
        for reach in [50, 900, 1_500, 4_000, 9_000, 20_000, 50_000] {
            for count in [1, 2, 5, 40] {
                let nodes: Vec<_> = (0..count).map(|_| node("a", [place(reach), place(reach)])).collect();
                for view in [Rect::new(0., 0., 64., 64.), Rect::new(60., 0., 530., 540.), Rect::new(0., 0., 700., 80.), Rect::new(76., 0., 1100., 640.)] {
                    let camera = Camera::fitting(&nodes, view);
                    for node in &nodes {
                        let [l, t, r, b] = drawn(camera, node);
                        assert!(l >= view.x && t >= view.y && r <= view.x + view.w && b <= view.y + view.h, "{reach} {count} {view:?}: {camera:?} {:?}", node.xy);
                    }
                    smallest = smallest.min(camera.zoom);
                }
            }
        }
        assert!(smallest < 0.002, "{smallest}");
        // The corners of what a graph may hold, in the smallest canvas the graph is fitted into.
        let far = [node("a", [-50_000, -50_000]), node("b", [50_000, 50_000])];
        let camera = Camera::fitting(&far, Rect::new(0., 0., 128., 128.));
        assert!(drawn(camera, &far[0])[0] >= 0. && drawn(camera, &far[1])[2] <= 128. && camera.zoom_percent() == 1, "{camera:?}");
    }

    #[test]
    fn a_zoom_under_the_smallest_only_goes_up() {
        let mut camera = Camera { zoom: 0.1, pan_x: 0., pan_y: 0. };
        camera.zoom_at(0., 0., 0.09);
        assert_eq!(camera.zoom, 0.1);
        camera.zoom_at(0., 0., 0.12);
        assert_eq!(camera.zoom, 0.12);
        camera.zoom_at(0., 0., 0.3);
        camera.zoom_at(0., 0., 0.01);
        assert_eq!(camera.zoom, ZOOM_MIN);
    }

    #[test]
    fn the_graph_is_fitted_beside_the_view_commands_unless_little_room_is_left() {
        let free = Rect::new(0., 0., 600., 400.);
        let beside = |tools: Option<Rect>, free: Rect| {
            GraphCanvas { viewport: Rect::new(250., 60., 600., 400.), tools_rect: tools, ..Default::default() }.beside_tools(free)
        };
        assert_eq!(beside(None, free), free);
        // A column at the left, and a row at the foot.
        assert_eq!(beside(Some(Rect::new(262., 200., 44., 248.)), free), Rect::new(56., 0., 544., 400.));
        assert_eq!(beside(Some(Rect::new(262., 404., 248., 44.)), free), Rect::new(0., 0., 600., 344.));
        let small = Rect::new(0., 0., 119., 400.);
        assert_eq!(beside(Some(Rect::new(262., 200., 44., 248.)), small), small);
        let wide = Rect::new(0., 0., 120., 400.);
        assert_eq!(beside(Some(Rect::new(262., 200., 44., 248.)), wide), Rect::new(56., 0., 64., 400.));
    }

    #[test]
    fn a_line_over_the_canvas_moves_neither_the_cards_nor_the_kept_view() {
        let (from, to) = (Camera { zoom: 0.4, pan_x: 20., pan_y: -60. }, Camera { zoom: 1.6, pan_x: -900., pan_y: 300. });
        let mut canvas = GraphCanvas { camera: from, viewport: Rect::new(40., 30., 800., 600.), ..GraphCanvas::new() };
        canvas.glide_to(to);
        let kept = canvas.view_to_keep();
        assert_eq!((kept.zoom, kept.pan), (to.zoom, [to.pan_x, to.pan_y]));
        canvas.begin_lower(32.);
        canvas.begin_lower(32.);
        // The canvas begins 32 px lower, so what it shows stands 32 px higher in it, also at the end of a move.
        assert_eq!(canvas.camera, Camera { pan_y: -92., ..from });
        assert_eq!(canvas.resting_camera(), Camera { pan_y: 268., ..to });
        assert_eq!(canvas.view_to_keep(), kept);
        canvas.stop_glide();
        canvas.show_kept_view(kept);
        assert_eq!(canvas.camera, Camera { pan_y: 268., ..to });
        canvas.begin_lower(0.);
        assert_eq!(canvas.camera, to);
    }

    #[test]
    fn a_glide_ends_at_its_view_unless_something_else_moves_the_camera() {
        let (from, to) = (Camera { zoom: 0.4, pan_x: 20., pan_y: -60. }, Camera { zoom: 1.6, pan_x: -900., pan_y: 300. });
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let canvas = || {
            let mut canvas = GraphCanvas { camera: from, viewport: Rect::new(40., 30., 800., 600.), ..GraphCanvas::new() };
            canvas.glide_to(to);
            canvas
        };
        let mut moving = canvas();
        // The view to remember is the end of the move from the first frame on.
        assert_eq!((moving.camera, moving.resting_camera()), (from, to));
        assert!(moving.advance_glide(at(0), false));
        assert_eq!(moving.camera.zoom, from.zoom);
        // Halfway the zoom has grown by half of the ratio, and the middle is halfway between the two.
        assert!(moving.advance_glide(at(175), false));
        assert!((moving.camera.zoom - 0.8).abs() < 1e-3, "{:?}", moving.camera);
        let middle = |camera: Camera| camera.local_to_graph(400., 300.);
        let (a, b, half) = (middle(from), middle(to), middle(moving.camera));
        assert!((half.0 - (a.0 + b.0) / 2.).abs() < 0.1 && (half.1 - (a.1 + b.1) / 2.).abs() < 0.1, "{a:?} {half:?} {b:?}");
        assert!(moving.advance_glide(at(349), false));
        assert_eq!(moving.resting_camera(), to);
        // It starts and ends slowly.
        let mut steps = canvas();
        let zooms = [0, 50, 150, 200, 300, 349].map(|ms| {
            assert!(steps.advance_glide(at(ms), false));
            steps.camera.zoom.ln()
        });
        let pace = |from: usize| (zooms[from + 1] - zooms[from]) / [50., 100., 50., 100., 49.][from];
        assert!(pace(0) * 3. < pace(2) && pace(4) * 3. < pace(2), "{zooms:?}");
        assert!(!moving.advance_glide(at(350), false));
        assert_eq!((moving.camera, moving.is_gliding()), (to, false));

        // The wheel, a step or a press on the canvas takes over where the camera is.
        for press in [false, true] {
            let mut taken = canvas();
            for ms in [0, 100] {
                assert!(taken.advance_glide(at(ms), false));
            }
            if press {
                taken.drag = Some(DragGesture::Pan { start_pointer: (0., 0.), start_pan: (0., 0.), moved: false, middle: false });
            } else {
                taken.camera.pan_x += 5.;
                assert_eq!(taken.resting_camera(), taken.camera);
            }
            let here = taken.camera;
            assert!(!taken.advance_glide(at(120), false));
            assert_eq!((taken.camera, taken.resting_camera(), taken.is_gliding()), (here, here, false));
        }
        // Reduced motion shows the view at once.
        let mut still = canvas();
        assert!(!still.advance_glide(at(0), true));
        assert_eq!(still.camera, to);
    }

    #[test]
    fn fitting_centering_and_revealing_count_the_settings_of_an_opened_card() {
        let project = sample_project();
        let mut canvas = GraphCanvas { viewport: Rect::new(0.0, 0.0, 1000.0, 600.0), ..Default::default() };
        let node = project.graph.nodes.iter().find(|node| node.kind == "core.output").unwrap();
        let ends = |canvas: &GraphCanvas| {
            let card = canvas.card(node);
            (canvas.camera.graph_to_local(card.x, card.y).1, canvas.camera.graph_to_local(card.x, card.y + card.h).1)
        };
        canvas.taller.insert(node.id.clone(), 2_000.0);
        canvas.camera = canvas.fitting(&project.graph.nodes, canvas.viewport);
        assert!(ends(&canvas).0 >= 0.0 && ends(&canvas).1 <= 600.0, "{:?}", ends(&canvas));
        canvas.taller.insert(node.id.clone(), 72.0);
        canvas.camera = Camera::default();
        canvas.center(node, 1000.0, 600.0);
        assert!(((ends(&canvas).0 + ends(&canvas).1) * 0.5 - 300.0).abs() < 0.5, "{:?}", ends(&canvas));
        canvas.camera.pan_y += 600.0 - ends(&canvas).0 - 118.0;
        assert!(ends(&canvas).1 > 600.0, "only the settings are out of view");
        assert!(canvas.reveal(node, Rect::new(0.0, 0.0, 1000.0, 600.0)));
        assert!(ends(&canvas).1 <= 600.0, "{:?}", ends(&canvas));
    }

    #[test]
    fn vertical_mode_updates_viewport_commits_active_drag_and_opens_search_on_slash() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = sample_project();
        project.set_node_xy("in.mic", [140, 120]);
        let catalog = super::super::search::build_node_catalog(&project);
        let theme = SegalTheme::lilac();
        struct Host {
            canvas: GraphCanvas,
            project: Project,
            catalog: Vec<NodeMeta>,
            theme: SegalTheme,
            settings: NodeSettings,
            events: Vec<CanvasEvent>,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.events.extend(self.canvas.show(ui, &self.theme, &self.project, &self.catalog, None, true, true, true, false, CardSettings { state: &mut self.settings, can_edit: true, unlocked: true }));
            }
        }
        let mut host = Host { canvas: GraphCanvas::default(), project, catalog, theme, settings: NodeSettings::default(), events: Vec::new() };
        // Simulate an active node drag carried over from wide mode before resizing to vertical mode.
        host.canvas.drag = Some(DragGesture::Node {
            id: "in.mic".into(),
            start_pointer: (0.0, 0.0),
            start_xy: [24, 36],
            preview: Some([140, 120]),
            hit_title: false,
        });
        host.canvas.request_focus_node("in.mic".into());

        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(540.0, 620.0, 1.0).unwrap();
        let _ = ctx.frame(&mut target, &mut host);
        assert!(host.canvas.viewport.w > 100.0 && host.canvas.viewport.h > 100.0, "vertical mode must update viewport");
        assert!(
            host.events.iter().any(|e| matches!(
                e,
                CanvasEvent::CommitNodeMove { id, from_xy: [24, 36], to_xy: [140, 120] } if id == "in.mic"
            )),
            "switching to vertical mode mid-drag must commit move for Undo, got: {:?}",
            host.events
        );

        // Next frames: node has focus, pressing '/' opens search in vertical mode.
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.text = "/".into();
        let _ = ctx.frame(&mut target, &mut host);
        assert!(
            host.events.contains(&CanvasEvent::OpenSearch),
            "vertical mode focused node must open search on '/', got: {:?}",
            host.events
        );
    }

    #[test]
    fn pinch_zoom_keeps_local_pinch_center_fixed_when_viewport_is_offset() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let project = sample_project();
        let catalog = super::super::search::build_node_catalog(&project);
        let theme = SegalTheme::lilac();
        struct Host {
            canvas: GraphCanvas,
            project: Project,
            catalog: Vec<NodeMeta>,
            theme: SegalTheme,
            settings: NodeSettings,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                // Offset the canvas viewport away from (0, 0) just like the real top bar does.
                ui.column().fill().pt(120.0).pl(80.0).children(|ui| {
                    let settings = CardSettings { state: &mut self.settings, can_edit: true, unlocked: true };
                    let _ = self.canvas.show(ui, &self.theme, &self.project, &self.catalog, None, true, true, false, false, settings);
                });
            }
        }
        let mut host = Host { canvas: GraphCanvas::default(), project, catalog, theme, settings: NodeSettings::default() };
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(900.0, 640.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let vp = host.canvas.viewport;
        assert!(vp.x >= 79.0 && vp.y >= 119.0);
        // Pinch at window coordinate (vp.x + 200, vp.y + 150) => local center (200, 150).
        let local_cx = 200.0_f32;
        let local_cy = 150.0_f32;
        let gx_before = (local_cx - host.canvas.camera.pan_x) / host.canvas.camera.zoom;
        let gy_before = (local_cy - host.canvas.camera.pan_y) / host.canvas.camera.zoom;
        ctx.input.pinch = Some(cpui::Pinch { factor: 1.5, center: (vp.x + local_cx, vp.y + local_cy) });
        let _ = ctx.frame(&mut target, &mut host);
        let (lx_after, ly_after) = host.canvas.camera.graph_to_local(gx_before, gy_before);
        assert!((lx_after - local_cx).abs() < 0.5, "pinch x drifted: {lx_after} vs {local_cx}");
        assert!((ly_after - local_cy).abs() < 0.5, "pinch y drifted: {ly_after} vs {local_cy}");
    }

    #[test]
    fn a_click_changes_a_cards_switch_once_however_long_the_button_is_held() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let project = sample_project();
        struct Host {
            canvas: GraphCanvas,
            project: Project,
            catalog: Vec<NodeMeta>,
            settings: NodeSettings,
            events: Vec<CanvasEvent>,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let settings = CardSettings { state: &mut self.settings, can_edit: true, unlocked: true };
                self.events.extend(self.canvas.show(ui, &SegalTheme::lilac(), &self.project, &self.catalog, None, true, true, false, false, settings));
            }
        }
        let catalog = super::super::search::build_node_catalog(&project);
        let mut host = Host { canvas: GraphCanvas::default(), project, catalog, settings: NodeSettings::default(), events: Vec::new() };
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let mic = host.project.graph.nodes.iter().find(|n| n.id == "in.mic").unwrap();
        let (x, y) = host.canvas.camera.graph_to_local(
            mic.xy[0] as f32 + super::super::card_frame::TOGGLE_X + 21.0,
            mic.xy[1] as f32 + super::super::card_frame::TOGGLE_Y + 12.0,
        );
        let switch = (host.canvas.viewport.x + x, host.canvas.viewport.y + y);
        // Presses on the switch, takes the pointer along `path`, one frame each, and lets go at its end.
        let mut press = |path: &[(f32, f32)], cancel: bool| {
            host.events.clear();
            ctx.input.pointer = Some(switch);
            let _ = ctx.frame(&mut target, &mut host);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            let _ = ctx.frame(&mut target, &mut host);
            for (dx, dy) in path {
                ctx.input.pointer = Some((switch.0 + dx, switch.1 + dy));
                let _ = ctx.frame(&mut target, &mut host);
            }
            (ctx.input.released, ctx.input.down, ctx.input.cancel) = (true, false, cancel);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            std::mem::take(&mut host.events)
        };
        let once = [CanvasEvent::ToggleNode { id: "in.mic".into() }];
        assert_eq!(press(&[], false), once);
        assert_eq!(press(&[(0., 0.), (0., 0.)], false), once);
        assert_eq!(press(&[(1., 0.), (2., 1.), (1., 0.)], false), once, "the pointer moves a little during a click");
        // Letting go beside the switch, or a press the system takes away, leaves it and the card as they were.
        assert_eq!(press(&[(0., 20.), (0., 45.)], false), []);
        assert_eq!(press(&[(0., 0.)], true), []);
    }

    #[test]
    fn keyboard_wiring_lists_candidates_across_all_output_ports_of_talk_ai() {
        let mut project = sample_project();
        let talk_ai = project.graph.add_node("core.talk_ai", [300, 120]).unwrap();
        let mut canvas = GraphCanvas::default();
        assert!(canvas.start_keyboard_wire(&talk_ai, &project));
        let kw = canvas.keyboard_wire.as_ref().expect("talk_ai must have keyboard wire candidates");
        assert!(
            kw.candidates.iter().any(|c| c.from_port == "audio" && c.port_kind == PortKind::Audio),
            "must include audio output candidates: {:?}",
            kw.candidates
        );
        assert!(
            kw.candidates.iter().any(|c| c.from_port == "text" && c.port_kind == PortKind::Text),
            "must include text output candidates: {:?}",
            kw.candidates
        );
    }

    #[test]
    fn hit_test_edges_detects_long_diagonal_edge_midway_between_samples() {
        let edge = PaintedEdge {
            key: EdgeKey {
                from_node: "a".into(),
                from_port: "text".into(),
                to_node: "b".into(),
                to_port: "text".into(),
            },
            from: (0.0, 100.0),
            to: (10000.0, 10100.0),
            out_fan: 0.0,
            in_fan: 0.0,
            color: Color::hex(0xffffff),
            flowing: true,
            selected: false,
            hovered: false,
            highlighted: false,
            will_replace: false,
        };
        let cam = Camera { zoom: 1.0, pan_x: 0.0, pan_y: 0.0 };
        let (a, b) = bezier_controls(0.0, 100.0, 10000.0, 10100.0, cam.zoom);
        let (x, y) = eval_cubic(edge.from, a, b, edge.to, 0.5 / 24.0);
        assert!(hit_test_edges(&[edge], cam, x, y).is_some());
    }

    #[test]
    fn hit_test_edges_detects_long_horizontal_edge_midway_between_samples() {
        let edge = PaintedEdge {
            key: EdgeKey {
                from_node: "a".into(),
                from_port: "text".into(),
                to_node: "b".into(),
                to_port: "text".into(),
            },
            from: (0.0, 100.0),
            to: (2400.0, 100.0),
            out_fan: 0.0,
            in_fan: 0.0,
            color: Color::hex(0xffffff),
            flowing: true,
            selected: false,
            hovered: false,
            highlighted: false,
            will_replace: false,
        };
        let cam = Camera { zoom: 1.0, pan_x: 0.0, pan_y: 0.0 };
        // Probe at x = 1250 (halfway between coarse sample points on a 2400px straight edge).
        let hit = hit_test_edges(&[edge], cam, 1250.0, 103.0);
        assert!(hit.is_some(), "segment distance check must hit long edges between sample points");
    }

    #[test]
    fn snap_excludes_ports_hidden_behind_overlay_drawer() {
        let project = sample_project();
        let nodes_by_id: HashMap<&str, &GraphNode> =
            project.graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let asr = nodes_by_id["asr.mic"];
        let (px, py) = port_center_at(CARD_WIDTH, PortDirection::In, 0);
        let gx = asr.xy[0] as f32 + px;
        let gy = asr.xy[1] as f32 + py;
        let wire = WireDragState {
            from_node: "in.mic".into(),
            from_port: "audio".into(),
            from_dir: PortDirection::Out,
            port_kind: PortKind::Audio,
            current_graph: (gx - 12.0, gy),
        };
        let cam = Camera { zoom: 1.0, pan_x: 0.0, pan_y: 0.0 };
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        // Without overlay, asr.mic:audio snaps.
        assert_eq!(
            find_nearest_compatible_port_visible(&nodes_by_id, &wire, WIRE_SNAP_RADIUS, cam, viewport, &[None, None]),
            Some(("asr.mic".into(), "audio".into()))
        );
        // With an overlay covering asr.mic's input port, it is excluded from snap candidates.
        let overlay = Rect::new(gx - 20.0, 0.0, 400.0, 720.0);
        for covers in [[Some(overlay), None], [None, Some(overlay)]] {
            assert_eq!(
                find_nearest_compatible_port_visible(&nodes_by_id, &wire, WIRE_SNAP_RADIUS, cam, viewport, &covers),
                None
            );
        }
    }

    #[test]
    fn preview_avoids_cards_or_uses_the_footer() {
        let card = Rect::new(160., 60., 200., 90.);
        let above = Rect::new(120., 0., 100., 60.);
        let below = Rect::new(120., 150., 100., 60.);
        let place = |occupied: &[Rect]| badge_position(160., card, occupied, (500., 300.), (80., 24.));
        assert_eq!(place(&[card]), Some((120., 28.)));
        assert_eq!(place(&[card, above]), Some((120., 158.)));
        assert_eq!(place(&[card, above, below]), None);

        let bottom = Rect::new(12., 160., 776., 176.);
        let high = Rect::new(160., 10., 200., 140.);
        assert_eq!(badge_position(160., high, &[high, bottom], (800., 348.), (80., 24.)), None);
        assert_eq!(badge_footer((800., 348.), Some(bottom)), (800., 160.));
        let right = Rect::new(588., 14., 398., 572.);
        assert_eq!(badge_footer((1000., 600.), Some(right)), (588., 600.));
        assert_eq!(badge_footer((800., 348.), None), (800., 348.));
    }

    #[test]
    fn escape_discards_a_drag_before_add_replace_or_link_release() {
        struct Host {
            canvas: GraphCanvas,
            project: Project,
            settings: NodeSettings,
            events: Vec<CanvasEvent>,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let catalog = super::super::search::build_node_catalog(&self.project);
                let settings = CardSettings { state: &mut self.settings, can_edit: true, unlocked: true };
                self.events.extend(self.canvas.show(ui, &SegalTheme::lilac(), &self.project, &catalog, None, true, true, false, false, settings));
            }
        }
        for (kind, port, destination, expected) in [
            ("core.chat", "text", "tx.send", Some(WirePreviewMode::Add)),
            ("core.mic", "audio", "asr.mic", Some(WirePreviewMode::Replace)),
            ("core.chat", "text", "tx.send", None),
        ] {
            let mut project = sample_project();
            let source = project.graph.add_node(kind, [0, 600]).unwrap();
            let node = project.graph.nodes.iter().find(|n| n.id == destination).unwrap();
            let at = port_graph_position(node, PortDirection::In, port).unwrap();
            let mut host = Host { canvas: GraphCanvas::default(), project, settings: NodeSettings::default(), events: vec![] };
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(900., 600., 1.).unwrap();
            host.canvas.camera = Camera::looking_at(at, 1., (450., 300.));
            let _ = ctx.frame(&mut target, &mut host);
            let pointer = if expected.is_some() { (450., 300.) } else { (450., 24.) };
            ctx.input.pointer = Some(pointer);
            ctx.input.down = true;
            host.canvas.drag = Some(DragGesture::Wire(WireDragState {
                from_node: source, from_port: port.into(), from_dir: PortDirection::Out,
                port_kind: if port == "text" { PortKind::Text } else { PortKind::Audio },
                current_graph: host.canvas.camera.local_to_graph(pointer.0, pointer.1),
            }));
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.canvas.wire_preview.as_ref().map(|w| w.mode), expected);
            ctx.input.push_key(Key::Escape);
            let _ = ctx.frame(&mut target, &mut host);
            assert!(host.canvas.active_wire().is_none() && host.canvas.wire_preview.is_none());
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(&mut target, &mut host);
            assert!(host.canvas.drag.is_none());
            assert!(!host.events.iter().any(|e| matches!(e, CanvasEvent::ConnectPorts { .. } | CanvasEvent::LinkRelease(_))));
        }
    }

    #[test]
    fn classify_wire_preview_distinguishes_add_replace_connect_and_already_connected() {
        let mut project = sample_project();
        // Existing canonical wire in.chat -> tx.send: AlreadyConnected.
        assert_eq!(
            classify_wire_preview(&project.graph, "in.chat", "text", "tx.send", "text"),
            WirePreviewMode::AlreadyConnected
        );
        // Adding a third text input to multi-input tx.send: Add (existing wires stay).
        let extra_chat = project.graph.add_node("core.chat", [0, 600]).unwrap();
        assert_eq!(
            classify_wire_preview(&project.graph, &extra_chat, "text", "tx.send", "text"),
            WirePreviewMode::Add
        );
        // Connecting a second audio source to single-input asr.mic: Replace.
        let extra_mic = project.graph.add_node("core.mic", [0, 700]).unwrap();
        assert_eq!(
            classify_wire_preview(&project.graph, &extra_mic, "audio", "asr.mic", "audio"),
            WirePreviewMode::Replace
        );
        // Direct bypass (decision set 547): branching in.chat -> fresh glossary or caption connects cleanly.
        let glossary = project.graph.add_node("core.glossary", [400, 600]).unwrap();
        assert_eq!(
            classify_wire_preview(&project.graph, "in.chat", "text", &glossary, "text"),
            WirePreviewMode::Connect
        );
    }

    #[test]
    fn many_wires_meet_the_same_round_input_without_stacking_at_its_rim() {
        let mut project = sample_project();
        for i in 0..6 {
            let chat = project.graph.add_node("core.chat", [40, 520 + i * 140]).unwrap();
            project.graph.connect_ports(&chat, "text", "tx.send", "text").unwrap();
        }
        let nodes: HashMap<_, _> = project.graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let center = port_graph_position(nodes["tx.send"], PortDirection::In, "text").unwrap();
        let edges = build_painted_edges(&project.graph.edges, &nodes, &HashMap::new(), None, None, None, None, false, &SegalTheme::lilac());
        let mut ys: Vec<_> = edges.iter().filter(|e| e.key.to_node == "tx.send" && e.key.to_port == "text").map(|e| e.to.1).collect();
        ys.sort_by(f32::total_cmp);
        assert_eq!(ys.len(), 8);
        assert!(ys.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(ys.iter().all(|y| (y - center.1).abs() + 1.8 <= PORT_RADIUS));
    }

    #[test]
    fn converging_and_diverging_edges_fan_out_and_each_hits_individually() {
        let mut project = sample_project();
        let extra_chat = project.graph.add_node("core.chat", [40, 520]).unwrap();
        project.graph.connect_ports(&extra_chat, "text", "tx.send", "text").unwrap();
        // Direct bypass branch from in.chat -> out.chatbox alongside in.chat -> tx.send (decision set 547).
        project.graph.connect_ports("in.chat", "text", "out.chatbox", "text").unwrap();

        let catalog = super::super::search::build_node_catalog(&project);
        let nodes: HashMap<&str, &GraphNode> = project.graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let metas: HashMap<&str, &NodeMeta> = catalog.iter().map(|m| (m.id.as_str(), m)).collect();
        let theme = SegalTheme::lilac();
        let cam = Camera { zoom: 1.0, pan_x: 0.0, pan_y: 0.0 };

        let edges = build_painted_edges(&project.graph.edges, &nodes, &metas, None, None, None, None, false, &theme);
        let into_tx: Vec<&PaintedEdge> = edges.iter().filter(|e| e.key.to_node == "tx.send" && e.key.to_port == "text").collect();
        assert_eq!(into_tx.len(), 3, "three converging wires into tx.send:text");
        // All 3 arrival points and curvature fans must be distinct.
        let ys: Vec<f32> = into_tx.iter().map(|e| e.to.1).collect();
        let fans: Vec<f32> = into_tx.iter().map(|e| e.in_fan).collect();
        assert!(ys[0] != ys[1] && ys[1] != ys[2] && ys[0] != ys[2], "arrival Y must fan: {ys:?}");
        assert!(fans[0] != fans[1] && fans[1] != fans[2], "in_fan must spread: {fans:?}");
        // Hit-testing each wire's midpoint selects THAT exact wire.
        for edge in &into_tx {
            let (mx, my) = edge_midpoint_local(edge, cam);
            assert_eq!(hit_test_edges(&edges, cam, mx, my).as_ref(), Some(&edge.key));
        }

        // Diverging wires from in.chat:text (translated route + direct bypass) have opposite out_fan.
        let from_chat: Vec<&PaintedEdge> = edges.iter().filter(|e| e.key.from_node == "in.chat" && e.key.from_port == "text").collect();
        assert_eq!(from_chat.len(), 2);
        assert!(from_chat[0].out_fan * from_chat[1].out_fan < 0.0, "diverging wires fan apart: {:?}", from_chat.iter().map(|e| e.out_fan).collect::<Vec<_>>());

        // Hovering one converging wire dims its siblings without changing its own alpha.
        let hovered_key = into_tx[0].key.clone();
        let hovered_edges = build_painted_edges(&project.graph.edges, &nodes, &metas, None, None, Some(&hovered_key), None, false, &theme);
        let active = hovered_edges.iter().find(|e| e.key == hovered_key).unwrap();
        let sibling = hovered_edges.iter().find(|e| e.key == into_tx[1].key).unwrap();
        assert!(active.hovered && !sibling.hovered);
        assert!(sibling.color.a < active.color.a, "sibling must dim when another wire is hovered");

        // Replace preview on single-input asr.mic flags its existing edge; Add preview on tx.send does not.
        let replace_preview = WirePreviewTarget {
            from_node: "in.speaker".into(),
            from_port: "audio".into(),
            to_node: "asr.mic".into(),
            to_port: "audio".into(),
            mode: WirePreviewMode::Replace,
        };
        let replace_edges = build_painted_edges(&project.graph.edges, &nodes, &metas, None, None, None, Some(&replace_preview), false, &theme);
        assert!(replace_edges.iter().any(|e| e.key.to_node == "asr.mic" && e.will_replace));

        let add_preview = WirePreviewTarget {
            from_node: extra_chat,
            from_port: "text".into(),
            to_node: "tx.send".into(),
            to_port: "text".into(),
            mode: WirePreviewMode::Add,
        };
        let add_edges = build_painted_edges(&project.graph.edges, &nodes, &metas, None, None, None, Some(&add_preview), false, &theme);
        assert!(add_edges.iter().all(|e| !e.will_replace));
    }

    #[test]
    fn per_edge_flow_animates_only_active_upstream_branch_on_multi_input_node() {
        let project = sample_project();
        let live = std::collections::BTreeSet::from(["in.chat".to_owned(), "tx.send".to_owned(), "out.chatbox".to_owned()]);
        let catalog = super::super::search::build_node_catalog_with_state(
            &project,
            &project.config_summary,
            false,
            &std::collections::BTreeSet::new(),
            &live,
        );
        let nodes: HashMap<&str, &GraphNode> = project.graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let metas: HashMap<&str, &NodeMeta> = catalog.iter().map(|m| (m.id.as_str(), m)).collect();
        let edges = build_painted_edges(&project.graph.edges, &nodes, &metas, None, None, None, None, false, &SegalTheme::lilac());
        let chat_to_tx = edges.iter().find(|e| e.key.from_node == "in.chat" && e.key.to_node == "tx.send").unwrap();
        let asr_to_tx = edges.iter().find(|e| e.key.from_node == "asr.mic" && e.key.to_node == "tx.send").unwrap();
        assert!(chat_to_tx.flowing, "active upstream branch must flow");
        assert!(!asr_to_tx.flowing, "idle upstream branch must stay still");
    }

    #[test]
    fn flowing_edges_sync_to_display_refresh_only_while_focused_and_motion_enabled() {
        use cpui::{App, Context, Offscreen};
        use super::super::node_settings::NodeSettings;

        struct Host {
            canvas: GraphCanvas,
            theme: SegalTheme,
            project: Project,
            catalog: Vec<NodeMeta>,
            settings: NodeSettings,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let settings = CardSettings { state: &mut self.settings, can_edit: true, unlocked: true };
                let _ = self.canvas.show(ui, &self.theme, &self.project, &self.catalog, None, true, true, false, false, settings);
            }
        }

        let project = sample_project();
        let live = std::collections::BTreeSet::from(["in.chat".to_owned(), "tx.send".to_owned(), "out.chatbox".to_owned()]);
        let catalog = super::super::search::build_node_catalog_with_state(
            &project,
            &project.config_summary,
            false,
            &std::collections::BTreeSet::new(),
            &live,
        );
        let start = Instant::now();
        let mut target = Offscreen::new(1200.0, 700.0, 1.0).unwrap();

        for (reduced, focused, expect_repaint) in [(false, true, true), (false, false, false), (true, true, false)] {
            let theme = SegalTheme::lilac().with_reduced_motion(reduced);
            let mut canvas = GraphCanvas { animate_active_edges: true, ..GraphCanvas::default() };
            canvas.camera = Camera { zoom: 1.0, pan_x: 0.0, pan_y: 0.0 };
            let mut host = Host { canvas, theme, project: project.clone(), catalog: catalog.clone(), settings: NodeSettings::default() };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(focused);
            ctx.input.time = Some(start);
            let _ = ctx.frame(&mut target, &mut host);
            ctx.input.time = Some(start + Duration::from_millis(16));
            let out = ctx.frame(&mut target, &mut host);
            assert_eq!(out.repaint, expect_repaint, "reduced={reduced}, focused={focused}");
            assert_eq!(out.wake, None, "must not use fixed-interval timer wake");
        }
    }
}
