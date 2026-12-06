//! Linux Wayland `zwlr_layer_shell_v1` overlay backend.
//!
//! Targets wlroots-based compositors (Sway, Hyprland, River, Wayfire) and KDE Plasma 6 / KWin,
//! which advertise the `zwlr_layer_shell_v1` global. Compositors that do not implement
//! `zwlr_layer_shell_v1` (such as GNOME / Mutter) fail cleanly at bind time with
//! [`WaylandConnectError::LayerShellUnsupported`], allowing [`crate::linux::default_linux_backend`]
//! to fall back to XWayland (when `DISPLAY` is available) or return [`OverlayError::Unsupported`].
//!
//! Uses `smithay-client-toolkit` (`calloop` + `wl_shm` `SlotPool`) and `wayland-client` already
//! locked in the workspace, sharing the [`crate::caption::CaptionRenderer`] software glyph layer
//! with the Windows and X11 backends.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::channel::{self, Channel, Sender};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopSignal};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
    registry_handlers,
};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_output, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};

use crate::caption::CaptionRenderer;
use crate::{
    OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec,
    validate_spec_against_capabilities,
};

/// Capabilities exposed by [`WaylandOverlayBackend`] on compositors with `zwlr_layer_shell_v1`.
pub const WAYLAND_OVERLAY_CAPABILITIES: OverlayCapabilities = OverlayCapabilities {
    always_on_top: true,
    frameless: true,
    transparent: true,
    click_through: true,
    skip_taskbar: true,
    programmatic_placement: true,
};

/// Explicit message returned when a Wayland compositor lacks `zwlr_layer_shell_v1` (e.g. GNOME/Mutter).
pub const WAYLAND_LAYER_SHELL_PROTOCOL_MISSING: &str =
    "wayland compositor does not expose zwlr_layer_shell_v1 (e.g. GNOME/Mutter)";

/// Structured connection error so [`crate::linux::default_linux_backend`] can distinguish missing
/// `zwlr_layer_shell_v1` (GNOME/Mutter -> XWayland fallback) from transport errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaylandConnectError {
    /// The Wayland compositor is reachable, but does not advertise `zwlr_layer_shell_v1`.
    LayerShellUnsupported,
    /// Socket connection, registry sync, or required core global (`wl_compositor` / `wl_shm`) failed.
    Backend(String),
}

impl WaylandConnectError {
    /// Converts this connection error into an [`OverlayError`].
    pub fn into_overlay_error(self) -> OverlayError {
        match self {
            Self::LayerShellUnsupported => {
                OverlayError::Unsupported(WAYLAND_LAYER_SHELL_PROTOCOL_MISSING)
            }
            Self::Backend(msg) => OverlayError::Backend(msg),
        }
    }
}

/// Pure layer-shell placement attributes derived from an [`OverlayWindowSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerPlacement {
    pub layer: Layer,
    pub anchor: Anchor,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub width: u32,
    pub height: u32,
    pub exclusive_zone: i32,
    pub keyboard_interactivity: KeyboardInteractivity,
}

/// Computes `zwlr_layer_shell_v1` parameters for `spec`.
pub fn compute_layer_placement(spec: &OverlayWindowSpec) -> LayerPlacement {
    let layer = if spec.always_on_top {
        Layer::Overlay
    } else {
        Layer::Top
    };
    LayerPlacement {
        layer,
        anchor: Anchor::TOP | Anchor::LEFT,
        margin_top: spec.bounds.y,
        margin_right: 0,
        margin_bottom: 0,
        margin_left: spec.bounds.x,
        width: spec.bounds.width.max(1),
        height: spec.bounds.height.max(1),
        // Never displace desktop panels or reserve work-area space.
        exclusive_zone: -1,
        // Overlays must not steal keyboard focus from VRChat or other desktop apps.
        keyboard_interactivity: KeyboardInteractivity::None,
    }
}

