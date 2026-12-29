//! Shared software caption glyph rendering layer for OS-native desktop overlays.
//!
//! Rasterizes caption text (Japanese and Latin) into a premultiplied BGRA8888 pixel buffer
//! (`[B, G, R, A]` per pixel, little-endian `0xAARRGGBB`) using `swash` (already locked in the
//! workspace via `cpui-render`), including variable-font `wght` axis evaluation so
//! `NotoSansJP[wght].ttf` (whose default master is `wght=100` Thin) renders at crisp readable
//! caption weight (`wght=500` Medium).
//!
//! All three OS overlay backends present this exact same surface without duplicating layout or
//! font loading:
//! - **Windows (`windows.rs`)**: Win32 GDI 32-bit `CreateDIBSection` + `UpdateLayeredWindow`
//!   (`ULW_ALPHA` + `AC_SRC_ALPHA`) for true per-pixel alpha compositing (or `SetDIBitsToDevice`
//!   when `decorations = true`).
//! - **Linux Wayland (`wayland.rs`)**: `smithay-client-toolkit` `SlotPool`
//!   (`wl_shm::Format::Argb8888`) attached directly to the `zwlr_layer_shell_v1` `LayerSurface`.
//! - **Linux X11 (`linux.rs`)**: `x11rb` `put_image` (`ImageFormat::Z_PIXMAP`) into the overlay's
//!   32-bit ARGB window (or flattened to 24-bit `BGRX` when no 32-bit visual is available).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::{Format, Vector};
use swash::{CacheKey, FontRef, NormalizedCoord};

/// Upper bound per axis to prevent unbounded surface allocations from malformed specs.
pub const MAX_SURFACE_DIM: u32 = 4096;

/// Bundled Japanese typeface filenames probed next to the binary or in `_internal/fonts/`.
const BUNDLED_FONT_FILENAMES: &[&str] = &[
    "NotoSansJP[wght].ttf",
    "NotoSansJP-VF.ttf",
    "NotoSansJP-Regular.ttf",
    "NotoSansCJKjp-Regular.otf",
];

/// Owned TrueType/OpenType font bytes plus its cached `swash` table offset and key.
#[derive(Clone)]
struct LoadedFont {
    data: Arc<Vec<u8>>,
    offset: u32,
    key: CacheKey,
}

impl std::fmt::Debug for LoadedFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedFont")
            .field("bytes", &self.data.len())
            .field("offset", &self.offset)
            .finish()
    }
}

impl LoadedFont {
    fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let font = FontRef::from_index(&bytes, 0)
            .ok_or_else(|| "invalid TrueType/OpenType font data".to_string())?;
        let offset = font.offset;
        let key = font.key;
        Ok(Self {
            data: Arc::new(bytes),
            offset,
            key,
        })
    }

    fn as_ref(&self) -> FontRef<'_> {
        FontRef {
            data: &self.data,
            offset: self.offset,
            key: self.key,
        }
    }

    fn normalized_weight_coords(&self, weight: f32) -> Vec<NormalizedCoord> {
        let font = self.as_ref();
        font.variations()
            .map(|axis| {
                let tag = axis.tag().to_be_bytes();
                let value = if &tag == b"wght" {
                    weight.clamp(axis.min_value(), axis.max_value())
                } else {
                    axis.default_value()
                };
                axis.normalize(value)
            })
            .collect()
    }
}

/// Visual styling parameters for rendered desktop captions.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptionStyle {
    /// Unpremultiplied RGBA color of the rounded caption pill backdrop.
    pub background_rgba: [u8; 4],
    /// Unpremultiplied RGBA color of the 1px pill border.
    pub border_rgba: [u8; 4],
    /// Unpremultiplied RGBA color of the caption glyphs.
    pub text_rgba: [u8; 4],
    /// Colors for the leading non-whitespace characters. Wrapping drops spaces at
    /// line breaks. A None entry (e.g. a separator) uses the normal text color.
    pub prefix_colors: Vec<Option<[u8; 4]>>,
    /// Unpremultiplied RGBA color of the 1px drop shadow behind glyphs.
    pub shadow_rgba: [u8; 4],
    /// Pill corner radius in logical pixels.
    pub corner_radius: f32,
    /// Horizontal inner padding in pixels.
    pub pad_x: f32,
    /// Vertical inner padding in pixels.
    pub pad_y: f32,
    /// Target glyph pixel height.
    pub font_size: f32,
    /// Variable-font `wght` axis value (defaults to `500.0` Medium for clear subtitle legibility).
    pub font_weight: f32,
    /// Line spacing multiplier relative to `font_size`.
    pub line_height_factor: f32,
    /// Maximum wrapped lines displayed before ellipsizing.
    pub max_lines: usize,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            // A translucent slate backdrop.
            background_rgba: [18, 20, 26, 224],
            border_rgba: [92, 104, 128, 180],
            prefix_colors: Vec::new(),
            text_rgba: [248, 250, 252, 255],
            shadow_rgba: [0, 0, 0, 185],
            corner_radius: 14.0,
            pad_x: 18.0,
            pad_y: 12.0,
            font_size: 24.0,
            font_weight: 500.0,
            line_height_factor: 1.3,
            max_lines: 3,
        }
    }
}

