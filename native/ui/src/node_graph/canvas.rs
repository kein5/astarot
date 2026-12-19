//! CPUI 0.4.0 node graph canvas: background grid, viewport-culled typed cubic Bezier edges,
//! subtree `scale`/`translate` host for individual focusable node widgets (Decision 366 Q5),
//! roving `tab_stop` (Report C §3), pointer pan/zoom/drag, and <= 620px vertical layout.

use std::collections::HashMap;

use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::{
    GraphEdge, GraphNode, PortKind, is_safety_guarded_kind, ports_for_kind,
};
use astarot_core::controller::messages::plan::view_state::{PAN_LIMIT, ZOOM_MAX, ZOOM_MIN};
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Color, FillRule, Font, FontWeight, Key, LineCap, Path, Rect, Response, Sizing, StrokeStyle, Ui};
use segal_cpui::SegalTheme;

use super::search::{NodeLane, NodeMeta, port_label};

/// Logical card dimensions in graph coordinates.
pub const NODE_WIDTH: f32 = 228.0;
pub const NODE_HEIGHT: f32 = 96.0;

/// Maximum automatic Fit View zoom (Report C §2: 135%).
pub const FIT_MAX_ZOOM: f32 = 1.35;

/// Manual +/- zoom step in logical ratio (Report C §2: 20 percentage points).
pub const ZOOM_STEP: f32 = 0.20;

/// Width at or below which the graph switches to vertical stacked lanes (Report C §2: 620px).
pub const VERTICAL_BREAKPOINT: f32 = 620.0;

/// Level-of-detail threshold below which secondary summary/port text is omitted for legibility
/// and CPU rasterization budget (calibrated against the 50-node / 80-edge benchmark).
pub const LOD_DETAIL_THRESHOLD: f32 = 0.55;

/// Margin around the viewport in screen px for culling off-screen edges and nodes.
const CULL_MARGIN: f32 = 120.0;

/// Safety clamp well below CPUI render's 8_000_000 px vector path limit.
const MAX_SAFE_PATH_COORD: f32 = 100_000.0;