/// Layer-shell namespace identifier for each [`OverlayKind`].
pub const fn layer_namespace(kind: OverlayKind) -> &'static str {
    match kind {
        OverlayKind::Caption => "astarot-caption",
        OverlayKind::CompanionHexagram => "astarot-companion",
        OverlayKind::Avatar => "astarot-avatar",
    }
}

enum WaylandCommand {
    Open {
        spec: OverlayWindowSpec,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Update {
        spec: OverlayWindowSpec,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    SetClickThrough {
        kind: OverlayKind,
        enabled: bool,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Close {
        kind: OverlayKind,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Shutdown,
}

struct WaylandSurfaceEntry {
    layer: LayerSurface,
    spec: OverlayWindowSpec,
    configured: bool,
    width: u32,
    height: u32,
    active_buffer: Option<Buffer>,
}

struct WaylandWorkerState {
    conn: Connection,
    qh: QueueHandle<Self>,
    registry_state: RegistryState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    renderer: CaptionRenderer,
    surfaces: BTreeMap<OverlayKind, WaylandSurfaceEntry>,
    open_kinds: Arc<Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>>,
    loop_signal: LoopSignal,
}

impl WaylandWorkerState {
    fn apply_layer_props(
        compositor: &CompositorState,
        layer: &LayerSurface,
        spec: &OverlayWindowSpec,
    ) -> Result<(), OverlayError> {
        let placement = compute_layer_placement(spec);
        layer.set_layer(placement.layer);
        layer.set_anchor(placement.anchor);
        layer.set_margin(
            placement.margin_top,
            placement.margin_right,
            placement.margin_bottom,
            placement.margin_left,
        );
        layer.set_size(placement.width, placement.height);
        layer.set_exclusive_zone(placement.exclusive_zone);
        layer.set_keyboard_interactivity(placement.keyboard_interactivity);
        Self::apply_input_region(compositor, layer, spec.click_through)?;
        Ok(())
    }

    fn apply_input_region(
        compositor: &CompositorState,
        layer: &LayerSurface,
        click_through: bool,
    ) -> Result<(), OverlayError> {
        if click_through {
            let empty_region = Region::new(compositor).map_err(|err| {
                OverlayError::Backend(format!("wayland create empty input region: {err}"))
            })?;
            layer
                .wl_surface()
                .set_input_region(Some(empty_region.wl_region()));
        } else {
            layer.wl_surface().set_input_region(None);
        }
        Ok(())
    }

    fn render_and_commit_kind(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        let Some(entry) = self.surfaces.get_mut(&kind) else {
            return Err(OverlayError::NotOpen(kind));
        };
        if !entry.configured {
            // Protocol requires waiting for the initial configure event before attaching a buffer.
            entry.layer.commit();
            return Ok(());
        }

        let width = entry.width.max(1);
        let height = entry.height.max(1);
        let rendered = match entry.spec.caption_text.as_deref() {
            Some(text) => self.renderer.render_caption(
                text,
                width,
                height,
                entry.spec.opacity,
                entry.spec.transparent,
                entry.spec.font_path.as_deref(),
            ),
            None => self.renderer.render_overlay_backdrop(
                width,
                height,
                entry.spec.opacity,
                entry.spec.transparent,
            ),
        };

        let stride = i32::try_from(rendered.stride())
            .map_err(|_| OverlayError::Backend("wayland shm stride overflow".to_string()))?;
        let buf_w = i32::try_from(rendered.width)
            .map_err(|_| OverlayError::Backend("wayland shm width overflow".to_string()))?;
        let buf_h = i32::try_from(rendered.height)
            .map_err(|_| OverlayError::Backend("wayland shm height overflow".to_string()))?;

        let (buffer, canvas) = self
            .pool
            .create_buffer(buf_w, buf_h, stride, wl_shm::Format::Argb8888)
            .map_err(|err| OverlayError::Backend(format!("wayland shm create_buffer: {err}")))?;

        let copy_len = canvas.len().min(rendered.pixels_bgra.len());
        canvas[..copy_len].copy_from_slice(&rendered.pixels_bgra[..copy_len]);

        let wl_surface = entry.layer.wl_surface();
        wl_surface.damage_buffer(0, 0, buf_w, buf_h);
        buffer
            .attach_to(wl_surface)
            .map_err(|err| OverlayError::Backend(format!("wayland buffer attach: {err}")))?;
        entry.layer.commit();
        // Retain the active buffer until the next frame replaces it so SlotPool reclaims slots
        // cleanly upon compositor release.
        entry.active_buffer = Some(buffer);
        Ok(())
    }

    fn handle_command(&mut self, cmd: WaylandCommand) {
        match cmd {
            WaylandCommand::Open { spec, reply } => {
                let res = self.handle_open(spec);
                let _ = self.conn.flush();
                let _ = reply.send(res);
            }
            WaylandCommand::Update { spec, reply } => {
                let res = self.handle_update(spec);
                let _ = self.conn.flush();
                let _ = reply.send(res);
            }
            WaylandCommand::SetClickThrough {
                kind,
                enabled,
                reply,
            } => {
                let res = self.handle_set_click_through(kind, enabled);
                let _ = self.conn.flush();
                let _ = reply.send(res);
            }
            WaylandCommand::Close { kind, reply } => {
                self.surfaces.remove(&kind);
                self.open_kinds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&kind);
                let _ = self.conn.flush();
                let _ = reply.send(Ok(()));
            }
            WaylandCommand::Shutdown => {
                self.surfaces.clear();
                self.open_kinds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clear();
                let _ = self.conn.flush();
                self.loop_signal.stop();
            }
        }
    }

    fn handle_open(&mut self, spec: OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(&spec, WAYLAND_OVERLAY_CAPABILITIES)?;

        let placement = compute_layer_placement(&spec);
        let wl_surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            wl_surface,
            placement.layer,
            Some(layer_namespace(spec.kind)),
            None,
        );
        Self::apply_layer_props(&self.compositor, &layer, &spec)?;
        // Initial bufferless commit triggers the compositor's configure event.
        layer.commit();

        let entry = WaylandSurfaceEntry {
            layer,
            width: placement.width,
            height: placement.height,
            configured: false,
            active_buffer: None,
            spec: spec.clone(),
        };
        self.surfaces.insert(spec.kind, entry);
        self.open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(spec.kind, spec);
        Ok(())
    }

    fn handle_update(&mut self, spec: OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(&spec, WAYLAND_OVERLAY_CAPABILITIES)?;
        let Some(entry) = self.surfaces.get_mut(&spec.kind) else {
            return Err(OverlayError::NotOpen(spec.kind));
        };
        Self::apply_layer_props(&self.compositor, &entry.layer, &spec)?;
        entry.width = spec.bounds.width.max(1);
        entry.height = spec.bounds.height.max(1);
        entry.spec = spec.clone();
        self.open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(spec.kind, spec.clone());
        self.render_and_commit_kind(spec.kind)?;
        Ok(())
    }

    fn handle_set_click_through(
        &mut self,
        kind: OverlayKind,
        enabled: bool,
    ) -> Result<(), OverlayError> {
        let Some(entry) = self.surfaces.get_mut(&kind) else {
            return Err(OverlayError::NotOpen(kind));
        };
        Self::apply_input_region(&self.compositor, &entry.layer, enabled)?;
        entry.spec.click_through = enabled;
        entry.layer.commit();
        if let Some(tracked) = self
            .open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&kind)
        {
            tracked.click_through = enabled;
        }
        Ok(())
    }
}

impl CompositorHandler for WaylandWorkerState {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for WaylandWorkerState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl ShmHandler for WaylandWorkerState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl LayerShellHandler for WaylandWorkerState {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        let closed_kind = self
            .surfaces
            .iter()
            .find(|(_, entry)| &entry.layer == layer)
            .map(|(&kind, _)| kind);
        if let Some(kind) = closed_kind {
            self.surfaces.remove(&kind);
            self.open_kinds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&kind);
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let target_kind = self
            .surfaces
            .iter()
            .find(|(_, entry)| &entry.layer == layer)
            .map(|(&kind, _)| kind);
        let Some(kind) = target_kind else {
            return;
        };
        if let Some(entry) = self.surfaces.get_mut(&kind) {
            if configure.new_size.0 > 0 {
                entry.width = configure.new_size.0;
            }
            if configure.new_size.1 > 0 {
                entry.height = configure.new_size.1;
            }
            entry.configured = true;
        }
        let _ = self.render_and_commit_kind(kind);
        let _ = self.conn.flush();
    }
}

delegate_compositor!(WaylandWorkerState);
delegate_output!(WaylandWorkerState);
delegate_shm!(WaylandWorkerState);
delegate_layer!(WaylandWorkerState);
delegate_registry!(WaylandWorkerState);

impl ProvidesRegistryState for WaylandWorkerState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

/// Real Wayland `zwlr_layer_shell_v1` overlay backend driven by a dedicated `calloop` thread.
pub struct WaylandOverlayBackend {
    cmd_tx: Sender<WaylandCommand>,
    open_kinds: Arc<Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>>,
    worker: Option<JoinHandle<()>>,
}

impl WaylandOverlayBackend {
    /// Connects to the active Wayland display (`WAYLAND_DISPLAY`), verifies `zwlr_layer_shell_v1`,
    /// `wl_compositor`, and `wl_shm` globals, and starts the overlay event loop thread.
    pub fn connect() -> Result<Self, WaylandConnectError> {
        let (cmd_tx, cmd_rx) = channel::channel::<WaylandCommand>();
        let open_kinds = Arc::new(Mutex::new(BTreeMap::new()));
        let worker_open = Arc::clone(&open_kinds);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), WaylandConnectError>>(1);

