//! The AI's avatar over the desktop (#977): the talk AI's conversation partner, drawn from the
//! user's own VRM file in a window of its own.
//!
//! Like the caption overlay, the window stays above the other windows, lets every click through
//! and never takes the focus, so the game under it keeps its input. The main window decides what
//! it shows: it hands over where the window goes, which file to draw and the avatar's cues (the
//! conversation's state, the answer's emotion and the tone of its voice, from the core), and the
//! avatar page reads them back through commands that check its label. Events carry no data.
//!
//! The avatar page reads the VRM file through [`avatar_overlay_model`], which reads only the file
//! the main window named, and only one that looks like a VRM (a glTF binary).
use crate::code::{Code, failed};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow};

pub const LABEL: &str = "avatar_overlay";
const TITLE: &str = "ASTAROT Avatar";
const MAIN: &str = "main";
const ORIGIN: &str = "app.avatar_overlay";
/// The longest path of the model, as the core keeps it (`TALK_AI_AVATAR_MODEL`).
const MAX_MODEL_PATH: usize = 1024;
/// The largest VRM file the page is given. Avatars for VRChat are a few to some tens of MB.
const MAX_MODEL_BYTES: u64 = 256 * 1024 * 1024;
/// How many cues wait for the page; an older one is dropped (the page reads them often).
const MAX_CUES: usize = 64;
/// The most frames of tone in one cue, and the frame lengths the core may use.
const MAX_FRAMES: usize = 250;
/// The avatar's window is this wide for its height.
const ASPECT: f64 = 0.75;
/// The gap between the window and the edges of the work area, as a part of the work area's height.
const MARGIN: f64 = 0.02;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Tone {
    frame_ms: u32,
    level: Vec<f32>,
    pitch: Vec<f32>,
    brightness: Vec<f32>,
}

/// One cue of the core's (`/run/talk_ai_avatar`, `native/core/src/controller/talk_ai/avatar_cues.rs`).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Cue {
    /// "idle", "listening", "thinking" or "speaking".
    state: String,
    /// "happy", "angry", "sad", "relaxed" or "surprised"; none for a plain face.
    emotion: Option<String>,
    /// How strong the emotion is, 0 to 1.
    emotion_weight: f32,
    /// The tone of the audio just played, if any.
    tone: Option<Tone>,
}

