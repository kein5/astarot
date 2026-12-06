//! Runs the Rust backend core (`native/core`) inside the application process (Issue #285).
//!
//! The UI talks to it the way it talked to the Python sidecar before 0.5.0: it writes request
//! lines and reads answer and notification lines (`docs/spec/ipc-protocol.md`). Only the main
//! window may start or stop it, as only the main window could spawn the sidecar. The lines reach
//! the UI through a channel, in order; the end of a run is sent as its exit code.
//!
//! The settings window (#1236) may write requests to the main window's run; it reads the core
//! through the shell's view of it (`ui_state`, #1325): the core's snapshot when it opens, and the
//! lines that change what it shows and those that answer it, numbered. It is not sent the other
//! lines, which are the main window's.
//!
//! The core is the only backend: the packages carry no Python
//! (`docs/internals/core-integration.md`).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::Manager;
use astarot_core::config::{Environment, Platform};
use astarot_core::dispatch::SETTINGS_WINDOW_ORIGIN;
use astarot_core::ui_snapshot::UiSnapshot;
use astarot_core::{Backend, Options, Sink};
use crate::code::{Code, failed};

#[derive(Default)]
pub struct BackendHost {
    session: Mutex<Option<(String, Backend)>>,
}

/// How long the stop before an update may take. The graceful stop saves the settings first and
/// then stops the servers; past this the run is ended anyway, which still saves the settings.
pub const UPDATE_STOP_LIMIT: Duration = Duration::from_secs(10);
/// How long a new run waits for the failed one it replaces to stop. Past this it starts anyway,
/// as before.
const RETRY_STOP_LIMIT: Duration = Duration::from_secs(10);
/// Where a start fails, in the app's log.
const ORIGIN: &str = "app.backend";

impl BackendHost {
    /// Stops the run when the application ends.
    pub fn shutdown(&self) {
        if let Some((_, backend)) = self.session.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            backend.kill();
        }
    }

    /// Stops the run the way `/run/shutdown` does and waits for it, up to `limit`: for an exit
    /// that skips RunEvent::Exit (the Windows updater).
    pub fn stop_and_wait(&self, why: &str, limit: Duration) {
        let Some((_, backend)) = self.session.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() else {
            return;
        };
        backend.escalate(why);
        if backend.wait(limit).is_none() {
            backend.kill();
            let _ = backend.wait(Duration::from_secs(3));
        }
    }
}

fn main_only_label(label: &str) -> Result<(), Code> {
    if label == "main" { Ok(()) } else { Err(Code::BackendForbidden) }
}

fn main_only<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Result<(), Code> {
    main_only_label(window.label())
}

/// The windows that may write requests: the main window, and the settings window (#1236).
fn writer_label(label: &str) -> Result<(), Code> {
    if label == "main" || label == crate::settings_window::LABEL { Ok(()) } else { Err(Code::BackendForbidden) }
}

fn writer<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Result<(), Code> {
    writer_label(window.label())
}

/// Stamps the settings window's lines with its origin and leaves the main window's lines as written.
fn stamp_line(label: &str, line: &str) -> String {
    if label == crate::settings_window::LABEL {
        with_origin(line, SETTINGS_WINDOW_ORIGIN)
    } else {
        line.to_string()
    }
}

/// Removes the running session from `slot` only when its id matches `session`.
fn take_matching<T>(slot: &mut Option<(String, T)>, session: &str) -> Option<T> {
    match slot.take() {
        Some((id, value)) if id == session => Some(value),
        other => {
            *slot = other;
            None
        }
    }
}

impl BackendHost {
    /// The session of the run and the core's snapshot (`ui_snapshot`), read now; `None` before the
    /// main window has started a run. With `settings`, and once the core is ready, every read the
    /// settings window shows. Read outside the session's lock.
    pub fn snapshot(&self, settings: bool) -> Option<(String, UiSnapshot)> {
        let (session, backend) = self.session.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()?;
        Some((session, backend.ui_snapshot(settings)))
    }
}

