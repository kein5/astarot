//! Where the main window is, saved away from the UI thread.
use super::*;

/// Saves the main window's place away from the UI thread.
///
/// `MAIN_WINDOW_GEOMETRY` is a setting the core writes to the file at once, on the thread that
/// changes it, and that write waits for the file's lock and for the disk. A frame must not: the
/// window would stop drawing while it is being moved about. In the Tauri app the write runs on
/// the core's request thread for the same reason.
///
/// One thread takes the places in order and saves only the newest it finds waiting. A failed
/// save is reported as every failed save is, through the core's own notice.
#[derive(Default)]
pub(super) struct PlaceSaver {
    places: Option<mpsc::Sender<WindowRect>>,
    /// Hears from the thread once it has saved everything and ended.
    ended: Option<mpsc::Receiver<()>>,
}

/// How long quitting waits for the window's last place to be saved. A save takes milliseconds;
/// one held up by the file's lock or the disk must not keep the microphone and the captions
/// from being stopped, so after this the app goes on quitting and that place may be lost.
const PLACE_SAVE_WAIT: Duration = Duration::from_secs(2);

impl PlaceSaver {
    pub(super) fn save(&mut self, config: &Arc<Config>, rect: WindowRect) {
        let places = self.places.get_or_insert_with(|| {
            let (sender, receiver) = mpsc::channel::<WindowRect>();
            let config = Arc::clone(config);
            let (ending, ended) = mpsc::channel::<()>();
            self.ended = Some(ended);
            std::thread::spawn(move || {
                while let Ok(mut rect) = receiver.recv() {
                    while let Ok(newer) = receiver.try_recv() {
                        rect = newer;
                    }
                    let place = astarot_core::config::SavedWindowGeometry {
                        x_pos: i64::from(rect.x),
                        y_pos: i64::from(rect.y),
                        width: i64::from(rect.width),
                        height: i64::from(rect.height),
                    };
                    // Refused only for a value that is no rectangle, which this one is.
                    let _ = config.write(keys::MAIN_WINDOW_GEOMETRY, place);
                }
                let _ = ending.send(());
            });
            sender
        });
        // The thread ends only when this sender is dropped, so the place is always taken.
        let _ = places.send(rect);
    }

    /// Waits until every place handed over is saved, [PLACE_SAVE_WAIT] at most. Called before
    /// the settings are closed, so a window moved just before the app quits is still found
    /// there the next time.
    pub(super) fn finish(&mut self) {
        self.places = None;
        if let Some(ended) = self.ended.take() {
            let _ = ended.recv_timeout(PLACE_SAVE_WAIT);
        }
    }
}