/// Premultiplied BGRA8888 rasterized overlay surface (`[B, G, R, A]` bytes per pixel).
///
/// On little-endian targets each 4-byte pixel is `0xAARRGGBB`, matching Win32 32-bit DIB sections,
/// Wayland `wl_shm::Format::Argb8888`, and X11 32-bit TrueColor `Z_PIXMAP` layouts directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionSurface {
    pub width: u32,
    pub height: u32,
    pub pixels_bgra: Vec<u8>,
}

impl CaptionSurface {
    /// Allocates a fully transparent surface of `width × height` pixels.
    pub fn transparent(width: u32, height: u32) -> Self {
        let w = width.clamp(1, MAX_SURFACE_DIM);
        let h = height.clamp(1, MAX_SURFACE_DIM);
        Self {
            width: w,
            height: h,
            pixels_bgra: vec![0_u8; (w as usize) * (h as usize) * 4],
        }
    }

    /// Byte stride of a single row (`width * 4`).
    pub const fn stride(&self) -> usize {
        (self.width as usize) * 4
    }

    /// Number of pixels whose alpha channel is non-zero.
    pub fn non_transparent_pixel_count(&self) -> usize {
        self.pixels_bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count()
    }

    /// Number of pixels whose unpremultiplied luminance indicates rendered bright glyph ink.
    pub fn bright_glyph_pixel_count(&self) -> usize {
        self.pixels_bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| {
                let a = u32::from(px[3]);
                if a == 0 {
                    return false;
                }
                let max_ch = u32::from(px[0].max(px[1]).max(px[2]));
                max_ch * 255 / a >= 180
            })
            .count()
    }

    /// Flattens premultiplied BGRA onto an opaque `matte_rgb` background (`0xFF` top byte) for
    /// 24-bit non-composited X11 windows.
    pub fn to_opaque_bgrx(&self, matte_rgb: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels_bgra.len());
        let mb = u32::from(matte_rgb[2]);
        let mg = u32::from(matte_rgb[1]);
        let mr = u32::from(matte_rgb[0]);
        for px in self.pixels_bgra.as_chunks::<4>().0 {
            let inv_a = 255_u32.saturating_sub(u32::from(px[3]));
            let b = (u32::from(px[0]) + (mb * inv_a + 127) / 255).min(255) as u8;
            let g = (u32::from(px[1]) + (mg * inv_a + 127) / 255).min(255) as u8;
            let r = (u32::from(px[2]) + (mr * inv_a + 127) / 255).min(255) as u8;
            out.extend_from_slice(&[b, g, r, 0xFF]);
        }
        out
    }

    #[inline]
    fn blend_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4], coverage: f32) {
        if x >= self.width || y >= self.height || coverage <= 0.0 {
            return;
        }
        let src_a = (f32::from(rgba[3]) / 255.0) * coverage.clamp(0.0, 1.0);
        if src_a <= 0.0 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let dst_b = f32::from(self.pixels_bgra[idx]) / 255.0;
        let dst_g = f32::from(self.pixels_bgra[idx + 1]) / 255.0;
        let dst_r = f32::from(self.pixels_bgra[idx + 2]) / 255.0;
        let dst_a = f32::from(self.pixels_bgra[idx + 3]) / 255.0;

        let sr = (f32::from(rgba[0]) / 255.0) * src_a;
        let sg = (f32::from(rgba[1]) / 255.0) * src_a;
        let sb = (f32::from(rgba[2]) / 255.0) * src_a;

        let inv = 1.0 - src_a;
        let out_b = (sb + dst_b * inv).clamp(0.0, 1.0);
        let out_g = (sg + dst_g * inv).clamp(0.0, 1.0);
        let out_r = (sr + dst_r * inv).clamp(0.0, 1.0);
        let out_a = (src_a + dst_a * inv).clamp(0.0, 1.0);

        self.pixels_bgra[idx] = (out_b * 255.0).round() as u8;
        self.pixels_bgra[idx + 1] = (out_g * 255.0).round() as u8;
        self.pixels_bgra[idx + 2] = (out_r * 255.0).round() as u8;
        self.pixels_bgra[idx + 3] = (out_a * 255.0).round() as u8;
    }

    fn scale_opacity(&mut self, opacity: f32) {
        let clamped = normalize_opacity(opacity);
        if (clamped - 1.0).abs() < f32::EPSILON {
            return;
        }
        for px in self.pixels_bgra.as_chunks_mut::<4>().0 {
            px[0] = (f32::from(px[0]) * clamped).round().clamp(0.0, 255.0) as u8;
            px[1] = (f32::from(px[1]) * clamped).round().clamp(0.0, 255.0) as u8;
            px[2] = (f32::from(px[2]) * clamped).round().clamp(0.0, 255.0) as u8;
            px[3] = (f32::from(px[3]) * clamped).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Stateful caption glyph renderer that caches the loaded TrueType/OpenType font and `swash`
/// scaling context across frames.
///
/// Keeps explicit `font_path` overrides separate from the default bundled/OS fallback font cache
/// so clearing `font_path` back to `None` (or passing an unreadable explicit path) resolves the
/// default font instead of reusing a stale explicit font.
pub struct CaptionRenderer {
    style: CaptionStyle,
    explicit_font: Option<(PathBuf, LoadedFont)>,
    default_font: Option<LoadedFont>,
    system_probe_done: bool,
    scale_ctx: ScaleContext,
}

impl std::fmt::Debug for CaptionRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptionRenderer")
            .field("style", &self.style)
            .field(
                "explicit_font_path",
                &self.explicit_font.as_ref().map(|(p, _)| p),
            )
            .field("has_default_font", &self.default_font.is_some())
            .finish()
    }
}

