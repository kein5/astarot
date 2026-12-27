//! Only core-owned captures enter this module. Workers never learn the window ID.
use super::*;

use astarot_ocr_runtime::{BgrImage, cv::Interpolation};

#[derive(Clone, Copy)]
struct Region(usize, usize, usize, usize);
impl Region {
    fn parse(text: &str, size: (u16, u16)) -> Result<Self, Fault> {
        let mut values = text.split_whitespace();
        let mut next = || {
            values
                .next()
                .and_then(|s| s.parse::<u16>().ok())
                .map(usize::from)
                .ok_or(Fault::Size)
        };
        let (x, y, w, h) = (next()?, next()?, next()?, next()?);
        if values.next().is_some()
            || w == 0
            || h == 0
            || x + w > size.0 as usize
            || y + h > size.1 as usize
            || w * h > 16 * 1024 * 1024
        {
            return Err(Fault::Size);
        }
        Ok(Self(x, y, w, h))
    }
    fn frame(self, source: &BgrImage) -> Result<(PipeFormat, Vec<u8>), Fault> {
        let Self(x, y, w, h) = self;
        if x + w > source.width || y + h > source.height {
            return Err(Fault::Size);
        }
        let crop = source.crop(x, y, w, h);
        let scale = (1280.0 / w.max(h) as f64)
            .min((1048576.0 / (w * h) as f64).sqrt())
            .min(1.0);
        let width = ((w as f64 * scale) as u16).max(1);
        let height = ((h as f64 * scale) as u16).max(1);
        let format = PipeFormat::new(Format::Rgba { width, height }).map_err(|_| Fault::Size)?;
        let small = crop.resize(width.into(), height.into(), Interpolation::Area);
        let pixels = small
            .data
            .chunks_exact(3)
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect();
        Ok((format, pixels))
    }
}

pub(super) fn read_text(mut rx: impl Read) -> io::Result<String> {
    let mut length = [0; 4];
    rx.read_exact(&mut length)?;
    let n = u32::from_le_bytes(length) as usize;
    if n > text_runner::LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; n];
    rx.read_exact(&mut data)?;
    let text = String::from_utf8(data).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(text.chars().filter(|c| !c.is_control()).take(512).collect())
}

pub(super) struct Capture {
    #[cfg(target_os = "linux")]
    window: astarot_ocr_runtime::capture::x11::X11WindowCapture,
    #[cfg(target_os = "linux")]
    size: (u16, u16),
    #[cfg(target_os = "linux")]
    region: Region,
}
impl Capture {
    #[cfg(not(target_os = "linux"))]
    pub(super) fn open(_: &str) -> Result<Self, Fault> {
        Err(Fault::Permission)
    }
    #[cfg(target_os = "linux")]
    pub(super) fn open(text: &str) -> Result<Self, Fault> {
        let mut window = astarot_ocr_runtime::capture::x11::X11WindowCapture::new("VRChat");
        let size = window.pin_region_target().ok_or(Fault::Permission)?;
        let region = Region::parse(text, size)?;
        Ok(Self {
            window,
            size,
            region,
        })
    }
    #[cfg(not(target_os = "linux"))]
    pub(super) fn run(self, _: &Arc<Core>, _: &Arc<Session>) -> Result<(), Fault> {
        Err(Fault::Permission)
    }
    #[cfg(target_os = "linux")]
    pub(super) fn run(mut self, core: &Arc<Core>, session: &Arc<Session>) -> Result<(), Fault> {
        use astarot_ocr_runtime::capture::WindowCapture;
        let weak = Arc::downgrade(core);
        let session = session.clone();
        std::thread::Builder::new()
            .name("plugin-region".into())
            .spawn(move || {
                let mut revision = 0;
                while session.active() && self.window.region_target() == Some(self.size) {
                    let Ok(Some(frame)) = self.window.capture_shared() else {
                        break;
                    };
                    if (frame.width, frame.height) != (self.size.0 as usize, self.size.1 as usize) {
                        break;
                    }
                    let Ok((format, bytes)) = self.region.frame(&frame) else {
                        break;
                    };
                    drop(frame);
                    if self.window.region_target() != Some(self.size) {
                        break;
                    }
                    let Ok(text) = session.exchange(Duration::from_secs(2), move |tx, rx| {
                        format.write(tx, &bytes)?;
                        read_text(rx)
                    }) else {
                        break;
                    };
                    if self.window.region_target() != Some(self.size) {
                        break;
                    }
                    let Some(core) = weak.upgrade() else { break };
                    revision += 1;
                    session.caption(&core, text, revision, "partial", 0);
                    drop(core);
                    std::thread::sleep(Duration::from_millis(500));
                }
                self.window.close();
                session.stop();
                if let Some(core) = weak.upgrade() {
                    core.discard_overlay_captions("plugin", &session.namespace);
                }
            })
            .map_err(|_| Fault::Exit)?;
        Ok(())
    }
}
impl Session {
    pub(super) fn caption(&self, core: &Core, text: String, revision: u64, state: &str, item: u64) {
        if !self.active() || text.is_empty() {
            return;
        }
        core.show_plugin_caption(
            &self.namespace,
            &item.to_string(),
            text,
            state,
            revision,
            &|| self.active(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_before_scaling_and_check_area() {
        let mut image = BgrImage::filled(1502, 1502, 255);
        for y in 1..1501 {
            image.data[(y * 1502 + 1) * 3..(y * 1502 + 1501) * 3].fill(0)
        }
        let region = Region::parse("1 1 1500 1500", (1502, 1502)).unwrap();
        let (_, pixels) = region.frame(&image).unwrap();
        assert_eq!(pixels.len(), 4 * 1024 * 1024);
        assert!(pixels.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
        assert!(Region::parse("1 1 1500 1500", (1500, 1500)).is_err());
        assert!(Region::parse("1 1 0 20", (100, 100)).is_err());
    }
    #[test]
    fn screen_results_are_private_and_only_feed_captions() {
        let (mut g, e) = super::super::tests::wired("screen.region", "core.mic", "core.caption");
        g.edges.remove(0);
        g.edges[0].from[1] = "text".into();
        g.edges[0].to[1] = "text".into();
        assert!(route(&g, "worker", &e).is_ok());
        assert!(crate::controller::messages::plan::free_graph::is_private_source_node(&g.nodes[1]));
        for target in ["core.chatbox", "core.tts", "core.translate"] {
            g.nodes[2].kind = target.into();
            assert!(route(&g, "worker", &e).is_err());
        }
    }
}
