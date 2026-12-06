//! Linux OS-native overlay backends:
//! 1. **Wayland layer-shell (`zwlr_layer_shell_v1`)** in [`crate::wayland`] for wlroots-based
//!    compositors and KDE Plasma 6 / KWin.
//! 2. **X11 override-redirect + SHAPE click-through** ([`X11OverlayBackend`]) for native X11
//!    sessions and as an XWayland fallback on Wayland compositors lacking `zwlr_layer_shell_v1`
//!    (such as GNOME / Mutter).
//!
//! Both backends share [`crate::caption::CaptionRenderer`] to rasterize caption text directly into
//! the overlay window client area. On X11, pixels are uploaded via pure-Rust `x11rb` `put_image`
//! (`ImageFormat::Z_PIXMAP`) into the overlay's 32-bit ARGB window (or flattened to 24-bit BGRX
//! when the X server exposes no 32-bit TrueColor visual), avoiding any C `libxcb`/`libX11`/Cairo
//! runtime dependency.

use std::collections::BTreeMap;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shape;
use x11rb::protocol::xproto::{
    self, AtomEnum, ChangeWindowAttributesAux, ClipOrdering, ColormapAlloc, ConfigureWindowAux,
    ConnectionExt, CreateGCAux, CreateWindowAux, ImageFormat, PropMode, Rectangle, VisualClass,
    Visualid, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::caption::{CaptionRenderer, CaptionSurface};
use crate::wayland::{
    WAYLAND_LAYER_SHELL_PROTOCOL_MISSING, WaylandConnectError, WaylandOverlayBackend,
};
use crate::{
    OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec,
    validate_spec_against_capabilities,
};

/// Explicit reason returned when Wayland layer-shell overlays are unavailable on the compositor
/// (kept as an alias for backwards compatibility).
pub const WAYLAND_LAYER_SHELL_UNSUPPORTED: &str = WAYLAND_LAYER_SHELL_PROTOCOL_MISSING;

/// Detected Linux display session type used to choose an overlay backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDisplaySession {
    /// Both `WAYLAND_DISPLAY` and `DISPLAY` are set: try native Wayland `zwlr_layer_shell_v1`
    /// first (wlroots / KDE), falling back to XWayland (`DISPLAY`) on GNOME / Mutter.
    WaylandWithX11Fallback,
    /// Pure Wayland (`WAYLAND_DISPLAY` is set without `DISPLAY`).
    WaylandOnly,
    /// Pure X11 (`DISPLAY` is set without `WAYLAND_DISPLAY`).
    X11,
    /// Neither `DISPLAY` nor `WAYLAND_DISPLAY` is set (headless).
    Headless,
}

/// Detects the active Linux display session from `DISPLAY` and `WAYLAND_DISPLAY`.
pub fn detect_display_session(
    display: Option<&str>,
    wayland_display: Option<&str>,
) -> LinuxDisplaySession {
    let has_x11 = display.is_some_and(|v| !v.trim().is_empty());
    let has_wayland = wayland_display.is_some_and(|v| !v.trim().is_empty());
    match (has_wayland, has_x11) {
        (true, true) => LinuxDisplaySession::WaylandWithX11Fallback,
        (true, false) => LinuxDisplaySession::WaylandOnly,
        (false, true) => LinuxDisplaySession::X11,
        (false, false) => LinuxDisplaySession::Headless,
    }
}

/// Converts normalized `opacity` (`0.0..=1.0`) to an X11 `_NET_WM_WINDOW_OPACITY` 32-bit cardinal.
pub fn opacity_to_cardinal(opacity: f32) -> u32 {
    let clamped = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    (f64::from(clamped) * f64::from(u32::MAX)).round() as u32
}

