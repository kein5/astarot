//! Tray companion (Issue #355): the app lives in the system tray, in every run.
//!
//! The tray icon, its menu and a small control panel for the everyday switches are always there.
//! The app starts in the tray without showing the main window, and closing the main window hides
//! it; where no tray icon can be seen, the main window shows and closing it quits, as nothing
//! else could bring it back. The main window is still created: it keeps starting and talking to
//! the backend and keeps driving the desktop caption overlay, as it always does.
//!
//! Only the hexagram, a handle hidden at a screen edge that brings the main switches out, has a
//! switch: the setting `TRAY_COMPANION_HEXAGRAM`, off by default, on the settings' appearance
//! page. Off, no hexagram window is made, the pointer is not watched, and the hexagram's commands
//! refuse; the panel still opens from the tray icon. The hexagram follows the setting as the core
//! holds it (`ui_state`, #1352): at launch, before the core runs, as config.json saved it, so that
//! the hexagram is there from the start. (All of this was the experimental feature
//! `tray_companion`, #361, before it graduated by the decision of 2026-11-29.)
//!
//! Where the hexagram is (off, starting, in or out) changes in one place, the companion's
//! [`machine`], each change numbered; a window call is carried out only for the latest change. One
//! thread turns the hexagram on and off as the setting asks and watches the pointer while it is on
//! (#1352).
//!
//! What the panel, the hexagram and the tray show comes from two places (#1352): the settings
//! (the UI language and theme, the hexagram's edge and monitor, whether it has told of the wheel,
//! the saved phrases) and whether the core is ready are the core's, read where every window reads
//! them (`ui_state`); the switches and the words of the menu are the main window's, which works
//! them out and reports them (`companion_publish`).
//!
//! As with the quick chat window, events carry no data: the panel reads the state back
//! through a command that checks its label, and the main window takes the queued actions the
//! same way. Nothing here carries recognized or typed text.
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Runtime, State, WebviewUrl,
    WebviewWindow, Window, WindowEvent,
};

use crate::code::{Code, failed};
#[cfg(target_os = "linux")]
use astarot_error_codes::DiagnosticCause;

/// Where the tray companion fails, in the app's log.
const ORIGIN: &str = "app.companion";

pub const PANEL: &str = "companion_panel";
pub const HANDLE: &str = "companion_handle";
const PANEL_TITLE: &str = "ASTAROT Control Panel";
const HANDLE_TITLE: &str = "ASTAROT Hexagram";
/// The panel, in logical px: the main screen's six switches one under another (#1235), under the top
/// bar's Stop speech and Mute (#1521). At 340 each name stays on one line beside its longest state
/// words, in English and Japanese; the panel's content then measured 403 px high in Chromium before
/// Stop speech and Mute, whose row adds [`VOICE_ROW`]. The list scrolls should a font need more.
const PANEL_SIZE: (f64, f64) = (340.0, 420.0 + VOICE_ROW + LEAVE_ROW);
/// What Stop speech and Mute add at the top of the panel (#1521), in logical px: the row of two
/// compact buttons (32 px) and the gap under it (12 px).
const VOICE_ROW: f64 = 44.0;
/// What the second row of the panel's foot adds (#1538), in logical px: "Close panel" and "Quit
/// ASTAROT" under the buttons that open the main window and the settings, a compact button (32 px)
/// and the gap above it (6 px).
const LEAVE_ROW: f64 = 38.0;
/// What the saved phrases under the switches add to the panel's height (#445), in logical px: their
/// heading, and each phrase's row. Taller than the work area, the panel stops there and scrolls.
const PHRASES_HEADING: f64 = 34.0;
const PHRASE_ROW: f64 = 40.0;
/// The hexagram's plate (its outer circle) as the handle page draws it, radius in logical px
/// (views/companion_handle: OPEN_RADIUS × 1.22).
const STAR_PLATE: f64 = 71.0;
/// The window while the hexagram is out, in logical px: beside a left or right edge, and along
/// a top or bottom edge. Half the hexagram shows; the rest is room for a docked label. Along a top
/// or bottom edge the common settings open 81 px from the centre; their card measured 207 px high
/// in English and 186 px in Japanese in Chromium (on Linux, with the Noto fonts), and was cut off
/// at 250 and, in English, at 290. At 320 it fits with room to spare for a larger font, and scrolls
/// should a font need more still (#1500; tests/integration/hexagramLayout.spec.ts).
const OUT_BESIDE: (f64, f64) = (360.0, 240.0);
const OUT_ALONG: (f64, f64) = (580.0, 320.0);
/// How near the edge the pointer must come to bring the hexagram out, how far beyond its
/// window it may stray, and for how long, before it hides again (logical px).
const HOT_DEPTH: f64 = 14.0;
const STAY_MARGIN: f64 = 18.0;
const HIDE_AFTER: Duration = Duration::from_millis(450);
/// How often the pointer is looked at while the hexagram is on.
const WATCH_EVERY: Duration = Duration::from_millis(80);
/// How long the pointer stays near the edge before the hexagram comes out (a few looks).
const COME_OUT_AFTER: Duration = Duration::from_millis(160);
/// How far the pointer may move toward or away from the edge and still count as staying
/// (logical px). Resting at the end of the desktop it does not move across the edge at all.
const STAY_STILL: f64 = 4.0;
/// The panel's distance from the hexagram's plate.
const PANEL_GAP: f64 = 10.0;/// A click on the tray icon first takes the focus from the open panel, which hides
/// it; the click that follows must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(400);
const MAX_ACTIONS: usize = 8;
const MAX_LABEL: usize = 80;
/// How often the list of monitors is read again, in rounds of the pointer watch (two seconds).
const DISPLAYS_EVERY: u32 = 25;
const LANGUAGES: [&str; 5] = ["en", "ja", "ko", "zh-Hans", "zh-Hant"];
/// What the panel, the hexagram and the tray may ask the main window to do: a switch to toggle,
/// (from the hexagram's common settings) the edge it hides at, (from the hexagram, the first
/// time it comes out) to keep that it has told the wheel turns it (#536), (from the hexagram) to
/// keep how far it was turned (#1502), (from the panel) to send a saved phrase (#445), or (from the
/// panel and the tray menu) the top bar's Stop speech, Mute and Unmute (#1521).
const ACTIONS: [&str; 20] = [
    "toggle_mic", "toggle_translation", "toggle_listening", "toggle_ocr", "toggle_tts", "toggle_rvc",
    "edge_right", "edge_left", "edge_top", "edge_bottom", "wheel_hint_seen",
    "turn_0", "turn_1", "turn_2", "turn_3", "turn_4", "turn_5",
    "stop_speech", "mute", "unmute",
];
// Talk AI's actions on an open conversation ([`talk_ai::ACTIONS`], #1501) are taken too.
/// How long the hexagram comes out on its own when it is turned on, or its edge, its monitor or
/// its place along the edge changes, or the settings ask to see where it is (#1502, decision 6).
const PEEK_FOR: Duration = Duration::from_secs(2);
/// The saved phrases' slots (#445; SAVED_PHRASE_IDS in native/core/src/config/schema.rs). The
/// main window sends the slot's phrase as typed text.
const PHRASES: [&str; 8] = [
    "saved_phrase_1", "saved_phrase_2", "saved_phrase_3", "saved_phrase_4",
    "saved_phrase_5", "saved_phrase_6", "saved_phrase_7", "saved_phrase_8",
];

mod machine;
use machine::{Generation, Hexagram, Machine, Move, Peeked, Watch};
mod talk_ai;

/// How long a hexagram turned off may take to lose its window before it is turned on again: the
/// new window takes the same label.
const GONE_WITHIN: Duration = Duration::from_secs(2);

/// The hexagram is on: its window is made, and it is in or out. The tray icon and the panel do
/// not depend on it.
pub(crate) fn hexagram_on<R: Runtime, M: Manager<R>>(manager: &M) -> bool {
    manager.try_state::<Companion>().is_some_and(|companion| companion.lock().is_ok_and(|state| state.hexagram.is_on()))
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Switch {
    on: bool,
    /// The backend has not confirmed the last change yet.
    #[serde(default)]
    pending: bool,
    /// Its main switch is greyed out with a reason, so turning it on is refused; the panel and the
    /// hexagram draw it so (#562). A main window that does not report it means not greyed out.
    #[serde(default)]
    blocked: bool,
    /// Mic input is on while Mute is on: the panel and the hexagram say that it still recognizes,
    /// as the main page does (#1529). Only the microphone's switch has it; a main window that does
    /// not report it means not.
    #[serde(default)]
    muted: bool,
}

/// The tray menu's words, in the UI language; the main window has the translations.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MenuLabels {
    start: String,
    stop: String,
    panel: String,
    main: String,
    /// Opens the settings window (#1236). A main window of an earlier build sends none.
    #[serde(default = "default_settings_label")]
    settings: String,
    quit: String,
    /// The monitor submenu: its title, the primary monitor, the word before a monitor's number,
    /// and a chosen monitor that is not connected now.
    #[serde(default = "default_monitor_label")]
    monitor: String,
    #[serde(default = "default_primary_label")]
    primary: String,
    #[serde(default = "default_display_label")]
    display: String,
    #[serde(default = "default_missing_label")]
    missing: String,
    /// Ends an open Talk AI conversation; the item is there only while one is open (#1501).
    #[serde(default = "default_talk_ai_stop_label")]
    talk_ai_stop: String,
    /// The top bar's Stop speech and Mute, at the top of the menu (#1521), under the top bar's names.
    #[serde(default = "default_stop_speech_label")]
    stop_speech: String,
    #[serde(default = "default_mute_label")]
    mute: String,
}

fn default_monitor_label() -> String {
    "Monitor".into()
}
fn default_primary_label() -> String {
    "Primary monitor".into()
}
fn default_display_label() -> String {
    "Display".into()
}
fn default_missing_label() -> String {
    "Monitor not connected".into()
}
fn default_talk_ai_stop_label() -> String {
    "End Talk AI".into()
}
fn default_stop_speech_label() -> String {
    "Stop speech".into()
}
// Mute's one name, as the top bar's accessible name and the voice route row have it (decided on
// 2026-12-01 in PR #1600).
fn default_mute_label() -> String {
    "Mute ASTAROT's audio output".into()
}

/// How a press of Stop speech is answered, as the top bar's stop says it (stopVoice.ts).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StopPhase {
    #[default]
    Idle,
    Stopping,
    Stopped,
}

/// The top bar's Stop speech and Mute as the main window has them (#1521): whether there is speech
/// to stop and how a press is answered, and the route's mute as the core reports it. The panel and
/// the tray menu offer both at their top.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Voice {
    stop_offered: bool,
    stop_phase: StopPhase,
    /// The core reported the route's mute: only then is Mute a toggle.
    mute_known: bool,
    muted: bool,
    /// Muted, and unmuting waits for the route to be ready.
    resume_blocked: bool,
}

impl Voice {
    /// Stop speech can be pressed: there is speech to stop, and no press waits for its answer.
    fn can_stop(&self) -> bool {
        self.stop_offered && self.stop_phase == StopPhase::Idle
    }
    /// Mute can be pressed: muting never waits, unmuting waits for the route.
    fn can_toggle_mute(&self) -> bool {
        !(self.muted && self.resume_blocked)
    }
    /// What a press of Mute asks: to unmute while muted, else to mute.
    fn mute_action(&self) -> &'static str {
        if self.muted { "unmute" } else { "mute" }
    }
}

/// A saved phrase the panel offers (#445): its slot and its words on one line, as the user wrote
/// them in the settings, or the name of its audio's file when it has no words, and whether its
/// audio plays in place of reading it aloud (#1746).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PhraseButton {
    id: String,
    label: String,
    audio: bool,
}

/// What the main window reports (#1352): the six main switches as its main page shows them, and
/// the words of the menu in the UI language. Only it works them out; everything else the panel,
/// the hexagram and the tray show is the core's ([`status_of`]).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Report {
    mic: Switch,
    translation: Switch,
    listening: Switch,
    ocr: Switch,
    tts: Switch,
    rvc: Switch,
    menu: MenuLabels,
    /// Talk AI's open conversation (#1501). A main window of an earlier build says none.
    #[serde(default)]
    talk_ai: talk_ai::TalkAi,
    /// Stop speech and Mute (#1521). A main window of an earlier build says none.
    #[serde(default)]
    voice: Voice,
}

/// What the panel and the hexagram read ([`status_now`]): the main window's [`Report`], with the
/// core's settings and readiness. No captions.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    /// The backend is running and the switches can be used.
    ready: bool,
    mic: Switch,
    translation: Switch,
    /// The other four main switches, which the handle's hexagram also shows.
    listening: Switch,
    ocr: Switch,
    tts: Switch,
    rvc: Switch,
    language: String,
    menu: MenuLabels,
    /// The screen edge the hexagram hides at (TRAY_COMPANION_EDGE).
    edge: String,
    /// The monitor it shows on, by the system's name for it; empty for the primary monitor
    /// (TRAY_COMPANION_MONITOR).
    monitor: String,
    /// Whether the hexagram has told that the wheel turns it (TRAY_COMPANION_WHEEL_HINT_SHOWN, #536).
    hinted: Option<bool>,
    /// How far the hexagram was turned, in points of 60° (TRAY_COMPANION_ROTATION, #1502).
    turns: u8,
    /// The app's theme (#965, #1105), for the control panel; none means the default theme.
    theme: Option<crate::quick_chat::ThemeSetting>,
    /// The saved phrases with words in them, in their order (#445).
    phrases: Vec<PhraseButton>,
    /// Talk AI's open conversation (#1501): fixed flags and the service's name.
    talk_ai: talk_ai::TalkAi,
    /// Stop speech and Mute (#1521).
    voice: Voice,
}

impl Default for MenuLabels {
    fn default() -> Self {
        Self {
            start: "Start recognition".into(),
            stop: "Stop recognition".into(),
            panel: "Open control panel".into(),
            main: "Open ASTAROT".into(),
            settings: default_settings_label(),
            quit: "Quit".into(),
            monitor: default_monitor_label(),
            primary: default_primary_label(),
            display: default_display_label(),
            missing: default_missing_label(),
            talk_ai_stop: default_talk_ai_stop_label(),
            stop_speech: default_stop_speech_label(),
            mute: default_mute_label(),
        }
    }
}

fn default_settings_label() -> String {
    "Open settings".into()
}

fn valid_label(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= MAX_LABEL && !value.chars().any(char::is_control)
}

/// A report whose menu has a word that is empty, too long or more than one line is refused.
fn validate(report: &Report) -> Result<(), Code> {
    let menu = &report.menu;
    let labels = [
        &menu.start, &menu.stop, &menu.panel, &menu.main, &menu.settings, &menu.quit, &menu.monitor, &menu.primary, &menu.display,
        &menu.missing, &menu.talk_ai_stop, &menu.stop_speech, &menu.mute,
    ];
    if labels.iter().all(|label| valid_label(label)) && talk_ai::valid(&report.talk_ai) { Ok(()) } else { Err(Code::CompanionInvalid) }
}

/// What the app uses of the PC now, as the hexagram shows it (#1924): its one figure with its
/// short name (the GPU memory the app uses, else its main memory) and the level its rings are
/// drawn in. The main window works them out in the UI language
/// (src-ui/logics/resources/resourceUsage.ts) and sends them while the hexagram is on.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Resources {
    /// The figure with its short name, as "VRAM 3.2 GB"; empty while there is none to show.
    value: String,
    /// `within`, `over_line` or `nearly_full`; none while there is no reading.
    level: Option<String>,
}

const RESOURCE_LEVELS: [&str; 3] = ["within", "over_line", "nearly_full"];
/// The longest figure: a short name, a few digits and a unit.
const MAX_FIGURE: usize = 16;

fn valid_resources(resources: &Resources) -> bool {
    let figure = resources.value.chars().count() <= MAX_FIGURE && !resources.value.chars().any(char::is_control);
    let level = resources.level.as_deref().is_none_or(|level| RESOURCE_LEVELS.contains(&level));
    figure && level
}

/// Keeps what the main window sent (none: it has stopped reading) and says whether it changed.
fn keep_resources(label: &str, state: &Companion, resources: Option<Resources>) -> Result<bool, Code> {
    from_main(label)?;
    if resources.as_ref().is_some_and(|resources| !valid_resources(resources)) {
        return Err(Code::CompanionInvalid);
    }
    let mut inner = state.lock()?;
    if inner.resources == resources {
        return Ok(false);
    }
    inner.resources = resources;
    Ok(true)
}