const NODE_KEYS: [Key; 7] = [
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Enter,
    Key::Space,
    Key::Escape,
];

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
    pub fn zoom_percent(self) -> i32 {
        (self.zoom * 100.0).round() as i32
    }

    pub fn graph_to_local(self, gx: f32, gy: f32) -> (f32, f32) {
        (self.pan_x + gx * self.zoom, self.pan_y + gy * self.zoom)
    }

    /// Zooms around a viewport-local point `(lx, ly)`, keeping that graph point fixed on screen.
    pub fn zoom_at(&mut self, lx: f32, ly: f32, new_zoom: f32) {
        let clamped = new_zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        if (clamped - self.zoom).abs() < f32::EPSILON {
            return;
        }
        let gx = (lx - self.pan_x) / self.zoom;
        let gy = (ly - self.pan_y) / self.zoom;
        self.zoom = clamped;
        self.pan_x = (lx - gx * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan_y = (ly - gy * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
    }

    /// Fits all nodes inside `(viewport_w, viewport_h)` up to [`FIT_MAX_ZOOM`].
    pub fn fit_nodes(&mut self, nodes: &[GraphNode], viewport_w: f32, viewport_h: f32) {
        if nodes.is_empty() || viewport_w <= 1.0 || viewport_h <= 1.0 {
            *self = Self::default();
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for n in nodes {
            let x = n.xy[0] as f32;
            let y = n.xy[1] as f32;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + NODE_WIDTH);
            max_y = max_y.max(y + NODE_HEIGHT);
        }
        let pad = 36.0;
        let content_w = (max_x - min_x).max(NODE_WIDTH);
        let content_h = (max_y - min_y).max(NODE_HEIGHT);
        let avail_w = (viewport_w - pad * 2.0).max(64.0);
        let avail_h = (viewport_h - pad * 2.0).max(64.0);
        let zoom = (avail_w / content_w).min(avail_h / content_h).clamp(ZOOM_MIN, FIT_MAX_ZOOM);
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        self.zoom = zoom;
        self.pan_x = (viewport_w * 0.5 - cx * zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan_y = (viewport_h * 0.5 - cy * zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
    }

    /// Centers the camera on `node`. When `ensure_readable` is true and zoom is below 80%,
    /// restores zoom to 100% (Report C §2).
    pub fn center_on(&mut self, node: &GraphNode, viewport_w: f32, viewport_h: f32, ensure_readable: bool) {
        if ensure_readable && self.zoom < 0.80 {
            self.zoom = 1.0;
        }
        let cx = node.xy[0] as f32 + NODE_WIDTH * 0.5;
        let cy = node.xy[1] as f32 + NODE_HEIGHT * 0.5;
        self.pan_x = (viewport_w * 0.5 - cx * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan_y = (viewport_h * 0.5 - cy * self.zoom).clamp(-PAN_LIMIT, PAN_LIMIT);
    }

    /// Pans only if `node` lies outside the padded viewport (for keyboard arrow traversal).
    pub fn reveal_node(&mut self, node: &GraphNode, viewport_w: f32, viewport_h: f32) {
        self.reveal_node_in_bounds(node, Rect::new(0.0, 0.0, viewport_w, viewport_h));
    }

    /// Pans by the minimum delta needed so `node` is unobstructed inside `visible_local`
    /// (in viewport-local coordinates). Leaves the camera untouched if already visible.
    pub fn reveal_node_in_bounds(&mut self, node: &GraphNode, visible_local: Rect) -> bool {
        if visible_local.w <= 1.0 || visible_local.h <= 1.0 {
            return false;
        }
        let (x0, y0) = self.graph_to_local(node.xy[0] as f32, node.xy[1] as f32);
        let x1 = x0 + NODE_WIDTH * self.zoom;
        let y1 = y0 + NODE_HEIGHT * self.zoom;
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

/// Active pointer drag gesture on the canvas.
#[derive(Debug, Clone)]
enum DragGesture {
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
        moved: bool,
    },
}

/// Events produced by the canvas widget in a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum CanvasEvent {
    SelectNode { id: String, focus_inspector: bool },
    ClearSelection,
    CloseDrawer,
    FocusNode(String),
    MoveNodePreview { id: String, xy: [i32; 2] },
    CommitNodeMove { id: String, from_xy: [i32; 2], to_xy: [i32; 2] },
    CameraChanged,
    OpenSearch,
    ZoomIn,
    ZoomOut,
    FitView,
    CenterSelection,
}

/// Interactive state of the graph canvas.
#[derive(Debug, Default)]
pub struct GraphCanvas {
    pub camera: Camera,
    pub viewport: Rect,
    /// Window-space rectangle currently covered by an overlaid detail or search panel.
    /// Pointer events inside this rectangle belong to the overlay and never pan/zoom the canvas.
    pub overlay_rect: Option<Rect>,
    drag: Option<DragGesture>,
    /// Node that should receive CPUI keyboard focus on the next frame.
    pending_focus: Option<String>,
    /// Last node focused or navigated to, used as the single roving Tab stop.
    pub roving_focus_id: Option<String>,
}

impl GraphCanvas {
    pub fn request_focus_node(&mut self, id: String) {
        self.roving_focus_id = Some(id.clone());
        self.pending_focus = Some(id);
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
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
        can_drag_nodes: bool,
        vertical_mode: bool,
    ) -> Vec<CanvasEvent> {
        let mut events = Vec::new();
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

        if vertical_mode {
            // Finalize any active wide-mode drag so previewed coordinates are not orphaned without Undo.
            if let Some(DragGesture::Node { id, start_xy, moved: true, .. }) = self.drag.take() {
                if let Some(node) = project.graph.nodes.iter().find(|n| n.id == id) {
                    events.push(CanvasEvent::CommitNodeMove {
                        id,
                        from_xy: start_xy,
                        to_xy: node.xy,
                    });
                }
            }
            self.show_vertical(ui, theme, catalog, selected_id, &mut events);
            return events;
        }

        let nodes_by_id: HashMap<&str, &GraphNode> = project.graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let meta_by_id: HashMap<&str, &NodeMeta> = catalog.iter().map(|m| (m.id.as_str(), m)).collect();

        // Snapshot edges and node rectangles for background painting.
        let edges_snapshot: Vec<PaintedEdge> = project
            .graph
            .edges
            .iter()
            .filter_map(|edge| build_painted_edge(edge, &nodes_by_id, selected_id, theme))
            .collect();
        let camera = self.camera;
        let palette = theme.palette;

        let (_, outer_resp) = ui
            .stack()
            .fill()
            .overflow_hidden()
            .bg(palette.rail)
            .rounded(theme.radii.control)
            .border(1.0, palette.border)
            .children_with_response(|ui| {
                // Layer 1: Background grid + viewport-culled cubic Bezier splines.
                let bg_resp = ui
                    .canvas(Sizing::FILL, Sizing::FILL)
                    .track_pointer()
                    .aria_label(tr!(ng::CANVAS_LABEL))
                    .paint(|p| {
                        let (vw, vh) = p.size();
                        p.rect(Rect::new(0.0, 0.0, vw, vh), palette.rail);
                        if camera.zoom >= LOD_DETAIL_THRESHOLD {
                            paint_dot_grid(p, vw, vh, camera, palette.border.alpha(0.32));
                        }
                        for pe in &edges_snapshot {
                            paint_edge(p, pe, camera, vw, vh);
                        }
                    });

                // Layer 2: CPUI 0.4.0 subtree scale/translate container hosting individual
                // focusable node widgets (Decision 366 Q5).
                let vw = self.viewport.w.max(bg_resp.rect().w);
                let vh = self.viewport.h.max(bg_resp.rect().h);
                let show_detail = camera.zoom >= LOD_DETAIL_THRESHOLD;
                let mut node_resps: Vec<(String, Response)> = Vec::with_capacity(catalog.len());

                ui.stack()
                    .fill()
                    .overflow_hidden()
                    .scale(camera.zoom)
                    .translate(camera.pan_x, camera.pan_y)
                    .children(|ui| {
                        for meta in catalog {
                            let Some(node) = nodes_by_id.get(meta.id.as_str()).copied() else {
                                continue;
                            };
                            let is_selected = selected_id == Some(meta.id.as_str());
                            let is_roving = self.roving_focus_id.as_deref() == Some(meta.id.as_str());
                            let is_pending_focus = self.pending_focus.as_deref() == Some(meta.id.as_str());

                            // Viewport culling: skip widgets completely off-screen unless focused/selected.
                            if vw > 1.0 && vh > 1.0 && !is_selected && !is_roving && !is_pending_focus {
                                let (lx, ly) = camera.graph_to_local(node.xy[0] as f32, node.xy[1] as f32);
                                let sw = NODE_WIDTH * camera.zoom;
                                let sh = NODE_HEIGHT * camera.zoom;
                                if lx + sw < -CULL_MARGIN
                                    || ly + sh < -CULL_MARGIN
                                    || lx > vw + CULL_MARGIN
                                    || ly > vh + CULL_MARGIN
                                {
                                    continue;
                                }
                            }

                            let resp = ui.key(("ng-node", meta.id.as_str()), |ui| {
                                render_node_widget(
                                    ui,
                                    theme,
                                    node,
                                    meta,
                                    is_selected,
                                    is_roving,
                                    show_detail,
                                )
                            });
                            if is_pending_focus {
                                ui.focus(&resp);
                                self.pending_focus = None;
                            }
                            node_resps.push((meta.id.clone(), resp));
                        }
                    });

                self.handle_interactions(
                    ui,
                    &bg_resp,
                    &node_resps,
                    &nodes_by_id,
                    &meta_by_id,
                    catalog,
                    selected_id,
                    wheel_zoom,
                    can_drag_nodes,
                    &mut events,
                );
            });

        self.viewport = outer_resp.rect();
        events
    }

    /// <= 620px vertical list/flow layout keeping stable node IDs without mutating saved `xy`.
    fn show_vertical(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        catalog: &[NodeMeta],
        selected_id: Option<&str>,
        events: &mut Vec<CanvasEvent>,
    ) {
        let lanes = [
            (NodeLane::Outgoing, ng::LANE_OUTGOING),
            (NodeLane::Incoming, ng::LANE_INCOMING),
            (NodeLane::Files, ng::LANE_FILES),
        ];
        let (_, area) = ui
            .scroll()
            .fill()
            .p(theme.spacing.small)
            .bg(theme.palette.rail)
            .rounded(theme.radii.control)
            .border(1.0, theme.palette.border)
            .children_with_response(|ui| {
                ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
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
                            let aria = node_aria_label(meta, is_selected);
                            let state_word = if meta.enabled { ng::STATUS_ON } else { ng::STATUS_OFF };
                            let short_summary = truncate_chars(&meta.summary, 16);
                            let label = if meta.enabled {
                                format!("{:02}  {} · {}", meta.number, meta.title, short_summary)
                            } else {
                                format!("{:02}  {} ({})", meta.number, meta.title, state_word)
                            };
                            let resp = ui.key(("ng-vnode", meta.id.as_str()), |ui| {
                                ui.button(&label)
                                    .small()
                                    .when(is_selected, |b| b.primary())
                                    .when(!is_selected, |b| b.outline())
                                    .w_fill()
                                    .tab_stop(is_roving)
                                    .aria_label(&aria)
                                    .response()
                            });
                            if self.pending_focus.as_deref() == Some(meta.id.as_str()) {
                                ui.focus(&resp);
                                self.pending_focus = None;
                            }
                            if resp.clicked() {
                                self.roving_focus_id = Some(meta.id.clone());
                                events.push(CanvasEvent::SelectNode {
                                    id: meta.id.clone(),
                                    focus_inspector: false,
                                });
                            }
                            if resp.focused() && ui.input().preedit.is_empty() {
                                self.handle_node_keyboard(ui, None, &meta.id, catalog, events);
                                if ui.input().text.contains('/') {
                                    events.push(CanvasEvent::OpenSearch);
                                }
                            }
                        }
                    }
                });
            });
        self.viewport = area.rect();
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_interactions(
        &mut self,
        ui: &mut Ui<'_>,
        bg_resp: &Response,
        node_resps: &[(String, Response)],
        nodes_by_id: &HashMap<&str, &GraphNode>,
        _meta_by_id: &HashMap<&str, &NodeMeta>,
        catalog: &[NodeMeta],
        selected_id: Option<&str>,
        wheel_zoom: bool,
        can_drag_nodes: bool,
        events: &mut Vec<CanvasEvent>,
    ) {
        let viewport = bg_resp.rect();
        if viewport.w > 0.0 && viewport.h > 0.0 {
            self.viewport = viewport;
        }
        let pointer = ui.input().pointer;
        let pointer_over_overlay = self
            .overlay_rect
            .is_some_and(|r| pointer.is_some_and(|(x, y)| r.contains(x, y)));
        let pointer_in_viewport =
            !pointer_over_overlay && pointer.is_some_and(|(x, y)| viewport.contains(x, y));

        // 1. Pinch zoom (trackpad pinch or Ctrl+wheel via CPUI).
        // `Ui::pinch_on` already returns viewport-local coordinates (`pinch.center - rect.origin`).
        if let Some(pinch) = ui.pinch_on(bg_resp) {
            let next = self.camera.zoom * pinch.factor;
            self.camera.zoom_at(pinch.center.0, pinch.center.1, next);
            events.push(CanvasEvent::CameraChanged);
        }

        // 2. Mouse wheel over viewport: bare wheel zooms by default (Decision 366 Q2),
        // or pans when wheel_zoom is toggled off (Ctrl+wheel always zooms).
        let scroll_y = ui.input().scroll;
        let scroll_x = ui.input().scroll_x;
        if pointer_in_viewport && (scroll_y.abs() > f32::EPSILON || scroll_x.abs() > f32::EPSILON) {
            let (px, py) = pointer.unwrap_or((viewport.x + viewport.w * 0.5, viewport.y + viewport.h * 0.5));
            let lx = px - viewport.x;
            let ly = py - viewport.y;
            if wheel_zoom || ui.input().command {
                let factor = (-scroll_y / 240.0).clamp(-0.5, 0.5).exp();
                let next = self.camera.zoom * factor;
                self.camera.zoom_at(lx, ly, next);
            } else {
                self.camera.pan_x = (self.camera.pan_x - scroll_x).clamp(-PAN_LIMIT, PAN_LIMIT);
                self.camera.pan_y = (self.camera.pan_y - scroll_y).clamp(-PAN_LIMIT, PAN_LIMIT);
            }
            events.push(CanvasEvent::CameraChanged);
        }

        // 3. Keyboard navigation on any focused node widget.
        let mut any_node_focused = false;
        for (id, resp) in node_resps {
            if resp.focused() {
                any_node_focused = true;
                self.roving_focus_id = Some(id.clone());
                if ui.input().preedit.is_empty() {
                    self.handle_node_keyboard(ui, Some(resp), id, catalog, events);
                    self.handle_canvas_shortcuts(ui, selected_id, events);
                }
            }
        }
        if !any_node_focused && bg_resp.focused() && ui.input().preedit.is_empty() {
            self.handle_canvas_shortcuts(ui, selected_id, events);
        }

        // 4. Start drag gestures: node press, middle-button pan, or empty-space left pan.
        let mut hit_node_press = false;
        if self.drag.is_none() && !pointer_over_overlay {
            for (id, resp) in node_resps {
                if resp.pressed()
                    && let Some(ptr) = pointer
                    && let Some(node) = nodes_by_id.get(id.as_str())
                {
                    hit_node_press = true;
                    self.roving_focus_id = Some(id.clone());
                    self.drag = Some(DragGesture::Node {
                        id: id.clone(),
                        start_pointer: ptr,
                        start_xy: node.xy,
                        moved: false,
                    });
                    break;
                }
            }
        }
        if self.drag.is_none() && !hit_node_press && !pointer_over_overlay {
            if pointer_in_viewport && ui.input().middle_pressed
                && let Some(ptr) = pointer
            {
                self.drag = Some(DragGesture::Pan {
                    start_pointer: ptr,
                    start_pan: (self.camera.pan_x, self.camera.pan_y),
                    moved: false,
                    middle: true,
                });
            } else if bg_resp.pressed()
                && let Some(ptr) = pointer
            {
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
                DragGesture::Pan { start_pointer, start_pan, mut moved, middle } => {
                    let still_down = if middle { ui.input().middle_down } else { ui.input().down };
                    if let Some(ptr) = pointer {
                        let dx = ptr.0 - start_pointer.0;
                        let dy = ptr.1 - start_pointer.1;
                        if dx.hypot(dy) > 3.0 {
                            moved = true;
                        }
                        if still_down && moved {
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
                            events.push(CanvasEvent::ClearSelection);
                        }
                    }
                }
                DragGesture::Node { id, start_pointer, start_xy, mut moved } => {
                    let still_down = ui.input().down;
                    let mut target_xy = start_xy;
                    if let Some(ptr) = pointer {
                        let dx = ptr.0 - start_pointer.0;
                        let dy = ptr.1 - start_pointer.1;
                        if can_drag_nodes && dx.hypot(dy) > 4.0 {
                            moved = true;
                        }
                        if moved {
                            let gx = (dx / self.camera.zoom).round() as i32;
                            let gy = (dy / self.camera.zoom).round() as i32;
                            target_xy = [start_xy[0] + gx, start_xy[1] + gy];
                        }
                    }
                    if still_down {
                        if moved {
                            events.push(CanvasEvent::MoveNodePreview { id: id.clone(), xy: target_xy });
                        }
                        self.drag = Some(DragGesture::Node { id, start_pointer, start_xy, moved });
                    } else {
                        self.drag = None;
                        if moved {
                            events.push(CanvasEvent::CommitNodeMove {
                                id,
                                from_xy: start_xy,
                                to_xy: target_xy,
                            });
                        } else {
                            events.push(CanvasEvent::SelectNode { id, focus_inspector: false });
                        }
                    }
                }
            }
        }
    }

    fn handle_node_keyboard(
        &mut self,
        ui: &mut Ui<'_>,
        canvas_resp: Option<&Response>,
        current_id: &str,
        catalog: &[NodeMeta],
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
        if pressed(ui, Key::Right) || pressed(ui, Key::Down) {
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
        } else if pressed(ui, Key::Escape) {
            events.push(CanvasEvent::CloseDrawer);
        }
    }

    fn handle_canvas_shortcuts(&self, ui: &mut Ui<'_>, selected_id: Option<&str>, events: &mut Vec<CanvasEvent>) {
        // Check character shortcuts (+, -, 0, /, .) without stealing IME input.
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
        }
    }
}