fn unit(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

fn validate_cue(cue: &Cue) -> Result<(), Code> {
    let invalid = || Err(Code::AvatarOverlayInvalid);
    if !matches!(cue.state.as_str(), "idle" | "listening" | "thinking" | "speaking")
        || !cue.emotion.as_deref().is_none_or(|emotion| matches!(emotion, "happy" | "angry" | "sad" | "relaxed" | "surprised"))
        || !unit(cue.emotion_weight)
    {
        return invalid();
    }
    if let Some(tone) = &cue.tone {
        let frames = tone.level.len();
        if !(10..=200).contains(&tone.frame_ms)
            || frames == 0
            || frames > MAX_FRAMES
            || tone.pitch.len() != frames
            || tone.brightness.len() != frames
            || !tone.level.iter().chain(&tone.brightness).all(|value| unit(*value))
            || !tone.pitch.iter().all(|value| value.is_finite() && (0.0..=2000.0).contains(value))
        {
            return invalid();
        }
    }
    Ok(())
}

/// A path the core would keep: one line that ends in `.vrm` (`valid_avatar_model` in the core).
fn valid_model_path(path: &str) -> bool {
    path.chars().count() <= MAX_MODEL_PATH
        && !path.chars().any(char::is_control)
        && path.len() > 4
        && path.trim() == path
        && path.get(path.len() - 4..).is_some_and(|end| end.eq_ignore_ascii_case(".vrm"))
}

#[derive(Default)]
struct Inner {
    /// The VRM file to draw, and a number that changes each time it does, so the page reloads it.
    model: String,
    model_revision: u64,
    /// The cues, numbered from 1, the newest last.
    cues: VecDeque<(u64, Cue)>,
    last_cue: u64,
}

#[derive(Default)]
pub struct AvatarOverlayState(Mutex<Inner>);

/// What the page reads: the model's revision, and the cues after the one it read last. `reset` says
/// some cues were dropped, or the numbering started again, so only the last state counts.
#[derive(Debug, PartialEq, Serialize)]
pub struct Snapshot {
    model_revision: u64,
    has_model: bool,
    last_cue: u64,
    reset: bool,
    cues: Vec<Cue>,
}

impl Inner {
    fn push(&mut self, cue: Cue) {
        self.last_cue += 1;
        self.cues.push_back((self.last_cue, cue));
        while self.cues.len() > MAX_CUES {
            self.cues.pop_front();
        }
    }

    fn since(&self, after: u64) -> Snapshot {
        let first = self.cues.front().map_or(self.last_cue + 1, |(number, _)| *number);
        // Cues the page has not read were dropped, or it read numbers that are no longer used.
        let reset = after > self.last_cue || (after + 1 < first && self.last_cue > 0);
        let from = if reset { first } else { after + 1 };
        Snapshot {
            model_revision: self.model_revision,
            has_model: !self.model.is_empty(),
            last_cue: self.last_cue,
            reset,
            cues: self.cues.iter().filter(|(number, _)| *number >= from).map(|(_, cue)| cue.clone()).collect(),
        }
    }

    /// The window closed: its cues go, so a window opened for the next conversation does not show
    /// the last one's. The numbers go on, so a page that read some is reset.
    fn forget_cues(&mut self) {
        self.cues.clear();
    }

    fn set_model(&mut self, model: &str) -> bool {
        if self.model == model {
            return false;
        }
        model.clone_into(&mut self.model);
        self.model_revision += 1;
        true
    }
}

fn sender(label: &str, expected: &str) -> Result<(), Code> {
    if label == expected { Ok(()) } else { Err(Code::AvatarOverlayForbidden) }
}

fn valid_corner(corner: &str) -> Result<(), Code> {
    if matches!(corner, "bottom_right" | "bottom_left") { Ok(()) } else { Err(Code::AvatarOverlayInvalid) }
}

fn valid_size(size: u8) -> Result<(), Code> {
    if (20..=80).contains(&size) { Ok(()) } else { Err(Code::AvatarOverlayInvalid) }
}

/// Where the window goes in a work area of `(x, y, width, height)` physical pixels: in `corner`,
/// `size` percent of the work area's height tall, never wider than the work area.
fn placed(work: (i32, i32, u32, u32), corner: &str, size: u8) -> (i32, i32, u32, u32) {
    let (x, y, width, height) = work;
    let margin = (f64::from(height) * MARGIN).round();
    let tall = (f64::from(height) * f64::from(size) / 100.0).round().max(1.0);
    let wide = (tall * ASPECT).round().min(f64::from(width) - 2.0 * margin).max(1.0);
    let top = f64::from(y) + f64::from(height) - tall - margin;
    let left = if corner == "bottom_left" { f64::from(x) + margin } else { f64::from(x) + f64::from(width) - wide - margin };
    (left.round() as i32, top.round() as i32, wide as u32, tall as u32)
}

/// A close hid the window but could not destroy it: its page still holds the closed conversation's
/// avatar, so the next open destroys it first instead of showing it again.
static STALE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// One open or close at a time, as for the caption overlay.
static LOCK: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// Shows the avatar's window in `corner` of the monitor the main window is on, drawing `model`, or
/// removes it.
#[tauri::command]
pub async fn avatar_overlay_set(
    window: WebviewWindow,
    app: tauri::AppHandle,
    state: State<'_, AvatarOverlayState>,
    open: bool,
    model: String,
    corner: String,
    size: u8,
) -> Result<(), Code> {
    sender(window.label(), MAIN)?;
    valid_corner(&corner)?;
    valid_size(size)?;
    if !model.is_empty() && !valid_model_path(&model) {
        return Err(Code::AvatarOverlayInvalid);
    }
    let _guard = LOCK.lock().await;
    let existing = app.get_webview_window(LABEL);
    if !open {
        state.0.lock().map_err(|_| Code::AvatarOverlayUnavailable)?.forget_cues();
        if let Some(overlay) = existing {
            // Hidden first, so the avatar leaves the screen even if the window cannot be destroyed.
            let hidden = overlay.hide();
            if let Err(error) = overlay.destroy() {
                STALE.store(true, std::sync::atomic::Ordering::SeqCst);
                return hidden.and(Err(error)).map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "destroy"));
            }
        }
        STALE.store(false, std::sync::atomic::Ordering::SeqCst);
        return Ok(());
    }
    if !crate::caption_overlay::platform_supported() {
        return Err(Code::AvatarOverlayUnsupported);
    }
    let existing = match existing {
        Some(overlay) if STALE.load(std::sync::atomic::Ordering::SeqCst) => {
            overlay.destroy().map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "destroy_stale"))?;
            STALE.store(false, std::sync::atomic::Ordering::SeqCst);
            for _ in 0..40 {
                if app.get_webview_window(LABEL).is_none() {
                    break;
                }
                tauri::async_runtime::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(50)))
                    .await
                    .map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "wait_destroyed"))?;
            }
            app.get_webview_window(LABEL)
        }
        other => other,
    };
    let changed = state.0.lock().map_err(|_| Code::AvatarOverlayUnavailable)?.set_model(&model);
    let monitor = window
        .current_monitor()
        .map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "current_monitor"))?
        .or(window.primary_monitor().map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "primary_monitor"))?)
        .ok_or(Code::AvatarOverlayNoMonitor)?;
    let work = monitor.work_area();
    let (x, y, width, height) = placed((work.position.x, work.position.y, work.size.width, work.size.height), &corner, size);
    let overlay = match existing {
        Some(overlay) => overlay,
        None => crate::webview_environment::window(&app, LABEL, WebviewUrl::App("avatar-overlay.html".into()))
            .title(TITLE)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .focusable(false)
            .visible(false)
            .build()
            .map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "create_window"))?,
    };
    #[cfg(target_os = "linux")]
    crate::caption_overlay::prepare(&overlay).await?;
    // The avatar is only looked at: clicks always go through to what is under it.
    overlay.set_ignore_cursor_events(true).map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "set_ignore_cursor_events"))?;
    overlay.set_position(PhysicalPosition::new(x, y)).map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "set_position"))?;
    overlay.set_size(PhysicalSize::new(width, height)).map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "set_size"))?;
    overlay.set_always_on_top(true).map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "set_always_on_top"))?;
    if changed {
        let _ = app.emit_to(LABEL, "avatar-overlay-changed", ());
    }
    #[cfg(target_os = "linux")]
    {
        crate::caption_overlay::show_without_focus(&overlay).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        crate::caption_overlay::show_without_focus(&overlay)
    }
}