/// The companion's one state: what the main window reported, what waits for it, the panel, the
/// tray and where the hexagram is. Changed only under its lock, which is never held across a
/// window call that waits for the main thread.
#[derive(Default)]
struct Inner {
    /// What the main window reported last.
    report: Report,
    /// What the app uses of the PC now, as the main window last sent it for the hexagram (#1924).
    resources: Option<Resources>,
    actions: VecDeque<String>,
    panel_hidden_at: Option<Instant>,
    tray: Option<tray::Items>,
    hexagram: Machine,
    /// The monitors connected now, in the order they are numbered (left to right, then top to
    /// bottom), as the watch last read them.
    displays: Vec<Display>,
    /// The hexagram's thread, which takes what the setting asks ([`want`]).
    wants: Option<mpsc::Sender<Want>>,
    /// Whether the hexagram was on, and where it was set to come out, when the settings last
    /// changed: a change of these brings it out for a moment (#1502).
    seen: Option<(bool, Spot)>,
}

/// What the hexagram's thread is asked.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    /// The setting turned it on or off.
    On(bool),
    /// Come out for a moment where it is set to, without the pointer (#1502).
    Peek,
}

/// A connected monitor: the system's name for it, its work area and size (physical px).
#[derive(Clone, Debug, PartialEq)]
struct Display {
    name: String,
    work: Rect,
    size: (u32, u32),
    scale: f64,
    primary: bool,
}

/// The hexagram is out: the window's rectangle and the hexagram's centre on the screen, in
/// physical px, and the centre inside the window in CSS px.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Out {
    edge: Edge,
    /// Where along the edge it is (#1502).
    along: Along,
    /// The work area it came out on: when the chosen monitor changes, it goes back in.
    work: Rect,
    rect: Rect,
    centre: (i32, i32),
    local: (f64, f64),
    /// The window's size in CSS px: the page keeps the labels inside it (#1500).
    size: (f64, f64),
    /// It came out on its own for a moment (#1502): until then it stays out with the pointer away.
    held_until: Option<Instant>,
}

#[derive(Default)]
pub struct Companion(Mutex<Inner>);

impl Companion {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>, Code> {
        self.0.lock().map_err(|_| Code::CompanionUnavailable)
    }
}

/// What the panel, the hexagram and the tray show now: `report`, the main window's switches and
/// words, with the settings and the readiness of the core's snapshot (`ui_state`, #1352).
fn status_of(report: &Report, slices: &astarot_core::ui_snapshot::Slices) -> Status {
    let language = slices.appearance.language.as_str();
    let Report { mic, translation, listening, ocr, tts, rvc, menu, talk_ai, voice } = report.clone();
    Status {
        ready: slices.status.ready,
        mic,
        translation,
        listening,
        ocr,
        tts,
        rvc,
        language: if LANGUAGES.contains(&language) { language.into() } else { "en".into() },
        menu,
        edge: slices.companion.edge.clone(),
        monitor: slices.companion.monitor.clone(),
        hinted: Some(slices.companion.wheel_hint_shown),
        turns: slices.companion.rotation,
        theme: slices.appearance.theme.clone(),
        phrases: slices
            .companion
            .saved_phrases
            .iter()
            .map(|phrase| PhraseButton { id: phrase.id.clone(), label: phrase.label.clone(), audio: phrase.audio })
            .collect(),
        talk_ai,
        voice,
    }
}

fn status_now<R: Runtime, M: Manager<R>>(manager: &M, reported: &Report) -> Status {
    crate::ui_state::with_slices(manager, |slices| status_of(reported, slices))
}

/// The edge the hexagram hides at, where along it (#1502) and the monitor it shows on (by its
/// name; empty for the primary one), as the settings hold them.
fn place_now<R: Runtime, M: Manager<R>>(manager: &M) -> (Edge, Along, String) {
    crate::ui_state::with_slices(manager, |slices| {
        (
            Edge::parse(&slices.companion.edge).unwrap_or_default(),
            Along::parse(&slices.companion.position).unwrap_or_default(),
            slices.companion.monitor.clone(),
        )
    })
}

/// Where the hexagram is set to come out: its edge, where along it and the monitor, by name.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    edge: Edge,
    along: Along,
    monitor: String,
}

/// The core's settings or readiness changed what the panel, the hexagram and the tray show, or
/// whether the hexagram is on.
pub(crate) fn snapshot_changed(app: &AppHandle) {
    let on = crate::ui_state::with_slices(app, |slices| slices.companion.hexagram);
    want(app, Want::On(on));
    // Turned on, or set to come out somewhere else: it comes out there for a moment, so the user
    // sees where it is without looking for it (#1502, decision 6). Not at launch: what the saved
    // settings say then is what was seen first.
    let (edge, along, monitor) = place_now(app);
    let now = (on, Spot { edge, along, monitor });
    let moved = app.state::<Companion>().lock().ok().is_some_and(|mut state| {
        let before = state.seen.replace(now.clone());
        peek_after(before.as_ref(), &now)
    });
    if moved {
        want(app, Want::Peek);
    }
    let reported = match app.state::<Companion>().lock() {
        Ok(state) => state.report.clone(),
        Err(_) => return,
    };
    tray::refresh(app, &status_now(app, &reported));
    let _ = app.emit_to(PANEL, "companion-changed", ());
    let _ = app.emit_to(HANDLE, "companion-changed", ());
}

/// The main window, for the commands of the tray icon, which is there in every run.
fn from_main(label: &str) -> Result<(), Code> {
    if label == "main" { Ok(()) } else { Err(Code::CompanionForbidden) }
}

/// Whether a command may come from `label`, one of `expected`. The panel is there in every run;
/// the hexagram only while it is `on`.
fn sender_is(label: &str, expected: &[&str], on: bool) -> Result<(), Code> {
    if !expected.contains(&label) {
        return Err(Code::CompanionForbidden);
    }
    if label == HANDLE && !on {
        return Err(Code::CompanionOff);
    }
    Ok(())
}

fn sender<R: Runtime>(window: &WebviewWindow<R>, expected: &[&str]) -> Result<(), Code> {
    sender_is(window.label(), expected, hexagram_on(window))
}

/// Queues an action for the main window and tells it to take it.
fn request<R: Runtime>(app: &AppHandle<R>, action: &str) -> Result<(), Code> {
    let state = app.state::<Companion>();
    let mut inner = state.lock()?;
    // `monitor:<name>`: a monitor connected now, or empty for the primary one.
    let monitor_ok = action
        .strip_prefix("monitor:")
        .is_some_and(|name| name.is_empty() || inner.displays.iter().any(|display| display.name == name));
    if !ACTIONS.contains(&action) && !PHRASES.contains(&action) && !talk_ai::ACTIONS.contains(&action) && !monitor_ok {
        return Err(Code::CompanionInvalid);
    }
    if inner.actions.len() >= MAX_ACTIONS {
        return Err(Code::CompanionBusy);
    }
    inner.actions.push_back(action.into());
    drop(inner);
    app.emit_to("main", "companion-requested", ()).map_err(failed(Code::CompanionUnavailable, ORIGIN, "tell_main"))
}

/// Opens the settings window, or brings it to the front (#1236). Made after the event that asks
/// returns: Windows can hang when a window is made from inside an event handler or a command
/// that is not async.
pub(crate) fn open_settings(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = crate::settings_window::open(&app, crate::settings_window::Navigation::default(), true) {
            crate::startup_log(&format!("Settings window failed: {error}"));
        }
    });
}

pub(crate) fn show_main<R: Runtime>(app: &AppHandle<R>) -> Result<(), Code> {
    let main = app.get_webview_window("main").ok_or(Code::CompanionNoMain)?;
    let shown = (|| {
        main.show().map_err(failed(Code::MainWindowUnavailable, ORIGIN, "show_main"))?;
        main.unminimize().map_err(failed(Code::MainWindowUnavailable, ORIGIN, "unminimize_main"))?;
        main.set_focus().map_err(failed(Code::MainWindowUnavailable, ORIGIN, "focus_main"))
    })();
    // Whatever step failed, the page is told how the steps before it left the window.
    crate::main_window_sight::follow(app);
    shown
}

/// Where a popover goes: right-aligned to `right`, above `top` if it fits in the
/// work area, else below `bottom`, and always inside the work area.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    right: f64,
    top: f64,
    bottom: f64,
}

fn place(anchor: Anchor, size: (u32, u32), work: (i32, i32, u32, u32)) -> (i32, i32) {
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let (left, top) = (f64::from(work.0), f64::from(work.1));
    let (right, bottom) = (left + f64::from(work.2), top + f64::from(work.3));
    let x = (anchor.right - width).clamp(left, (right - width).max(left));
    let above = anchor.top - height;
    let y = if above >= top { above } else { anchor.bottom };
    let y = y.clamp(top, (bottom - height).max(top));
    (x.round() as i32, y.round() as i32)
}

fn build_panel<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<WebviewWindow<R>> {
    crate::webview_environment::window(manager, PANEL, WebviewUrl::App("companion-panel.html".into()))
        .title(PANEL_TITLE)
        .inner_size(PANEL_SIZE.0, PANEL_SIZE.1)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        // Made hidden ahead of time; it must not take the focus from the window in use.
        .focused(false)
        .visible(false)
        .build()
}

/// The panel's height in logical px, with `phrases` saved phrases under the switches (#445).
fn panel_height(phrases: usize) -> f64 {
    if phrases == 0 { PANEL_SIZE.1 } else { PANEL_SIZE.1 + PHRASES_HEADING + PHRASE_ROW * phrases as f64 }
}

/// Opens the panel at `anchor`, or closes it when it is open.
pub(crate) fn toggle_panel<R: Runtime>(app: &AppHandle<R>, anchor: Anchor) -> Result<(), Code> {
    toggle_panel_by(app, (anchor.right, anchor.top), move |size, work, _| place(anchor, size, work))
}

/// At start-up: the control panel's window, made hidden so that its first opening shows it at once
/// (decided on 2026-11-29). It is there in every run, whether or not the hexagram is on. Doing it
/// twice changes nothing; a panel that could not be made now is made when it is first opened.
pub(crate) fn prepare_panel<R: Runtime>(app: &AppHandle<R>) -> Result<(), Code> {
    if app.get_webview_window(PANEL).is_none() {
        build_panel(app).map_err(failed(Code::CompanionUnavailable, ORIGIN, "create_panel"))?;
    }
    Ok(())
}

/// Opens the panel where `position` puts it on the monitor at `point`, or closes it when it is open.
fn toggle_panel_by<R: Runtime>(
    app: &AppHandle<R>,
    point: (f64, f64),
    position: impl FnOnce((u32, u32), Rect, f64) -> (i32, i32),
) -> Result<(), Code> {
    let state = app.state::<Companion>();
    let existing = app.get_webview_window(PANEL);
    if let Some(panel) = existing.as_ref().filter(|panel| panel.is_visible().unwrap_or(false)) {
        state.lock()?.panel_hidden_at = Some(Instant::now());
        return panel.hide().map_err(failed(Code::CompanionUnavailable, ORIGIN, "hide_panel"));
    }
    if state.lock()?.panel_hidden_at.take().is_some_and(|at| at.elapsed() < REOPEN_GUARD) {
        return Ok(());
    }
    // Made at start-up (`prepare_panel`); made here only if that failed.
    let panel = match existing {
        Some(panel) => panel,
        None => build_panel(app).map_err(failed(Code::CompanionUnavailable, ORIGIN, "create_panel"))?,
    };
    let monitor = app
        .monitor_from_point(point.0, point.1)
        .map_err(failed(Code::CompanionUnavailable, ORIGIN, "monitor_from_point"))?
        .or(app.primary_monitor().map_err(failed(Code::CompanionUnavailable, ORIGIN, "primary_monitor"))?)
        .ok_or(Code::CompanionNoMonitor)?;
    let scale = monitor.scale_factor();
    let work = monitor.work_area();
    let phrases = crate::ui_state::with_slices(app, |slices| slices.companion.saved_phrases.len());
    // Talk AI's strip at the top, while a conversation is open (#1501).
    let height = ((panel_height(phrases) + talk_ai::strip_height(app)) * scale).round().min(f64::from(work.size.height));
    let size = ((PANEL_SIZE.0 * scale).round() as u32, height as u32);
    let (x, y) = position(size, (work.position.x, work.position.y, work.size.width, work.size.height), scale);
    // Move first: a move to a monitor with another scale makes Windows rescale the window,
    // which would undo a size set before it. Then size it, and place it again at that size.
    let at = PhysicalPosition::new(x, y);
    let place = |reason| failed(Code::CompanionUnavailable, ORIGIN, reason);
    panel.set_position(at).map_err(place("set_position"))?;
    panel.set_size(PhysicalSize::new(size.0, size.1)).map_err(place("set_size"))?;
    panel.set_position(at).map_err(place("set_position"))?;
    panel.set_always_on_top(true).map_err(place("set_always_on_top"))?;
    panel.show().map_err(place("show_panel"))?;
    panel.set_focus().map_err(place("focus_panel"))?;
    panel.emit("companion-opened", ()).map_err(place("tell_opened"))
}

/// A rectangle as (x, y, width, height), in physical px.
type Rect = (i32, i32, u32, u32);

/// The screen edge the hexagram hides at (TRAY_COMPANION_EDGE; the main window reports it).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Edge {
    #[default]
    Right,
    Left,
    Top,
    Bottom,
}

impl Edge {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "right" => Some(Self::Right),
            "left" => Some(Self::Left),
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

/// Where along its edge the hexagram is (TRAY_COMPANION_POSITION, #1502): a quarter of the way
/// (from the top or the left), halfway, or three quarters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Along {
    Start,
    #[default]
    Center,
    End,
}

impl Along {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "start" => Some(Self::Start),
            "center" => Some(Self::Center),
            "end" => Some(Self::End),
            _ => None,
        }
    }

    /// The part of the edge's length before the hexagram's centre.
    fn part(self) -> f64 {
        match self {
            Self::Start => 0.25,
            Self::Center => 0.5,
            Self::End => 0.75,
        }
    }
}

/// Whether the settings' change from `before` to `now` brings the hexagram out for a moment: it
/// was turned on, or it is on and its edge, its place along it or its monitor changed. The first
/// settings seen, at launch, bring nothing.
fn peek_after(before: Option<&(bool, Spot)>, now: &(bool, Spot)) -> bool {
    let (on, spot) = now;
    match before {
        Some((was_on, was)) => *on && (!was_on || was != spot),
        None => false,
    }
}

/// The hexagram's centre while it is out: at `along` of the edge of the work area.
fn edge_centre(edge: Edge, along: Along, work: Rect) -> (i32, i32) {
    let (x, y, width, height) = work;
    let (mid_x, mid_y) = (x + (f64::from(width) * along.part()).round() as i32, y + (f64::from(height) * along.part()).round() as i32);
    match edge {
        Edge::Right => (x + width as i32, mid_y),
        Edge::Left => (x, mid_y),
        Edge::Top => (mid_x, y),
        Edge::Bottom => (mid_x, y + height as i32),
    }
}

/// The window while the hexagram is out, and the hexagram's centre inside it (physical px). The
/// centre is on the edge, so half the hexagram shows; the window lies on the screen's side.
fn out_rect(edge: Edge, along: Along, work: Rect, scale: f64) -> (Rect, (i32, i32)) {
    let (logical_width, logical_height) = out_size(edge);
    let (width, height) = ((logical_width * scale).round() as u32, (logical_height * scale).round() as u32);
    let (cx, cy) = edge_centre(edge, along, work);
    let clamp = |value: i32, start: i32, length: u32, side: u32| value.clamp(start, (start + length as i32 - side as i32).max(start));
    let (x, y) = match edge {
        Edge::Right => (cx - width as i32, clamp(cy - height as i32 / 2, work.1, work.3, height)),
        Edge::Left => (cx, clamp(cy - height as i32 / 2, work.1, work.3, height)),
        Edge::Top => (clamp(cx - width as i32 / 2, work.0, work.2, width), cy),
        Edge::Bottom => (clamp(cx - width as i32 / 2, work.0, work.2, width), cy - height as i32),
    };
    ((x, y, width, height), (cx - x, cy - y))
}

/// The window's size while the hexagram is out at `edge`, in logical px.
fn out_size(edge: Edge) -> (f64, f64) {
    match edge {
        Edge::Right | Edge::Left => OUT_BESIDE,
        Edge::Top | Edge::Bottom => OUT_ALONG,
    }
}

