//! A microphone in memory.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use astarot_audio_routing::windows_route::{Capture, CaptureCallbacks};
use astarot_audio_routing::{Code, Error, Result};

/// A microphone that gives 10 ms of a quiet tone (48 kHz mono s16le) every 10 ms until stopped.
pub struct ToneCapture {
    /// Its start fails with this code.
    fails: Option<String>,
    callbacks: Option<CaptureCallbacks>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ToneCapture {
    /// `fails`: its start fails with this code, one of the route's table or any text a capture
    /// might say.
    pub fn new(fails: Option<String>, callbacks: CaptureCallbacks) -> Self {
        Self { fails, callbacks: Some(callbacks), stop: Arc::new(AtomicBool::new(false)), thread: None }
    }
}

/// The 10 ms of tone [`ToneCapture`] gives each time.
pub fn tone() -> Vec<u8> {
    (0..480).flat_map(|i: i32| (((i % 48) - 24) as i16 * 100).to_le_bytes()).collect()
}

impl Capture for ToneCapture {
    fn start(&mut self) -> Result<()> {
        if let Some(code) = &self.fails {
            return Err(Code::from_wire(code).map_or_else(|| Error::reported_speech(code.as_str()), Error::new));
        }
        let mut callbacks = self.callbacks.take().ok_or_else(|| Error::reported_speech("vc_capture_failed"))?;
        let stop = self.stop.clone();
        self.thread = Some(std::thread::spawn(move || {
            let block = tone();
            while !stop.load(Ordering::SeqCst) {
                if !(callbacks.on_audio)(&block) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }));
        Ok(())
    }
    fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
    fn stop(&mut self) {
        self.request_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