/// Where the settings live (config.json), as the backend finds it. Only the folders: the start-up
/// reads it before the window shows, and the compute devices would start ONNX Runtime (#425).
pub(crate) fn state_dir(executable: &Path) -> PathBuf {
    folders(executable).state_dir
}

/// Where settings, logs and models live: the same folders the Python sidecar used, so that a
/// user's settings carry over ([`runtime_paths.py`], [`config.py`]). They are settled once per process
/// ([`settle_folders`]), and every reader gets the same answer.
///
/// [`runtime_paths.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/runtime_paths.py
/// [`config.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/config.py
#[derive(Clone, Debug, PartialEq, Eq)]
struct Folders {
    state_dir: PathBuf,
    app_dir: PathBuf,
    data_dir: PathBuf,
}

static FOLDERS: OnceLock<Folders> = OnceLock::new();

/// Settles the folders at the start, before anything reads them, and answers the line for the
/// start-up log when the Linux packages' folders were looked at, or when the Windows installer
/// moved the install folder. On Linux the folders of 0.5.x move from `vrct-vox` to `astarot`
/// (ADR-014, 2.4; `astarot_core::storage::linux`), which first asks the session bus whether another
/// ASTAROT or VRCT-VOX runs: call it after the start has set its environment variables, as that
/// starts a thread. On Windows the paths saved under the folder the installer moved from are
/// rewritten (2.5; `astarot_core::storage::installer`).
pub(crate) fn settle_folders(executable: &Path) -> Option<String> {
    let mut line = None;
    FOLDERS.get_or_init(|| {
        let (folders, summary) = resolve(executable);
        line = summary;
        folders
    });
    line
}

fn folders(executable: &Path) -> Folders {
    FOLDERS.get_or_init(|| resolve(executable).0).clone()
}

fn resolve(executable: &Path) -> (Folders, Option<String>) {
    use astarot_app_identity::env::CONFIG_DIR;
    #[cfg(target_os = "linux")]
    use astarot_app_identity::env::DATA_DIR;
    resolve_with(
        executable,
        CONFIG_DIR.value_os().map(PathBuf::from),
        #[cfg(target_os = "linux")]
        (option_env!("ASTAROT_LINUX_BUNDLE") == Some("1")),
        #[cfg(target_os = "linux")]
        DATA_DIR.value_os().map(PathBuf::from),
        #[cfg(target_os = "linux")]
        std::env::var_os,
        #[cfg(target_os = "linux")]
        astarot_core::storage::linux::other_instance,
        cfg!(windows),
    )
}

fn resolve_with(
    executable: &Path,
    config_dir: Option<PathBuf>,
    #[cfg(target_os = "linux")] linux_bundle: bool,
    #[cfg(target_os = "linux")] data_dir: Option<PathBuf>,
    #[cfg(target_os = "linux")] env: impl Fn(&'static str) -> Option<std::ffi::OsString>,
    #[cfg(target_os = "linux")] other_instance: impl FnOnce() -> astarot_core::storage::linux::Others,
    check_installer_move: bool,
) -> (Folders, Option<String>) {
    let app_dir = executable.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    #[cfg(target_os = "linux")]
    if linux_bundle {
        use astarot_core::storage::linux::{Location, settle};
        let home = PathBuf::from(env("HOME").unwrap_or_default());
        // ASTAROT_CONFIG_DIR and ASTAROT_DATA_DIR, or the VRCT_ names 0.5.x documented, name a
        // folder that is used as it is. Otherwise the XDG folder, under its old and new names.
        let location = |configured: Option<PathBuf>, variable: &'static str, fallback: &str| match configured {
            Some(dir) => Location::Given(dir),
            None => {
                let base = env(variable).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(fallback));
                let name = astarot_app_identity::LINUX_FOLDER;
                Location::Default { legacy: base.join(name.legacy), current: base.join(name.current()) }
            }
        };
        let settled = settle(location(config_dir, "XDG_CONFIG_HOME", ".config"), location(data_dir, "XDG_DATA_HOME", ".local/share"), other_instance);
        let line = settled.summary();
        return (Folders { state_dir: settled.state_dir, app_dir, data_dir: settled.data_dir }, Some(line));
    }
    let state_dir = config_dir.unwrap_or_else(|| app_dir.clone());
    // Windows keeps the settings and models in the install folder. When the installer moved it
    // from VRCT-VOX to ASTAROT it left a file naming the old folder (ADR-014, 2.5): the paths
    // saved under the old folder are rewritten here, before anything reads the settings.
    let line = check_installer_move
        .then(|| astarot_core::storage::installer::take_installer_move(&app_dir, &state_dir))
        .flatten()
        .map(|taken| taken.summary());
    (Folders { state_dir, data_dir: app_dir.clone(), app_dir }, line)
}