/// The hexagram out at `along` of `edge` of the work area `work` at `scale`: its window, its centre
/// on the screen and inside the window, and the window's size in CSS px.
fn out_at(edge: Edge, along: Along, work: Rect, scale: f64) -> Out {
    let ((x, y, width, height), (cx, cy)) = out_rect(edge, along, work, scale);
    Out {
        edge,
        along,
        work,
        rect: (x, y, width, height),
        centre: (x + cx, y + cy),
        local: (f64::from(cx) / scale, f64::from(cy) / scale),
        size: out_size(edge),
        held_until: None,
    }
}

/// The pointer is near enough to the hidden hexagram to bring it out: within a strip along
/// the edge, as wide as the hexagram, a few px deep.
fn near_edge(edge: Edge, along: Along, work: Rect, scale: f64, cursor: (f64, f64)) -> bool {
    let (cx, cy) = edge_centre(edge, along, work);
    let (depth, half) = (HOT_DEPTH * scale, (STAR_PLATE + 8.0) * scale);
    let (x, y) = cursor;
    let (left, top) = (f64::from(work.0), f64::from(work.1));
    let (right, bottom) = (left + f64::from(work.2), top + f64::from(work.3));
    match edge {
        Edge::Right => x >= right - depth && x <= right + 1.0 && (y - f64::from(cy)).abs() <= half,
        Edge::Left => x <= left + depth && x >= left - 1.0 && (y - f64::from(cy)).abs() <= half,
        Edge::Top => y <= top + depth && y >= top - 1.0 && (x - f64::from(cx)).abs() <= half,
        Edge::Bottom => y >= bottom - depth && y <= bottom + 1.0 && (x - f64::from(cx)).abs() <= half,
    }
}

/// How far the pointer is from the edge, inward (physical px).
fn depth(edge: Edge, work: Rect, cursor: (f64, f64)) -> f64 {
    let (left, top) = (f64::from(work.0), f64::from(work.1));
    let (right, bottom) = (left + f64::from(work.2), top + f64::from(work.3));
    match edge {
        Edge::Right => right - cursor.0,
        Edge::Left => cursor.0 - left,
        Edge::Top => cursor.1 - top,
        Edge::Bottom => bottom - cursor.1,
    }
}

/// The pointer has stayed near the edge for `COME_OUT_AFTER`, at about the same depth (`near`
/// is its depth, `None` when it is not near). Between two monitors the edge is not the end of
/// the desktop: a pointer passing over it to the other monitor is near for one look or two,
/// and must not bring the hexagram out. One that passes slowly is near for longer, but keeps
/// moving across the strip, so the wait starts again each time it has moved `still` (#563).
fn held_near(near: Option<f64>, since: &mut Option<(Instant, f64)>, now: Instant, still: f64) -> bool {
    let Some(depth) = near else {
        *since = None;
        return false;
    };
    match *since {
        Some((_, anchor)) if (depth - anchor).abs() <= still => {}
        _ => *since = Some((now, depth)),
    }
    since.is_some_and(|(started, _)| now.duration_since(started) >= COME_OUT_AFTER)
}

fn inside(rect: Rect, cursor: (f64, f64), margin: f64) -> bool {
    let (x, y, width, height) = rect;
    let (left, top) = (f64::from(x) - margin, f64::from(y) - margin);
    let (right, bottom) = (f64::from(x) + f64::from(width) + margin, f64::from(y) + f64::from(height) + margin);
    (left..=right).contains(&cursor.0) && (top..=bottom).contains(&cursor.1)
}

/// The panel beside the hexagram, on the screen's side of it, inside the work area.
fn panel_beside(edge: Edge, centre: (i32, i32), plate: f64, size: (u32, u32), work: Rect) -> (i32, i32) {
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let (cx, cy) = (f64::from(centre.0), f64::from(centre.1));
    let (x, y) = match edge {
        Edge::Right => (cx - plate - width, cy - height / 2.0),
        Edge::Left => (cx + plate, cy - height / 2.0),
        Edge::Top => (cx - width / 2.0, cy + plate),
        Edge::Bottom => (cx - width / 2.0, cy - plate - height),
    };
    let (left, top) = (f64::from(work.0), f64::from(work.1));
    let (right, bottom) = (left + f64::from(work.2), top + f64::from(work.3));
    (
        x.clamp(left, (right - width).max(left)).round() as i32,
        y.clamp(top, (bottom - height).max(top)).round() as i32,
    )
}

fn build_handle<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<WebviewWindow<R>> {
    let builder = crate::webview_environment::window(manager, HANDLE, WebviewUrl::App("companion-handle.html".into()))
        .title(HANDLE_TITLE)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        // Clicked, never focused: the game keeps the keyboard.
        .focusable(false)
        .visible(false);
    // WebKitGTK 2.54 without the GPU keeps only the last change of a transparent page; the page
    // then draws itself whole on every frame (whole_repaint.rs).
    #[cfg(target_os = "linux")]
    let builder = match crate::whole_repaint::script() {
        Some(script) => {
            crate::startup_log("Tray companion hexagram repaints whole: WebKitGTK draws without the GPU");
            builder.initialization_script(script)
        }
        None => builder,
    };
    builder.build()
}

/// The monitors connected now, numbered left to right, then top to bottom.
fn read_displays(app: &AppHandle) -> Result<Vec<Display>, Code> {
    let primary = app.primary_monitor().map_err(failed(Code::CompanionUnavailable, ORIGIN, "primary_monitor"))?;
    let primary_name = primary.as_ref().and_then(|monitor| monitor.name().cloned());
    let mut displays: Vec<Display> = app
        .available_monitors()
        .map_err(failed(Code::CompanionUnavailable, ORIGIN, "available_monitors"))?
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| {
            let work = monitor.work_area();
            let name = monitor.name().cloned().unwrap_or_else(|| format!("monitor-{index}"));
            Display {
                primary: primary_name.as_deref() == Some(name.as_str()),
                name,
                work: (work.position.x, work.position.y, work.size.width, work.size.height),
                size: (monitor.size().width, monitor.size().height),
                scale: monitor.scale_factor(),
            }
        })
        .collect();
    displays.sort_by_key(|display| (display.work.0, display.work.1));
    let no_primary = !displays.iter().any(|display| display.primary);
    if let Some(first) = displays.first_mut().filter(|_| no_primary) {
        first.primary = true;
    }
    Ok(displays)
}

/// The monitor the hexagram lives on: the chosen one while it is connected, else the primary.
fn pick<'a>(displays: &'a [Display], wanted: &str) -> Option<&'a Display> {
    displays
        .iter()
        .find(|display| !wanted.is_empty() && display.name == wanted)
        .or_else(|| displays.iter().find(|display| display.primary))
        .or_else(|| displays.first())
}
/// Brings the hexagram out as `out`, for the change at `generation`: half of it shows over the
/// edge of the screen. Carried out on the main thread, and only while that change is the latest,
/// so it never comes after the hide of a later change. Not waited for: a window call made from
/// the hexagram's thread that waits for the main thread could hang there (hiding did).
fn show_out(app: &AppHandle, generation: Generation, out: Out) {
    let target = app.clone();
    let asked = app.run_on_main_thread(move || {
        if !is_current(&target, generation) {
            return;
        }
        let Some(handle) = target.get_webview_window(HANDLE) else { return };
        let (x, y, width, height) = out.rect;
        // Move, size, then move again: a move to a monitor with another scale rescales the window.
        let at = PhysicalPosition::new(x, y);
        let _ = handle.set_position(at);
        let _ = handle.set_size(PhysicalSize::new(width, height));
        let _ = handle.set_position(at);
        let _ = handle.set_always_on_top(true);
        let _ = handle.emit("companion-handle-changed", ());
        if let Err(error) = crate::caption_overlay::show_now_without_focus(&handle) {
            crate::startup_log(&format!("Tray companion hexagram could not show: {error}"));
        }
    });
    if let Err(error) = asked {
        crate::startup_log(&format!("Tray companion hexagram could not show: {error}"));
    }
}

/// Hides the hexagram at its edge again, for the change at `generation`, on the main thread.
fn hide_in(app: &AppHandle, generation: Generation) {
    let target = app.clone();
    let asked = app.run_on_main_thread(move || {
        if !is_current(&target, generation) {
            return;
        }
        if let Some(handle) = target.get_webview_window(HANDLE) {
            hide_window(&handle);
            let _ = handle.emit("companion-handle-changed", ());
        }
    });
    if let Err(error) = asked {
        crate::startup_log(&format!("Tray companion hexagram could not hide: {error}"));
    }
}

/// Tells the hexagram's page that where it is changed (it began to leave, or came back), for the
/// change at `generation`: its window stays as it is, and the page reads its layout again.
fn tell_handle(app: &AppHandle, generation: Generation) {
    if is_current(app, generation) {
        let _ = app.emit_to(HANDLE, "companion-handle-changed", ());
    }
}

/// Whether a window call asked for at `generation` is for the latest change.
fn is_current(app: &AppHandle, generation: Generation) -> bool {
    app.state::<Companion>().lock().is_ok_and(|state| state.hexagram.is_current(generation))
}

/// Puts the hexagram that is out back in, at once: its page opens the main window or the settings.
fn go_in_now(app: &AppHandle) -> Result<(), Code> {
    let generation = app.state::<Companion>().lock()?.hexagram.go_in();
    if let Some(generation) = generation {
        hide_in(app, generation);
    }
    Ok(())
}

/// Hides the hexagram's window the way it was shown (caption_overlay::show_without_focus, past
/// Tauri): Tauri's own hide skips a window it does not know is shown.
#[cfg(windows)]
fn hide_window(handle: &WebviewWindow) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ShowWindow(window: *mut std::ffi::c_void, command: i32) -> i32;
    }
    const SW_HIDE: i32 = 0;
    if let Ok(window) = handle.hwnd() {
        // SAFETY: the handle is this process's own live window; ShowWindow has no other precondition.
        unsafe { ShowWindow(window.0, SW_HIDE) };
    }
}