/// Accessible label carrying number, name, destination, state, and selection (Report C §3).
pub fn node_aria_label(meta: &NodeMeta, selected: bool) -> String {
    let state = if meta.enabled { ng::STATUS_ON } else { ng::STATUS_OFF };
    let sel = if selected { ng::STATUS_SELECTED } else { ng::STATUS_NOT_SELECTED };
    tr!(
        ng::NODE_ARIA,
        number = format!("{:02}", meta.number),
        name = meta.title.as_str(),
        destination = meta.destination.as_str(),
        state = state.to_string(),
        selected = sel.to_string()
    )
    .to_string()
}

/// Port color from Segal palette (always paired with shape + label text).
pub fn port_color(kind: PortKind, theme: &SegalTheme) -> Color {
    match kind {
        PortKind::Audio => theme.palette.speaker_b,
        PortKind::Text => theme.palette.primary,
        PortKind::Event => theme.palette.speaker_c,
    }
}

/// Draws a single node as its own focusable CPUI widget inside the transformed graph container.
fn render_node_widget(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    node: &GraphNode,
    meta: &NodeMeta,
    selected: bool,
    roving_tab_stop: bool,
    show_detail: bool,
) -> Response {
    let palette = theme.palette;
    let aria = node_aria_label(meta, selected);
    let accent = port_color(meta.primary_port, theme);
    let (in_ports, out_ports) = ports_for_kind(&node.kind);
    let guarded = is_safety_guarded_kind(&node.kind);
    let number_str = format!("{:02}", meta.number);
    let title = meta.title.clone();
    let summary = meta.summary.clone();
    let enabled = meta.enabled;
    let in_label = in_ports.first().map(|p| (p.kind, port_label(p.kind).to_string()));
    let out_label = out_ports.first().map(|p| (p.kind, port_label(p.kind).to_string()));

    let mut result = None;
    ui.column()
        .absolute()
        .left(node.xy[0] as f32)
        .top(node.xy[1] as f32)
        .children(|ui| {
            let mut canvas = ui
                .canvas(NODE_WIDTH, NODE_HEIGHT)
                .aria_role(Role::Button)
                .aria_label(&aria)
                .rounded(theme.radii.control);
            // Roving Tabindex: only the active node registers as focusable/Tab stop,
            // so Tab crosses the entire graph in one stop while Arrow keys move node-by-node.
            if roving_tab_stop {
                canvas = canvas.keys(&NODE_KEYS);
            }
            let resp = canvas.paint(|p| {
                    let (w, h) = p.size();
                    let rect = Rect::new(0.0, 0.0, w, h);
                    let hovered = p.response().hovered();
                    let focused = p.response().focused();

                    // Quiet neutral card fill (Winc grammar + Segal Dark Studio surface).
                    let fill = if !enabled {
                        palette.canvas
                    } else if selected {
                        palette.surface_elevated
                    } else if hovered {
                        palette.surface_elevated
                    } else {
                        palette.surface
                    };
                    let border_color = if focused {
                        palette.focus
                    } else if selected {
                        palette.primary
                    } else if hovered {
                        palette.field_border
                    } else {
                        palette.border
                    };
                    let border_w = if selected || focused { 2.0 } else { 1.0 };

                    // Outer border + inner card fill (clean single elevation, no blurry halo).
                    p.rounded(rect, theme.radii.control, border_color);
                    let inner = Rect::new(border_w, border_w, (w - border_w * 2.0).max(0.0), (h - border_w * 2.0).max(0.0));
                    p.rounded(inner, (theme.radii.control - border_w).max(0.0), fill);

                    // Top header row: small port-type glyph + number + node title (measured to card width).
                    draw_port_shape(p, meta.primary_port, (16.0, 19.0), 4.5, if enabled { accent } else { palette.field_border });
                    p.text(
                        Font::ui(11.0).weight(FontWeight::SEMIBOLD),
                        (26.0, 12.0),
                        &number_str,
                        palette.description_text,
                    );
                    let title_font = Font::ui(12.5).weight(FontWeight::SEMIBOLD);
                    let title_text = fit_text(p, title_font, &title, (w - 58.0).max(40.0));
                    p.text(
                        title_font,
                        (46.0, 11.0),
                        &title_text,
                        if enabled { palette.text } else { palette.secondary_text },
                    );

                    // LOD detail rows: hidden below LOD_DETAIL_THRESHOLD for legibility & CPU budget.
                    if show_detail {
                        let summary_font = Font::ui(11.5);
                        let summary_text = fit_text(p, summary_font, &summary, (w - 24.0).max(40.0));
                        p.text(
                            summary_font,
                            (12.0, 39.0),
                            &summary_text,
                            if guarded { palette.state_warning } else { palette.secondary_text },
                        );

                        // Port badges at bottom: color + shape + text label (pixel-measured).
                        let port_font = Font::ui(10.5);
                        if let Some((kind, text)) = &in_label {
                            let c = if enabled { port_color(*kind, theme) } else { palette.field_border };
                            draw_port_shape(p, *kind, (14.0, h - 16.0), 3.8, c);
                            p.text(port_font, (24.0, h - 22.0), text, palette.description_text);
                        }
                        if let Some((kind, text)) = &out_label {
                            let c = if enabled { port_color(*kind, theme) } else { palette.field_border };
                            draw_port_shape(p, *kind, (w - 14.0, h - 16.0), 3.8, c);
                            let text_w = p.measure(port_font, text);
                            let label_x = (w - 24.0 - text_w).max(w * 0.5);
                            p.text(port_font, (label_x, h - 22.0), text, palette.description_text);
                        }
                    }
                });
            result = Some(resp);
        });
    result.expect("node widget rendered")
}