fn environment(executable: &Path, version: String) -> Environment {
    let Folders { state_dir, app_dir, data_dir } = folders(executable);
    // The ONNX Runtime library first (the shipped CPU build, or the GPU build the user set up
    // for translation): the compute devices are its execution providers.
    astarot_core::shipped_libraries::use_libraries(&app_dir, &state_dir);
    // The CPU, the GPU provider of the library chosen, and the GPU builds set up that need a
    // restart.
    let compute_devices = astarot_core::controller::translation::compute_devices_for(&state_dir);
    Environment {
        version,
        state_dir,
        app_dir,
        data_dir,
        platform: Platform::current(),
        compute_devices,
        devices: None,
        websocket_token: None,
    }
}

/// The Rust core is the app's backend; the Python sidecar's local translation is gone with it,
/// so the core retires the CTranslate2 weights that backend downloaded (decision 5).
pub const CORE_IS_DEFAULT: bool = true;

/// One start at a time: a second one waits until the first has its run.
static STARTING: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// Starts a run for the UI session `session`. Its lines go to `lines`, its end to `exit`.
///
/// Async, so that neither waiting for a failed run to stop (up to `RETRY_STOP_LIMIT`) nor the
/// start itself holds up the main thread, which every window, the tray and the hotkeys need
/// (Issues #456, #561). The start runs on a blocking worker thread. What it does before the run's
/// own threads take over uses no COM and nothing tied to its thread: ONNX Runtime's environment
/// and its list of execution providers (the compute devices), the log, `config.json` and the key
/// store (DPAPI and the credential store). Audio devices (WASAPI) are listed later, on the run's
/// threads, which set up their own COM. The tests and the example programs have always started
/// runs from threads without COM.
#[tauri::command]
pub async fn backend_start(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    session: String,
    lines: Channel<String>,
    exit: Channel<i32>,
) -> Result<(), Code> {
    main_only(&window)?;
    let _starting = STARTING.lock().await;
    let host = app.state::<BackendHost>();
    let previous = host.session.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    let continue_logs = previous.is_some();
    if let Some((_, previous)) = previous {
        // The UI starts again only after a failed run; that run must not keep its ports, and its
        // last save must not overwrite the new run's settings, so its stop is waited for.
        tauri::async_runtime::spawn_blocking(move || {
            previous.kill_and_wait(RETRY_STOP_LIMIT);
        })
        .await
        .map_err(failed(Code::BackendStartFailed, ORIGIN, "stop_previous"))?;
    }
    let target = app.clone();
    // A start that panics answers as one that never reported back did on the main thread.
    tauri::async_runtime::spawn_blocking(move || start_run(&target, session, lines, exit, continue_logs))
        .await
        .unwrap_or_else(|error| Err(failed(Code::BackendStartFailed, ORIGIN, "start")(error)))
}