#[cfg(target_os = "linux")]
fn hide_window(handle: &WebviewWindow) {
    use gtk::prelude::*;
    if let Ok(window) = handle.gtk_window() {
        window.hide();
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn hide_window(handle: &WebviewWindow) {
    let _ = handle.hide();
}

/// At launch: starts the hexagram's thread, and turns the hexagram on when `on` (the saved
/// setting). Doing it twice changes nothing.
pub(crate) fn start(app: &AppHandle, on: bool) {
    let (sender, wants) = mpsc::channel();
    {
        let companion = app.state::<Companion>();
        let Ok(mut state) = companion.lock() else { return };
        if state.wants.is_some() {
            return;
        }
        state.wants = Some(sender);
    }
    // What the saved settings say at launch is what was seen first: it brings nothing out.
    let (edge, along, monitor) = place_now(app);
    if let Ok(mut state) = app.state::<Companion>().lock() {
        state.seen.get_or_insert((on, Spot { edge, along, monitor }));
    }
    let target = app.clone();
    let spawned = std::thread::Builder::new().name("astarot-hexagram".into()).spawn(move || run(&target, &wants));
    if let Err(error) = spawned {
        crate::startup_log(&format!("Tray companion hexagram could not start: {error}"));
        return;
    }
    want(app, Want::On(on));
}

/// The setting asks for the hexagram on or off, or for it to come out for a moment. The
/// hexagram's thread does it; when several come before it takes them, the latest on or off
/// decides, and a moment out comes after it.
fn want(app: &AppHandle, wanted: Want) {
    let sender = app.state::<Companion>().lock().ok().and_then(|state| state.wants.clone());
    if let Some(sender) = sender {
        let _ = sender.send(wanted);
    }
}

/// The hexagram's thread: turns it on and off as `wants` asks, one change at a time, and while it
/// is on looks at the pointer a dozen times a second: near the hexagram's edge it brings the
/// hexagram out; away from it for a moment, it hides it again. Hidden, the hexagram has no window
/// on the screen, so it takes no click from the game.
fn run(app: &AppHandle, wants: &mpsc::Receiver<Want>) {
    let mut watch = Watch::default();
    let mut round: u32 = 0;
    loop {
        let next = if hexagram_on(app) { wants.recv_timeout(WATCH_EVERY) } else { wants.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match next {
            Ok(first) => {
                let (mut on, mut peek) = (None, false);
                for wanted in std::iter::once(first).chain(std::iter::from_fn(|| wants.try_recv().ok())) {
                    match wanted {
                        Want::On(value) => on = Some(value),
                        Want::Peek => peek = true,
                    }
                }
                if let Some(on) = on {
                    switch(app, on);
                    watch = Watch::default();
                    round = 0;
                }
                if peek {
                    come_out_for_a_moment(app);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                look(app, &mut watch, round);
                round = round.wrapping_add(1);
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Turns the hexagram on (its window, made hidden so that it shows at once when it comes out) or
/// off (its window goes; the tray icon and the panel stay, with the tray's monitor item greyed
/// out). The panel is made at start-up, apart from it.
fn switch(app: &AppHandle, on: bool) {
    let companion = app.state::<Companion>();
    if on {
        let Some(generation) = companion.lock().ok().and_then(|mut state| state.hexagram.begin_start()) else { return };
        // Without a tray (a desktop with no tray support) the hexagram still works.
        if let Err(error) = install_tray(app) {
            crate::startup_log(&format!("Tray icon could not be made: {error}"));
        }
        let made = make_handle(app);
        let now_on = companion.lock().is_ok_and(|mut state| state.hexagram.started(generation, made.is_ok()));
        if let Err(error) = made {
            crate::startup_log(&format!("Tray companion could not start: {error}"));
        }
        if !now_on {
            // A start that failed half way leaves no window behind: the hexagram stays off, and
            // turning it off later finds nothing to undo (#563).
            destroy_handle(app);
        }
    } else {
        if companion.lock().ok().and_then(|mut state| state.hexagram.stop()).is_none() {
            return;
        }
        destroy_handle(app);
    }
    tray::refresh_feature(app);
}

/// One look at the pointer while the hexagram is on. The monitors are read again every two
/// seconds; a change rebuilds the tray's list.
fn look(app: &AppHandle, watch: &mut Watch, round: u32) {
    if let Some(displays) = round.is_multiple_of(DISPLAYS_EVERY).then(|| read_displays(app).ok()).flatten() {
        let changed = app.state::<Companion>().lock().is_ok_and(|mut state| {
            let changed = state.displays != displays;
            state.displays = displays;
            changed
        });
        if changed {
            tray::refresh_monitors(app);
        }
    }
    let Ok(cursor) = app.cursor_position() else { return };
    let (edge, along, monitor) = place_now(app);
    let Ok((hexagram, place)) = app.state::<Companion>().lock().map(|state| {
        (state.hexagram.hexagram(), pick(&state.displays, &monitor).map(|display| (display.work, display.scale)))
    }) else { return };
    let Some((work, scale)) = place else { return };
    let decided = watch.decide(hexagram, Place { edge, along, work, scale }, (cursor.x, cursor.y), Instant::now());
    match decided {
        Move::Stay => {}
        Move::ComeOut => {
            let out = out_at(edge, along, work, scale);
            let generation = app.state::<Companion>().lock().ok().and_then(|mut state| state.hexagram.come_out(out));
            if let Some(generation) = generation {
                show_out(app, generation, out);
            }
        }
        // It slides back behind its edge, or out again, on its page; its window stays shown (#1500).
        Move::Leave | Move::ComeBack => {
            let generation = app.state::<Companion>().lock().ok().and_then(|mut state| {
                if matches!(decided, Move::Leave) { state.hexagram.leave() } else { state.hexagram.come_back() }
            });
            if let Some(generation) = generation {
                tell_handle(app, generation);
            }
        }
        Move::GoIn => {
            if let Err(error) = go_in_now(app) {
                crate::startup_log(&format!("Tray companion hexagram failed: {error}"));
            }
        }
    }
}

/// Where the hexagram comes out on the screen: its edge and the place along it, on a work area at
/// a scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    edge: Edge,
    along: Along,
    work: Rect,
    scale: f64,
}

/// The hexagram comes out where it is set to, for [`PEEK_FOR`], without the pointer (#1502,
/// decision 6). Out there already, it stays for that long; out somewhere else, it moves there.
fn come_out_for_a_moment(app: &AppHandle) {
    let (edge, along, monitor) = place_now(app);
    let known = app.state::<Companion>().lock().map(|state| state.displays.clone()).unwrap_or_default();
    // Just turned on, the monitors may not have been read yet.
    let displays = if known.is_empty() { read_displays(app).unwrap_or_default() } else { known };
    let Some(display) = pick(&displays, &monitor) else { return };
    let out = Out { held_until: Some(Instant::now() + PEEK_FOR), ..out_at(edge, along, display.work, display.scale) };
    let peeked = app.state::<Companion>().lock().ok().and_then(|mut state| {
        if state.displays.is_empty() {
            state.displays = displays.clone();
        }
        state.hexagram.peek(out)
    });
    match peeked {
        Some(Peeked::Shown(generation)) => show_out(app, generation, out),
        Some(Peeked::Held(generation)) => tell_handle(app, generation),
        None => {}
    }
}

/// The settings page asks to see where the hexagram is (#1502, decision 6): it comes out there for
/// a moment. Refused while it is off.
#[tauri::command]
pub fn companion_peek(window: WebviewWindow) -> Result<(), Code> {
    if !crate::settings_window::main_or_settings(window.label()) {
        return Err(Code::CompanionForbidden);
    }
    if !hexagram_on(&window) {
        return Err(Code::CompanionOff);
    }
    want(window.app_handle(), Want::Peek);
    Ok(())
}

/// The panel closes like a popover: when it loses the focus, or is asked to close.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != PANEL {
        return;
    }
    match event {
        WindowEvent::Focused(false) => {
            if window.is_visible().unwrap_or(false) {
                if let Ok(mut inner) = window.state::<Companion>().lock() {
                    inner.panel_hidden_at = Some(Instant::now());
                }
                crate::log_hide_failure(window.label(), window.hide());
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            crate::log_hide_failure(window.label(), window.hide());
        }
        _ => {}
    }
}

/// The app's one tray icon, made at start-up in every run: its menu opens the main window, the
/// settings and the control panel, starts and stops recognition and quits, and while the hexagram
/// is on it also chooses the hexagram's monitor. Doing it twice changes nothing.
pub(crate) fn install_tray(app: &AppHandle) -> Result<(), Code> {
    let state = app.state::<Companion>();
    if state.lock()?.tray.is_none() {
        // On Linux the tray loads libappindicator at run time and panics when it is missing
        // (Issue #420): without it the app starts with no tray icon instead.
        #[cfg(target_os = "linux")]
        if !linux_tray::library_loads() {
            // None of linux_tray::LIBRARIES loads.
            return Err(crate::code::report(Code::CompanionUnavailable, &DiagnosticCause::new(ORIGIN, "appindicator_missing")));
        }
        let items = tray::install(app).map_err(failed(Code::CompanionUnavailable, ORIGIN, "install_tray"))?;
        state.lock()?.tray = Some(items);
    }
    Ok(())
}

fn make_handle(app: &AppHandle) -> Result<(), Code> {
    // The hexagram's window is made hidden; it shows only while the hexagram is out.
    if app.get_webview_window(HANDLE).is_none() {
        let handle = build_handle(app).map_err(failed(Code::CompanionUnavailable, ORIGIN, "create_hexagram"))?;
        #[cfg(windows)]
        windows_focus::keep_away(&handle);
        #[cfg(not(windows))]
        let _ = handle;
    }
    Ok(())
}

/// Whether the hexagram can come out on this desktop (#1503). It watches the pointer outside the
/// app's windows, which native Wayland does not let a client read; there the settings say so, and
/// the tray icon and the control panel work as everywhere. X11 and XWayland (the AppImage on a
/// Wayland desktop) can, as Windows can.
fn hexagram_supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        !crate::quick_chat::native_wayland()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// The settings page asks whether the hexagram can come out here (#1503), and so does the main
/// window, which reads and sends what the app uses for the hexagram only where it can (#1924).
#[tauri::command]
pub fn companion_hexagram_supported(window: WebviewWindow) -> Result<bool, Code> {
    if !crate::settings_window::main_or_settings(window.label()) {
        return Err(Code::CompanionForbidden);
    }
    Ok(hexagram_supported())
}

/// Windows: the hexagram is pressed without taking the keyboard from the game (#1503, Issue #355
/// constraint 2). The window is made unfocusable, yet WebView2 activated it when it was pressed,
/// and the game lost the keyboard. Its window now answers the press that would activate it with
/// "do not activate", and should it be activated all the same (WebView2 handles the press in a
/// window of its own), it gives the foreground back at once to the window that had it before the
/// press. The control panel, the main window and the settings window, which a press of the
/// hexagram opens, take the foreground as they did: they are other windows, and the hexagram only
/// gives back a foreground it holds itself.
#[cfg(windows)]
mod windows_focus {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use tauri::WebviewWindow;

    type Window = *mut c_void;
    type SubclassProc = unsafe extern "system" fn(Window, u32, usize, isize, usize, usize) -> isize;

    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(window: Window, proc: SubclassProc, id: usize, data: usize) -> i32;
        fn DefSubclassProc(window: Window, message: u32, wparam: usize, lparam: isize) -> isize;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> Window;
        fn SetForegroundWindow(window: Window) -> i32;
        fn PostMessageW(window: Window, message: u32, wparam: usize, lparam: isize) -> i32;
        fn IsWindow(window: Window) -> i32;
    }

    const WM_ACTIVATE: u32 = 0x0006;
    const WM_MOUSEACTIVATE: u32 = 0x0021;
    const WA_INACTIVE: usize = 0;
    const MA_NOACTIVATE: isize = 3;
    /// Posted to itself when it was activated: give the foreground back once the press is handled.
    const WM_GIVE_BACK: u32 = 0x8000 + 0x355;
    const SUBCLASS_ID: usize = 0x355;

    /// The window that had the foreground when the hexagram was last pressed: the game, as a rule.
    static BEFORE: AtomicIsize = AtomicIsize::new(0);

    pub(super) fn keep_away(handle: &WebviewWindow) {
        if let Ok(window) = handle.hwnd() {
            // SAFETY: the handle is this process's own live window, and the procedure outlives it
            // (a function of the program). comctl32 version 6 is the app's, as Tauri's windows
            // subclass theirs the same way.
            unsafe { SetWindowSubclass(window.0, keep_away_proc, SUBCLASS_ID, 0) };
        }
    }

    unsafe extern "system" fn keep_away_proc(window: Window, message: u32, wparam: usize, lparam: isize, _id: usize, _data: usize) -> isize {
        match message {
            WM_MOUSEACTIVATE => {
                // Pressed: keep which window has the foreground, and do not take it.
                // SAFETY: no precondition.
                let before = unsafe { GetForegroundWindow() };
                if !before.is_null() && before != window {
                    BEFORE.store(before as isize, Ordering::Relaxed);
                }
                MA_NOACTIVATE
            }
            WM_ACTIVATE if wparam & 0xffff != WA_INACTIVE => {
                // Activated all the same: give the foreground back after this message.
                // SAFETY: the window is this procedure's own.
                unsafe { PostMessageW(window, WM_GIVE_BACK, 0, 0) };
                // SAFETY: the arguments are the ones this message came with.
                unsafe { DefSubclassProc(window, message, wparam, lparam) }
            }
            WM_GIVE_BACK => {
                let before = BEFORE.load(Ordering::Relaxed) as Window;
                // Only a foreground the hexagram holds itself: a panel or window it opened keeps it.
                // SAFETY: GetForegroundWindow and IsWindow have no precondition; SetForegroundWindow
                // is given a window that still exists, and the app holds the foreground then.
                unsafe {
                    if GetForegroundWindow() == window && !before.is_null() && IsWindow(before) != 0 {
                        SetForegroundWindow(before);
                    }
                }
                0
            }
            // SAFETY: the arguments are the ones this message came with.
            _ => unsafe { DefSubclassProc(window, message, wparam, lparam) },
        }
    }
}

/// The hexagram's window goes. Waits until it has gone, up to [`GONE_WITHIN`]: turned on again at
/// once, the new window takes its label (#563).
fn destroy_handle(app: &AppHandle) {
    let Some(window) = app.get_webview_window(HANDLE) else { return };
    let _ = window.destroy();
    let until = Instant::now() + GONE_WITHIN;
    while app.get_webview_window(HANDLE).is_some() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// At launch: whether the main window may stay hidden in the tray. Only a
/// tray icon brings it back for sure, so without one it shows (Issue #455): the hexagram, when it
/// is on, may never come out where the pointer cannot be read (native Wayland). On Linux the icon can be made yet
/// not shown (Issue #422); asking the session bus takes up to two seconds, so the start-up does
/// not wait for the answer, and the main window shows once it says no tray host is there.
pub(crate) fn may_start_hidden(app: &AppHandle) -> bool {
    let has_tray = app.state::<Companion>().lock().is_ok_and(|inner| inner.tray.is_some());
    #[cfg(target_os = "linux")]
    if has_tray {
        let app = app.clone();
        let asked = std::thread::Builder::new().name("astarot-tray-at-start".into()).spawn(move || {
            if linux_tray::shown() {
                return;
            }
            crate::startup_log("Tray icon is not shown on this desktop: showing the main window");
            let target = app.clone();
            let shown = app.run_on_main_thread(move || {
                if let Err(error) = show_main(&target) {
                    crate::startup_log(&format!("Main window show failed: {error}"));
                }
            });
            if let Err(error) = shown {
                crate::startup_log(&format!("Main window show failed: {error}"));
            }
        });
        // Without the thread nothing would show it later: show it now.
        return asked.is_ok();
    }
    has_tray
}

mod tray {
    use super::{hexagram_on, open_settings, pick, place_now, request, show_main, toggle_panel, Anchor, Code, Companion, Status};
    use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Emitter, Manager, Wry};

    pub const TRAY: &str = "astarot";

    /// The menu items are handles: a clone changes the same item in the menu.
    #[derive(Clone)]
    pub struct Items {
        /// The top bar's Stop speech and Mute, at the top of the menu (#1521). Mute is checked while
        /// the route is muted.
        stop_speech: MenuItem<Wry>,
        mute: CheckMenuItem<Wry>,
        toggle: MenuItem<Wry>,
        panel: MenuItem<Wry>,
        main: MenuItem<Wry>,
        settings: MenuItem<Wry>,
        quit: MenuItem<Wry>,
        /// Where the hexagram shows: the primary monitor, then each connected one.
        monitors: Submenu<Wry>,
        /// The monitor names behind the submenu's items, in their order ("monitor-<index>").
        names: Vec<String>,
        /// The menu, and the item that ends an open Talk AI conversation with the line under it: at
        /// the top only while one is open (#1501).
        menu: Menu<Wry>,
        talk_ai: MenuItem<Wry>,
        talk_ai_line: PredefinedMenuItem<Wry>,
    }

    fn log(result: Result<(), Code>, what: &str) {
        if let Err(error) = result {
            crate::startup_log(&format!("Tray {what} failed: {error}"));
        }
    }

    pub fn install(app: &AppHandle) -> tauri::Result<Items> {
        // The main window sends the words in the UI language once it has the settings.
        let labels = app.state::<Companion>().lock().map(|inner| inner.report.menu.clone()).unwrap_or_default();
        // Until the backend is ready there is nothing to start, stop or mute.
        let stop_speech = MenuItem::with_id(app, "stop_speech", &labels.stop_speech, false, None::<&str>)?;
        let mute = CheckMenuItem::with_id(app, "mute", &labels.mute, false, false, None::<&str>)?;
        let toggle = MenuItem::with_id(app, "toggle", &labels.start, false, None::<&str>)?;
        // The panel opens in every run; the monitor item is the hexagram's, usable while it is on.
        let panel = MenuItem::with_id(app, "panel", &labels.panel, true, None::<&str>)?;
        let main = MenuItem::with_id(app, "main", &labels.main, true, None::<&str>)?;
        // The settings open in a window of their own, beside the main window (#1236).
        let settings = MenuItem::with_id(app, "settings", &labels.settings, true, None::<&str>)?;
        let quit = MenuItem::with_id(app, "quit", &labels.quit, true, None::<&str>)?;
        let monitors = Submenu::with_id(app, "monitors", &labels.monitor, hexagram_on(app))?;
        let talk_ai = MenuItem::with_id(app, "talk_ai_stop", &labels.talk_ai_stop, true, None::<&str>)?;
        let talk_ai_line = PredefinedMenuItem::separator(app)?;
        // Stop speech and Mute first, so that the voice is silenced at once from the tray (#1521).
        let menu = Menu::with_items(
            app,
            &[&stop_speech, &mute, &PredefinedMenuItem::separator(app)?, &main, &settings, &toggle,
              &PredefinedMenuItem::separator(app)?, &panel, &monitors, &PredefinedMenuItem::separator(app)?, &quit],
        )?;
        let mut builder = TrayIconBuilder::with_id(TRAY)
            // The display name (ADR-011); the tray's id (`TRAY`) keeps the internal name.
            .tooltip("ASTAROT")
            .menu(&menu)
            // Left click opens or closes the control panel, in every run; the menu is on the
            // right button.
            .show_menu_on_left_click(false)
            .on_menu_event(|app, event| match event.id().as_ref() {
                "toggle" => log(request(app, "toggle_mic"), "toggle"),
                "stop_speech" => log(request(app, "stop_speech"), "stop speech"),
                "mute" => press_mute(app),
                "talk_ai_stop" => log(request(app, "talk_ai_stop"), "Talk AI"),
                "panel" => open_panel_near_cursor(app),
                "main" => log(show_main(app), "main window"),
                "settings" => open_settings(app),
                "quit" => quit_app(app),
                id if hexagram_on(app) => choose_monitor(app, id),
                _ => {}
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } = event
                {
                    let app = tray.app_handle().clone();
                    let anchor = Anchor { right: position.x, top: position.y, bottom: position.y };
                    // Windows can hang when a window is made or shown from inside an
                    // event handler; let the event return first.
                    tauri::async_runtime::spawn(async move { log(toggle_panel(&app, anchor), "panel") });
                }
            });
        if let Some(icon) = app.default_window_icon() {
            builder = builder.icon(icon.clone());
        }
        builder.build(app)?;
        Ok(Items { stop_speech, mute, toggle, panel, main, settings, quit, monitors, names: Vec::new(), menu, talk_ai, talk_ai_line })
    }

    /// Mute pressed in the menu: the main window mutes, or unmutes while muted, as the top bar's
    /// Mute does. The item keeps the mark the core's state gives it, not the one the click toggled;
    /// the main window's next report moves it once the route has changed.
    fn press_mute(app: &AppHandle) {
        let voice = app.state::<Companion>().lock().map(|inner| inner.report.voice.clone()).unwrap_or_default();
        if voice.can_toggle_mute() {
            log(request(app, voice.mute_action()), "mute");
        }
        if let Some(items) = items(app) {
            let _ = items.mute.set_checked(voice.muted);
        }
    }

    /// A monitor chosen in the submenu: the main window saves it as TRAY_COMPANION_MONITOR.
    fn choose_monitor(app: &AppHandle, id: &str) {
        let name = if id == "monitor-primary" {
            Some(String::new())
        } else {
            id.strip_prefix("monitor-").and_then(|index| index.parse::<usize>().ok()).and_then(|index| {
                let state = app.state::<Companion>();
                let inner = state.lock().ok()?;
                inner.tray.as_ref()?.names.get(index).cloned()
            })
        };
        if let Some(name) = name {
            log(request(app, &format!("monitor:{name}")), "monitor");
        }
    }

    /// Runs `update` on the main thread, which is where the menu is changed (Issue #454). A menu
    /// call made on another thread waits for the main thread, and the main thread's synchronous
    /// commands take the state's lock: a thread that held the lock across a menu call could stop
    /// the whole app. So the menu is changed only on the main thread, and the updates take the
    /// lock just long enough to copy what they need. On the main thread `update` runs at once;
    /// from another thread it is queued and not waited for.
    fn on_main(app: &AppHandle, update: impl FnOnce(&AppHandle) + Send + 'static) {
        let target = app.clone();
        if let Err(error) = app.run_on_main_thread(move || update(&target)) {
            crate::startup_log(&format!("Tray update failed: {error}"));
        }
    }

    /// The tray's items, copied out of the state. The lock is let go before this returns.
    fn items(app: &AppHandle) -> Option<Items> {
        app.state::<Companion>().lock().ok()?.tray.clone()
    }

    /// Rebuilds the monitor submenu: the primary monitor, each connected one, and the chosen one
    /// while it is not connected. The one the hexagram uses is checked.
    pub fn refresh_monitors(app: &AppHandle) {
        on_main(app, |app| {
            let (_, _, wanted) = place_now(app);
            let (monitors, labels, displays) = {
                let state = app.state::<Companion>();
                let Ok(mut inner) = state.lock() else { return };
                let names = inner.displays.iter().map(|display| display.name.clone()).collect();
                let Some(items) = inner.tray.as_mut() else { return };
                // The names behind the items made below: a click reads them by the item's index.
                items.names = names;
                let monitors = items.monitors.clone();
                (monitors, inner.report.menu.clone(), inner.displays.clone())
            };
            let using = pick(&displays, &wanted).map(|display| display.name.clone());
            if let Ok(old) = monitors.items() {
                for item in old {
                    let _ = monitors.remove(&item);
                }
            }
            let _ = CheckMenuItem::with_id(app, "monitor-primary", &labels.primary, true, wanted.is_empty(), None::<&str>)
                .map(|item| monitors.append(&item));
            for (index, display) in displays.iter().enumerate() {
                let text = format!("{} {} ({}×{})", labels.display, index + 1, display.size.0, display.size.1);
                let checked = !wanted.is_empty() && using.as_deref() == Some(display.name.as_str());
                let _ = CheckMenuItem::with_id(app, format!("monitor-{index}"), text, true, checked, None::<&str>)
                    .map(|item| monitors.append(&item));
            }
            if !wanted.is_empty() && !displays.iter().any(|display| display.name == wanted) {
                let _ = CheckMenuItem::with_id(app, "monitor-missing", &labels.missing, false, true, None::<&str>)
                    .map(|item| monitors.append(&item));
            }
        });
    }

    fn open_panel_near_cursor(app: &AppHandle) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let anchor = match app.cursor_position() {
                Ok(at) => Anchor { right: at.x, top: at.y, bottom: at.y },
                Err(_) => Anchor { right: f64::MAX, top: f64::MAX, bottom: f64::MAX },
            };
            log(toggle_panel(&app, anchor), "panel");
        });
    }

    /// Quits the way the main window's close button does, so the backend saves
    /// the settings first; if the main window does not end the app, end it anyway. The menu's Quit
    /// and the panel's (#1538).
    pub(super) fn quit_app(app: &AppHandle) {
        if app.emit_to("main", "companion-quit", ()).is_err() || app.get_webview_window("main").is_none() {
            app.exit(0);
            return;
        }
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(6));
            crate::startup_log("Tray quit: main window did not close in time");
            app.exit(0);
        });
    }

    /// Whether the top "End Talk AI" item and its separator are inserted, removed or left alone.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum TalkAiItem {
        Keep,
        Insert,
        Remove,
    }

    /// The labels, enabled flags, check mark and Talk AI item action `refresh` applies to the tray menu.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct MenuState<'a> {
        pub toggle_text: &'a str,
        pub toggle_enabled: bool,
        pub stop_speech_text: &'a str,
        pub stop_speech_enabled: bool,
        pub mute_text: &'a str,
        pub mute_checked: bool,
        pub mute_enabled: bool,
        pub panel_text: &'a str,
        pub main_text: &'a str,
        pub settings_text: &'a str,
        pub quit_text: &'a str,
        pub monitors_text: &'a str,
        pub talk_ai_text: &'a str,
        pub talk_ai_item: TalkAiItem,
    }

    pub(super) fn menu_state(status: &Status, talk_ai_listed: bool) -> MenuState<'_> {
        let menu = &status.menu;
        let talk_ai_item = match (status.talk_ai.active, talk_ai_listed) {
            (true, false) => TalkAiItem::Insert,
            (false, true) => TalkAiItem::Remove,
            _ => TalkAiItem::Keep,
        };
        MenuState {
            toggle_text: if status.mic.on { &menu.stop } else { &menu.start },
            toggle_enabled: status.ready && !status.mic.pending,
            stop_speech_text: &menu.stop_speech,
            stop_speech_enabled: status.ready && status.voice.can_stop(),
            mute_text: &menu.mute,
            mute_checked: status.voice.muted,
            mute_enabled: status.ready && status.voice.can_toggle_mute(),
            panel_text: &menu.panel,
            main_text: &menu.main,
            settings_text: &menu.settings,
            quit_text: &menu.quit,
            monitors_text: &menu.monitor,
            talk_ai_text: &menu.talk_ai_stop,
            talk_ai_item,
        }
    }

    pub fn refresh(app: &AppHandle, status: &Status) {
        let status = status.clone();
        on_main(app, move |app| {
            let Some(items) = items(app) else { return };
            // "End Talk AI" at the top while a conversation is open (#1501), and gone after it.
            let listed = items.menu.get(items.talk_ai.id()).is_some();
            let next = menu_state(&status, listed);
            let _ = items.toggle.set_text(next.toggle_text);
            let _ = items.toggle.set_enabled(next.toggle_enabled);
            let _ = items.stop_speech.set_text(next.stop_speech_text);
            let _ = items.stop_speech.set_enabled(next.stop_speech_enabled);
            let _ = items.mute.set_text(next.mute_text);
            let _ = items.mute.set_checked(next.mute_checked);
            let _ = items.mute.set_enabled(next.mute_enabled);
            let _ = items.panel.set_text(next.panel_text);
            let _ = items.main.set_text(next.main_text);
            let _ = items.settings.set_text(next.settings_text);
            let _ = items.quit.set_text(next.quit_text);
            let _ = items.monitors.set_text(next.monitors_text);
            let _ = items.talk_ai.set_text(next.talk_ai_text);
            match next.talk_ai_item {
                TalkAiItem::Insert => {
                    let _ = items.menu.insert_items(&[&items.talk_ai as &dyn IsMenuItem<Wry>, &items.talk_ai_line], 0);
                }
                TalkAiItem::Remove => {
                    let _ = items.menu.remove(&items.talk_ai);
                    let _ = items.menu.remove(&items.talk_ai_line);
                }
                TalkAiItem::Keep => {}
            }
            refresh_feature(app);
            refresh_monitors(app);
        });
    }

    /// The hexagram's monitor item follows its switch: usable while it is on, greyed out while off.
    pub fn refresh_feature(app: &AppHandle) {
        on_main(app, |app| {
            let Some(items) = items(app) else { return };
            // Read when it runs: a change queued from another thread shows the latest state.
            let _ = items.monitors.set_enabled(hexagram_on(app));
        });
    }
}