impl Default for CaptionRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptionRenderer {
    /// Creates a new renderer that lazily discovers a bundled or system Japanese font on first draw.
    pub fn new() -> Self {
        Self {
            style: CaptionStyle::default(),
            explicit_font: None,
            default_font: None,
            system_probe_done: false,
            scale_ctx: ScaleContext::new(),
        }
    }

    /// Overrides the visual styling parameters.
    #[must_use]
    pub fn with_style(mut self, style: CaptionStyle) -> Self {
        self.style = style;
        self
    }

    /// Uses `style` for the captions drawn from now on.
    pub fn set_style(&mut self, style: CaptionStyle) {
        self.style = style;
    }

    /// Returns `true` if a font is currently loaded and ready to rasterize glyphs.
    pub fn has_loaded_font(&self) -> bool {
        self.explicit_font.is_some()
            || self.default_font.is_some()
    }

    /// Resolves the font to use for `preferred_path`:
    /// - Valid `Some(path)` takes precedence and is cached separately from the default font.
    /// - `None` or an unreadable explicit path never reuses a previous explicit font; it resolves
    ///   the bundled/OS fallback font instead.
    fn resolve_font(&mut self, preferred_path: Option<&Path>) -> Option<LoadedFont> {
        if let Some(path) = preferred_path {
            if let Some((cached_path, font)) = &self.explicit_font
                && cached_path.as_path() == path
            {
                return Some(font.clone());
            }
            if let Ok(font) = load_font_from_path(path) {
                self.explicit_font = Some((path.to_path_buf(), font.clone()));
                return Some(font);
            }
            // Explicit path failed to load: drop stale explicit cache and fall back to default.
            self.explicit_font = None;
        }

        if let Some(font) = &self.default_font {
            return Some(font.clone());
        }
        if self.system_probe_done {
            return None;
        }
        self.system_probe_done = true;

        for candidate in discover_fallback_font_paths() {
            if let Ok(font) = load_font_from_path(&candidate) {
                self.default_font = Some(font.clone());
                return Some(font);
            }
        }
        None
    }

    /// Ensures a font is loaded, honoring `preferred_path` when provided and falling back to
    /// bundled or OS Japanese typefaces.
    pub fn ensure_font(&mut self, preferred_path: Option<&Path>) -> bool {
        self.resolve_font(preferred_path).is_some()
    }

