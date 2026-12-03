//! The windows' view of the core's state, kept by the shell (#1352).
//!
//! What the tray, the control panel, the hexagram, Quick Chat and each window's first paint show
//! of the settings, and whether the core is ready, comes from one place: the typed slices of the
//! core's snapshot (`astarot_core::ui_snapshot`). At launch, before any window is made, they are
//! read from the saved settings ([`BootstrapConfig`]). Once a run of the core starts, each change it
//! sends replaces them, in the order of its generations; a run that has been replaced says nothing
//! more. When a run ends they stay as they were, not ready, until the next run sends its own.
//!
//! Each change that alters a slice tells the windows that show it: Quick Chat hears
//! `quick-chat-context-changed`, the control panel and the hexagram `companion-changed`, and the
//! tray's menu is redrawn. The pages then read what they need through their own commands, which
//! check the window's label; the events carry nothing.
//!
//! The settings window shows every setting (#1325). While it is open it has a view of the core:
//! it reads the core's snapshot when it opens (`settings_window::settings_view_open`), and is sent,
//! numbered, each line of the run that changed what the windows show (status 200) and each that
//! answers its own requests ([`for_view`]), when a run starts and when the core is ready or the
//! run has ended ([`ViewMessage`]). It is sent no other line: the main window handles those.

use astarot_core::config::bootstrap::BootstrapConfig;
use astarot_core::dispatch::SETTINGS_WINDOW_ORIGIN;
use astarot_core::ui_snapshot::{Changed, Observer, Slices, UiChange, UiLine};
use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Manager, Runtime};

/// What the settings window's view is sent (#1325).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ViewMessage {
    /// A line of the run, as the UI reads it: one that changed what the windows show, or one that
    /// answers the settings window.
    Line { generation: u64, line: String },
    /// A run started: the session its requests name.
    Run { session: String },
    /// The core is ready (true), or the run has ended (false).
    Ready { generation: u64, ready: bool },
}

/// Where the settings window's view goes. Called while the core holds the order of its lines, so
/// it must only pass the message on.
pub type ViewSink = Box<dyn Fn(ViewMessage) + Send + Sync>;

/// Whether the settings window is sent `line`: one of status 200, which may change what it shows,
/// or one that answers its own request.
pub fn for_view(line: &UiLine) -> bool {
    line.status == 200 || line.origin.as_deref() == Some(SETTINGS_WINDOW_ORIGIN)
}

pub struct UiState {
    inner: Mutex<Inner>,
}

struct Inner {
    /// The generation of the last change taken; 0 until a run has sent one.
    generation: u64,
    slices: Slices,
    /// The session of the run whose changes are taken.
    run: Option<String>,
    /// The settings window's view, while it is open.
    view: Option<ViewSink>,
}