/// The main window hands over a cue of the core's.
#[tauri::command]
pub fn avatar_overlay_cue(window: WebviewWindow, state: State<AvatarOverlayState>, cue: Cue) -> Result<(), Code> {
    sender(window.label(), MAIN)?;
    validate_cue(&cue)?;
    state.0.lock().map_err(|_| Code::AvatarOverlayUnavailable)?.push(cue);
    // No window yet is not an error: it reads the last state when it opens.
    let _ = window.app_handle().emit_to(LABEL, "avatar-overlay-changed", ());
    Ok(())
}

/// The avatar page reads the cues after the one it read last, and whether its model changed.
#[tauri::command]
pub fn avatar_overlay_snapshot(window: WebviewWindow, state: State<AvatarOverlayState>, after: u64) -> Result<Snapshot, Code> {
    sender(window.label(), LABEL)?;
    Ok(state.0.lock().map_err(|_| Code::AvatarOverlayUnavailable)?.since(after))
}

/// What the avatar page may report to the main window, which says it as a notice: the model could
/// not be read or drawn.
const PROBLEMS: [&str; 8] = [
    "avatar_overlay_model_missing",
    "avatar_overlay_model_too_large",
    "avatar_overlay_model_unreadable",
    "avatar_overlay_model_invalid",
    "avatar_model_not_vrm",
    "avatar_model_external_image",
    "avatar_model_images_too_large",
    "avatar_model_unreadable",
];

fn valid_problem(code: &str) -> Result<(), Code> {
    if PROBLEMS.contains(&code) { Ok(()) } else { Err(Code::AvatarOverlayInvalid) }
}

/// The avatar page could not show the model: the main window says why.
#[tauri::command]
pub fn avatar_overlay_report(window: WebviewWindow, code: String) -> Result<(), Code> {
    sender(window.label(), LABEL)?;
    valid_problem(&code)?;
    window.app_handle().emit_to(MAIN, "avatar-overlay-problem", code).map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "emit_problem"))
}

/// Whether `bytes` start as a glTF binary does, which every VRM file is.
fn is_glb(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"glTF"
}