    /// Renders `caption_text` into a premultiplied BGRA8888 [`CaptionSurface`].
    ///
    /// Returns a clean translucent pill backdrop with anti-aliased Japanese/Latin glyphs when a
    /// font is available. When `caption_text` is blank, returns a clear surface (transparent when
    /// `transparent = true`, or a flat dark backdrop when `transparent = false`).
    pub fn render_caption(
        &mut self,
        caption_text: &str,
        width: u32,
        height: u32,
        opacity: f32,
        transparent: bool,
        preferred_font_path: Option<&Path>,
    ) -> CaptionSurface {
        let w = width.clamp(1, MAX_SURFACE_DIM);
        let h = height.clamp(1, MAX_SURFACE_DIM);
        let cleaned = sanitize_caption_text(caption_text);

        let mut surface = CaptionSurface::transparent(w, h);
        if cleaned.is_empty() {
            if !transparent {
                fill_solid_backdrop(&mut surface, self.style.background_rgba);
                surface.scale_opacity(opacity);
            }
            return surface;
        }

        if transparent {
            draw_rounded_pill(
                &mut surface,
                self.style.corner_radius,
                self.style.background_rgba,
                self.style.border_rgba,
            );
        } else {
            fill_solid_backdrop(&mut surface, self.style.background_rgba);
        }

        if let Some(font) = self.resolve_font(preferred_font_path) {
            render_text_into_surface(
                &mut surface,
                &font,
                &mut self.scale_ctx,
                &cleaned,
                &self.style,
            );
        }

        surface.scale_opacity(opacity);
        surface
    }

    /// Renders a subtle translucent placeholder surface for non-caption overlay windows that need
    /// an initial Wayland `wl_shm` or X11 backing buffer before custom content is supplied.
    pub fn render_overlay_backdrop(
        &self,
        width: u32,
        height: u32,
        opacity: f32,
        transparent: bool,
    ) -> CaptionSurface {
        let w = width.clamp(1, MAX_SURFACE_DIM);
        let h = height.clamp(1, MAX_SURFACE_DIM);
        let mut surface = CaptionSurface::transparent(w, h);
        if transparent {
            draw_rounded_pill(
                &mut surface,
                self.style.corner_radius,
                [18, 20, 26, 176],
                [92, 104, 128, 128],
            );
        } else {
            fill_solid_backdrop(&mut surface, self.style.background_rgba);
        }
        surface.scale_opacity(opacity);
        surface
    }
}

fn normalize_opacity(opacity: f32) -> f32 {
    if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn load_font_from_path(path: &Path) -> Result<LoadedFont, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read font {}: {e}", path.display()))?;
    LoadedFont::from_bytes(bytes)
}