/// Draws a distinct geometric shape per [`PortKind`] (circle = Audio, square = Text, diamond = Event)
/// so color never carries meaning alone.
fn draw_port_shape(p: &mut cpui::Painter<'_>, kind: PortKind, center: (f32, f32), r: f32, color: Color) {
    match kind {
        PortKind::Audio => {
            p.rounded(Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0), r, color);
        }
        PortKind::Text => {
            p.rounded(Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0), 2.0, color);
        }
        PortKind::Event => {
            let mut path = Path::new();
            path.move_to(center.0, center.1 - r)
                .line_to(center.0 + r, center.1)
                .line_to(center.0, center.1 + r)
                .line_to(center.0 - r, center.1)
                .close();
            p.fill_path(&path, FillRule::NonZero, color);
        }
    }
}

fn fit_text(p: &cpui::Painter<'_>, font: Font, s: &str, max_width: f32) -> String {
    if p.measure(font, s) <= max_width {
        return s.to_owned();
    }
    let ellipsis = "…";
    let mut out = String::new();
    for ch in s.chars() {
        let mut candidate = out.clone();
        candidate.push(ch);
        candidate.push_str(ellipsis);
        if p.measure(font, &candidate) > max_width {
            break;
        }
        out.push(ch);
    }
    out.push_str(ellipsis);
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// Precomputed edge geometry in graph space.
struct PaintedEdge {
    from: (f32, f32),
    to: (f32, f32),
    color: Color,
    enabled: bool,
    highlighted: bool,
}

fn build_painted_edge(
    edge: &GraphEdge,
    nodes: &HashMap<&str, &GraphNode>,
    selected_id: Option<&str>,
    theme: &SegalTheme,
) -> Option<PaintedEdge> {
    let from_node = nodes.get(edge.from[0].as_str())?;
    let to_node = nodes.get(edge.to[0].as_str())?;
    let (_, out_ports) = ports_for_kind(&from_node.kind);
    let kind = out_ports
        .iter()
        .find(|p| p.id == edge.from[1])
        .map_or(PortKind::Text, |p| p.kind);

    let enabled = edge.is_enabled();
    let highlighted = selected_id.is_some_and(|sel| sel == from_node.id || sel == to_node.id);
    let color = if !enabled {
        theme.palette.field_border.alpha(0.45)
    } else if highlighted {
        port_color(kind, theme)
    } else {
        port_color(kind, theme).alpha(0.75)
    };

    Some(PaintedEdge {
        from: (from_node.xy[0] as f32 + NODE_WIDTH, from_node.xy[1] as f32 + NODE_HEIGHT * 0.55),
        to: (to_node.xy[0] as f32, to_node.xy[1] as f32 + NODE_HEIGHT * 0.55),
        color,
        enabled,
        highlighted,
    })
}

fn paint_dot_grid(p: &mut cpui::Painter<'_>, vw: f32, vh: f32, camera: Camera, color: Color) {
    let spacing = 32.0 * camera.zoom;
    if spacing < 10.0 || vw <= 0.0 || vh <= 0.0 {
        return;
    }
    let start_x = camera.pan_x.rem_euclid(spacing);
    let start_y = camera.pan_y.rem_euclid(spacing);
    let dot = (1.5 * camera.zoom).clamp(1.0, 2.5);
    let mut y = start_y;
    while y < vh {
        let mut x = start_x;
        while x < vw {
            p.rect(Rect::new(x, y, dot, dot), color);
            x += spacing;
        }
        y += spacing;
    }
}

fn paint_edge(p: &mut cpui::Painter<'_>, edge: &PaintedEdge, camera: Camera, vw: f32, vh: f32) {
    let (x0, y0) = camera.graph_to_local(edge.from.0, edge.from.1);
    let (x1, y1) = camera.graph_to_local(edge.to.0, edge.to.1);

    // Viewport culling before building any path (also guarantees coordinates stay below CPUI's 8M px cap).
    let min_x = x0.min(x1);
    let max_x = x0.max(x1);
    let min_y = y0.min(y1);
    let max_y = y0.max(y1);
    if max_x < -CULL_MARGIN || min_x > vw + CULL_MARGIN || max_y < -CULL_MARGIN || min_y > vh + CULL_MARGIN {
        return;
    }

    let clamp = |v: f32| v.clamp(-MAX_SAFE_PATH_COORD, MAX_SAFE_PATH_COORD);
    let (x0, y0, x1, y1) = (clamp(x0), clamp(y0), clamp(x1), clamp(y1));
    let dx = ((x1 - x0).abs() * 0.45).max(40.0 * camera.zoom);
    let mut path = Path::new();
    path.move_to(x0, y0)
        .cubic_to(clamp(x0 + dx), y0, clamp(x1 - dx), y1, x1, y1);

    let width = if edge.highlighted {
        (2.6 * camera.zoom).clamp(1.6, 3.6)
    } else {
        (1.8 * camera.zoom).clamp(1.2, 2.8)
    };
    let dashes = [6.0 * camera.zoom.clamp(0.5, 1.5), 4.0 * camera.zoom.clamp(0.5, 1.5)];
    let style = if edge.enabled {
        StrokeStyle::new(width).cap(LineCap::Round)
    } else {
        StrokeStyle::new(width).cap(LineCap::Round).dash(&dashes, 0.0)
    };
    p.stroke_path(&path, style, edge.color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Config, Environment, Platform as CorePlatform};
    use astarot_core::controller::messages::plan::view_state::SavedViewport;
    use cpui::{App, Context, Offscreen};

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
        let (x0, y0) = cam.graph_to_local(50_000.0, 50_000.0);
        assert!(x0 >= 0.0 && x0 + NODE_WIDTH * cam.zoom <= 800.0 + 1.0, "far node x0={x0} outside viewport");
        assert!(y0 >= 0.0 && y0 + NODE_HEIGHT * cam.zoom <= 600.0 + 1.0, "far node y0={y0} outside viewport");
        // Persisting through SavedViewport::sanitized keeps the same pan without clipping to ±50_000.
        let saved = SavedViewport { zoom: cam.zoom, pan: [cam.pan_x, cam.pan_y] }.sanitized().unwrap();
        assert!((saved.pan[0] - cam.pan_x).abs() < 0.5);
        assert!((saved.pan[1] - cam.pan_y).abs() < 0.5);
    }

    #[test]
    fn vertical_mode_updates_viewport_commits_active_drag_and_opens_search_on_slash() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = sample_project();
        project.set_node_xy("in.mic", [140, 120]);
        let catalog = super::super::search::build_node_catalog(&project);
        let theme = SegalTheme::dark_studio();
        struct Host {
            canvas: GraphCanvas,
            project: Project,
            catalog: Vec<NodeMeta>,
            theme: SegalTheme,
            events: Vec<CanvasEvent>,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.events.extend(self.canvas.show(ui, &self.theme, &self.project, &self.catalog, None, true, true, true));
            }
        }
        let mut host = Host { canvas: GraphCanvas::default(), project, catalog, theme, events: Vec::new() };
        // Simulate an active node drag carried over from wide mode before resizing to vertical mode.
        host.canvas.drag = Some(DragGesture::Node {
            id: "in.mic".into(),
            start_pointer: (0.0, 0.0),
            start_xy: [24, 36],
            moved: true,
        });
        host.canvas.request_focus_node("in.mic".into());

        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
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
        let theme = SegalTheme::dark_studio();
        struct Host {
            canvas: GraphCanvas,
            project: Project,
            catalog: Vec<NodeMeta>,
            theme: SegalTheme,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                // Offset the canvas viewport away from (0, 0) just like the real top bar does.
                ui.column().fill().pt(120.0).pl(80.0).children(|ui| {
                    let _ = self.canvas.show(ui, &self.theme, &self.project, &self.catalog, None, true, true, false);
                });
            }
        }
        let mut host = Host { canvas: GraphCanvas::default(), project, catalog, theme };
        let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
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
}