fn publish_report<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    state: &Companion,
    report: Report,
    notify_shell: impl FnOnce(&AppHandle<R>, &Status),
) -> Result<(), Code> {
    from_main(label)?;
    validate(&report)?;
    state.lock()?.report = report.clone();
    notify_shell(app, &status_now(app, &report));
    // The panel or the handle may not exist yet: they read the state when they open.
    let _ = app.emit_to(PANEL, "companion-changed", ());
    let _ = app.emit_to(HANDLE, "companion-changed", ());
    Ok(())
}

/// The main window reports the switches and the words of the panel and the tray ([`Report`]). The
/// tray icon and the panel are there whether or not the hexagram is on, so this is taken either way.
#[tauri::command]
pub fn companion_publish(window: WebviewWindow, state: State<Companion>, report: Report) -> Result<(), Code> {
    publish_report(window.app_handle(), window.label(), &state, report, |app, status| {
        tray::refresh(app, status);
        // While a Talk AI conversation is open, the pill watches whether a window shows its band (#1501).
        talk_ai::follow(app);
    })
}

/// The main window sends what the app uses of the PC now while the hexagram is on (#1924). Apart
/// from [`companion_publish`]: it comes every few seconds, and only the hexagram shows it, so the
/// tray and the panel are not refreshed for it. The hexagram is told only when it changed.
#[tauri::command]
pub fn companion_publish_resources<R: Runtime>(window: WebviewWindow<R>, state: State<Companion>, resources: Option<Resources>) -> Result<(), Code> {
    if keep_resources(window.label(), &state, resources)? {
        // The hexagram may not exist yet: it reads them when it opens.
        let _ = window.app_handle().emit_to(HANDLE, "companion-resources-changed", ());
    }
    Ok(())
}

/// What the app uses of the PC now, for the hexagram ([`Resources`]); none until the main window
/// has sent it.
#[tauri::command]
pub fn companion_resources<R: Runtime>(window: WebviewWindow<R>, state: State<Companion>) -> Result<Option<Resources>, Code> {
    sender(&window, &[HANDLE])?;
    Ok(state.lock()?.resources.clone())
}

fn take_actions(label: &str, state: &Companion) -> Result<Vec<String>, Code> {
    from_main(label)?;
    Ok(state.lock()?.actions.drain(..).collect())
}

/// The main window takes what the panel, the hexagram or the tray asked for (the tray and the panel
/// ask whether or not the hexagram is on).
#[tauri::command]
pub fn companion_take<R: Runtime>(window: WebviewWindow<R>, state: State<Companion>) -> Result<Vec<String>, Code> {
    take_actions(window.label(), &state)
}

/// The main window needs the user, for a consent dialog for example. It may be hidden in the tray
/// in any run.
#[tauri::command]
pub fn companion_show_main(window: WebviewWindow) -> Result<(), Code> {
    from_main(window.label())?;
    show_main(window.app_handle())
}

/// Closing the main window only hides it: the app stays in the tray, and the tray menu's Quit
/// ends it. Answers whether it hid the window: without a tray icon (a desktop with no tray
/// support) nothing could bring it back, so the main window quits as before. On Linux the icon
/// can be made yet not shown (GNOME without an AppIndicator extension, Issue #422), so the tray
/// host is asked at each close. The main window has no hide permission of its own.
/// Async: on Linux it waits for the session bus.
#[tauri::command]
pub async fn companion_hide_main(window: WebviewWindow, state: State<'_, Companion>) -> Result<bool, Code> {
    from_main(window.label())?;
    if !tray_shown(&state).await? {
        crate::startup_log("Tray icon is not shown on this desktop: closing quits");
        return Ok(false);
    }
    window.hide().map_err(failed(Code::MainWindowUnavailable, ORIGIN, "hide_main"))?;
    crate::main_window_sight::follow(window.app_handle());
    Ok(true)
}

/// Whether closing the main window now would put it away in the tray (true) or quit (false),
/// asked the way [`companion_hide_main`] asks: the close button's name says which.
#[tauri::command]
pub async fn companion_close_hides(window: WebviewWindow, state: State<'_, Companion>) -> Result<bool, Code> {
    from_main(window.label())?;
    tray_shown(&state).await
}

/// Whether the tray icon was made and, on Linux, a tray host shows it.
async fn tray_shown(state: &State<'_, Companion>) -> Result<bool, Code> {
    // A statement of its own: the lock must not be held across the wait below.
    let has_tray = state.lock()?.tray.is_some();
    #[cfg(target_os = "linux")]
    if has_tray {
        return Ok(tauri::async_runtime::spawn_blocking(linux_tray::shown).await.unwrap_or(false));
    }
    Ok(has_tray)
}

/// Whether a tray icon can be made and seen on Linux.
#[cfg(target_os = "linux")]
mod linux_tray {
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::time::Duration;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    const RTLD_LAZY: c_int = 0x0001;
    /// The libraries libappindicator-sys 0.9 loads, in its order; it panics when neither loads.
    pub const LIBRARIES: [&CStr; 2] = [c"libayatana-appindicator3.so.1", c"libappindicator3.so.1"];
    /// The names a StatusNotifierItem host registers. libappindicator shows its icon through one.
    const WATCHERS: [&str; 2] = ["org.kde.StatusNotifierWatcher", "org.freedesktop.StatusNotifierWatcher"];
    /// How long the session bus may take to answer before the icon counts as not shown.
    const ASK_FOR: Duration = Duration::from_secs(2);

    /// Loads the way libappindicator-sys does (dlopen with the default search path).
    pub fn library_loads() -> bool {
        LIBRARIES.iter().any(|name| {
            // SAFETY: a NUL-terminated name; the handle is closed at once. The libraries' own
            // initializers are the ones the tray would run when it loads them.
            let handle = unsafe { dlopen(name.as_ptr(), RTLD_LAZY) };
            if handle.is_null() {
                return false;
            }
            unsafe { dlclose(handle) };
            true
        })
    }

    /// Whether a tray host (a StatusNotifierWatcher) is on the session bus. Without one the
    /// icon is made but nowhere to be seen. An XEmbed-only tray also counts as not shown, so
    /// closing quits there as before 0.5.0. Anything that fails counts as not shown.
    pub fn shown() -> bool {
        let (sender, receiver) = std::sync::mpsc::channel();
        let asked = std::thread::Builder::new().name("astarot-tray-host".into()).spawn(move || {
            let _ = sender.send(watcher_present());
        });
        asked.is_ok() && receiver.recv_timeout(ASK_FOR).unwrap_or(false)
    }

    /// Runs on a thread of its own ([`shown`]); zbus 6 has no blocking API, so it waits here.
    fn watcher_present() -> bool {
        zbus::block_on(async {
            let Ok(connection) = zbus::Connection::session().await else { return false };
            for name in WATCHERS {
                let reply = connection
                    .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"),
                        "NameHasOwner", &(name,))
                    .await;
                if reply.ok().and_then(|reply| reply.body().deserialize::<bool>().ok()).unwrap_or(false) {
                    return true;
                }
            }
            false
        })
    }
}
#[tauri::command]
pub fn companion_status(window: WebviewWindow, state: State<Companion>) -> Result<Status, Code> {
    sender(&window, &[PANEL, HANDLE, talk_ai::PILL])?;
    let reported = state.lock()?.report.clone();
    Ok(status_now(window.app_handle(), &reported))
}

/// Only the control panel quits the app (#1538), as the tray menu does: the hexagram and the Talk AI
/// pill have no Quit.
fn may_quit(label: &str) -> bool {
    label == PANEL
}

/// What a companion window's request does, decided from who asked, whether the hexagram is on,
/// and the action name.
#[derive(Debug, PartialEq, Eq)]
enum CompanionAction<'a> {
    Quit,
    OpenMain { retract_handle: bool },
    OpenSettings { retract_handle: bool },
    Forward(&'a str),
}

fn plan_request<'a>(label: &str, hexagram_is_on: bool, action: &'a str) -> Result<CompanionAction<'a>, Code> {
    sender_is(label, &[PANEL, HANDLE, talk_ai::PILL], hexagram_is_on)?;
    // The Talk AI pill only ends the conversation it shows (#1501).
    if label == talk_ai::PILL && action != "talk_ai_stop" {
        return Err(Code::CompanionForbidden);
    }
    // The panel's Quit (#1538) ends the app as the tray menu's does; the hexagram has none.
    if action == "quit" {
        if !may_quit(label) {
            return Err(Code::CompanionForbidden);
        }
        return Ok(CompanionAction::Quit);
    }
    if action == "open_main" {
        return Ok(CompanionAction::OpenMain { retract_handle: label == HANDLE });
    }
    if action == "open_settings" {
        return Ok(CompanionAction::OpenSettings { retract_handle: label == HANDLE });
    }
    Ok(CompanionAction::Forward(action))
}

/// The panel or the handle asks for a switch to change, or for the main window; the panel may also
/// ask to quit.
#[tauri::command]
pub fn companion_request(window: WebviewWindow, action: String) -> Result<(), Code> {
    match plan_request(window.label(), hexagram_on(&window), &action)? {
        CompanionAction::Quit => {
            crate::log_hide_failure(window.label(), window.hide());
            tray::quit_app(window.app_handle());
            Ok(())
        }
        CompanionAction::OpenMain { retract_handle } => {
            if retract_handle {
                go_in_now(window.app_handle())?;
            } else {
                crate::log_hide_failure(window.label(), window.hide());
            }
            show_main(window.app_handle())
        }
        CompanionAction::OpenSettings { retract_handle } => {
            if retract_handle {
                go_in_now(window.app_handle())?;
            } else {
                crate::log_hide_failure(window.label(), window.hide());
            }
            open_settings(window.app_handle());
            Ok(())
        }
        CompanionAction::Forward(action) => request(window.app_handle(), action),
    }
}

#[tauri::command]
pub fn companion_panel_hide(window: WebviewWindow) -> Result<(), Code> {
    sender(&window, &[PANEL])?;
    window.hide().map_err(failed(Code::CompanionUnavailable, ORIGIN, "hide_panel"))
}

/// The hexagram's middle opens the panel beside it, on the screen's side.
#[tauri::command]
pub async fn companion_panel_toggle(window: WebviewWindow) -> Result<(), Code> {
    sender(&window, &[HANDLE])?;
    let app = window.app_handle();
    let out = app.state::<Companion>().lock()?.hexagram.out().ok_or(Code::CompanionNoHandle)?;
    let point = (f64::from(out.centre.0), f64::from(out.centre.1));
    toggle_panel_by(app, point, move |size, work, scale| {
        panel_beside(out.edge, out.centre, (STAR_PLATE + PANEL_GAP) * scale, size, work)
    })
}