struct X11Atoms {
    utf8_string: xproto::Atom,
    net_wm_name: xproto::Atom,
    net_wm_window_type: xproto::Atom,
    net_wm_window_type_dock: xproto::Atom,
    net_wm_state: xproto::Atom,
    net_wm_state_above: xproto::Atom,
    net_wm_state_skip_taskbar: xproto::Atom,
    net_wm_window_opacity: xproto::Atom,
}

impl X11Atoms {
    fn intern(conn: &RustConnection) -> Result<Self, OverlayError> {
        let intern_one = |name: &[u8]| -> Result<xproto::Atom, OverlayError> {
            conn.intern_atom(false, name)
                .map_err(|e| OverlayError::Backend(format!("x11 intern_atom send: {e}")))?
                .reply()
                .map_err(|e| OverlayError::Backend(format!("x11 intern_atom reply: {e}")))
                .map(|r| r.atom)
        };
        Ok(Self {
            utf8_string: intern_one(b"UTF8_STRING")?,
            net_wm_name: intern_one(b"_NET_WM_NAME")?,
            net_wm_window_type: intern_one(b"_NET_WM_WINDOW_TYPE")?,
            net_wm_window_type_dock: intern_one(b"_NET_WM_WINDOW_TYPE_DOCK")?,
            net_wm_state: intern_one(b"_NET_WM_STATE")?,
            net_wm_state_above: intern_one(b"_NET_WM_STATE_ABOVE")?,
            net_wm_state_skip_taskbar: intern_one(b"_NET_WM_STATE_SKIP_TASKBAR")?,
            net_wm_window_opacity: intern_one(b"_NET_WM_WINDOW_OPACITY")?,
        })
    }
}

struct X11WindowEntry {
    window: Window,
    gc: xproto::Gcontext,
    depth: u8,
    colormap: Option<xproto::Colormap>,
    spec: OverlayWindowSpec,
}

/// Real X11 override-redirect overlay backend built on `x11rb` + X11 SHAPE extension + shared
/// software caption glyph rendering.
pub struct X11OverlayBackend {
    conn: RustConnection,
    screen_num: usize,
    argb_visual: Option<Visualid>,
    capabilities: OverlayCapabilities,
    atoms: X11Atoms,
    renderer: CaptionRenderer,
    windows: BTreeMap<OverlayKind, X11WindowEntry>,
}