/// Ordered candidate font paths probed when no explicit `font_path` is provided on the spec.
pub fn discover_fallback_font_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();

    if let Ok(override_path) = std::env::var("ASTAROT_CPUI_FONT_FILE") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            paths.push(PathBuf::from(trimmed));
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(app_dir) = exe.parent()
    {
        for dir in [
            app_dir.join("fonts"),
            app_dir.join("_internal").join("fonts"),
        ] {
            for name in BUNDLED_FONT_FILENAMES {
                paths.push(dir.join(name));
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(prefix) = app_dir.parent() {
            let appimage_fonts = prefix
                .join("lib")
                .join("astarot")
                .join("_internal")
                .join("fonts");
            for name in BUNDLED_FONT_FILENAMES {
                paths.push(appimage_fonts.join(name));
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir")) {
            let fonts_dir = PathBuf::from(root).join("Fonts");
            for name in [
                "YuGothM.ttc",
                "YuGothR.ttc",
                "meiryo.ttc",
                "msgothic.ttc",
                "segoeui.ttf",
                "arial.ttf",
            ] {
                paths.push(fonts_dir.join(name));
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for candidate in [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansJP-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ] {
            paths.push(PathBuf::from(candidate));
        }
    }

    paths
}

/// Normalizes newlines, expands tabs, and strips non-newline control characters.
pub fn sanitize_caption_text(raw: &str) -> String {
    let normalized = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "  ");
    normalized
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

fn fill_solid_backdrop(surface: &mut CaptionSurface, rgba: [u8; 4]) {
    let opaque = [rgba[0], rgba[1], rgba[2], 255];
    for y in 0..surface.height {
        for x in 0..surface.width {
            surface.blend_pixel(x, y, opaque, 1.0);
        }
    }
}

/// Draws an anti-aliased rounded rectangle with a 1px inner border using a signed-distance field.
fn draw_rounded_pill(
    surface: &mut CaptionSurface,
    corner_radius: f32,
    fill_rgba: [u8; 4],
    border_rgba: [u8; 4],
) {
    let w = surface.width as f32;
    let h = surface.height as f32;
    let r = corner_radius.clamp(0.0, (w.min(h) * 0.5).floor());
    let half_w = w * 0.5;
    let half_h = h * 0.5;
    let inner_w = (half_w - r).max(0.0);
    let inner_h = (half_h - r).max(0.0);

    for y in 0..surface.height {
        let py = (y as f32 + 0.5 - half_h).abs();
        for x in 0..surface.width {
            let px = (x as f32 + 0.5 - half_w).abs();
            let qx = (px - inner_w).max(0.0);
            let qy = (py - inner_h).max(0.0);
            let outside = (qx * qx + qy * qy).sqrt();
            let inside = (px - inner_w).max(py - inner_h).min(0.0);
            let sdf = outside + inside - r;

            let fill_cov = (0.5 - sdf).clamp(0.0, 1.0);
            if fill_cov > 0.0 {
                surface.blend_pixel(x, y, fill_rgba, fill_cov);
            }

            // 1px stroke centered around sdf = -0.5.
            let border_dist = (sdf + 0.5).abs();
            let border_cov = (0.75 - border_dist).clamp(0.0, 1.0);
            if border_cov > 0.0 && fill_cov > 0.0 {
                surface.blend_pixel(x, y, border_rgba, border_cov * fill_cov);
            }
        }
    }
}

fn effective_font_size(style: &CaptionStyle, height: u32) -> f32 {
    let avail_h = (height as f32 - style.pad_y * 2.0).max(12.0);
    style.font_size.min(avail_h * 0.85).clamp(11.0, 72.0)
}

fn measure_text_width(
    font: FontRef<'_>,
    coords: &[NormalizedCoord],
    font_size: f32,
    text: &str,
) -> f32 {
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(coords).scale(font_size);
    text.chars()
        .map(|ch| metrics.advance_width(charmap.map(ch)))
        .sum()
}

/// Wraps caption text into at most `max_lines` lines within `max_width` pixels, ellipsizing if
/// content overflows.
fn wrap_caption_lines(
    font: FontRef<'_>,
    coords: &[NormalizedCoord],
    font_size: f32,
    text: &str,
    max_width: f32,
    max_lines: usize,
) -> Vec<String> {
    // Reserve the last line for an explicitly marked preview. A one-line
    // surface keeps the ordinary caption. Neither row can change the other.
    let wrap = |part: &str, count| wrap_text(font, coords, font_size, part, max_width, count);
    if max_lines >= 2
        && let Some((normal, preview)) = text.rsplit_once('\n')
        && preview.starts_with("… ")
    {
        let mut lines = wrap(normal, max_lines - 1);
        lines.extend(wrap(preview, max_lines - lines.len()));
        return lines;
    }
    wrap(text, max_lines)
}

fn wrap_text(
    font: FontRef<'_>,
    coords: &[NormalizedCoord],
    font_size: f32,
    text: &str,
    max_width: f32,
    max_lines: usize,
) -> Vec<String> {
    let limit = max_lines.max(1);
    let max_w = max_width.max(16.0);
    let mut lines: Vec<String> = Vec::new();
    let mut overflowed = false;

    for raw_para in text.split('\n') {
        let para = raw_para.trim();
        if para.is_empty() {
            continue;
        }
        let mut current = String::new();
        for token in tokenize_for_wrap(para) {
            let candidate = if current.is_empty() {
                token.trim_start().to_string()
            } else {
                format!("{current}{token}")
            };
            if measure_text_width(font, coords, font_size, &candidate) <= max_w
                || current.is_empty()
            {
                if measure_text_width(font, coords, font_size, &candidate) <= max_w {
                    current = candidate;
                } else {
                    for ch in candidate.chars() {
                        let mut next = current.clone();
                        next.push(ch);
                        if measure_text_width(font, coords, font_size, &next) <= max_w
                            || current.is_empty()
                        {
                            current = next;
                        } else {
                            lines.push(std::mem::take(&mut current).trim_end().to_string());
                            if lines.len() >= limit {
                                overflowed = true;
                                break;
                            }
                            current.push(ch);
                        }
                    }
                }
            } else {
                lines.push(std::mem::take(&mut current).trim_end().to_string());
                if lines.len() >= limit {
                    overflowed = true;
                    break;
                }
                current = token.trim_start().to_string();
                if measure_text_width(font, coords, font_size, &current) > max_w {
                    let overflow_token = std::mem::take(&mut current);
                    for ch in overflow_token.chars() {
                        let mut next = current.clone();
                        next.push(ch);
                        if measure_text_width(font, coords, font_size, &next) <= max_w
                            || current.is_empty()
                        {
                            current = next;
                        } else {
                            lines.push(std::mem::take(&mut current).trim_end().to_string());
                            if lines.len() >= limit {
                                overflowed = true;
                                break;
                            }
                            current.push(ch);
                        }
                    }
                }
            }
            if overflowed {
                break;
            }
        }
        if overflowed {
            break;
        }
        if !current.trim().is_empty() {
            if lines.len() >= limit {
                overflowed = true;
                break;
            }
            lines.push(current.trim_end().to_string());
        }
    }

    if overflowed && let Some(last) = lines.last_mut() {
        ellipsize_to_width(font, coords, font_size, last, max_w);
    }

    lines
}

fn ellipsize_to_width(
    font: FontRef<'_>,
    coords: &[NormalizedCoord],
    font_size: f32,
    line: &mut String,
    max_w: f32,
) {
    const ELLIPSIS: &str = "…";
    let mut trimmed = line.trim_end().to_string();
    loop {
        let candidate = format!("{trimmed}{ELLIPSIS}");
        if measure_text_width(font, coords, font_size, &candidate) <= max_w || trimmed.is_empty() {
            *line = candidate;
            return;
        }
        trimmed.pop();
    }
}

/// Keeps ASCII alphanumeric runs together so English words wrap cleanly at spaces, while yielding
/// individual CJK/punctuation characters so Japanese wraps naturally at any character boundary.
fn tokenize_for_wrap(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii_word = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '\'' | '-' | '_') {
            ascii_word.push(ch);
        } else {
            if !ascii_word.is_empty() {
                tokens.push(std::mem::take(&mut ascii_word));
            }
            tokens.push(ch.to_string());
        }
    }
    if !ascii_word.is_empty() {
        tokens.push(ascii_word);
    }
    tokens
}

fn render_text_into_surface(
    surface: &mut CaptionSurface,
    loaded: &LoadedFont,
    scale_ctx: &mut ScaleContext,
    text: &str,
    style: &CaptionStyle,
) {
    let font = loaded.as_ref();
    let coords = loaded.normalized_weight_coords(style.font_weight);
    let font_size = effective_font_size(style, surface.height);
    let metrics = font.metrics(&coords).scale(font_size);
    let line_height = (font_size * style.line_height_factor)
        .max(metrics.ascent + metrics.descent + metrics.leading);

    let avail_w = (surface.width as f32 - style.pad_x * 2.0).max(16.0);
    let avail_h = (surface.height as f32 - style.pad_y * 2.0).max(font_size);
    let fit_lines = ((avail_h / line_height).floor() as usize)
        .max(1)
        .min(style.max_lines.max(1));

    let lines = wrap_caption_lines(font, &coords, font_size, text, avail_w, fit_lines);
    if lines.is_empty() {
        return;
    }

    let total_h = line_height * (lines.len() as f32);
    let start_y = ((surface.height as f32 - total_h) * 0.5).max(style.pad_y * 0.5);
    let ascent = metrics.ascent;

    let mut scaler = scale_ctx
        .builder(font)
        .size(font_size)
        .hint(true)
        .normalized_coords(&coords)
        .build();

    let charmap = font.charmap();
    let glyph_metrics = font.glyph_metrics(&coords).scale(font_size);

    let mut colors = style.prefix_colors.iter().copied();
    for (idx, line) in lines.iter().enumerate() {
        let line_w = measure_text_width(font, &coords, font_size, line);
        let start_x = ((surface.width as f32 - line_w) * 0.5).max(style.pad_x);
        let baseline_y = start_y + (idx as f32) * line_height + ascent;

        draw_glyph_run(
            surface,
            &mut scaler,
            &charmap,
            &glyph_metrics,
            line,
            start_x + 1.0,
            baseline_y + 1.0,
            style.shadow_rgba,
            &mut std::iter::empty(),
        );
        draw_glyph_run(
            surface,
            &mut scaler,
            &charmap,
            &glyph_metrics,
            line,
            start_x,
            baseline_y,
            style.text_rgba,
            &mut colors,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_glyph_run(
    surface: &mut CaptionSurface,
    scaler: &mut swash::scale::Scaler<'_>,
    charmap: &swash::Charmap<'_>,
    glyph_metrics: &swash::GlyphMetrics<'_>,
    line: &str,
    origin_x: f32,
    baseline_y: f32,
    default: [u8; 4],
    colors: &mut impl Iterator<Item = Option<[u8; 4]>>,
) {
    let mut cursor_x = origin_x;
    for ch in line.chars() {
        let rgba = if ch.is_whitespace() { default } else { colors.next().flatten().unwrap_or(default) };
        let gid = charmap.map(ch);
        let offset = Vector::new(cursor_x.fract(), baseline_y.fract());
        if let Some(image) = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .offset(offset)
            .render(scaler, gid)
        {
            let base_x = cursor_x.floor() as i32 + image.placement.left;
            let base_y = baseline_y.floor() as i32 - image.placement.top;
            let w = image.placement.width as usize;
            let h = image.placement.height as usize;
            for gy in 0..h {
                let py = base_y + gy as i32;
                if py < 0 || py >= surface.height as i32 {
                    continue;
                }
                for gx in 0..w {
                    let cov_byte = image.data[gy * w + gx];
                    if cov_byte == 0 {
                        continue;
                    }
                    let px = base_x + gx as i32;
                    if px >= 0 && px < surface.width as i32 {
                        surface.blend_pixel(
                            px as u32,
                            py as u32,
                            rgba,
                            f32::from(cov_byte) / 255.0,
                        );
                    }
                }
            }
        }
        cursor_x += glyph_metrics.advance_width(gid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_noto_sans_jp() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("repo root")
            .join("fonts")
            .join("NotoSansJP[wght].ttf")
    }

    #[test]
    fn prefix_colors_cross_line_breaks_without_tinting_the_caption_body() {
        let mut renderer = CaptionRenderer::new().with_style(CaptionStyle {
            prefix_colors: vec![Some([255, 0, 0, 255]), Some([0, 255, 0, 255])],
            ..CaptionStyle::default()
        });
        let surface = renderer.render_caption("A  \nB  C", 300, 130, 1.0, true, Some(&repo_noto_sans_jp()));
        let pixels = surface.pixels_bgra.chunks_exact(4);
        assert!(pixels.clone().any(|p| p[2] > 200 && p[1] < 50));
        assert!(pixels.clone().any(|p| p[1] > 200 && p[2] < 50));
        assert!(pixels.clone().any(|p| p[0] > 200 && p[1] > 200 && p[2] > 200));
    }

    #[test]
    fn renders_japanese_and_ascii_glyphs_with_bundled_noto_sans_jp() {
        let font_path = repo_noto_sans_jp();
        assert!(
            font_path.is_file(),
            "expected bundled NotoSansJP[wght].ttf at {}",
            font_path.display()
        );

        let mut renderer = CaptionRenderer::new();
        let surface = renderer.render_caption(
            "こんにちは世界 / Hello VRChat!",
            480,
            96,
            1.0,
            true,
            Some(&font_path),
        );

        assert!(renderer.has_loaded_font());
        assert_eq!(surface.width, 480);
        assert_eq!(surface.height, 96);
        assert_eq!(surface.pixels_bgra.len(), 480 * 96 * 4);

        // Corner pixel (0, 0) outside the rounded pill stays transparent.
        assert_eq!(
            surface.pixels_bgra[3], 0,
            "rounded pill corner must be transparent"
        );

        // Interior has translucent pill pixels AND crisp wght=500 foreground glyph ink pixels.
        assert!(
            surface.non_transparent_pixel_count() > 20_000,
            "expected filled translucent pill interior"
        );
        let bright = surface.bright_glyph_pixel_count();
        assert!(
            bright > 500,
            "expected visible anti-aliased wght=500 Japanese + ASCII glyph pixels, got {bright}"
        );
    }

    #[test]
    fn variable_weight_axis_produces_heavier_strokes_than_thin_default() {
        let font_path = repo_noto_sans_jp();
        let mut thin_renderer = CaptionRenderer::new().with_style(CaptionStyle {
            font_weight: 100.0,
            ..CaptionStyle::default()
        });
        let mut bold_renderer = CaptionRenderer::new().with_style(CaptionStyle {
            font_weight: 700.0,
            ..CaptionStyle::default()
        });
        let thin = thin_renderer.render_caption("日本語字幕", 320, 80, 1.0, true, Some(&font_path));
        let bold = bold_renderer.render_caption("日本語字幕", 320, 80, 1.0, true, Some(&font_path));
        assert!(
            bold.bright_glyph_pixel_count() > thin.bright_glyph_pixel_count(),
            "wght=700 ({}) must have more ink pixels than wght=100 ({})",
            bold.bright_glyph_pixel_count(),
            thin.bright_glyph_pixel_count()
        );
    }

    #[test]
    fn opacity_scales_premultiplied_alpha_and_channels() {
        let font_path = repo_noto_sans_jp();
        let mut renderer = CaptionRenderer::new();
        let full = renderer.render_caption("テスト", 320, 80, 1.0, true, Some(&font_path));
        let half = renderer.render_caption("テスト", 320, 80, 0.5, true, Some(&font_path));
        let zero = renderer.render_caption("テスト", 320, 80, 0.0, true, Some(&font_path));

        let full_alpha_sum: u64 = full
            .pixels_bgra
            .iter()
            .skip(3)
            .step_by(4)
            .map(|&a| u64::from(a))
            .sum();
        let half_alpha_sum: u64 = half
            .pixels_bgra
            .iter()
            .skip(3)
            .step_by(4)
            .map(|&a| u64::from(a))
            .sum();
        assert!(full_alpha_sum > 0);
        assert!(
            half_alpha_sum < full_alpha_sum && half_alpha_sum > full_alpha_sum / 3,
            "half opacity should scale alpha proportionally (full={full_alpha_sum}, half={half_alpha_sum})"
        );
        assert_eq!(zero.non_transparent_pixel_count(), 0);
    }

    #[test]
    fn blank_caption_yields_fully_transparent_surface_when_transparent() {
        let mut renderer = CaptionRenderer::new();
        let surface = renderer.render_caption("   \n\t ", 320, 80, 1.0, true, None);
        assert_eq!(surface.non_transparent_pixel_count(), 0);
    }

    #[test]
    fn long_final_leaves_room_for_the_independent_preview() {
        let loaded = load_font_from_path(&repo_noto_sans_jp()).expect("load bundled font");
        let coords = loaded.normalized_weight_coords(500.0);
        let text = "駅の前で待っています。雨が降っているので屋根のある場所に移動します。\n… もうすぐ着きます";
        let lines = wrap_caption_lines(loaded.as_ref(), &coords, 28.0, text, 440.0, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with('…'));
        assert_eq!(lines[1], "… もうすぐ着きます");
    }

    #[test]
    fn long_japanese_caption_wraps_and_ellipsizes_cleanly() {
        let font_path = repo_noto_sans_jp();
        let loaded = load_font_from_path(&font_path).expect("load bundled font");
        let coords = loaded.normalized_weight_coords(500.0);
        let long_text = "これは長い日本語の字幕テキストであり複数行に折り返されたあと最後に省略記号が付くことを検証します。";
        let lines = wrap_caption_lines(loaded.as_ref(), &coords, 24.0, long_text, 240.0, 2);
        assert_eq!(lines.len(), 2);
        assert!(
            lines[1].ends_with('…'),
            "overflowing caption should end with ellipsis, got: {:?}",
            lines
        );
    }

    #[test]
    fn opaque_bgrx_conversion_flattens_alpha_to_ff() {
        let font_path = repo_noto_sans_jp();
        let mut renderer = CaptionRenderer::new();
        let surface = renderer.render_caption("字幕", 160, 64, 0.9, true, Some(&font_path));
        let bgrx = surface.to_opaque_bgrx([18, 20, 26]);
        assert_eq!(bgrx.len(), surface.pixels_bgra.len());
        assert!(bgrx.as_chunks::<4>().0.iter().all(|px| px[3] == 0xFF));
    }

    #[test]
    fn clearing_explicit_font_path_probes_default_font_instead_of_reusing_explicit_font() {
        let font_path = repo_noto_sans_jp();
        let mut renderer = CaptionRenderer::new();
        assert!(renderer.ensure_font(Some(&font_path)));
        assert!(!renderer.system_probe_done);
        assert!(renderer.default_font.is_none());

        // Switching to `None` must run the default/OS font probe rather than clinging to `explicit_font`.
        let _ = renderer.ensure_font(None);
        assert!(renderer.system_probe_done);

        // Passing an unreadable explicit path must also clear `explicit_font` and fall back to default.
        let _ = renderer.ensure_font(Some(Path::new("definitely-missing-font-override.ttf")));
        assert!(renderer.explicit_font.is_none());
    }
}
