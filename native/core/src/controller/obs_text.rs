//! A separate file owner clears the live caption when the desktop process dies.
//! Only translated text travels over its private pipe, never on the command line.

use std::fs::{self, File};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use super::{Core, error, ok};
use crate::config::keys;
use crate::errors::UiErrorCode;
use crate::protocol::Reply;

pub const CHILD_ARG: &str = "--obs-caption-writer";
pub fn path(state: &Path) -> PathBuf {
    state.join("obs").join("caption.txt")
}

fn replace(file: &Path, text: &str) -> io::Result<()> {
    let tmp = file.with_extension("tmp");
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&tmp)?;
    let result = out.write_all(text.as_bytes());
    drop(out);
    let result = result.and_then(|_| fs::rename(&tmp, file));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn clear(file: &Path) -> io::Result<()> {
    // OBS or a scanner may briefly hold the old file open on Windows.
    for _ in 0..10 {
        if replace(file, "").is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    replace(file, "")
}

/// Called before the desktop starts. EOF includes abrupt termination of the parent.
pub fn child(state: &Path) -> io::Result<()> {
    let file = path(state);
    let dir = file.parent().unwrap();
    fs::create_dir_all(dir)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("writer.lock"))?;
    lock.try_lock()?;
    let _ = fs::remove_file(file.with_extension("tmp"));
    clear(&file)?;
    let result = serve(&file);
    clear(&file)?;
    result
}

fn serve(file: &Path) -> io::Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("obs-pipe".into())
        .spawn(move || {
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        })?;
    let ack = || io::stdout().write_all(b"1\n");
    ack()?;
    let mut timeout = None;
    loop {
        let line = if let Some(duration) = timeout {
            match rx.recv_timeout(duration) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    clear(file)?;
                    timeout = None;
                    continue;
                }
                Err(_) => break,
            }
        } else {
            let Ok(line) = rx.recv() else { break };
            line
        };
        let (seconds, text): (u64, String) = serde_json::from_str(&line)?;
        if text.is_empty() {
            clear(file)?;
            timeout = None;
        } else {
            replace(file, &text)?;
            timeout = Some(Duration::from_secs(seconds.clamp(1, 120)));
        }
        ack()?;
    }
    Ok(())
}

struct Writer {
    process: Child,
    pending: Option<mpsc::SyncSender<(i64, String)>>,
    ready: mpsc::Receiver<()>,
}

impl Writer {
    fn open(state: &Path) -> io::Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut process = command
            .arg(CHILD_ARG)
            .arg(state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = process.stdin.take().unwrap();
        let mut output = process.stdout.take().unwrap();
        let (pending, rx) = mpsc::sync_channel::<(i64, String)>(1);
        let (tx, ready) = mpsc::sync_channel(1);
        let writer = Self {
            process,
            pending: Some(pending),
            ready,
        };
        std::thread::Builder::new()
            .name("obs-caption".into())
            .spawn(move || {
                let mut ack = [0; 2];
                while output.read_exact(&mut ack).is_ok() && &ack == b"1\n" {
                    if tx.send(()).is_err() {
                        break;
                    }
                    let Ok(update) = rx.recv() else { break };
                    if serde_json::to_writer(&mut input, &update).is_err()
                        || input.write_all(b"\n").is_err()
                    {
                        break;
                    }
                }
            })?;
        writer
            .ready
            .recv_timeout(Duration::from_secs(4))
            .map_err(|_| io::Error::other("OBS caption writer did not start"))?;
        Ok(writer)
    }

    fn write(&self, seconds: i64, text: String) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|tx| tx.try_send((seconds, text)).is_ok())
            && self.ready.recv_timeout(Duration::from_secs(1)).is_ok()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Release the pipe before waiting for the child's final clear.
        self.pending.take();
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            if matches!(self.process.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[derive(Default)]
pub(super) struct Output(Mutex<Option<Writer>>);

impl Core {
    pub(super) fn set_obs_text(&self, enabled: bool) -> Reply {
        let mut slot = self.obs_text.0.lock().unwrap();
        let config = self.config();
        let key = keys::OBS_TEXT_FILE;
        let state = &config.environment().state_dir;
        if enabled && slot.is_none() {
            if self.shutdown_requested() {
                return error(UiErrorCode::GeneralException, false.into());
            }
            match Writer::open(state) {
                Ok(writer) => *slot = Some(writer),
                Err(_) => {
                    self.step("OBS caption file unavailable");
                    let _ = config.write(key, false);
                    return error(UiErrorCode::GeneralException, false.into());
                }
            }
        }
        if !enabled {
            slot.take();
        }
        if config.read(key) != enabled && config.write(key, enabled).is_err() {
            slot.take();
            return error(UiErrorCode::GeneralException, false.into());
        }
        ok(enabled)
    }

    pub(super) fn close_obs_text(&self) {
        self.obs_text.0.lock().unwrap().take();
    }

    pub(super) fn write_obs_text(&self, text: String, current: impl FnOnce() -> bool) {
        let mut slot = self.obs_text.0.lock().unwrap();
        if let Some(writer) = slot.as_ref()
            && current()
            && !writer.write(
                self.config()
                    .read(keys::OBS_BROWSER_SOURCE_DISPLAY_DURATION),
                text,
            )
        {
            self.step("OBS caption file write failed");
            slot.take();
        }
    }
}

pub(super) fn format_caption(value: &serde_json::Value) -> String {
    let mut lines = Vec::new();
    let who = value["speakers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str())
        .map(|label| value["speaker_names"][label].as_str().unwrap_or(label))
        .collect::<Vec<_>>()
        .join("·");
    if !who.is_empty() {
        lines.push(who.as_str());
    }
    lines.extend(
        value["translation"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str()),
    );
    lines.join("\n")
}

#[test]
fn caption_text_uses_only_projected_fields() {
    let mut value =
        serde_json::json!({"speakers":["A","B"],"message":"hidden","translation":["一","二"]});
    assert_eq!(format_caption(&value), "A·B\n一\n二");
    value["speaker_names"] = serde_json::json!({"A":"Mika"});
    assert_eq!(format_caption(&value), "Mika·B\n一\n二");
}