impl X11OverlayBackend {
    /// Connects to the default X11 display (`DISPLAY`) and probes 32-bit ARGB visual and SHAPE
    /// extension availability.
    pub fn connect() -> Result<Self, OverlayError> {
        let (conn, screen_num) = x11rb::connect(None)
            .map_err(|err| OverlayError::Backend(format!("x11 connect failed: {err}")))?;
        let screen = &conn.setup().roots[screen_num];
        let argb_visual = find_argb_visual(screen);
        let has_shape = conn
            .extension_information(shape::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some();
        let atoms = X11Atoms::intern(&conn)?;

        let capabilities = OverlayCapabilities {
            always_on_top: true,
            frameless: true,
            transparent: argb_visual.is_some(),
            click_through: has_shape,
            skip_taskbar: true,
            programmatic_placement: true,
        };

        Ok(Self {
            conn,
            screen_num,
            argb_visual,
            capabilities,
            atoms,
            renderer: CaptionRenderer::new(),
            windows: BTreeMap::new(),
        })
    }

    fn apply_properties(
        &self,
        win: Window,
        spec: &OverlayWindowSpec,
    ) -> Result<(), OverlayError> {
        self.conn
            .change_property8(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_name,
                self.atoms.utf8_string,
                spec.title.as_bytes(),
            )
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_NAME send: {e}")))?
            .check()
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_NAME reply: {e}")))?;

        self.conn
            .change_property32(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_window_type,
                AtomEnum::ATOM,
                &[self.atoms.net_wm_window_type_dock],
            )
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_TYPE send: {e}")))?
            .check()
            .map_err(|e| {
                OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_TYPE reply: {e}"))
            })?;

        let mut states = Vec::new();
        if spec.always_on_top {
            states.push(self.atoms.net_wm_state_above);
        }
        if spec.skip_taskbar {
            states.push(self.atoms.net_wm_state_skip_taskbar);
        }
        self.conn
            .change_property32(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_state,
                AtomEnum::ATOM,
                &states,
            )
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_STATE send: {e}")))?
            .check()
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_STATE reply: {e}")))?;

        let opacity = opacity_to_cardinal(spec.opacity);
        self.conn
            .change_property32(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_window_opacity,
                AtomEnum::CARDINAL,
                &[opacity],
            )
            .map_err(|e| {
                OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_OPACITY send: {e}"))
            })?
            .check()
            .map_err(|e| {
                OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_OPACITY reply: {e}"))
            })?;

        Ok(())
    }

    fn apply_input_shape(
        &self,
        win: Window,
        width: u32,
        height: u32,
        click_through: bool,
    ) -> Result<(), OverlayError> {
        if !self.capabilities.click_through {
            if click_through {
                return Err(OverlayError::Unsupported(
                    "click_through (X11 SHAPE extension missing)",
                ));
            }
            return Ok(());
        }
        let full_rect = [Rectangle {
            x: 0,
            y: 0,
            width: u16::try_from(width.max(1)).unwrap_or(u16::MAX),
            height: u16::try_from(height.max(1)).unwrap_or(u16::MAX),
        }];
        let rects: &[Rectangle] = if click_through { &[] } else { &full_rect };
        shape::rectangles(
            &self.conn,
            shape::SO::SET,
            shape::SK::INPUT,
            ClipOrdering::UNSORTED,
            win,
            0,
            0,
            rects,
        )
        .map_err(|e| OverlayError::Backend(format!("x11 shape::rectangles send: {e}")))?
        .check()
        .map_err(|e| OverlayError::Backend(format!("x11 shape::rectangles reply: {e}")))?;
        Ok(())
    }

    fn upload_caption_if_present(
        &mut self,
        win: Window,
        gc: xproto::Gcontext,
        depth: u8,
        spec: &OverlayWindowSpec,
    ) -> Result<(), OverlayError> {
        let Some(caption_text) = spec.caption_text.as_deref() else {
            return Ok(());
        };
        let surface = self.renderer.render_caption(
            caption_text,
            spec.bounds.width.max(1),
            spec.bounds.height.max(1),
            spec.opacity,
            spec.transparent && depth == 32,
            spec.font_path.as_deref(),
        );
        upload_surface_x11(&self.conn, win, gc, depth, &surface)
    }

    fn create_checked_window(
        &mut self,
        spec: &OverlayWindowSpec,
    ) -> Result<X11WindowEntry, OverlayError> {
        let screen = &self.conn.setup().roots[self.screen_num];
        let root = screen.root;
        let root_depth = screen.root_depth;
        let root_visual = screen.root_visual;
        let win = self
            .conn
            .generate_id()
            .map_err(|e| OverlayError::Backend(format!("x11 generate_id: {e}")))?;

        let (create_depth, pixel_depth, visual, colormap) = if spec.transparent
            && let Some(argb_visual) = self.argb_visual
        {
            let cm = self
                .conn
                .generate_id()
                .map_err(|e| OverlayError::Backend(format!("x11 colormap id: {e}")))?;
            self.conn
                .create_colormap(ColormapAlloc::NONE, cm, root, argb_visual)
                .map_err(|e| OverlayError::Backend(format!("x11 create_colormap send: {e}")))?
                .check()
                .map_err(|e| OverlayError::Backend(format!("x11 create_colormap reply: {e}")))?;
            (32_u8, 32_u8, argb_visual, Some(cm))
        } else {
            (x11rb::COPY_DEPTH_FROM_PARENT, root_depth, root_visual, None)
        };

        let mut aux = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .override_redirect(u32::from(!spec.decorations));
        if let Some(cm) = colormap {
            aux = aux.colormap(cm);
        }

        let x = i16::try_from(spec.bounds.x).unwrap_or(0);
        let y = i16::try_from(spec.bounds.y).unwrap_or(0);
        let width = u16::try_from(spec.bounds.width.max(1)).unwrap_or(u16::MAX);
        let height = u16::try_from(spec.bounds.height.max(1)).unwrap_or(u16::MAX);

        let create_res = self
            .conn
            .create_window(
                create_depth,
                win,
                root,
                x,
                y,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &aux,
            )
            .map_err(|e| OverlayError::Backend(format!("x11 create_window send: {e}")))
            .and_then(|cookie| {
                cookie
                    .check()
                    .map_err(|e| OverlayError::Backend(format!("x11 create_window reply: {e}")))
            });
        if let Err(err) = create_res {
            if let Some(cm) = colormap {
                let _ = self.conn.free_colormap(cm);
                let _ = self.conn.flush();
            }
            return Err(err);
        }

        let gc = match self.conn.generate_id() {
            Ok(id) => id,
            Err(err) => {
                let _ = self.conn.destroy_window(win);
                if let Some(cm) = colormap {
                    let _ = self.conn.free_colormap(cm);
                }
                let _ = self.conn.flush();
                return Err(OverlayError::Backend(format!("x11 gc id: {err}")));
            }
        };

        let setup_res = self
            .conn
            .create_gc(gc, win, &CreateGCAux::new())
            .map_err(|e| OverlayError::Backend(format!("x11 create_gc send: {e}")))
            .and_then(|cookie| {
                cookie
                    .check()
                    .map_err(|e| OverlayError::Backend(format!("x11 create_gc reply: {e}")))
            })
            .and_then(|()| self.apply_properties(win, spec))
            .and_then(|()| {
                self.apply_input_shape(win, spec.bounds.width, spec.bounds.height, spec.click_through)
            })
            .and_then(|()| {
                self.conn
                    .map_window(win)
                    .map_err(|e| OverlayError::Backend(format!("x11 map_window send: {e}")))?
                    .check()
                    .map_err(|e| OverlayError::Backend(format!("x11 map_window reply: {e}")))
            })
            .and_then(|()| self.upload_caption_if_present(win, gc, pixel_depth, spec))
            .and_then(|()| {
                self.conn
                    .flush()
                    .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))
            });