/// A connected monitor, for the settings page's list: its name, its number (as the tray menu
/// numbers it), its size and whether it is the primary one.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MonitorInfo {
    id: String,
    number: usize,
    width: u32,
    height: u32,
    primary: bool,
}

fn monitor_infos(displays: &[Display]) -> Vec<MonitorInfo> {
    displays
        .iter()
        .enumerate()
        .map(|(index, display)| MonitorInfo {
            id: display.name.clone(),
            number: index + 1,
            width: display.size.0,
            height: display.size.1,
            primary: display.primary,
        })
        .collect()
}

/// The monitors connected now, for the settings page. Answered whether or not the hexagram is on
/// yet: just after it is turned on, its windows may still be in the making.
#[tauri::command]
pub fn companion_monitors(window: WebviewWindow) -> Result<Vec<MonitorInfo>, Code> {
    // The settings page that asks is in the settings window since #1236.
    if !crate::settings_window::main_or_settings(window.label()) {
        return Err(Code::CompanionForbidden);
    }
    Ok(monitor_infos(&read_displays(window.app_handle())?))
}

/// What the hexagram page draws: whether it is out, at which edge, where its centre is inside the
/// window and the window's size (CSS px), whether it is leaving, sliding back behind its edge
/// (#1500), and whether it came out for a moment on its own, without the pointer (#1502): the page
/// does not count the wheel's hint said then as told (#1522).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HandleLayout {
    out: bool,
    edge: &'static str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    leaving: bool,
    peek: bool,
}

/// The page's layout of a hexagram that is out at `edge`.
fn layout_out(out: Out, edge: &'static str, leaving: bool) -> HandleLayout {
    HandleLayout {
        out: true, edge, x: out.local.0, y: out.local.1, width: out.size.0, height: out.size.1, leaving, peek: out.held_until.is_some(),
    }
}

fn edge_name(edge: Edge) -> &'static str {
    match edge {
        Edge::Right => "right",
        Edge::Left => "left",
        Edge::Top => "top",
        Edge::Bottom => "bottom",
    }
}

fn handle_layout(hexagram: Hexagram, fallback_edge: Edge) -> HandleLayout {
    match hexagram {
        Hexagram::Out(out) => layout_out(out, edge_name(out.edge), false),
        Hexagram::Leaving(out) => layout_out(out, edge_name(out.edge), true),
        _ => HandleLayout {
            out: false,
            edge: edge_name(fallback_edge),
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            leaving: false,
            peek: false,
        },
    }
}

#[tauri::command]
pub fn companion_handle_layout<R: Runtime>(window: WebviewWindow<R>, state: State<Companion>) -> Result<HandleLayout, Code> {
    sender(&window, &[HANDLE])?;
    let hexagram = state.lock()?.hexagram.hexagram();
    Ok(handle_layout(hexagram, place_now(window.app_handle()).0))
}

