//! Linux: how the VR UI's page reaches the VR overlay in the app's process.
//!
//! On Windows the VR page lives in a window parked off-screen, and the core
//! photographs that window and posts mouse messages to it. A Wayland client can
//! neither place a window off-screen nor read another window, so here the page
//! is moved into a `GtkOffscreenWindow`: it never appears on the desktop, GTK
//! hands us every repaint, and synthetic GDK events reach WebKit like a mouse.
//!
//! Each repaint goes to the core's [`PageHandoff`] as the page's newest picture,
//! and the sizes and the mouse come back from it as [`PageCommand`]s, which are
//! queued for GTK's main thread (#1491). Nothing is written to a file and
//! nothing goes through a socket: the core runs in this process.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use astarot_core::vr_overlay::surface::{Frame, PageCommand, PageHandoff, PointerInput, WHEEL_UNITS_PER_GDK_DELTA};
use crate::code::{Code, failed};
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};

/// The atlas the page draws before the core asks for another size.
const DEFAULT_SIZE: (i32, i32) =
    (astarot_core::vr_overlay::layout::DEFAULT.atlas.0 as i32, astarot_core::vr_overlay::layout::DEFAULT.atlas.1 as i32);
const MAX_SIDE: i32 = 8192;
/// Where the page's hand-over fails, in the app's log.
const ORIGIN: &str = "app.vr_panel";
/// Copying a frame costs a few MB; the overlay does not show more than this.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

/// One command for GDK, in page pixels.
#[derive(Debug, PartialEq)]
pub enum Command {
    Move { x: f64, y: f64, pressed: bool },
    Down { x: f64, y: f64 },
    Up { x: f64, y: f64 },
    /// `delta` in wheel notches, positive scrolls the page down.
    Wheel { x: f64, y: f64, delta: f64 },
    Resize { width: i32, height: i32 },
}

/// What the core's command asks of GDK. A size the page cannot take is ignored.
pub fn command_for(command: PageCommand) -> Option<Command> {
    Some(match command {
        PageCommand::Resize { width, height } => {
            let valid = |side: u32| (1..=MAX_SIDE as u32).contains(&side);
            if !valid(width) || !valid(height) {
                return None;
            }
            Command::Resize { width: width as i32, height: height as i32 }
        }
        PageCommand::Pointer(PointerInput::Move { x, y, pressed }) => Command::Move { x: x as f64, y: y as f64, pressed },
        PageCommand::Pointer(PointerInput::Down { x, y }) => Command::Down { x: x as f64, y: y as f64 },
        PageCommand::Pointer(PointerInput::Up { x, y }) => Command::Up { x: x as f64, y: y as f64 },
        PageCommand::Pointer(PointerInput::Wheel { x, y, delta }) => {
            Command::Wheel { x: x as f64, y: y as f64, delta: delta as f64 / WHEEL_UNITS_PER_GDK_DELTA }
        }
    })
}

/// The rows of an image `stride` bytes apart, packed into `width` x `height` BGRA.
pub fn packed(data: &[u8], width: usize, height: usize, stride: usize) -> Option<Vec<u8>> {
    let row = width.checked_mul(4)?;
    if stride < row || data.len() < stride.checked_mul(height.checked_sub(1)?)?.checked_add(row)? {
        return None;
    }
    if stride == row {
        return Some(data[..row * height].to_vec());
    }
    Some(data.chunks(stride).take(height).flat_map(|line| line[..row].iter().copied()).collect())
}

struct Panel {
    offscreen: gtk::OffscreenWindow,
    view: webkit2gtk::WebView,
    handoff: Arc<PageHandoff>,
    /// This page's number in the handoff.
    instance: u64,
    image: Option<cairo::ImageSurface>,
    pressed: bool,
    timer: Option<glib::SourceId>,
}