        if let Err(err) = setup_res {
            let _ = self.conn.free_gc(gc);
            let _ = self.conn.destroy_window(win);
            if let Some(cm) = colormap {
                let _ = self.conn.free_colormap(cm);
            }
            let _ = self.conn.flush();
            return Err(err);
        }

        Ok(X11WindowEntry {
            window: win,
            gc,
            depth: pixel_depth,
            colormap,
            spec: spec.clone(),
        })
    }

    fn destroy_entry(&self, entry: &X11WindowEntry) -> Result<(), OverlayError> {
        let _ = self.conn.free_gc(entry.gc);
        let destroy_res = self
            .conn
            .destroy_window(entry.window)
            .map_err(|e| OverlayError::Backend(format!("x11 destroy_window send: {e}")))?
            .check();
        match destroy_res {
            Ok(()) => {}
            // If the X server reports `BadWindow`, the window was already destroyed externally;
            // still free any colormap and let `close()` clear the stale tracking entry.
            Err(x11rb::errors::ReplyError::X11Error(err))
                if err.error_kind == x11rb::protocol::ErrorKind::Window => {}
            Err(err) => {
                return Err(OverlayError::Backend(format!(
                    "x11 destroy_window reply: {err}"
                )));
            }
        }
        if let Some(cm) = entry.colormap {
            let _ = self.conn.free_colormap(cm);
        }
        self.conn
            .flush()
            .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))?;
        Ok(())
    }
}