/// The hexagram's page has slid it back behind its edge (#1500): its window hides now. Said late,
/// after it came out again or hid on its own, it changes nothing.
#[tauri::command]
pub fn companion_handle_retracted(window: WebviewWindow, state: State<Companion>) -> Result<(), Code> {
    sender(&window, &[HANDLE])?;
    let generation = state.lock()?.hexagram.gone_in();
    if let Some(generation) = generation {
        hide_in(window.app_handle(), generation);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    /// With the hexagram off, the panel still opens from the tray and answers; only the hexagram's
    /// own window is refused (2026-11-29 decision on #1453).
    #[test]
    fn with_the_hexagram_off_the_panel_still_works_and_only_the_hexagram_is_refused() {
        assert_eq!(sender_is(PANEL, &[PANEL, HANDLE], false), Ok(()));
        assert_eq!(sender_is(PANEL, &[PANEL], false), Ok(()));
        assert_eq!(sender_is(HANDLE, &[PANEL, HANDLE], false), Err(Code::CompanionOff));
        assert_eq!(sender_is(HANDLE, &[HANDLE], false), Err(Code::CompanionOff));
        assert_eq!(sender_is(HANDLE, &[HANDLE], true), Ok(()));
        assert_eq!(sender_is("quick_chat", &["main"], true), Err(Code::CompanionForbidden));
        assert_eq!(sender_is(HANDLE, &[PANEL], true), Err(Code::CompanionForbidden));
        assert_eq!(sender_is("main", &[PANEL, HANDLE], true), Err(Code::CompanionForbidden));
    }

    /// What the app uses of the PC (#1924) is a short figure without control characters and one
    /// of the readout's levels, or none.
    #[test]
    fn the_resources_are_a_short_figure_and_a_known_level() {
        let glance = |value: &str, level: Option<&str>| Resources { value: value.into(), level: level.map(Into::into) };
        for good in [glance("3.2 GB", Some("within")), glance("12.0 GB", Some("over_line")), glance("1234567890123456", Some("nearly_full")), glance("", None)] {
            assert!(valid_resources(&good), "{good:?}");
        }
        for bad in [glance("3.2 GB", Some("full")), glance("3.2\nGB", Some("within")), glance("3.2\u{7}GB", None), glance("12345678901234567", None)] {
            assert!(!valid_resources(&bad), "{bad:?}");
        }
    }

    /// What the app uses of the PC (#1924) comes from the main window only, in its shape, and the
    /// hexagram is told only when it changed. Dropping `Companion` pulls `tray::Items` into the
    /// test binary, which lacks the Windows manifest (as `companion_take_only_drains_for_the_main_window`).
    #[cfg(not(windows))]
    #[test]
    fn the_resources_come_from_the_main_window_and_tell_only_a_change() {
        let state = Companion::default();
        let glance = |value: &str, level: Option<&str>| Resources { value: value.into(), level: level.map(Into::into) };
        let within = glance("3.2 GB", Some("within"));
        assert_eq!(keep_resources(HANDLE, &state, Some(within.clone())), Err(Code::CompanionForbidden));
        assert_eq!(keep_resources(PANEL, &state, Some(within.clone())), Err(Code::CompanionForbidden));
        for bad in [
            glance("3.2 GB", Some("full")),
            glance("3.2\nGB", Some("within")),
            glance("12345678901234567", None),
        ] {
            assert_eq!(keep_resources("main", &state, Some(bad.clone())), Err(Code::CompanionInvalid), "{bad:?}");
        }
        assert_eq!(state.lock().unwrap().resources, None);
        assert_eq!(keep_resources("main", &state, Some(within.clone())), Ok(true));
        assert_eq!(keep_resources("main", &state, Some(within.clone())), Ok(false));
        assert_eq!(keep_resources("main", &state, Some(glance("", None))), Ok(true));
        assert_eq!(keep_resources("main", &state, None), Ok(true));
        assert_eq!(keep_resources("main", &state, None), Ok(false));
    }

    /// What the main window reports to the tray and the panel (its switches, the menu's words)
    /// comes from the main window only: the panel, the hexagram and the other windows cannot pass
    /// for it.
    #[test]
    fn only_the_main_window_reports_to_the_tray() {
        assert_eq!(from_main("main"), Ok(()));
        for label in [PANEL, HANDLE, talk_ai::PILL, crate::settings_window::LABEL, "quick_chat", "vr_panel", "caption_overlay", "Main", ""] {
            assert_eq!(from_main(label), Err(Code::CompanionForbidden), "{label}");
        }
    }

    /// Every edge and every place along it that the settings offer (the core's
    /// TRAY_COMPANION_EDGE_LIST and TRAY_COMPANION_POSITION_LIST) is one of the hexagram's own,
    /// each a different one, and the core's default is the hexagram's. A value the settings do not
    /// offer (a config.json written by hand) is none, which `place_now` reads as the default.
    #[test]
    fn the_hexagram_knows_every_edge_and_place_along_it_the_settings_offer() {
        let folder = tempfile::tempdir().unwrap();
        let env = astarot_core::config::Environment {
            version: "0.0.0".into(),
            state_dir: folder.path().into(),
            app_dir: folder.path().into(),
            data_dir: folder.path().into(),
            platform: astarot_core::config::Platform::current(),
            compute_devices: vec![astarot_core::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let defaults = astarot_core::config::schema::defaults(&env);
        let offered = |key: &str| -> Vec<String> {
            defaults[key].as_array().unwrap().iter().map(|value| value.as_str().unwrap().to_owned()).collect()
        };
        let edges: Vec<Edge> = offered("TRAY_COMPANION_EDGE_LIST").iter().map(|value| Edge::parse(value).expect(value)).collect();
        assert_eq!(edges, [Edge::Right, Edge::Left, Edge::Top, Edge::Bottom]);
        let places: Vec<Along> = offered("TRAY_COMPANION_POSITION_LIST").iter().map(|value| Along::parse(value).expect(value)).collect();
        assert_eq!(places, [Along::Start, Along::Center, Along::End]);
        assert_eq!(Edge::parse(defaults["TRAY_COMPANION_EDGE"].as_str().unwrap()), Some(Edge::default()));
        assert_eq!(Along::parse(defaults["TRAY_COMPANION_POSITION"].as_str().unwrap()), Some(Along::default()));
        for odd in ["", "Right", "middle", "centre", " left"] {
            assert_eq!(Edge::parse(odd), None, "{odd:?}");
            assert_eq!(Along::parse(odd), None, "{odd:?}");
        }
    }

    #[test]
    fn the_panel_reads_the_settings_from_the_core_and_the_switches_from_the_main_window() {
        let saved = astarot_core::config::bootstrap::BootstrapConfig::parse(r##"{"UI_LANGUAGE": "ja", "TRAY_COMPANION_EDGE": "top",
            "TRAY_COMPANION_MONITOR": "DISPLAY2", "TRAY_COMPANION_WHEEL_HINT_SHOWN": true,
            "THEME": {"preset": "midnight", "custom": {"base": "#14203a", "accent": "#6ea8fe"}},
            "SAVED_PHRASES": {"saved_phrase_2": {"text": "またね"}}, "EXPERIMENTAL_FEATURES": {"saved_phrases": true}}"##);
        let mut slices = saved.ui_slices().clone();
        // The main window's report: the switches and the menu's words.
        let mut reported = Report::default();
        reported.mic.on = true;
        reported.menu.quit = "終了".into();
        let status = status_of(&reported, &slices);
        assert!(status.mic.on, "the switches are the main window's");
        assert_eq!(status.menu.quit, "終了", "and so are the menu's words");
        assert!(!status.ready, "the core is not ready yet");
        assert_eq!((status.language.as_str(), status.edge.as_str(), status.monitor.as_str()), ("ja", "top", "DISPLAY2"));
        assert_eq!(status.hinted, Some(true));
        assert_eq!(status.theme.map(|theme| theme.preset), Some("midnight".into()));
        assert_eq!(status.phrases, vec![PhraseButton { id: "saved_phrase_2".into(), label: "またね".into(), audio: false }]);
        assert!(validate(&reported).is_ok());
        slices.status.ready = true;
        slices.appearance.language = "fr".into();
        let status = status_of(&reported, &slices);
        assert!(status.ready);
        assert_eq!(status.language, "en", "a language the panel has no words in");
    }

    #[test]
    fn a_pointer_passing_over_the_edge_does_not_bring_the_hexagram_out() {
        let start = Instant::now();
        let mut since = None;
        // Passing to the next monitor: near for one look, then gone.
        assert!(!held_near(Some(5.0), &mut since, start, STAY_STILL));
        assert!(!held_near(None, &mut since, start + WATCH_EVERY, STAY_STILL));
        assert_eq!(since, None);
        // Resting at the edge: out after a few looks.
        assert!(!held_near(Some(1.0), &mut since, start + WATCH_EVERY * 2, STAY_STILL));
        assert!(!held_near(Some(1.0), &mut since, start + WATCH_EVERY * 3, STAY_STILL));
        assert!(held_near(Some(1.0), &mut since, start + WATCH_EVERY * 2 + COME_OUT_AFTER, STAY_STILL));
    }

    #[test]
    fn a_pointer_crossing_the_strip_slowly_does_not_bring_the_hexagram_out() {
        // #563: crossing the 14 px strip to the next monitor at 3 px a look (about 40 px a
        // second) kept the pointer near for 400 ms, and the hexagram came out on the way.
        let start = Instant::now();
        let mut since = None;
        let mut looked = start;
        for step in 0..5 {
            let depth = HOT_DEPTH - 3.0 * f64::from(step);
            assert!(!held_near(Some(depth), &mut since, looked, STAY_STILL), "look {step}");
            looked += WATCH_EVERY;
        }
        assert!(!held_near(None, &mut since, looked, STAY_STILL));
        // Stopping inside the strip, or sliding along the edge at the same depth, still does.
        let mut since = None;
        for step in 0..3 {
            let near = held_near(Some(6.0 + 0.5 * f64::from(step)), &mut since, start + WATCH_EVERY * step, STAY_STILL);
            assert_eq!(near, WATCH_EVERY * step >= COME_OUT_AFTER, "look {step}");
        }
        // At 150 % the pointer may move further in physical px.
        let mut since = None;
        assert!(!held_near(Some(10.0), &mut since, start, STAY_STILL * 1.5));
        assert!(held_near(Some(5.0), &mut since, start + COME_OUT_AFTER, STAY_STILL * 1.5));
    }

    #[test]
    fn depth_is_measured_inward_from_each_edge() {
        assert_eq!(depth(Edge::Right, WORK, (1919.0, 500.0)), 1.0);
        assert_eq!(depth(Edge::Left, WORK, (3.0, 500.0)), 3.0);
        assert_eq!(depth(Edge::Top, WORK, (900.0, 2.0)), 2.0);
        assert_eq!(depth(Edge::Bottom, WORK, (900.0, 1030.0)), f64::from(WORK.1) + f64::from(WORK.3) - 1030.0);
    }

    #[test]
    fn a_report_with_odd_words_is_refused() {
        assert!(validate(&Report::default()).is_ok());
        let cases: Vec<Box<dyn Fn(&mut Report)>> = vec![
            Box::new(|r| r.menu.start = " ".into()),
            Box::new(|r| r.menu.quit = "a\nb".into()),
            Box::new(|r| r.menu.panel = "あ".repeat(MAX_LABEL + 1)),
            Box::new(|r| r.menu.missing = String::new()),
            Box::new(|r| r.menu.talk_ai_stop = "a\tb".into()),
            Box::new(|r| r.menu.stop_speech = " ".into()),
        ];
        for change in cases {
            let mut report = Report::default();
            change(&mut report);
            assert_eq!(validate(&report), Err(Code::CompanionInvalid));
        }
        let mut long = Report::default();
        long.menu.main = "あ".repeat(MAX_LABEL);
        assert!(validate(&long).is_ok());
    }

    #[test]
    fn the_panel_opens_above_the_tray_and_stays_in_the_work_area() {
        // A 1920x1080 monitor with a 48px taskbar at the bottom; the tray icon is in it.
        let work = (0, 0, 1920, 1032);
        let at = Anchor { right: 1800.0, top: 1060.0, bottom: 1060.0 };
        assert_eq!(place(at, (300, 232), work), (1500, 800));
        // Near the right edge it is moved left, never off the screen.
        let edge = Anchor { right: 2000.0, top: 1060.0, bottom: 1060.0 };
        assert_eq!(place(edge, (300, 232), work).0, 1620);
        // A panel at the top of the screen opens below its anchor.
        let top = Anchor { right: 1800.0, top: 10.0, bottom: 40.0 };
        assert_eq!(place(top, (300, 232), work), (1500, 40));
        // A second monitor left of the first one has a negative origin.
        let (x, y) = place(Anchor { right: -100.0, top: 500.0, bottom: 520.0 }, (300, 232), (-1920, 0, 1920, 1080));
        assert!(x >= -1920 && x + 300 <= 0 && (0..=1080 - 232).contains(&y));
    }

    // A 1920x1080 monitor with a 48px taskbar at the bottom, at 125 %.
    const WORK: Rect = (0, 0, 1920, 1032);

    #[test]
    fn the_hexagram_comes_out_half_over_the_middle_of_its_edge() {
        for (edge, centre) in [
            (Edge::Right, (1920, 516)),
            (Edge::Left, (0, 516)),
            (Edge::Top, (960, 0)),
            (Edge::Bottom, (960, 1032)),
        ] {
            assert_eq!(edge_centre(edge, Along::Center, WORK), centre, "{edge:?}");
            let ((x, y, width, height), (cx, cy)) = out_rect(edge, Along::Center, WORK, 1.25);
            // The window lies on the screen, inside the work area, with the centre on its edge.
            assert!(x >= 0 && y >= 0 && x + width as i32 <= 1920 && y + height as i32 <= 1032, "{edge:?}");
            assert_eq!((x + cx, y + cy), centre, "{edge:?}");
        }
        // Beside a side edge the window is the narrow one; along a top or bottom edge, the wide one.
        assert_eq!(out_rect(Edge::Right, Along::Center, WORK, 1.0).0, (1920 - 360, 516 - 120, 360, 240));
        // Along a top or bottom edge it is tall enough for the common settings' card (#1500).
        assert_eq!(out_rect(Edge::Bottom, Along::Center, WORK, 1.0).0, (960 - 290, 1032 - 320, 580, 320));
        // The page is told the window's size in CSS px, to keep the labels inside it.
        assert_eq!(out_at(Edge::Top, Along::Center, WORK, 1.25).size, OUT_ALONG);
        assert_eq!(out_at(Edge::Left, Along::Center, WORK, 1.5).size, OUT_BESIDE);
    }

    // #1502, decision 9: a quarter, half or three quarters of the way along its edge.
    #[test]
    fn the_hexagram_comes_out_where_along_its_edge_it_is_set_to() {
        assert_eq!(edge_centre(Edge::Right, Along::Start, WORK), (1920, 258));
        assert_eq!(edge_centre(Edge::Right, Along::End, WORK), (1920, 774));
        assert_eq!(edge_centre(Edge::Top, Along::Start, WORK), (480, 0));
        assert_eq!(edge_centre(Edge::Bottom, Along::End, (100, 0, 1000, 1000)), (850, 1000));
        // The pointer brings it out where it is, not at the middle.
        assert!(near_edge(Edge::Right, Along::Start, WORK, 1.0, (1919.0, 258.0)));
        assert!(!near_edge(Edge::Right, Along::Start, WORK, 1.0, (1919.0, 516.0)));
        for along in [Along::Start, Along::Center, Along::End] {
            for edge in [Edge::Right, Edge::Left, Edge::Top, Edge::Bottom] {
                let ((x, y, width, height), _) = out_rect(edge, along, WORK, 1.5);
                assert!(x >= 0 && y >= 0 && x + width as i32 <= 1920 && y + height as i32 <= 1032, "{edge:?} {along:?}");
            }
        }
        assert_eq!(Along::parse("end"), Some(Along::End));
        assert_eq!(Along::parse("middle"), None);
    }

    // #1502, decision 6: turned on, or set to come out somewhere else, it comes out for a moment;
    // at launch, and while it stays off, nothing comes out.
    #[test]
    fn turning_it_on_or_moving_it_brings_it_out_for_a_moment() {
        let spot = |edge: Edge, along: Along, monitor: &str| Spot { edge, along, monitor: monitor.into() };
        let right = spot(Edge::Right, Along::Center, "");
        assert!(!peek_after(None, &(true, right.clone())), "the settings at launch");
        assert!(peek_after(Some(&(false, right.clone())), &(true, right.clone())), "turned on");
        assert!(!peek_after(Some(&(true, right.clone())), &(true, right.clone())), "another setting changed");
        assert!(peek_after(Some(&(true, right.clone())), &(true, spot(Edge::Top, Along::Center, ""))), "another edge");
        assert!(peek_after(Some(&(true, right.clone())), &(true, spot(Edge::Right, Along::End, ""))), "along the edge");
        assert!(peek_after(Some(&(true, right.clone())), &(true, spot(Edge::Right, Along::Center, "DISPLAY2"))), "another monitor");
        assert!(!peek_after(Some(&(true, right.clone())), &(false, right.clone())), "turned off");
        assert!(!peek_after(Some(&(false, right.clone())), &(false, spot(Edge::Top, Along::Center, ""))), "moved while off");
    }

    #[test]
    fn the_page_is_told_when_the_hexagram_is_out_on_its_own() {
        // #1522: out for a moment on its own (#1502), the page says the wheel's hint without
        // counting it as told; brought out by the pointer, it counts.
        let by_pointer = out_at(Edge::Right, Along::Center, WORK, 1.0);
        let on_its_own = Out { held_until: Some(Instant::now() + PEEK_FOR), ..by_pointer };
        let layout = layout_out(by_pointer, "right", false);
        assert!(layout.out && !layout.peek && !layout.leaving);
        assert_eq!((layout.width, layout.height), OUT_BESIDE);
        assert!(layout_out(on_its_own, "right", false).peek);
        assert!(layout_out(on_its_own, "right", true).peek, "still on its own while it leaves");
        assert_eq!(serde_json::to_value(layout_out(on_its_own, "right", false)).unwrap()["peek"], true);
    }

    #[test]
    fn only_the_pointer_at_the_edge_near_the_hexagram_brings_it_out() {
        assert!(near_edge(Edge::Right, Along::Center, WORK, 1.0, (1919.0, 516.0)));
        assert!(near_edge(Edge::Right, Along::Center, WORK, 1.0, (1910.0, 560.0)));
        // Too far from the edge, or along it too far from the hexagram.
        assert!(!near_edge(Edge::Right, Along::Center, WORK, 1.0, (1890.0, 516.0)));
        assert!(!near_edge(Edge::Right, Along::Center, WORK, 1.0, (1919.0, 700.0)));
        // The other edges, and the taskbar below the work area does not count as the bottom edge.
        assert!(near_edge(Edge::Left, Along::Center, WORK, 1.0, (0.0, 500.0)));
        assert!(near_edge(Edge::Top, Along::Center, WORK, 1.0, (970.0, 3.0)));
        assert!(near_edge(Edge::Bottom, Along::Center, WORK, 1.0, (960.0, 1030.0)));
        assert!(!near_edge(Edge::Bottom, Along::Center, WORK, 1.0, (960.0, 1060.0)));
        // At 150 % the strip is deeper in physical px.
        assert!(near_edge(Edge::Right, Along::Center, WORK, 1.5, (1900.0, 516.0)));
    }

    #[test]
    fn it_stays_out_while_the_pointer_is_on_its_window_or_just_beside() {
        let rect = (1590, 396, 330, 240);
        assert!(inside(rect, (1700.0, 500.0), 18.0));
        assert!(inside(rect, (1580.0, 390.0), 18.0));
        assert!(!inside(rect, (1560.0, 500.0), 18.0));
    }

    #[test]
    fn the_panel_opens_beside_the_hexagram_on_the_screens_side() {
        let size = (375, 260);
        assert_eq!(panel_beside(Edge::Right, (1920, 516), 100.0, size, WORK), (1920 - 100 - 375, 516 - 130));
        assert_eq!(panel_beside(Edge::Left, (0, 516), 100.0, size, WORK), (100, 386));
        assert_eq!(panel_beside(Edge::Bottom, (960, 1032), 100.0, size, WORK), (773, 1032 - 100 - 260));
        // Near a corner it stays inside the work area.
        let (x, y) = panel_beside(Edge::Top, (10, 0), 100.0, size, WORK);
        assert!(x >= 0 && y >= 0);
    }

    #[test]
    fn a_greyed_out_switch_reaches_the_panel_and_one_not_said_is_not() {
        // The panel and the hexagram read the switches back through companion_status.
        let mut report = Report::default();
        report.ocr.blocked = true;
        let read: Report = serde_json::from_value(serde_json::json!({
            "mic": { "on": false }, "translation": { "on": true, "pending": true },
            "listening": { "on": false }, "ocr": { "on": false, "blocked": true }, "tts": { "on": false }, "rvc": { "on": false },
            "menu": serde_json::to_value(&report.menu).unwrap(),
        })).unwrap();
        assert!(read.ocr.blocked);
        assert!(!read.mic.blocked && read.translation.pending, "a field not said is false");
        let status = status_of(&read, &astarot_core::ui_snapshot::Slices::default());
        assert_eq!(serde_json::to_value(&status).unwrap()["ocr"]["blocked"], true);
        assert!(ACTIONS.contains(&"wheel_hint_seen"));
    }

    #[test]
    fn mic_input_on_while_muted_reaches_the_panel_and_one_not_said_is_not() {
        // #1529: the panel and the hexagram say that Mic input still recognizes while Mute is on.
        let menu = serde_json::to_value(MenuLabels::default()).unwrap();
        let read: Report = serde_json::from_value(serde_json::json!({
            "mic": { "on": true, "muted": true }, "translation": { "on": true }, "listening": { "on": false },
            "ocr": { "on": false }, "tts": { "on": false }, "rvc": { "on": false }, "menu": menu,
        })).unwrap();
        assert!(read.mic.muted);
        assert!(!read.translation.muted, "a field not said is false");
        let status = serde_json::to_value(status_of(&read, &astarot_core::ui_snapshot::Slices::default())).unwrap();
        assert_eq!((&status["mic"]["muted"], &status["translation"]["muted"]), (&serde_json::json!(true), &serde_json::json!(false)));
    }

    #[test]
    fn an_open_talk_ai_conversation_reaches_the_panel_and_its_actions_are_taken() {
        // #1501: the main window reports it with the switches; a main window that says nothing of it
        // reports none.
        let mut report: Report = serde_json::from_value(serde_json::json!({
            "mic": { "on": false }, "translation": { "on": false }, "listening": { "on": false }, "ocr": { "on": false },
            "tts": { "on": false }, "rvc": { "on": false }, "menu": serde_json::to_value(MenuLabels::default()).unwrap(),
        })).unwrap();
        assert!(!report.talk_ai.active);
        assert_eq!(report.menu.talk_ai_stop, "End Talk AI", "an earlier main window sends no such word");
        report.talk_ai = serde_json::from_value(serde_json::json!({ "active": true, "ready": true, "sending_audio": true,
            "provider_name": "OpenAI Realtime" })).unwrap();
        assert!(validate(&report).is_ok());
        let status = serde_json::to_value(status_of(&report, &astarot_core::ui_snapshot::Slices::default())).unwrap();
        assert_eq!(status["talk_ai"]["active"], true);
        assert_eq!(status["talk_ai"]["provider_name"], "OpenAI Realtime");
        // Its actions end it, stop the answer and end the turn; none starts one, and none is a switch's.
        assert_eq!(talk_ai::ACTIONS, ["talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn", "talk_ai_resume"]);
        assert!(talk_ai::ACTIONS.iter().all(|action| !ACTIONS.contains(action) && !PHRASES.contains(action)));
        report.talk_ai = serde_json::from_value(serde_json::json!({ "active": true, "provider_name": "a\nb" })).unwrap();
        assert_eq!(validate(&report), Err(Code::CompanionInvalid));
    }

    #[test]
    fn only_the_panel_quits_and_quitting_is_not_a_request_for_the_main_window() {
        // #1538: the panel's Quit is the tray menu's; the hexagram and the pill cannot quit.
        assert!(may_quit(PANEL));
        assert!(!may_quit(HANDLE) && !may_quit(talk_ai::PILL) && !may_quit("main"));
        assert!(!ACTIONS.contains(&"quit") && !talk_ai::ACTIONS.contains(&"quit"), "never queued for the main window");
    }

    #[test]
    fn stop_speech_and_mute_reach_the_panel_and_the_tray_and_their_actions_are_taken() {
        // #1521: the main window reports them with the switches; one that says nothing of them
        // reports nothing to stop and the route not muted.
        let mut report: Report = serde_json::from_value(serde_json::json!({
            "mic": { "on": false }, "translation": { "on": false }, "listening": { "on": false }, "ocr": { "on": false },
            "tts": { "on": false }, "rvc": { "on": false }, "menu": { "start": "s", "stop": "s", "panel": "p", "main": "m", "quit": "q" },
        })).unwrap();
        assert_eq!(report.voice, Voice::default());
        assert_eq!((report.menu.stop_speech.as_str(), report.menu.mute.as_str()), ("Stop speech", "Mute ASTAROT's audio output"), "an earlier main window sends no such words");
        assert!(!report.voice.can_stop());
        assert_eq!(report.voice.mute_action(), "mute");
        report.voice = serde_json::from_value(serde_json::json!({ "stop_offered": true, "stop_phase": "stopping", "mute_known": true,
            "muted": true, "resume_blocked": true })).unwrap();
        assert!(!report.voice.can_stop(), "a press waits for its answer");
        assert!(!report.voice.can_toggle_mute(), "unmuting waits for the route");
        assert_eq!(report.voice.mute_action(), "unmute");
        report.voice.stop_phase = StopPhase::Idle;
        report.voice.resume_blocked = false;
        assert!(report.voice.can_stop() && report.voice.can_toggle_mute());
        let status = serde_json::to_value(status_of(&report, &astarot_core::ui_snapshot::Slices::default())).unwrap();
        assert_eq!(status["voice"], serde_json::json!({ "stop_offered": true, "stop_phase": "idle", "mute_known": true, "muted": true,
            "resume_blocked": false }));
        // A phase the top bar does not have is refused with the report.
        assert!(serde_json::from_value::<Voice>(serde_json::json!({ "stop_phase": "paused" })).is_err());
        // The panel and the tray ask for them as for the switches.
        for action in ["stop_speech", "mute", "unmute"] {
            assert!(ACTIONS.contains(&action), "{action}");
        }
        report.menu.mute = "a\nb".into();
        assert_eq!(validate(&report), Err(Code::CompanionInvalid));
    }

    fn display(name: &str, x: i32, primary: bool) -> Display {
        Display { name: name.into(), work: (x, 0, 1920, 1032), size: (1920, 1080), scale: 1.0, primary }
    }

    #[test]
    fn the_chosen_monitor_is_used_while_connected_and_the_primary_one_otherwise() {
        let displays = [display("\\\\.\\DISPLAY2", -1920, false), display("\\\\.\\DISPLAY1", 0, true)];
        assert_eq!(pick(&displays, "").unwrap().name, "\\\\.\\DISPLAY1", "empty means the primary monitor");
        assert_eq!(pick(&displays, "\\\\.\\DISPLAY2").unwrap().name, "\\\\.\\DISPLAY2");
        // Unplugged: the primary one, until it comes back.
        assert_eq!(pick(&displays, "\\\\.\\DISPLAY3").unwrap().name, "\\\\.\\DISPLAY1");
        assert!(pick(&[], "").is_none());
        // The settings page numbers them as the tray menu does: left to right.
        let infos = monitor_infos(&displays);
        assert_eq!(infos.iter().map(|info| (info.number, info.primary)).collect::<Vec<_>>(), [(1, false), (2, true)]);
    }

    #[test]
    fn each_saved_phrase_makes_the_panel_taller_and_is_not_a_switch() {
        // #445: the panel's buttons send the slot's phrase; the core gives the buttons (ui_state).
        assert!(PHRASES.iter().all(|id| !ACTIONS.contains(id)));
        // Each phrase makes the panel taller; without one it keeps the switches' height.
        assert_eq!(panel_height(0), PANEL_SIZE.1);
        assert_eq!(panel_height(2), PANEL_SIZE.1 + PHRASES_HEADING + 2.0 * PHRASE_ROW);
    }

    /// An app on Tauri's mock runtime with the companion, whose shell holds what `saved` holds.
    #[cfg(not(windows))]
    fn companion_app(saved: &str) -> tauri::App<tauri::test::MockRuntime> {
        let app = crate::ui_state::mock::app(saved);
        app.manage(Companion::default());
        app
    }

    /// What the panel, the hexagram and the tray ask for waits, in order, for the main window, which
    /// is told each time to take it. An action of no list is refused, a monitor only while it is
    /// connected, and the ninth while eight wait; a refusal tells the main window nothing.
    #[cfg(not(windows))]
    #[test]
    fn the_main_window_is_told_of_each_action_and_takes_them_in_order() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use std::sync::Arc;
        use tauri::Listener;
        let app = companion_app("{}");
        let main = crate::webview_environment::window(&app, "main", tauri::WebviewUrl::default()).build().unwrap();
        let told = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&told);
        main.listen("companion-requested", move |_| {
            count.fetch_add(1, SeqCst);
        });
        app.state::<Companion>().lock().unwrap().displays = vec![display("DISPLAY2", 1920, false)];
        let asked = ["toggle_mic", "saved_phrase_8", "talk_ai_end_turn", "monitor:", "monitor:DISPLAY2", "edge_top", "turn_5", "unmute"];
        for action in asked {
            assert_eq!(request(app.handle(), action), Ok(()), "{action}");
        }
        assert_eq!(told.load(SeqCst), asked.len());
        assert_eq!(request(app.handle(), "toggle_tts"), Err(Code::CompanionBusy));
        let taken: Vec<String> = app.state::<Companion>().lock().unwrap().actions.drain(..).collect();
        assert_eq!(taken, asked);
        // Taken, there is room again.
        assert_eq!(request(app.handle(), "toggle_tts"), Ok(()));
        for odd in ["quit", "open_main", "open_settings", "toggle_mic ", "saved_phrase_9", "monitor:DISPLAY3", "monitor", ""] {
            assert_eq!(request(app.handle(), odd), Err(Code::CompanionInvalid), "{odd:?}");
        }
        assert_eq!(told.load(SeqCst), asked.len() + 1);
        assert_eq!(app.state::<Companion>().lock().unwrap().actions, ["toggle_tts"]);
    }

    /// The hexagram is on only once its start has made its window. Without the companion's state,
    /// or with one a panic left behind, it counts as off and Talk AI's strip as closed.
    #[cfg(not(windows))]
    #[test]
    fn the_hexagram_counts_as_on_only_once_its_window_is_made() {
        let app = crate::ui_state::mock::app("{}");
        assert!(!hexagram_on(&app), "no companion");
        app.manage(Companion::default());
        assert!(!hexagram_on(&app), "off by default");
        let generation = app.state::<Companion>().lock().unwrap().hexagram.begin_start().expect("off, it starts");
        assert!(!hexagram_on(&app), "starting");
        assert!(app.state::<Companion>().lock().unwrap().hexagram.started(generation, true));
        assert!(hexagram_on(app.handle()));
    }

    /// A thread that panicked while it held the companion's state leaves it unusable: a request is
    /// refused with a code of its own, the hexagram counts as off and Talk AI's strip as closed.
    #[cfg(not(windows))]
    #[test]
    fn a_companion_state_left_by_a_panic_refuses_requests() {
        let app = companion_app("{}");
        {
            let companion = app.state::<Companion>();
            let mut state = companion.lock().unwrap();
            let generation = state.hexagram.begin_start().unwrap();
            state.hexagram.started(generation, true);
            state.report.talk_ai.active = true;
        }
        assert!(hexagram_on(&app));
        assert!(talk_ai::strip_height(&app) > 0.0);
        let handle = app.handle().clone();
        let panicked = std::thread::spawn(move || {
            let companion = handle.state::<Companion>();
            let _held = companion.0.lock().unwrap();
            panic!("a panic while the state is held");
        })
        .join();
        assert!(panicked.is_err());
        assert_eq!(request(app.handle(), "toggle_mic"), Err(Code::CompanionUnavailable));
        assert!(!hexagram_on(&app));
        assert_eq!(talk_ai::strip_height(&app), 0.0);
    }

    /// The hexagram comes out at the edge, the place along it and on the monitor the shell holds
    /// now: the saved ones at launch, then the run's.
    #[cfg(not(windows))]
    #[test]
    fn the_hexagram_comes_out_where_the_shell_holds_it_now() {
        let app = crate::ui_state::mock::app(r#"{"TRAY_COMPANION_EDGE": "bottom", "TRAY_COMPANION_POSITION": "end",
            "TRAY_COMPANION_MONITOR": "DISPLAY2"}"#);
        assert_eq!(place_now(&app), (Edge::Bottom, Along::End, "DISPLAY2".into()));
        let mut live = crate::ui_state::slices(&app);
        live.companion.edge = "left".into();
        live.companion.position = "start".into();
        live.companion.monitor = String::new();
        crate::ui_state::mock::run_sends(&app, &live);
        assert_eq!(place_now(app.handle()), (Edge::Left, Along::Start, String::new()));
        assert_eq!(place_now(&crate::ui_state::mock::app("{}")), (Edge::default(), Along::default(), String::new()));
    }

    /// The panel and the hexagram show the main window's switches with the settings and the
    /// readiness the shell holds now.
    #[cfg(not(windows))]
    #[test]
    fn the_panel_shows_the_main_windows_switches_with_what_the_shell_holds_now() {
        let app = companion_app(r#"{"UI_LANGUAGE": "ja", "TRAY_COMPANION_EDGE": "top"}"#);
        let mut reported = Report::default();
        reported.tts.on = true;
        let status = status_now(&app, &reported);
        assert!(status.tts.on && !status.mic.on && !status.ready);
        assert_eq!((status.language.as_str(), status.edge.as_str()), ("ja", "top"));
        let mut live = crate::ui_state::slices(&app);
        live.status.ready = true;
        live.appearance.language = "ko".into();
        crate::ui_state::mock::run_sends(&app, &live);
        let status = status_now(app.handle(), &reported);
        assert!(status.tts.on && status.ready);
        assert_eq!((status.language.as_str(), status.edge.as_str()), ("ko", "top"));
    }

    /// The panel is made hidden at start-up, once. A click on the tray icon while it is open (Tauri's
    /// mock runtime says every window is) hides it and notes when, so that the click that follows
    /// the loss of focus does not open it again ([`REOPEN_GUARD`]).
    #[cfg(not(windows))]
    #[test]
    fn a_click_on_the_tray_icon_while_the_panel_is_open_hides_it_and_notes_when() {
        let app = companion_app("{}");
        prepare_panel(app.handle()).unwrap();
        prepare_panel(app.handle()).unwrap();
        assert_eq!(app.webview_windows().keys().collect::<Vec<_>>(), [PANEL]);
        assert!(app.state::<Companion>().lock().unwrap().panel_hidden_at.is_none());
        let anchor = Anchor { right: 1900.0, top: 1040.0, bottom: 1080.0 };
        let before = Instant::now();
        assert_eq!(toggle_panel(app.handle(), anchor), Ok(()));
        let after = Instant::now();
        let hidden_at = app.state::<Companion>().lock().unwrap().panel_hidden_at;
        assert!(hidden_at.is_some_and(|at| before <= at && at <= after), "noted when it was hidden");
    }

    #[test]
    fn tray_menu_state_reflects_readiness_voice_controls_and_talk_ai_item() {
        let mut status = status_of(&Report::default(), astarot_core::config::bootstrap::BootstrapConfig::default().ui_slices());
        status.menu = MenuLabels {
            start: "Start".into(),
            stop: "Stop".into(),
            stop_speech: "Silence".into(),
            mute: "Mute".into(),
            panel: "Panel".into(),
            main: "Open".into(),
            settings: "Settings".into(),
            monitor: "Monitor".into(),
            primary: "Primary".into(),
            display: "Display".into(),
            missing: "Missing".into(),
            quit: "Quit".into(),
            talk_ai_stop: "End Talk AI".into(),
        };
        status.voice = Voice { stop_offered: true, stop_phase: StopPhase::Idle, muted: true, ..Voice::default() };

        // While the backend is not ready, live controls stay disabled even if voice is active,
        // while the mute check mark still follows the reported muted state.
        let unready = tray::menu_state(&status, false);
        assert_eq!(unready.toggle_text, "Start");
        assert!(!unready.toggle_enabled);
        assert!(!unready.stop_speech_enabled);
        assert!(unready.mute_checked);
        assert!(!unready.mute_enabled);
        assert_eq!(unready.panel_text, "Panel");
        assert_eq!(unready.main_text, "Open");
        assert_eq!(unready.settings_text, "Settings");
        assert_eq!(unready.quit_text, "Quit");
        assert_eq!(unready.monitors_text, "Monitor");
        assert_eq!(unready.talk_ai_text, "End Talk AI");
        assert_eq!(unready.talk_ai_item, tray::TalkAiItem::Keep);

        // Ready with mic on and Talk AI active: labels switch to Stop, controls enable, and
        // "End Talk AI" is inserted only when not already listed.
        status.ready = true;
        status.mic.on = true;
        status.talk_ai.active = true;
        let ready = tray::menu_state(&status, false);
        assert_eq!(ready.toggle_text, "Stop");
        assert!(ready.toggle_enabled);
        assert!(ready.stop_speech_enabled);
        assert!(ready.mute_enabled);
        assert_eq!(ready.talk_ai_item, tray::TalkAiItem::Insert);
        assert_eq!(tray::menu_state(&status, true).talk_ai_item, tray::TalkAiItem::Keep);

        // A pending mic toggle disables the toggle item; ending Talk AI removes the item when listed.
        status.mic.pending = true;
        status.talk_ai.active = false;
        let pending = tray::menu_state(&status, true);
        assert!(!pending.toggle_enabled);
        assert_eq!(pending.talk_ai_item, tray::TalkAiItem::Remove);
    }

    #[test]
    fn companion_request_dispatch_enforces_window_permissions_and_retract_rules() {
        // Unauthorized windows are refused.
        for label in ["main", crate::settings_window::LABEL, "quick_chat", "vr_panel"] {
            assert_eq!(plan_request(label, true, "toggle_mic"), Err(Code::CompanionForbidden), "{label}");
        }
        // The hexagram is refused whenever it is turned off.
        assert_eq!(plan_request(HANDLE, false, "toggle_mic"), Err(Code::CompanionOff));
        assert_eq!(plan_request(HANDLE, false, "open_main"), Err(Code::CompanionOff));

        // The Talk AI pill may only end Talk AI.
        assert_eq!(plan_request(talk_ai::PILL, false, "talk_ai_stop"), Ok(CompanionAction::Forward("talk_ai_stop")));
        for denied in ["quit", "open_main", "open_settings", "toggle_mic"] {
            assert_eq!(plan_request(talk_ai::PILL, true, denied), Err(Code::CompanionForbidden), "{denied}");
        }

        // Only the control panel may quit; the hexagram cannot.
        assert_eq!(plan_request(PANEL, false, "quit"), Ok(CompanionAction::Quit));
        assert_eq!(plan_request(HANDLE, true, "quit"), Err(Code::CompanionForbidden));

        // Opening main or settings retracts the hexagram when asked from the handle, and hides
        // the panel otherwise.
        assert_eq!(plan_request(PANEL, false, "open_main"), Ok(CompanionAction::OpenMain { retract_handle: false }));
        assert_eq!(plan_request(HANDLE, true, "open_main"), Ok(CompanionAction::OpenMain { retract_handle: true }));
        assert_eq!(plan_request(PANEL, false, "open_settings"), Ok(CompanionAction::OpenSettings { retract_handle: false }));
        assert_eq!(plan_request(HANDLE, true, "open_settings"), Ok(CompanionAction::OpenSettings { retract_handle: true }));

        // Other actions are forwarded to the main window's queue.
        assert_eq!(plan_request(PANEL, false, "toggle_mic"), Ok(CompanionAction::Forward("toggle_mic")));
        assert_eq!(plan_request(HANDLE, true, "saved_phrase_1"), Ok(CompanionAction::Forward("saved_phrase_1")));
    }

    #[test]
    fn handle_layout_maps_every_edge_and_hexagram_state() {
        let out = |edge: Edge, held_until: Option<Instant>| Out {
            edge,
            along: Along::default(),
            work: (0, 0, 1920, 1080),
            rect: (0, 0, 80, 90),
            centre: (100, 200),
            local: (12.5, 34.5),
            size: (80.0, 90.0),
            held_until,
        };
        for (edge, name) in [(Edge::Right, "right"), (Edge::Left, "left"), (Edge::Top, "top"), (Edge::Bottom, "bottom")] {
            let layout = handle_layout(Hexagram::Out(out(edge, None)), Edge::Right);
            assert_eq!(layout, HandleLayout { out: true, edge: name, x: 12.5, y: 34.5, width: 80.0, height: 90.0, leaving: false, peek: false });

            let leaving = handle_layout(Hexagram::Leaving(out(edge, Some(Instant::now()))), Edge::Right);
            assert_eq!(leaving, HandleLayout { out: true, edge: name, x: 12.5, y: 34.5, width: 80.0, height: 90.0, leaving: true, peek: true });

            let hidden = handle_layout(Hexagram::In, edge);
            assert_eq!(hidden, HandleLayout { out: false, edge: name, x: 0.0, y: 0.0, width: 0.0, height: 0.0, leaving: false, peek: false });
        }
    }

    /// Dropping `Companion` pulls `tray::Items` (`muda`/Common Controls v6) into the test binary,
    /// which lacks the Windows manifest (same as the mock-runtime tests below).
    #[cfg(not(windows))]
    #[test]
    fn companion_take_only_drains_for_the_main_window() {
        let state = Companion::default();
        state.lock().unwrap().actions.extend(["toggle_mic".into(), "unmute".into()]);
        assert_eq!(take_actions(PANEL, &state), Err(Code::CompanionForbidden));
        assert_eq!(state.lock().unwrap().actions.len(), 2);
        assert_eq!(take_actions("main", &state), Ok(vec!["toggle_mic".into(), "unmute".into()]));
        assert_eq!(take_actions("main", &state), Ok(Vec::new()));
    }

    #[cfg(not(windows))]
    #[test]
    fn companion_publish_take_and_handle_layout_commands_enforce_callers_and_notify_windows() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use std::sync::Arc;
        use tauri::Listener;

        let app = companion_app(r#"{"TRAY_COMPANION_EDGE": "left"}"#);
        let main = crate::webview_environment::window(&app, "main", tauri::WebviewUrl::default()).build().unwrap();
        let panel = crate::webview_environment::window(&app, PANEL, tauri::WebviewUrl::default()).build().unwrap();
        let handle = crate::webview_environment::window(&app, HANDLE, tauri::WebviewUrl::default()).build().unwrap();

        let panel_events = Arc::new(AtomicUsize::new(0));
        let handle_events = Arc::new(AtomicUsize::new(0));
        let pc = Arc::clone(&panel_events);
        panel.listen("companion-changed", move |_| { pc.fetch_add(1, SeqCst); });
        let hc = Arc::clone(&handle_events);
        handle.listen("companion-changed", move |_| { hc.fetch_add(1, SeqCst); });

        // publish_report refuses non-main callers and invalid reports before touching state or notifying.
        let mut report = Report::default();
        report.tts.on = true;
        let notified = Arc::new(AtomicUsize::new(0));
        let nc = Arc::clone(&notified);
        assert_eq!(publish_report(app.handle(), PANEL, &app.state::<Companion>(), report.clone(), |_, _| { nc.fetch_add(1, SeqCst); }), Err(Code::CompanionForbidden));
        let mut bad = report.clone();
        bad.menu.quit = "bad\nline".into();
        let nc = Arc::clone(&notified);
        assert_eq!(publish_report(app.handle(), "main", &app.state::<Companion>(), bad, |_, _| { nc.fetch_add(1, SeqCst); }), Err(Code::CompanionInvalid));
        assert_eq!((notified.load(SeqCst), panel_events.load(SeqCst), handle_events.load(SeqCst)), (0, 0, 0));

        // A valid report from main stores the report, passes the computed status to the shell hook,
        // and emits companion-changed to both panel and handle.
        let mut saw_tts = false;
        assert_eq!(
            publish_report(app.handle(), "main", &app.state::<Companion>(), report.clone(), |_, status| {
                saw_tts = status.tts.on && status.edge == "left";
            }),
            Ok(())
        );
        assert!(saw_tts);
        assert!(app.state::<Companion>().lock().unwrap().report.tts.on);
        assert_eq!((panel_events.load(SeqCst), handle_events.load(SeqCst)), (1, 1));

        // companion_take drains queued actions for main only.
        app.state::<Companion>().lock().unwrap().actions.push_back("toggle_mic".into());
        assert_eq!(companion_take(panel.clone(), app.state::<Companion>()), Err(Code::CompanionForbidden));
        assert_eq!(companion_take(main, app.state::<Companion>()), Ok(vec!["toggle_mic".into()]));

        // companion_handle_layout requires the hexagram window while the hexagram is on.
        assert_eq!(companion_handle_layout(panel, app.state::<Companion>()), Err(Code::CompanionForbidden));
        assert_eq!(companion_handle_layout(handle.clone(), app.state::<Companion>()), Err(Code::CompanionOff));
        {
            let companion = app.state::<Companion>();
            let mut inner = companion.lock().unwrap();
            let generation = inner.hexagram.begin_start().unwrap();
            assert!(inner.hexagram.started(generation, true));
        }
        let layout = companion_handle_layout(handle, app.state::<Companion>()).unwrap();
        assert_eq!(layout, HandleLayout { out: false, edge: "left", x: 0.0, y: 0.0, width: 0.0, height: 0.0, leaving: false, peek: false });
    }
}