/// Reads the model the main window named, for the avatar page only.
fn read_model(path: &str) -> Result<Vec<u8>, Code> {
    if path.is_empty() {
        return Err(Code::AvatarOverlayModelMissing);
    }
    // A file that is gone or held open is the user's to fix, and its code says so: it is not written
    // to the app's log, which the page could otherwise fill by asking again.
    let metadata = std::fs::metadata(path).map_err(|_| Code::AvatarOverlayModelMissing)?;
    if !metadata.is_file() {
        return Err(Code::AvatarOverlayModelMissing);
    }
    if metadata.len() > MAX_MODEL_BYTES {
        return Err(Code::AvatarOverlayModelTooLarge);
    }
    // Read no more than the limit, also when the file grew after its size was looked at.
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_MODEL_BYTES + 1), &mut bytes))
        .map_err(|_| Code::AvatarOverlayModelUnreadable)?;
    if bytes.len() as u64 > MAX_MODEL_BYTES {
        return Err(Code::AvatarOverlayModelTooLarge);
    }
    if !is_glb(&bytes) {
        return Err(Code::AvatarOverlayModelInvalid);
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn avatar_overlay_model(window: WebviewWindow, state: State<'_, AvatarOverlayState>) -> Result<tauri::ipc::Response, Code> {
    sender(window.label(), LABEL)?;
    let path = state.0.lock().map_err(|_| Code::AvatarOverlayUnavailable)?.model.clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || read_model(&path))
        .await
        .map_err(failed(Code::AvatarOverlayUnavailable, ORIGIN, "read_model"))??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(state: &str) -> Cue {
        Cue { state: state.into(), emotion: Some("happy".into()), emotion_weight: 0.8, tone: Some(tone(3)) }
    }

    fn tone(frames: usize) -> Tone {
        Tone { frame_ms: 40, level: vec![0.5; frames], pitch: vec![180.0; frames], brightness: vec![0.2; frames] }
    }

    #[test]
    fn only_the_main_window_writes_and_only_the_avatar_reads() {
        assert!(sender(MAIN, MAIN).is_ok() && sender(LABEL, LABEL).is_ok());
        for label in [LABEL, "caption_overlay", "quick_chat", "settings", ""] {
            assert_eq!(sender(label, MAIN), Err(Code::AvatarOverlayForbidden));
        }
        for label in [MAIN, "caption_overlay", "settings"] {
            assert_eq!(sender(label, LABEL), Err(Code::AvatarOverlayForbidden));
        }
    }

    #[test]
    fn a_cue_of_the_core_is_taken_and_one_out_of_bounds_is_refused() {
        for state in ["idle", "listening", "thinking", "speaking"] {
            assert!(validate_cue(&cue(state)).is_ok(), "{state}");
        }
        assert!(validate_cue(&Cue { emotion: None, tone: None, emotion_weight: 0.0, ..cue("idle") }).is_ok());
        // The core's notice reads as a cue.
        let read: Cue = serde_json::from_value(serde_json::json!({ "session_id": 3, "state": "speaking", "emotion": null, "emotion_weight": 0.0,
            "tone": { "frame_ms": 40, "level": [0.1], "pitch": [0.0], "brightness": [0.3] } })).unwrap();
        assert!(validate_cue(&read).is_ok());
        let cases: Vec<Box<dyn Fn(&mut Cue)>> = vec![
            Box::new(|c| c.state = "dancing".into()),
            Box::new(|c| c.emotion = Some("joy".into())),
            Box::new(|c| c.emotion_weight = 1.5),
            Box::new(|c| c.emotion_weight = f32::NAN),
            Box::new(|c| c.tone = Some(tone(0))),
            Box::new(|c| c.tone = Some(tone(MAX_FRAMES + 1))),
            Box::new(|c| c.tone.as_mut().unwrap().frame_ms = 5),
            Box::new(|c| c.tone.as_mut().unwrap().pitch.pop().map(drop).unwrap_or(())),
            Box::new(|c| c.tone.as_mut().unwrap().level[0] = -0.1),
            Box::new(|c| c.tone.as_mut().unwrap().brightness[1] = f32::INFINITY),
            Box::new(|c| c.tone.as_mut().unwrap().pitch[2] = 5000.0),
        ];
        for change in cases {
            let mut value = cue("speaking");
            change(&mut value);
            assert_eq!(validate_cue(&value), Err(Code::AvatarOverlayInvalid), "{value:?}");
        }
    }

    #[test]
    fn the_page_reads_the_cues_it_has_not_read_and_a_gap_resets_it() {
        let mut inner = Inner::default();
        assert_eq!(inner.since(0), Snapshot { model_revision: 0, has_model: false, last_cue: 0, reset: false, cues: vec![] });
        inner.push(cue("listening"));
        inner.push(cue("thinking"));
        let read = inner.since(0);
        assert_eq!((read.last_cue, read.reset, read.cues.len()), (2, false, 2));
        let read = inner.since(1);
        assert_eq!((read.reset, read.cues), (false, vec![cue("thinking")]));
        assert!(inner.since(2).cues.is_empty());
        // More than the queue holds came since the page read: it starts again from what is kept.
        for _ in 0..MAX_CUES + 5 {
            inner.push(cue("speaking"));
        }
        let read = inner.since(2);
        assert_eq!((read.reset, read.cues.len(), read.last_cue), (true, MAX_CUES, 2 + MAX_CUES as u64 + 5));
        // A closed window's cues are forgotten; the numbers go on, and a page that read some is reset.
        inner.forget_cues();
        let read = inner.since(4);
        assert!(read.cues.is_empty() && read.reset);
        inner.push(cue("idle"));
        assert_eq!(inner.since(0).cues, vec![cue("idle")]);
        // A page that read numbers from before (the app started again) is reset too.
        let fresh = Inner::default();
        assert!(fresh.since(9).reset);
    }

    #[test]
    fn a_new_model_has_a_new_revision_and_the_same_one_does_not() {
        let mut inner = Inner::default();
        assert!(inner.set_model("C:\\Avatars\\Mio.vrm"));
        assert!(!inner.set_model("C:\\Avatars\\Mio.vrm"));
        assert!(inner.set_model(""));
        let read = inner.since(0);
        assert_eq!((read.model_revision, read.has_model), (2, false));
    }

    #[test]
    fn the_page_reports_only_the_problems_of_a_model() {
        for code in PROBLEMS {
            assert!(valid_problem(code).is_ok(), "{code}");
        }
        for code in ["", "anything", "avatar_overlay_forbidden", "<b>"] {
            assert_eq!(valid_problem(code), Err(Code::AvatarOverlayInvalid), "{code}");
        }
    }

    #[test]
    fn a_model_path_is_one_line_that_ends_in_vrm() {
        for path in ["C:\\Users\\a\\アバター.vrm", "/home/a/model.VRM", "x.vrm"] {
            assert!(valid_model_path(path), "{path}");
        }
        let long = format!("{}.vrm", "a".repeat(MAX_MODEL_PATH));
        for path in ["", ".vrm", "model.glb", "model.vrm ", "a\nb.vrm", long.as_str()] {
            assert!(!valid_model_path(path), "{path}");
        }
    }

    #[test]
    fn only_a_glb_file_of_a_bounded_size_is_read() {
        let dir = std::env::temp_dir().join(format!("astarot-avatar-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.vrm");
        let mut glb = b"glTF".to_vec();
        glb.extend_from_slice(&[2, 0, 0, 0, 20, 0, 0, 0, 0, 0, 0, 0]);
        std::fs::write(&good, &glb).unwrap();
        let text = dir.join("text.vrm");
        std::fs::write(&text, b"not a model at all").unwrap();
        assert_eq!(read_model(good.to_str().unwrap()), Ok(glb));
        assert_eq!(read_model(text.to_str().unwrap()), Err(Code::AvatarOverlayModelInvalid));
        assert_eq!(read_model(dir.join("gone.vrm").to_str().unwrap()), Err(Code::AvatarOverlayModelMissing));
        assert_eq!(read_model(dir.to_str().unwrap()), Err(Code::AvatarOverlayModelMissing));
        assert_eq!(read_model(""), Err(Code::AvatarOverlayModelMissing));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_window_stands_in_its_corner_inside_the_work_area() {
        // A 1920x1080 monitor with a 48px taskbar at the bottom.
        let work = (0, 0, 1920, 1032);
        let (x, y, width, height) = placed(work, "bottom_right", 40);
        assert_eq!((width, height), (310, 413));
        assert_eq!(x + width as i32, 1920 - 21);
        assert_eq!(y + height as i32, 1032 - 21);
        let (left, ..) = placed(work, "bottom_left", 40);
        assert_eq!(left, 21);
        // A monitor left of the primary one has a negative origin; the window stays on it.
        let (x, y, width, height) = placed((-1920, 0, 1920, 1080), "bottom_right", 80);
        assert!(x >= -1920 && x + width as i32 <= 0 && y >= 0 && y + height as i32 <= 1080);
        // A narrow work area keeps the window inside it.
        let (x, _, width, _) = placed((0, 0, 300, 2000), "bottom_left", 80);
        assert!(x >= 0 && x + width as i32 <= 300);
        assert!(valid_size(20).is_ok() && valid_size(80).is_ok() && valid_size(19).is_err() && valid_size(81).is_err());
        assert!(valid_corner("bottom_left").is_ok() && valid_corner("top").is_err());
    }
}