impl Drop for X11OverlayBackend {
    fn drop(&mut self) {
        let entries = std::mem::take(&mut self.windows);
        for (_, entry) in entries {
            let _ = self.conn.free_gc(entry.gc);
            let _ = self.conn.destroy_window(entry.window);
            if let Some(cm) = entry.colormap {
                let _ = self.conn.free_colormap(cm);
            }
        }
        let _ = self.conn.flush();
    }
}

impl OverlayBackend for X11OverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        self.capabilities
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, self.capabilities)?;
        let new_entry = self.create_checked_window(spec)?;
        if let Some(old_entry) = self.windows.insert(spec.kind, new_entry) {
            let _ = self.destroy_entry(&old_entry);
        }
        Ok(())
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        let Some((win, gc, depth, prev_transparent)) = self
            .windows
            .get(&spec.kind)
            .map(|entry| (entry.window, entry.gc, entry.depth, entry.spec.transparent))
        else {
            return Err(OverlayError::NotOpen(spec.kind));
        };
        validate_spec_against_capabilities(spec, self.capabilities)?;

        // Changing `transparent` alters the X11 window depth/visual/colormap, which X11 fixes at
        // creation time. Recreate the window first so any failure preserves the existing window.
        if prev_transparent != spec.transparent {
            let new_entry = self.create_checked_window(spec)?;
            if let Some(old_entry) = self.windows.insert(spec.kind, new_entry) {
                let _ = self.destroy_entry(&old_entry);
            }
            return Ok(());
        }

        let cfg = ConfigureWindowAux::new()
            .x(spec.bounds.x)
            .y(spec.bounds.y)
            .width(spec.bounds.width.max(1))
            .height(spec.bounds.height.max(1));
        self.conn
            .configure_window(win, &cfg)
            .map_err(|e| OverlayError::Backend(format!("x11 configure_window send: {e}")))?
            .check()
            .map_err(|e| OverlayError::Backend(format!("x11 configure_window reply: {e}")))?;
        self.conn
            .change_window_attributes(
                win,
                &ChangeWindowAttributesAux::new().override_redirect(u32::from(!spec.decorations)),
            )
            .map_err(|e| {
                OverlayError::Backend(format!("x11 change_window_attributes send: {e}"))
            })?
            .check()
            .map_err(|e| {
                OverlayError::Backend(format!("x11 change_window_attributes reply: {e}"))
            })?;
        self.apply_properties(win, spec)?;
        self.apply_input_shape(win, spec.bounds.width, spec.bounds.height, spec.click_through)?;
        self.upload_caption_if_present(win, gc, depth, spec)?;
        self.conn
            .flush()
            .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))?;

        if let Some(entry) = self.windows.get_mut(&spec.kind) {
            entry.spec = spec.clone();
        }
        Ok(())
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        let Some((win, width, height)) = self
            .windows
            .get(&kind)
            .map(|e| (e.window, e.spec.bounds.width, e.spec.bounds.height))
        else {
            return Err(OverlayError::NotOpen(kind));
        };
        self.apply_input_shape(win, width, height, enabled)?;
        self.conn
            .flush()
            .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))?;
        if let Some(entry) = self.windows.get_mut(&kind) {
            entry.spec.click_through = enabled;
        }
        Ok(())
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        let Some(entry) = self.windows.get(&kind) else {
            return Ok(());
        };
        self.destroy_entry(entry)?;
        self.windows.remove(&kind);
        Ok(())
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.windows.contains_key(&kind)
    }

    fn supports_caption_glyph_rendering(&self) -> bool {
        true
    }
}