/// The start itself, on a blocking worker thread.
fn start_run(
    app: &tauri::AppHandle,
    session: String,
    lines: Channel<String>,
    exit: Channel<i32>,
    continue_logs: bool,
) -> Result<(), Code> {
    let executable = std::env::current_exe().map_err(failed(Code::BackendStartFailed, ORIGIN, "current_exe"))?;
    // Every line to the main window. The settings window hears the run through the shell's view
    // of it (ui_state).
    let sink = Sink {
        line: std::sync::Arc::new(move |line| {
            let _ = lines.send(line);
        }),
        exit: std::sync::Arc::new(move |code| {
            let _ = exit.send(code);
        }),
    };
    if cfg!(debug_assertions) {
        // A development build runs from the workspace's target/; the files a package ships in
        // `_internal` (build/speechcpp, the helper programs) are staged in the checkout's build/.
        // Before the environment, which looks for the ONNX Runtime library.
        astarot_core::resources::use_development_checkout(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    }
    let mut options = Options::new(environment(&executable, app.package_info().version.to_string()));
    // A run started again keeps the failed run's record in process.log.
    options.continue_logs = continue_logs;
    // The windows read the core's state through the shell's copy, which takes this run's changes
    // from now on, numbered after the last run's (ui_state, #1352).
    options.first_generation = app.state::<crate::ui_state::UiState>().begin_run(&session);
    options.ui_observer = Some(crate::ui_state::observer(app.clone(), session.clone()));
    options.services.translation.retire_legacy_weights = CORE_IS_DEFAULT;
    // The update endpoints use the update page's updater (app_update.rs; decision 20).
    options.services.software_updates = std::sync::Arc::new(crate::app_update::CoreUpdates::new(app.clone()));
    #[cfg(target_os = "linux")]
    {
        options.services.talk_ai.screen = std::sync::Arc::new(crate::portal_screencast::open_talk_screen);
    }
    // The VR panel's page, which the app hands over when it makes the page (#1491).
    let page: std::sync::Arc<dyn astarot_core::vr_overlay::surface::PanelSurface> = app.state::<crate::VrPanelPage>().0.clone();
    options.services.vr.panel_surface = Some(page);
    let backend = Backend::start(options, sink);
    let host = app.state::<BackendHost>();
    let id = session.clone();
    *host.session.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((session, backend));
    // After the session, so that the settings window can write to it at once.
    app.state::<crate::ui_state::UiState>().announce_run(&id);
    Ok(())
}

fn with_session<T>(host: &BackendHost, session: &str, action: impl FnOnce(&Backend) -> T) -> Result<T, Code> {
    let current = host.session.lock().unwrap();
    match current.as_ref() {
        Some((id, backend)) if id == session => Ok(action(backend)),
        _ => Err(Code::BackendSessionEnded),
    }
}

/// One request line of the session, from the main window or the settings window. The settings
/// window's lines are named its own here, whatever the page wrote, so the core answers them so and
/// each window tells its answers from the other's (#1236).
#[tauri::command]
pub fn backend_write<R: tauri::Runtime>(
    window: tauri::WebviewWindow<R>,
    host: tauri::State<'_, BackendHost>,
    session: String,
    line: String,
) -> Result<(), Code> {
    writer(&window)?;
    let line = stamp_line(window.label(), &line);
    with_session(&host, &session, |backend| backend.write_line(&line))
}

/// The request line with its origin set to `origin`. A line that is not a JSON object is left as
/// it is: the core answers it as one it cannot read.
fn with_origin(line: &str, origin: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(line) {
        Ok(serde_json::Value::Object(mut object)) => {
            object.insert("origin".into(), serde_json::Value::String(origin.into()));
            serde_json::Value::Object(object).to_string()
        }
        _ => line.to_string(),
    }
}

/// Ends the session's run, as killing the sidecar did.
#[tauri::command]
pub fn backend_kill<R: tauri::Runtime>(
    window: tauri::WebviewWindow<R>,
    host: tauri::State<'_, BackendHost>,
    session: String,
) -> Result<(), Code> {
    main_only(&window)?;
    let mut current = host.session.lock().unwrap();
    if let Some(backend) = take_matching(&mut current, &session) {
        backend.kill();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        BackendHost, Code, Folders, main_only_label, resolve_with, stamp_line, take_matching, with_origin,
        with_session, writer_label,
    };
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};

    /// A request line names its run. Before the main window has started one, or once it has been
    /// ended, the line is refused, and the page that wrote it hears that the run is over.
    #[test]
    fn a_request_for_a_run_that_is_not_there_is_refused() {
        let host = BackendHost::default();
        let written = with_session(&host, "0b3c9f2e", |_| unreachable!("there is no run to write to"));
        assert_eq!(written, Err::<(), _>(Code::BackendSessionEnded));
    }

    #[test]
    fn the_settings_windows_lines_are_named_its_own() {
        let named: Value = serde_json::from_str(&with_origin(r#"{"endpoint": "/get/data/ui_language"}"#, "settings")).unwrap();
        assert_eq!(named, json!({ "endpoint": "/get/data/ui_language", "origin": "settings" }));
        // Whatever the page wrote: it cannot pass as the VR panel's relay.
        let replaced: Value = serde_json::from_str(&with_origin(r#"{"endpoint": "/x", "origin": "vr_panel"}"#, "settings")).unwrap();
        assert_eq!(replaced["origin"], "settings");
        // A line the core cannot read stays as it is.
        assert_eq!(with_origin("not json", "settings"), "not json");
        assert_eq!(with_origin("[1]", "settings"), "[1]");
    }

    #[test]
    fn only_the_main_window_controls_the_run_and_the_settings_window_may_also_write() {
        assert_eq!(main_only_label("main"), Ok(()));
        for other in [crate::settings_window::LABEL, "quick_chat", "vr_panel", "Main", ""] {
            assert_eq!(main_only_label(other), Err(Code::BackendForbidden), "{other:?}");
        }
        assert_eq!(writer_label("main"), Ok(()));
        assert_eq!(writer_label(crate::settings_window::LABEL), Ok(()));
        for other in ["quick_chat", "vr_panel", crate::companion::PANEL, "Main", ""] {
            assert_eq!(writer_label(other), Err(Code::BackendForbidden), "{other:?}");
        }

        // Main window lines pass unchanged; settings window lines are stamped with its origin.
        let raw = r#"{"endpoint":"/get/data/ui_language"}"#;
        assert_eq!(stamp_line("main", raw), raw);
        let from_settings: Value = serde_json::from_str(&stamp_line(crate::settings_window::LABEL, raw)).unwrap();
        assert_eq!(from_settings, json!({ "endpoint": "/get/data/ui_language", "origin": "settings" }));
    }

    #[test]
    fn a_kill_ends_only_the_matching_session() {
        let mut empty: Option<(String, &str)> = None;
        assert_eq!(take_matching(&mut empty, "s1"), None);
        assert_eq!(empty, None);

        let mut running = Some(("s1".to_string(), "active"));
        assert_eq!(take_matching(&mut running, "s0"), None);
        assert_eq!(running, Some(("s1".to_string(), "active")));
        assert_eq!(take_matching(&mut running, "s1"), Some("active"));
        assert_eq!(running, None);
    }

    #[test]
    fn resolve_places_portable_folders_beside_the_binary_or_in_the_configured_dir() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("astarot");
        let run = |exe: &Path, config: Option<PathBuf>, installer: bool| {
            #[cfg(target_os = "linux")]
            {
                resolve_with(exe, config, false, None, |_| None, || unreachable!(), installer)
            }
            #[cfg(not(target_os = "linux"))]
            {
                resolve_with(exe, config, installer)
            }
        };

        let (folders, summary) = run(&exe, None, false);
        assert_eq!(folders, Folders { state_dir: dir.path().into(), app_dir: dir.path().into(), data_dir: dir.path().into() });
        assert_eq!(summary, None);

        let custom = dir.path().join("custom-state");
        let (folders, summary) = run(&exe, Some(custom.clone()), false);
        assert_eq!(folders, Folders { state_dir: custom, app_dir: dir.path().into(), data_dir: dir.path().into() });
        assert_eq!(summary, None);

        // An executable path without a parent falls back to `.`.
        let (folders, _) = run(Path::new(""), None, false);
        assert_eq!(folders.app_dir, PathBuf::from("."));

        // With installer-move checking enabled: nothing when no marker exists, a summary when one does.
        let (_, summary) = run(&exe, None, true);
        assert_eq!(summary, None);
        let old = dir.path().join("old-install");
        std::fs::write(dir.path().join(astarot_core::storage::installer::MOVED_FROM), old.to_string_lossy().as_bytes()).unwrap();
        let (_, summary) = run(&exe, None, true);
        assert_eq!(summary.as_deref(), Some("installer_move=unchanged"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn resolve_uses_given_or_xdg_folders_in_a_linux_bundle() {
        use astarot_core::storage::linux::Others;
        use std::ffi::OsString;

        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("bin").join("astarot");
        let home = dir.path().join("home");
        let xdg_cfg = dir.path().join("xdg-cfg");
        let xdg_data = dir.path().join("xdg-data");

        // Explicit CONFIG_DIR / DATA_DIR are used as given.
        let given_cfg = dir.path().join("given-cfg");
        let given_data = dir.path().join("given-data");
        let (folders, summary) = resolve_with(&exe, Some(given_cfg.clone()), true, Some(given_data.clone()), |_| None, || Others::None, false);
        assert_eq!(folders, Folders { state_dir: given_cfg, app_dir: dir.path().join("bin"), data_dir: given_data });
        assert!(summary.is_some());

        // Absolute XDG paths place the folders under the new app name.
        let name = astarot_app_identity::LINUX_FOLDER.current();
        let (folders, summary) = resolve_with(
            &exe,
            None,
            true,
            None,
            |var| match var {
                "HOME" => Some(OsString::from(&home)),
                "XDG_CONFIG_HOME" => Some(OsString::from(&xdg_cfg)),
                "XDG_DATA_HOME" => Some(OsString::from(&xdg_data)),
                _ => None,
            },
            || Others::None,
            false,
        );
        assert_eq!(folders.state_dir, xdg_cfg.join(name));
        assert_eq!(folders.data_dir, xdg_data.join(name));
        assert!(summary.is_some());

        // Relative XDG paths are ignored per XDG spec and fall back to $HOME/.config and $HOME/.local/share.
        let (folders, summary) = resolve_with(
            &exe,
            None,
            true,
            None,
            |var| match var {
                "HOME" => Some(OsString::from(&home)),
                "XDG_CONFIG_HOME" => Some(OsString::from("relative/cfg")),
                "XDG_DATA_HOME" => Some(OsString::from("relative/data")),
                _ => None,
            },
            || Others::None,
            false,
        );
        assert_eq!(folders.state_dir, home.join(".config").join(name));
        assert_eq!(folders.data_dir, home.join(".local/share").join(name));
        assert!(summary.is_some());
    }

    #[cfg(not(windows))]
    #[test]
    fn backend_commands_check_the_window_and_handle_an_idle_host() {
        use super::{backend_kill, backend_write};
        use tauri::Manager;

        let app = crate::ui_state::mock::app("{}");
        app.manage(BackendHost::default());
        let main = crate::webview_environment::window(&app, "main", tauri::WebviewUrl::default()).build().unwrap();
        let settings = crate::webview_environment::window(&app, crate::settings_window::LABEL, tauri::WebviewUrl::default()).build().unwrap();
        let chat = crate::webview_environment::window(&app, "quick_chat", tauri::WebviewUrl::default()).build().unwrap();

        assert_eq!(backend_write(chat.clone(), app.state::<BackendHost>(), "s1".into(), "{}".into()), Err(Code::BackendForbidden));
        assert_eq!(backend_write(main.clone(), app.state::<BackendHost>(), "s1".into(), "{}".into()), Err(Code::BackendSessionEnded));
        assert_eq!(backend_write(settings.clone(), app.state::<BackendHost>(), "s1".into(), "{}".into()), Err(Code::BackendSessionEnded));

        assert_eq!(backend_kill(settings, app.state::<BackendHost>(), "s1".into()), Err(Code::BackendForbidden));
        assert_eq!(backend_kill(chat, app.state::<BackendHost>(), "s1".into()), Err(Code::BackendForbidden));
        assert_eq!(backend_kill(main, app.state::<BackendHost>(), "s1".into()), Ok(()));
    }
}