thread_local! {
    // GTK objects stay on the main thread.
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

impl Panel {
    fn open(view: webkit2gtk::WebView, handoff: Arc<PageHandoff>) -> Self {
        // The core's commands arrive on its threads: each is queued for this thread, where it
        // applies only to the page it was meant for.
        let instance = handoff.attach(Arc::new(|instance, command| {
            let Some(command) = command_for(command) else { return };
            glib::MainContext::default().invoke(move || {
                PANEL.with(|panel| {
                    if let Some(panel) = panel.borrow_mut().as_mut().filter(|panel| panel.instance == instance) {
                        panel.apply(command);
                    }
                });
            });
        }));

        // An offscreen window has no GL surface, and WebKit aborts the whole app when a page
        // that composites on the GPU asks for one. The policy only binds a web process that
        // starts after it is set, and Tauri has already started loading the page, so end
        // that process and load the page again once it sits in the offscreen window.
        let address = view.uri();
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        }
        view.terminate_web_process();
        if let Some(parent) = view.parent().and_then(|parent| parent.downcast::<gtk::Container>().ok()) {
            parent.remove(&view);
        }
        let offscreen = gtk::OffscreenWindow::new();
        offscreen.set_default_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
        view.set_size_request(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
        offscreen.add(&view);
        offscreen.show_all();
        match address {
            Some(address) => view.load_uri(&address),
            None => view.reload(),
        }

        let dirty = Rc::new(Cell::new(true));
        let damaged = dirty.clone();
        offscreen.connect_damage_event(move |_, _| {
            damaged.set(true);
            false
        });
        let timer = glib::timeout_add_local(FRAME_INTERVAL, move || {
            if dirty.replace(false) {
                PANEL.with(|panel| {
                    if let Some(panel) = panel.borrow_mut().as_mut() {
                        panel.publish();
                    }
                });
            }
            glib::ControlFlow::Continue
        });
        Self { offscreen, view, handoff, instance, image: None, pressed: false, timer: Some(timer) }
    }

    /// Hands what GTK last painted to the core.
    fn publish(&mut self) {
        let Some(surface) = self.offscreen.surface() else { return };
        let (width, height) = (self.offscreen.allocated_width(), self.offscreen.allocated_height());
        if width <= 0 || height <= 0 || width > MAX_SIDE || height > MAX_SIDE {
            return;
        }
        if self.image.as_ref().is_none_or(|image| (image.width(), image.height()) != (width, height)) {
            self.image = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).ok();
        }
        let Some(image) = self.image.as_mut() else { return };
        {
            // Logical pixels on every display scale: the core's layout counts in those.
            let Ok(context) = cairo::Context::new(&*image) else { return };
            context.set_operator(cairo::Operator::Source);
            if context.set_source_surface(&surface, 0.0, 0.0).is_err() || context.paint().is_err() {
                return;
            }
        }
        image.flush();
        let stride = image.stride() as usize;
        let Ok(data) = image.data() else { return };
        // Cairo's ARGB32 lies in memory as BGRA on a little-endian machine, as the overlay reads it.
        let Some(bgra) = packed(&data, width as usize, height as usize, stride) else { return };
        self.handoff.publish(self.instance, Frame { bgra, width: width as u32, height: height as u32 });
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Resize { width, height } => {
                self.view.set_size_request(width, height);
                self.offscreen.resize(width, height);
            }
            Command::Move { x, y, pressed } => {
                self.pressed = pressed;
                self.pointer(gdk::ffi::GDK_MOTION_NOTIFY, x, y, 0.0);
            }
            Command::Down { x, y } => {
                self.pointer(gdk::ffi::GDK_BUTTON_PRESS, x, y, 0.0);
                self.pressed = true;
            }
            Command::Up { x, y } => {
                self.pressed = true; // The release itself still carries the button.
                self.pointer(gdk::ffi::GDK_BUTTON_RELEASE, x, y, 0.0);
                self.pressed = false;
            }
            Command::Wheel { x, y, delta } => self.pointer(gdk::ffi::GDK_SCROLL, x, y, delta),
        }
    }

    /// Hands WebKit one pointer event the way GDK would for a real mouse.
    fn pointer(&self, kind: gdk::ffi::GdkEventType, x: f64, y: f64, delta: f64) {
        use glib::translate::ToGlibPtr;
        let Some(window) = self.view.window() else { return };
        let state = if self.pressed { gdk::ffi::GDK_BUTTON1_MASK } else { 0 };
        let time = (glib::monotonic_time() / 1000) as u32;
        let device = gdk::Display::default().and_then(|display| display.default_seat()).and_then(|seat| seat.pointer());
        // SAFETY: the event is created, filled and freed here on the GTK thread; it
        // owns the window reference it is given, and GTK copies what it keeps.
        unsafe {
            let event = gdk::ffi::gdk_event_new(kind);
            (*event).any.window = window.to_glib_full();
            (*event).any.send_event = 1;
            if let Some(device) = &device {
                gdk::ffi::gdk_event_set_device(event, device.to_glib_none().0);
            }
            match kind {
                gdk::ffi::GDK_MOTION_NOTIFY => {
                    let motion = &mut (*event).motion;
                    (motion.time, motion.x, motion.y, motion.x_root, motion.y_root, motion.state) = (time, x, y, x, y, state);
                }
                gdk::ffi::GDK_BUTTON_PRESS | gdk::ffi::GDK_BUTTON_RELEASE => {
                    let button = &mut (*event).button;
                    (button.time, button.x, button.y, button.x_root, button.y_root, button.state) = (time, x, y, x, y, state);
                    button.button = 1;
                }
                _ => {
                    let scroll = &mut (*event).scroll;
                    (scroll.time, scroll.x, scroll.y, scroll.x_root, scroll.y_root, scroll.state) = (time, x, y, x, y, state);
                    scroll.direction = gdk::ffi::GDK_SCROLL_SMOOTH;
                    scroll.delta_y = delta;
                }
            }
            gtk::ffi::gtk_main_do_event(event);
            gdk::ffi::gdk_event_free(event);
        }
    }

    fn close(mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        // The core stops seeing the page, and its last picture (it can show the conversation) goes.
        self.handoff.detach(self.instance);
        // The web view belongs to Tauri, which destroys it with its window.
        self.offscreen.remove(&self.view);
        // SAFETY: nothing else holds the offscreen window.
        unsafe { self.offscreen.destroy() };
    }
}