/// Uploads a [`CaptionSurface`] to an X11 window via `PutImage(Z_PIXMAP)` in horizontal bands
/// sized safely below `maximum_request_bytes`.
fn upload_surface_x11(
    conn: &RustConnection,
    win: Window,
    gc: xproto::Gcontext,
    depth: u8,
    surface: &CaptionSurface,
) -> Result<(), OverlayError> {
    if depth != 32 && depth != 24 {
        return Ok(());
    }
    let width = u16::try_from(surface.width)
        .map_err(|_| OverlayError::Backend("x11 surface width overflow".to_string()))?;
    let stride = surface.stride();
    let max_bytes = conn.maximum_request_bytes().saturating_sub(64).max(stride);
    let rows_per_chunk = (max_bytes / stride).max(1) as u32;

    let opaque_buf;
    let pixels: &[u8] = if depth == 32 {
        &surface.pixels_bgra
    } else {
        opaque_buf = surface.to_opaque_bgrx([18, 20, 26]);
        &opaque_buf
    };

    let mut row = 0_u32;
    while row < surface.height {
        let chunk_rows = rows_per_chunk.min(surface.height - row);
        let chunk_h = u16::try_from(chunk_rows)
            .map_err(|_| OverlayError::Backend("x11 chunk height overflow".to_string()))?;
        let dst_y = i16::try_from(row)
            .map_err(|_| OverlayError::Backend("x11 chunk y overflow".to_string()))?;
        let start = (row as usize) * stride;
        let end = start + (chunk_rows as usize) * stride;
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            win,
            gc,
            width,
            chunk_h,
            0,
            dst_y,
            0,
            depth,
            &pixels[start..end],
        )
        .map_err(|e| OverlayError::Backend(format!("x11 put_image send: {e}")))?
        .check()
        .map_err(|e| OverlayError::Backend(format!("x11 put_image reply: {e}")))?;
        row += chunk_rows;
    }
    Ok(())
}

fn find_argb_visual(screen: &xproto::Screen) -> Option<Visualid> {
    screen
        .allowed_depths
        .iter()
        .filter(|depth| depth.depth == 32)
        .flat_map(|depth| depth.visuals.iter())
        .find(|visual| visual.class == VisualClass::TRUE_COLOR)
        .map(|visual| visual.visual_id)
}

/// Deterministic backend selector shared by [`default_linux_backend`] and unit tests.
fn select_linux_backend<W, X>(
    session: LinuxDisplaySession,
    connect_wayland: W,
    connect_x11: X,
) -> Result<Box<dyn OverlayBackend>, OverlayError>
where
    W: FnOnce() -> Result<Box<dyn OverlayBackend>, WaylandConnectError>,
    X: FnOnce() -> Result<Box<dyn OverlayBackend>, OverlayError>,
{
    match session {
        LinuxDisplaySession::WaylandWithX11Fallback => match connect_wayland() {
            Ok(backend) => Ok(backend),
            Err(WaylandConnectError::LayerShellUnsupported)
            | Err(WaylandConnectError::Backend(_)) => connect_x11(),
        },
        LinuxDisplaySession::WaylandOnly => {
            connect_wayland().map_err(WaylandConnectError::into_overlay_error)
        }
        LinuxDisplaySession::X11 => connect_x11(),
        LinuxDisplaySession::Headless => Err(OverlayError::Unsupported(
            "no Linux display server (DISPLAY / WAYLAND_DISPLAY unset)",
        )),
    }
}