impl UiState {
    /// At launch: the slices the saved settings hold.
    pub fn from_saved(saved: &BootstrapConfig) -> Self {
        Self { inner: Mutex::new(Inner { generation: 0, slices: saved.ui_slices().clone(), run: None, view: None }) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The slices now.
    pub fn slices(&self) -> Slices {
        self.lock().slices.clone()
    }

    /// A run of `session` starts: from now on its changes are taken, and those of any run before
    /// it are not. Answers the generation it starts after, the last one heard, so the generations
    /// keep growing.
    pub fn begin_run(&self, session: &str) -> u64 {
        let mut inner = self.lock();
        inner.run = Some(session.to_string());
        inner.generation
    }

    /// The run of `session` has been stored and may be written to: the settings window's view hears
    /// it, and names it in its requests from now on.
    pub fn announce_run(&self, session: &str) {
        let inner = self.lock();
        if inner.run.as_deref() == Some(session) {
            if let Some(view) = &inner.view {
                view(ViewMessage::Run { session: session.to_string() });
            }
        }
    }

    /// The settings window opened its view: it is sent the changes from now on, in place of a view
    /// opened before. Answers the session of the run being taken.
    pub fn open_view(&self, view: ViewSink) -> Option<String> {
        let mut inner = self.lock();
        inner.view = Some(view);
        inner.run.clone()
    }

    /// The settings window went away.
    pub fn close_view(&self) {
        self.lock().view = None;
    }

    /// Keeps `change` when it is of the run being taken and newer than the last one kept, and
    /// sends the settings window's view what it is sent of it. Answers what it changed of the slices
    /// kept, with what the core says it changed; `None` when it is not taken.
    fn take(&self, session: &str, change: &UiChange) -> Option<Changed> {
        let mut inner = self.lock();
        if inner.run.as_deref() != Some(session) || change.generation <= inner.generation {
            return None;
        }
        let changed = change.changed | change.slices.changed_from(&inner.slices);
        inner.generation = change.generation;
        inner.slices = change.slices.clone();
        if let Some(view) = &inner.view {
            let generation = change.generation;
            match &change.line {
                Some(line) if for_view(line) => view(ViewMessage::Line { generation, line: line.text.clone() }),
                Some(_) => {}
                None => view(ViewMessage::Ready { generation, ready: change.slices.status.ready }),
            }
        }
        Some(changed)
    }
}

/// The slices now, for a window made or a command answered now. Without the state (a test that
/// makes no app), what the saved settings hold.
pub(crate) fn slices<R: Runtime, M: Manager<R>>(manager: &M) -> Slices {
    match manager.try_state::<UiState>() {
        Some(state) => state.slices(),
        None => {
            let Ok(executable) = std::env::current_exe() else { return Slices::default() };
            BootstrapConfig::load(&crate::backend_host::state_dir(&executable)).ui_slices().clone()
        }
    }
}

/// Reads the slices now without copying them; [`slices`] otherwise.
pub(crate) fn with_slices<R: Runtime, M: Manager<R>, T>(manager: &M, read: impl FnOnce(&Slices) -> T) -> T {
    match manager.try_state::<UiState>() {
        Some(state) => read(&state.lock().slices),
        None => read(&slices(manager)),
    }
}

/// What the run of `session` tells of its changes. Called by the core one change at a time, in
/// order; it keeps the change and tells the windows, and reads nothing back from the core.
pub(crate) fn observer(app: AppHandle, session: String) -> Observer {
    Arc::new(move |change: &UiChange| {
        let Some(changed) = app.state::<UiState>().take(&session, change) else { return };
        tell_windows(&app, changed);
    })
}

/// Tells the windows that show a slice that changed.
fn tell_windows(app: &AppHandle, changed: Changed) {
    if changed.touches(Changed::STATUS | Changed::APPEARANCE | Changed::QUICK_CHAT) {
        crate::quick_chat::context_changed(app);
    }
    if changed.touches(Changed::STATUS | Changed::APPEARANCE | Changed::COMPANION) {
        crate::companion::snapshot_changed(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::ui_snapshot::UiLine;

    fn line(status: u16, origin: Option<&str>) -> UiLine {
        UiLine { text: format!("{{\"status\": {status}}}"), status, endpoint: Some("/set/data/osc_ip_address".into()), origin: origin.map(str::to_owned) }
    }

    #[test]
    fn the_settings_window_is_sent_what_changes_what_it_shows_and_what_answers_it() {
        assert!(for_view(&line(200, None)), "the main window's answer of 200");
        assert!(for_view(&line(200, Some("vr_panel"))), "the VR panel's");
        assert!(for_view(&line(400, Some("settings"))), "a refusal of its own request");
        assert!(!for_view(&line(400, None)), "the main window's refusal is the main window's");
        assert!(!for_view(&line(423, Some("vr_panel"))));
    }

    #[test]
    fn the_view_hears_the_runs_lines_in_order_and_the_runs_start_and_end() {
        let heard: Arc<Mutex<Vec<ViewMessage>>> = Arc::default();
        let state = UiState::from_saved(&BootstrapConfig::default());
        let keep = Arc::clone(&heard);
        assert_eq!(state.open_view(Box::new(move |message| keep.lock().unwrap().push(message))), None, "no run yet");
        state.begin_run("a");
        state.announce_run("a");
        let mut slices = state.slices();
        let numbered = |generation, line: Option<UiLine>, slices: &Slices| UiChange { generation, changed: Changed::NOTHING, slices: slices.clone(), line };
        state.take("a", &numbered(1, Some(line(200, None)), &slices));
        state.take("a", &numbered(2, Some(line(400, None)), &slices));
        state.take("a", &numbered(3, Some(line(404, Some("settings"))), &slices));
        slices.status.ready = true;
        state.take("a", &numbered(4, None, &slices));
        // A run replaced says nothing more; a run not announced is not named.
        state.announce_run("old");
        state.take("old", &numbered(9, Some(line(200, None)), &slices));
        assert_eq!(*heard.lock().unwrap(), vec![
            ViewMessage::Run { session: "a".into() },
            ViewMessage::Line { generation: 1, line: line(200, None).text },
            ViewMessage::Line { generation: 3, line: line(404, Some("settings")).text },
            ViewMessage::Ready { generation: 4, ready: true },
        ]);
        // Reopened, it is told the run being taken; closed, it hears nothing.
        assert_eq!(state.open_view(Box::new(|_| {})), Some("a".into()));
        state.close_view();
        let count = heard.lock().unwrap().len();
        state.take("a", &numbered(5, Some(line(200, None)), &slices));
        assert_eq!(heard.lock().unwrap().len(), count);
    }

    /// A run that starts while the settings window is closed is told to the window when it opens:
    /// opening its view answers the session.
    #[test]
    fn a_settings_window_opened_after_the_run_started_learns_its_session_when_it_opens() {
        let state = UiState::from_saved(&BootstrapConfig::default());
        state.begin_run("a");
        state.announce_run("a");
        let heard: Arc<Mutex<Vec<ViewMessage>>> = Arc::default();
        let keep = Arc::clone(&heard);
        assert_eq!(state.open_view(Box::new(move |message| keep.lock().unwrap().push(message))), Some("a".into()));
        assert!(heard.lock().unwrap().is_empty(), "the run was announced before the view opened");
    }

    fn change(generation: u64, slices: &Slices) -> UiChange {
        UiChange {
            generation,
            changed: Changed::SETTINGS,
            slices: slices.clone(),
            line: Some(UiLine { text: "{}".into(), status: 200, endpoint: Some("/get/data/ui_language".into()), origin: None }),
        }
    }

    #[test]
    fn the_saved_settings_hold_until_a_run_sends_its_own() {
        let saved = BootstrapConfig::parse(r#"{"UI_LANGUAGE": "ja", "TRAY_COMPANION_EDGE": "left"}"#);
        let state = UiState::from_saved(&saved);
        assert_eq!(state.slices().appearance.language, "ja");
        assert_eq!(state.slices().companion.edge, "left");
        // No run yet: nothing is taken.
        let mut live = state.slices();
        live.appearance.language = "en".into();
        assert_eq!(state.take("a", &change(1, &live)), None);
        assert_eq!(state.begin_run("a"), 0);
        // The run's first change differs from the saved file: what differs is named.
        let changed = state.take("a", &change(1, &live)).expect("taken");
        assert!(changed.contains(Changed::APPEARANCE | Changed::SETTINGS));
        assert!(!changed.touches(Changed::COMPANION));
        assert_eq!(state.slices().appearance.language, "en");
    }

    #[test]
    fn an_older_change_or_one_of_a_run_replaced_is_not_taken() {
        let state = UiState::from_saved(&BootstrapConfig::default());
        state.begin_run("a");
        let mut slices = state.slices();
        slices.status.ready = true;
        assert!(state.take("a", &change(5, &slices)).is_some());
        // Not newer than the last.
        slices.appearance.language = "ja".into();
        assert_eq!(state.take("a", &change(5, &slices)), None);
        assert_eq!(state.take("a", &change(4, &slices)), None);
        // The next run starts after the last generation; the run it replaced is not heard again,
        // whatever its generations.
        assert_eq!(state.begin_run("b"), 5);
        assert_eq!(state.take("a", &change(9, &slices)), None);
        assert!(state.take("b", &change(6, &slices)).is_some());
        assert_eq!(state.slices().appearance.language, "ja");
    }

    #[test]
    fn the_panel_shows_the_saved_phrase_labels_the_ui_would() {
        // The core cuts a phrase's label at the length the UI's own label uses.
        let page = include_str!("../../src-ui/logics/savedPhrases/savedPhrases.ts");
        let max = astarot_core::ui_snapshot::SAVED_PHRASE_LABEL_MAX_CHARS;
        assert!(page.contains(&format!("SAVED_PHRASE_LABEL_MAX_CHARS = {max};")), "savedPhrases.ts cuts at {max}");
    }

    /// A window made or a command answered reads what the shell holds now: the saved settings at
    /// launch, then each change the run sends, whether it reads them in place or takes a copy.
    #[cfg(not(windows))]
    #[test]
    fn a_window_reads_what_the_shell_holds_now() {
        let app = mock::app(r#"{"UI_LANGUAGE": "ja", "TRAY_COMPANION_EDGE": "left"}"#);
        assert_eq!(slices(&app).appearance.language, "ja");
        assert_eq!(with_slices(&app, |slices| slices.companion.edge.clone()), "left");
        assert!(!with_slices(&app, |slices| slices.status.ready), "no run yet");
        let mut live = slices(&app);
        live.appearance.language = "en".into();
        live.status.ready = true;
        mock::run_sends(&app, &live);
        assert_eq!(slices(app.handle()), live);
        assert_eq!(with_slices(app.handle(), |slices| (slices.appearance.language.clone(), slices.status.ready)), ("en".into(), true));
    }
}

/// Test support: an app on Tauri's mock runtime (`tauri::test`) for the code that is generic over
/// `Runtime`, and the changes a run of the core sends it.
///
/// Not on Windows. There the test binary that made windows on the mock runtime did not start: it
/// ended with STATUS_ENTRYPOINT_NOT_FOUND before any test ran, a function its DLLs lack. The
/// window code it then links likely asks for Common Controls 6, which only a manifest provides, and
/// tauri-build puts the manifest in the app's executable only.
#[cfg(all(test, not(windows)))]
pub(crate) mod mock {
    use super::{Changed, Slices, UiChange, UiState};
    use astarot_core::config::bootstrap::BootstrapConfig;
    use tauri::test::MockRuntime;
    use tauri::{App, Manager, Runtime};

    /// An app whose shell holds what `saved`, the text of a config.json, holds, as the app's does at
    /// launch.
    pub(crate) fn app(saved: &str) -> App<MockRuntime> {
        let app = tauri::test::mock_app();
        app.manage(UiState::from_saved(&BootstrapConfig::parse(saved)));
        app
    }

    /// A run of the core sends `slices` as its next change, and the shell takes it.
    pub(crate) fn run_sends<R: Runtime, M: Manager<R>>(manager: &M, slices: &Slices) {
        let state = manager.state::<UiState>();
        let generation = state.begin_run("mock") + 1;
        let change = UiChange { generation, changed: Changed::NOTHING, slices: slices.clone(), line: None };
        assert!(state.take("mock", &change).is_some(), "the shell takes the run's change");
    }
}