/// Moves the VR page of `window` off the desktop and starts handing it to the core
/// through `handoff`. The window itself must stay hidden.
pub async fn attach(window: &tauri::WebviewWindow, handoff: Arc<PageHandoff>) -> Result<(), Code> {
    let (sender, receiver) = std::sync::mpsc::channel();
    window.with_webview(move |webview| {
        PANEL.with(|panel| {
            if let Some(old) = panel.borrow_mut().take() {
                old.close();
            }
            *panel.borrow_mut() = Some(Panel::open(webview.inner(), handoff));
        });
        let _ = sender.send(());
    }).map_err(failed(Code::VrPanelUnavailable, ORIGIN, "with_webview"))?;
    tauri::async_runtime::spawn_blocking(move || receiver.recv_timeout(Duration::from_secs(5)))
        .await
        .map_err(failed(Code::VrPanelUnavailable, ORIGIN, "wait_attached"))?
        .map_err(|_| Code::VrPanelSurfaceTimeout)
}

/// Stops handing the page over. Call before its window is destroyed.
pub async fn detach<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let dispatched = app.run_on_main_thread(move || {
        PANEL.with(|panel| {
            if let Some(panel) = panel.borrow_mut().take() {
                panel.close();
            }
        });
        let _ = sender.send(());
    });
    if dispatched.is_ok() {
        let _ = tauri::async_runtime::spawn_blocking(move || receiver.recv_timeout(Duration::from_secs(5))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_s_commands_become_gdk_s() {
        let pointer = |input| command_for(PageCommand::Pointer(input));
        assert_eq!(pointer(PointerInput::Move { x: 10, y: 20, pressed: true }), Some(Command::Move { x: 10.0, y: 20.0, pressed: true }));
        assert_eq!(pointer(PointerInput::Move { x: -1, y: -1, pressed: false }), Some(Command::Move { x: -1.0, y: -1.0, pressed: false }));
        assert_eq!(pointer(PointerInput::Down { x: 1, y: 2 }), Some(Command::Down { x: 1.0, y: 2.0 }));
        assert_eq!(pointer(PointerInput::Up { x: 1, y: 2 }), Some(Command::Up { x: 1.0, y: 2.0 }));
        // A notch of the stick down (Windows units, -120) scrolls GDK's page down by 2.
        assert_eq!(pointer(PointerInput::Wheel { x: 3, y: 4, delta: -120 }), Some(Command::Wheel { x: 3.0, y: 4.0, delta: 2.0 }));
        assert_eq!(pointer(PointerInput::Wheel { x: 3, y: 4, delta: 90 }), Some(Command::Wheel { x: 3.0, y: 4.0, delta: -1.5 }));
        assert_eq!(command_for(PageCommand::Resize { width: 1628, height: 880 }), Some(Command::Resize { width: 1628, height: 880 }));
    }

    #[test]
    fn a_size_the_page_cannot_take_is_ignored() {
        for (width, height) in [(0, 10), (10, 0), (8193, 10), (10, 9000), (u32::MAX, 1)] {
            assert_eq!(command_for(PageCommand::Resize { width, height }), None, "{width} x {height}");
        }
        assert_eq!(command_for(PageCommand::Resize { width: 8192, height: 1 }), Some(Command::Resize { width: 8192, height: 1 }));
    }

    #[test]
    fn rows_are_packed_without_their_padding() {
        // 2 x 2 pixels, rows 12 bytes apart.
        let data: Vec<u8> = (0..24).collect();
        assert_eq!(packed(&data, 2, 2, 12), Some([&data[0..8], &data[12..20]].concat()));
        assert_eq!(packed(&data[..20], 2, 2, 12).map(|pixels| pixels.len()), Some(16), "the last row needs no padding");
        assert_eq!(packed(&data[..16], 2, 2, 8), Some(data[..16].to_vec()));
        assert_eq!(packed(&data, 2, 2, 4), None, "a stride shorter than a row");
        assert_eq!(packed(&data[..18], 2, 2, 12), None, "too few bytes");
        assert_eq!(packed(&data, 2, 0, 8), None);
    }
}