/// Selects the default Linux overlay backend based on the active display environment:
/// - Wayland + XWayland (`WAYLAND_DISPLAY` and `DISPLAY` both set): tries native Wayland
///   `zwlr_layer_shell_v1` first (wlroots / KDE Plasma 6); if the compositor lacks
///   `zwlr_layer_shell_v1` (e.g. GNOME / Mutter), falls back to [`X11OverlayBackend`].
/// - Pure Wayland (`WAYLAND_DISPLAY` only): connects [`WaylandOverlayBackend`], or returns
///   [`OverlayError::Unsupported`] when `zwlr_layer_shell_v1` is absent.
/// - Pure X11 (`DISPLAY` only): connects [`X11OverlayBackend`].
/// - Headless: returns [`OverlayError::Unsupported`].
pub fn default_linux_backend() -> Result<Box<dyn OverlayBackend>, OverlayError> {
    let display = std::env::var("DISPLAY").ok();
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let session = detect_display_session(display.as_deref(), wayland.as_deref());
    select_linux_backend(
        session,
        || {
            WaylandOverlayBackend::connect()
                .map(|backend| Box::new(backend) as Box<dyn OverlayBackend>)
        },
        || {
            X11OverlayBackend::connect()
                .map(|backend| Box::new(backend) as Box<dyn OverlayBackend>)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoopOverlayBackend;
    use crate::wayland::WAYLAND_OVERLAY_CAPABILITIES;

    #[test]
    fn detect_display_session_distinguishes_wayland_x11_and_headless() {
        assert_eq!(
            detect_display_session(Some(":0"), None),
            LinuxDisplaySession::X11
        );
        assert_eq!(
            detect_display_session(Some(":0"), Some("wayland-0")),
            LinuxDisplaySession::WaylandWithX11Fallback
        );
        assert_eq!(
            detect_display_session(None, Some("wayland-0")),
            LinuxDisplaySession::WaylandOnly
        );
        assert_eq!(
            detect_display_session(Some(""), Some("wayland-0")),
            LinuxDisplaySession::WaylandOnly
        );
        assert_eq!(
            detect_display_session(None, None),
            LinuxDisplaySession::Headless
        );
    }

    #[test]
    fn select_linux_backend_prefers_wayland_layer_shell_and_falls_back_on_gnome() {
        // wlroots / KDE: Wayland layer-shell succeeds, X11 is never probed.
        let mut x11_called = false;
        let res = select_linux_backend(
            LinuxDisplaySession::WaylandWithX11Fallback,
            || Ok(Box::new(NoopOverlayBackend::with_capabilities(WAYLAND_OVERLAY_CAPABILITIES))),
            || {
                x11_called = true;
                Ok(Box::new(NoopOverlayBackend::with_capabilities(WAYLAND_OVERLAY_CAPABILITIES)))
            },
        );
        assert!(res.is_ok());
        assert!(!x11_called, "X11 must not be probed when Wayland layer-shell succeeds");

        // GNOME / Mutter with XWayland: Wayland lacks zwlr_layer_shell_v1 -> falls back to X11.
        let mut x11_fallback_called = false;
        let res = select_linux_backend(
            LinuxDisplaySession::WaylandWithX11Fallback,
            || Err(WaylandConnectError::LayerShellUnsupported),
            || {
                x11_fallback_called = true;
                Ok(Box::new(NoopOverlayBackend::with_capabilities(WAYLAND_OVERLAY_CAPABILITIES)))
            },
        );
        assert!(res.is_ok());
        assert!(x11_fallback_called, "GNOME/Mutter must fall back to XWayland");

        // Pure Wayland GNOME without XWayland -> explicit OverlayError::Unsupported.
        let err = select_linux_backend(
            LinuxDisplaySession::WaylandOnly,
            || Err(WaylandConnectError::LayerShellUnsupported),
            || unreachable!("X11 must not run in pure Wayland"),
        )
        .err()
        .expect("pure Wayland without layer-shell must error");
        assert_eq!(
            err,
            OverlayError::Unsupported(WAYLAND_LAYER_SHELL_PROTOCOL_MISSING)
        );
    }

    #[test]
    fn opacity_to_cardinal_clamps_bounds() {
        assert_eq!(opacity_to_cardinal(0.0), 0);
        assert_eq!(opacity_to_cardinal(1.0), u32::MAX);
        assert_eq!(opacity_to_cardinal(2.0), u32::MAX);
        assert_eq!(opacity_to_cardinal(-0.5), 0);
        assert_eq!(opacity_to_cardinal(f32::NAN), u32::MAX);
    }
}