        let worker = thread::Builder::new()
            .name("astarot-overlay-wayland".to_string())
            .spawn(move || run_wayland_worker(cmd_rx, worker_open, ready_tx))
            .map_err(|err| {
                WaylandConnectError::Backend(format!("spawn wayland overlay thread: {err}"))
            })?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                cmd_tx,
                open_kinds,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker.join();
                Err(WaylandConnectError::Backend(
                    "wayland overlay thread exited before completing initialization".to_string(),
                ))
            }
        }
    }

    fn send_and_wait(
        &self,
        cmd: WaylandCommand,
        reply_rx: mpsc::Receiver<Result<(), OverlayError>>,
    ) -> Result<(), OverlayError> {
        self.cmd_tx.send(cmd).map_err(|_| {
            OverlayError::Backend("wayland overlay worker channel closed".to_string())
        })?;
        reply_rx.recv().map_err(|_| {
            OverlayError::Backend("wayland overlay worker dropped reply".to_string())
        })?
    }
}

impl Drop for WaylandOverlayBackend {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WaylandCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl OverlayBackend for WaylandOverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        WAYLAND_OVERLAY_CAPABILITIES
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, WAYLAND_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::Open {
                spec: spec.clone(),
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, WAYLAND_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::Update {
                spec: spec.clone(),
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::SetClickThrough {
                kind,
                enabled,
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        if !self.is_open(kind) {
            return Ok(());
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::Close {
                kind,
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&kind)
    }

    fn supports_caption_glyph_rendering(&self) -> bool {
        true
    }
}

fn run_wayland_worker(
    cmd_rx: Channel<WaylandCommand>,
    open_kinds: Arc<Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>>,
    ready_tx: mpsc::SyncSender<Result<(), WaylandConnectError>>,
) {
    let conn = match Connection::connect_to_env() {
        Ok(c) => c,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland connect failed: {err}"
            ))));
            return;
        }
    };

    let (globals, event_queue) = match registry_queue_init::<WaylandWorkerState>(&conn) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland registry init failed: {err}"
            ))));
            return;
        }
    };
    let qh = event_queue.handle();

    let compositor = match CompositorState::bind(&globals, &qh) {
        Ok(c) => c,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland wl_compositor unavailable: {err}"
            ))));
            return;
        }
    };
    let layer_shell = match LayerShell::bind(&globals, &qh) {
        Ok(ls) => ls,
        Err(_) => {
            let _ = ready_tx.send(Err(WaylandConnectError::LayerShellUnsupported));
            return;
        }
    };
    let shm = match Shm::bind(&globals, &qh) {
        Ok(s) => s,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland wl_shm unavailable: {err}"
            ))));
            return;
        }
    };
    let pool = match SlotPool::new(480 * 96 * 4, &shm) {
        Ok(p) => p,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland shm SlotPool init failed: {err}"
            ))));
            return;
        }
    };

    let mut event_loop: EventLoop<WaylandWorkerState> = match EventLoop::try_new() {
        Ok(ev) => ev,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "calloop EventLoop init failed: {err}"
            ))));
            return;
        }
    };
    let loop_handle = event_loop.handle();
    let loop_signal = event_loop.get_signal();

    if let Err(err) = WaylandSource::new(conn.clone(), event_queue).insert(loop_handle.clone()) {
        let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
            "wayland calloop source insert failed: {err}"
        ))));
        return;
    }

    if let Err(err) = loop_handle.insert_source(cmd_rx, |event, _, state| match event {
        channel::Event::Msg(cmd) => state.handle_command(cmd),
        channel::Event::Closed => state.handle_command(WaylandCommand::Shutdown),
    }) {
        let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
            "wayland command channel insert failed: {err}"
        ))));
        return;
    }

    let mut state = WaylandWorkerState {
        conn,
        qh: qh.clone(),
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        renderer: CaptionRenderer::new(),
        surfaces: BTreeMap::new(),
        open_kinds,
        loop_signal,
    };

    let _ = ready_tx.send(Ok(()));
    let _ = event_loop.run(None, &mut state, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OverlayRect;

    #[test]
    fn compute_layer_placement_maps_always_on_top_and_margins() {
        let caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 120,
            y: 48,
            width: 540,
            height: 96,
        });
        let placed = compute_layer_placement(&caption);
        assert_eq!(placed.layer, Layer::Overlay);
        assert_eq!(placed.anchor, Anchor::TOP | Anchor::LEFT);
        assert_eq!(placed.margin_left, 120);
        assert_eq!(placed.margin_top, 48);
        assert_eq!(placed.width, 540);
        assert_eq!(placed.height, 96);
        assert_eq!(placed.exclusive_zone, -1);
        assert_eq!(placed.keyboard_interactivity, KeyboardInteractivity::None);

        let mut non_topmost = caption;
        non_topmost.always_on_top = false;
        non_topmost.bounds.width = 0;
        non_topmost.bounds.height = 0;
        let placed2 = compute_layer_placement(&non_topmost);
        assert_eq!(placed2.layer, Layer::Top);
        assert_eq!(placed2.width, 1);
        assert_eq!(placed2.height, 1);
    }

    #[test]
    fn layer_namespaces_are_distinct_per_kind() {
        assert_eq!(layer_namespace(OverlayKind::Caption), "astarot-caption");
        assert_eq!(
            layer_namespace(OverlayKind::CompanionHexagram),
            "astarot-companion"
        );
        assert_eq!(layer_namespace(OverlayKind::Avatar), "astarot-avatar");
    }

    #[test]
    fn layer_shell_unsupported_maps_to_explicit_unsupported_error() {
        let err = WaylandConnectError::LayerShellUnsupported.into_overlay_error();
        assert_eq!(
            err,
            OverlayError::Unsupported(WAYLAND_LAYER_SHELL_PROTOCOL_MISSING)
        );
    }
}
