//! Local wallpaper for the main graph. File access and decoding stay off the frame thread.
use std::{fs::File, io::{Cursor, Read}, path::Path, sync::mpsc, time::Duration};

use astarot_core::config::Theme;
use cpui::{Bitmap, Color, Rect, Ui};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use segal_cpui::themes::CUSTOM_PRESET;

const MAX_BYTES: u64 = 24 * 1024 * 1024;
const MAX_PIXELS: u64 = 24_000_000;

fn decode(path: &Path) -> Option<Bitmap> {
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    let mut data = Vec::new();
    File::open(path).ok()?.take(MAX_BYTES + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > MAX_BYTES {
        return None;
    }
    let format = image::guess_format(&data).ok()?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP) {
        return None;
    }
    let (w, h) = ImageReader::with_format(Cursor::new(&data), format).into_dimensions().ok()?;
    if w.max(h) > 8192 || w.min(h) == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;
    // Keep the allocation budget that ImageReader::decode reserves for the output.
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let pixels = image.into_rgba8();
    Bitmap::from_rgba(pixels.width(), pixels.height(), pixels.into_raw())
}

#[derive(Default, Debug)]
pub(crate) struct Background {
    path: String,
    loading: Option<mpsc::Receiver<Option<Bitmap>>>,
    pub(crate) bitmap: Option<Bitmap>,
    opacity: u8,
}

impl Background {
    pub(crate) fn visible(&self) -> bool {
        self.bitmap.is_some() && self.opacity > 0
    }

    pub(crate) fn failed(&self) -> bool {
        !self.path.is_empty() && self.loading.is_none() && self.bitmap.is_none()
    }

    pub(crate) fn update(&mut self, ui: &mut Ui<'_>, theme: &Theme) {
        let Some(image) = theme.custom.background.as_ref().filter(|_| theme.preset == CUSTOM_PRESET) else {
            *self = Self::default();
            return;
        };
        self.opacity = image.opacity;
        if self.path != image.path {
            self.path.clone_from(&image.path);
            self.bitmap = None;
            let path = self.path.clone();
            let (send, receive) = mpsc::channel();
            self.loading = Some(receive);
            // Replacing the receiver also discards a late result from a previous selection.
            let _ = std::thread::Builder::new().name("theme-image".into()).spawn(move || {
                let _ = send.send(decode(Path::new(&path)));
            });
        }
        if let Some(loading) = &self.loading {
            match loading.try_recv() {
                Err(mpsc::TryRecvError::Empty) => ui.request_repaint_after(Duration::from_millis(40)),
                result => {
                    self.bitmap = result.ok().flatten();
                    self.loading = None;
                }
            }
        }
    }

    pub(crate) fn paint(&self, ui: &mut Ui<'_>, viewport: Rect, ground: Color) {
        let Some(bitmap) = self.bitmap.as_ref().filter(|_| self.opacity > 0) else { return };
        if viewport.w <= 0. || viewport.h <= 0. {
            return;
        }
        let (w, h) = bitmap.size();
        let scale = (viewport.w / w as f32).max(viewport.h / h as f32);
        let (w, h) = (w as f32 * scale, h as f32 * scale);
        ui.column().absolute().left((viewport.w - w) / 2.).top((viewport.h - h) / 2.).w(w).h(h).children(|ui| {
            ui.image(bitmap).size(w, h);
        });
        ui.column().absolute().top(0.).left(0.).fill().bg(ground.alpha(1. - f32::from(self.opacity) / 100.)).children(|_| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::jpeg::JpegEncoder};

    #[test]
    fn jpeg_orientation_rotates_the_background_before_sizing_the_bitmap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portrait.jpg");
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new(&mut bytes);
        // Little-endian TIFF with a single Orientation tag (6 = 90 degrees clockwise).
        encoder.set_exif_metadata(b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec()).unwrap();
        encoder.encode(&[0, 255], 2, 1, ExtendedColorType::L8).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let bitmap = decode(&path).unwrap();
        assert_eq!(bitmap.size(), (1, 2));
        assert!(bitmap.rgba()[0] < bitmap.rgba()[4], "the left pixel should be on top");
    }
}
