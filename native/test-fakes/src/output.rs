//! Outputs in memory: one that records what it is given, and a device that breaks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astarot_audio_routing::router::{Output, PlaybackToken};
use astarot_audio_routing::{Code, Error, Result};

/// What one output received: the device, its format and the bytes written.
#[derive(Clone, Debug, Default)]
pub struct Played {
    pub device: String,
    pub rate: u32,
    pub channels: u16,
    pub bytes: Vec<u8>,
    pub closed: bool,
}

/// An output that adds what it is given to its [`Played`].
pub struct Recorder {
    played: Arc<Mutex<Played>>,
}

impl Recorder {
    pub fn new(played: Arc<Mutex<Played>>) -> Self {
        Self { played }
    }
}

impl Output for Recorder {
    fn write(&mut self, pcm: &[u8], token: &dyn PlaybackToken) -> Result<()> {
        token.check()?;
        self.played.lock().unwrap().bytes.extend_from_slice(pcm);
        // At about the pace of a device, so that a stop can come while speech plays.
        std::thread::sleep(Duration::from_millis(1));
        Ok(())
    }
    fn close(&mut self, _: bool, _: &dyn PlaybackToken) -> Result<()> {
        self.played.lock().unwrap().closed = true;
        Ok(())
    }
}

/// How a device fails (the faults of Python's `test_monitor_vc.py`).
#[derive(Clone, Default)]
pub enum MonitorFault {
    #[default]
    None,
    /// It does not open (`output_missing`).
    Missing,
    /// It opens, then every write fails (`output_disconnected`).
    Unplugged,
    /// It opens, then a write waits until the flag is set.
    Stalled(Arc<AtomicBool>),
}

/// A device that breaks as its fault says, around the output it writes to.
pub struct FaultyOutput {
    output: Box<dyn Output>,
    fault: MonitorFault,
}

impl FaultyOutput {
    pub fn new(output: Box<dyn Output>, fault: MonitorFault) -> Self {
        Self { output, fault }
    }
}

impl Output for FaultyOutput {
    fn write(&mut self, pcm: &[u8], token: &dyn PlaybackToken) -> Result<()> {
        match &self.fault {
            MonitorFault::Unplugged => return Err(Error::new(Code::OutputDisconnected)),
            MonitorFault::Stalled(release) => {
                while !release.load(Ordering::SeqCst) {
                    token.check()?;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            MonitorFault::None | MonitorFault::Missing => {}
        }
        self.output.write(pcm, token)
    }
    fn close(&mut self, drain: bool, token: &dyn PlaybackToken) -> Result<()> {
        self.output.close(drain, token)
    }
}
