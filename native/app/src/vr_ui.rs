//! Runs the app's pages inside VR on a thread of their own: what the controllers did goes to
//! [`VrUi`], and its pictures go to the overlay. The desktop's windows need not be open or drawn.
//!
//! The thread waits while the launcher is off or SteamVR does not run. It draws nothing then.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use astarot_ui::{RealtimeController, VrUi};
use segal_cpui::FontConfig;

/// How often to look whether the core has made its overlay, while it starts.
const START_EVERY: Duration = Duration::from_millis(200);

/// The running thread. [`Self::stop`] ends it before the core.
pub struct VrUiThread {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl VrUiThread {
    /// Starts the thread. `fonts` are those of the desktop's windows. Without a thread the app goes
    /// on: only the pages inside VR are missing.
    pub fn start(controller: &Arc<RealtimeController>, fonts: FontConfig) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, controller) = (Arc::clone(&stop), Arc::clone(controller));
        let run = move || run(&controller, &fonts, &stopped);
        let thread = std::thread::Builder::new().name("astarot-vr-ui".to_owned()).spawn(run);
        if let Err(error) = &thread {
            crate::startup_log::line(&format!("The pages inside VR are off: no thread ({:?})", error.kind()));
        }
        Self { stop, thread: thread.ok() }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn run(controller: &Arc<RealtimeController>, fonts: &FontConfig, stop: &AtomicBool) {
    let pages = loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match controller.backend().core().vr_pages() {
            Some(pages) => break pages,
            None => std::thread::park_timeout(START_EVERY),
        }
    };
    let mut ui = VrUi::new(Arc::clone(controller), astarot_ui::font_downloads::font_set(fonts));
    let mut wait = Duration::ZERO;
    while !stop.load(Ordering::Relaxed) {
        let (view, events) = pages.events(wait);
        let turn = ui.turn(view, &events, Instant::now());
        for (pane, picture) in turn.pictures {
            pages.show(pane, picture);
        }
        match turn.panel {
            Some(true) => pages.open_panel(),
            Some(false) => pages.close_panel(),
            None => {}
        }
        if let Some(hidden) = turn.captions_hidden {
            pages.hide_captions(hidden);
        }
        wait = turn.wait;
    }
}
