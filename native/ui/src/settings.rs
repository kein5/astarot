//! Representative Settings screen built on CPUI and `segal-cpui`.
//!
//! Reads and writes real settings directly through `astarot_core::config::Config` in-process
//! (no WebView IPC or JSON line protocol). Layout is based on the 860×640 PoC
//! settings prototype while keeping every control backed by real persisted settings.

mod avatar;
mod labels;
mod focused_text;
mod place_saver;
mod presses;
mod quick_chat_window;
mod recovery;
mod saving;
mod sidebar_dialog;
pub(crate) use sidebar_dialog::SIDEBAR_DIALOG;
use sidebar_dialog::{SidebarDialog, show_sidebar_dialog};
pub(crate) mod stop_question;
pub(crate) mod talk_ai;
mod tray;

pub use tray::tray_labels;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use astarot_core::config::secrets::SECRET_SETTINGS;
use astarot_core::config::{ComputeDevice, Config, SaveOutcome, SettingValue, keys, schema};
use astarot_core::controller::audio_devices::Source as MicSource;
use astarot_core::controller::live::transport::LiveIpcHost;
use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::GraphNode;
use astarot_core::controller::messages::plan::node_values::voices_of;
use astarot_core::controller::messages::plan::runtimes::SettingsEngines;
use astarot_i18n::keys::config_page::common::compute_device as compute_text;
use astarot_i18n::keys::config_page::common::restart_offer as restart_text;
use astarot_i18n::keys::config_page::translation::llm_translation_instructions::errors as instructions_error;
use astarot_i18n::keys::config_page::advanced_settings as telemetry_text;
use astarot_i18n::keys::cpui::settings as text;
use astarot_i18n::keys::virtual_mic::entry as virtual_mic_text;
use astarot_i18n::keys::model_downloads as model_text;
use astarot_i18n::keys::vc_runtime as runtime_text;
use astarot_i18n::keys::{common_error, config_page, main_page, studio, voice_ui};
use astarot_i18n::{Key, tr};
use astarot_platform::{
    AppCommand, ChromeButton, ChromeInput, ChromeMetrics, ChromeWaker, HotkeyError,
    LiveCliUiCommand, Platform, TalkAction, TrayLabels, TrayVoice, WindowRect,
};
use cpui::{Align, App, AppControl, Appearance, FontWeight, Rect, Response, Style, Ui, Waker, Window};
use segal_cpui::{
    FontConfig, FontStrategy, PRESET_JAPANESE_FAMILIES, PackagedFont, ReadoutTone, SegalTheme, SwitchOptions,
    TitleBarActions, TitleBarButton, TitleBarConfig, TitleBarLabels, TitleBarMetrics, TitleBarPointer,
    TitleBarState, TrailingControl, UI_SCALING_MAX, UI_SCALING_MIN, chosen_family, danger_theme, group,
    packaged_font, scaled_switch, setting_group, setting_row_trailing, setting_row_trailing_with_lead, setting_row_with_focus, setting_toggle_row, lead_description,
    ToastPlacement, ToastTone, dialog, focus_when_shown, place_toasts, restart_offer, status_readout, window_border_color, window_frame,
};
use serde_json::Value;

use self::stop_question::AskedIn;
pub use self::stop_question::{CONFIRM_GUARD, CONFIRM_WINDOW};
use crate::bench::BenchHooks;
use crate::core_link::CoreLink;
use crate::feature_switches::{Block, Feature, FeatureSwitches, SwitchInputs};
use crate::hotkey_state::VisibilityPress;
use crate::model_downloads::ModelDownloads;
use crate::io_flow::{InputStarts, IoFlow, ProjectAction, Projects};
use crate::node_graph::{BarIo, EDGE, FOOT, LiveAudienceSummary, NodeGraphAction, NodeGraphContext, NodeGraphView};
use crate::language_settings::LanguageSettings;
use crate::live_cli::LiveUiBridge;
use crate::message_box::{MessageBox, SendRules};
use crate::notices::{CAPTION_WINDOW, MIC_WAIT, Notice, NoticeTone, Notices, caption_window_notice, mic_wait_notice, startup_failure_reason};
use crate::panel::{ChatView, ControlPanel, MessageView, PanelAction, PanelContext, PanelRefusal, WorkflowsView};
use crate::quick_chat::{QuickChat, QuickChatAction, QuickChatContext, QuickChatState, quick_chat_window};
use crate::about_page::AboutPage;
use crate::advanced_page::AdvancedPage;
use crate::appearance_page::AppearancePage;
use crate::device_page::{DevicePage, realtime_input_words};
use crate::avatar_controls::{AvatarControls, SwitchNow, Target};
use crate::experimental_page::ExperimentalPage;
use crate::hotkeys_page::HotkeysPage;
use crate::rvc_page::RvcPage;
use crate::saved_phrases_page::{PhraseSender, SavedPhrasesPage};
use crate::ocr_page::OcrPage;
use crate::transcription_page::TranscriptionPage;
use crate::tts_page::TtsPage;
use crate::translation_page::TranslationPage;
use crate::captions_page::CaptionsPage;
use crate::plugins_page::PluginsPage;
use crate::resources_page::{ResourcesAction, ResourcesPage};
use crate::updater_page::UpdaterPage;
use crate::vrchat_page::VrchatPage;
use crate::runtime_setup::RuntimeSetup;
use crate::realtime::{DesktopCaptionLook, RealtimeController, RealtimePhase, RealtimeSnapshot};
use crate::settings_frame::{FrameContext, FrameParts, MenuNews, PageId, PageUi, SettingsFrame, sections};
use crate::virtual_mic::{GuideAction, VirtualMic};
use crate::telemetry::Telemetry;
use crate::first_run::{self, FirstRun};
use crate::setup_progress::{SetupMonitor, SetupProgress, SetupStepId, Speaker};
use crate::voice_controls::{POLL_EVERY, StopPhase, VoiceControls, VoiceRefusal, VoiceState};

pub use labels::{
    compute_device_options, font_summary, format_save_failure_message, format_scaling_label, format_unreadable_backup_message,
    onto_ui_scaling_steps, packaged_font_label,
};
use labels::{build_compute_type_options, build_font_options, compute_device_key, format_config_value};
use place_saver::PlaceSaver;

/// How long the end of the app waits for the core to answer what was typed last.
const EXIT_SAVE_WAIT: Duration = Duration::from_secs(2);
/// How long the end of the app waits at most for a change of the settings pages that the core
/// has not answered yet. The core runs a few requests at a time, and drops what still waits when
/// it stops: a change queued behind checks of servers that take long is waited for this long.
const EXIT_QUEUED_SAVE_WAIT: Duration = Duration::from_secs(12);

/// Names of the window buttons, which are also their tooltips: the words of `studio.minimize`,
/// `studio.maximize`, `studio.close` and `studio.close_to_tray` in the locale files, shown in
/// the language of the UI.
pub const TITLE_BAR_MINIMIZE: Key = studio::MINIMIZE;
/// One name for both states of the button: its icon shows which one a press brings.
pub const TITLE_BAR_MAXIMIZE: Key = studio::MAXIMIZE;
pub const TITLE_BAR_CLOSE: Key = studio::CLOSE;
pub const TITLE_BAR_CLOSE_TO_TRAY: Key = studio::CLOSE_TO_TRAY;

/// The close button's name. `close_hides_to_tray` says what the button does here, so its
/// tooltip tells before the press.
pub fn title_bar_close_label(close_hides_to_tray: bool) -> Key {
    if close_hides_to_tray { TITLE_BAR_CLOSE_TO_TRAY } else { TITLE_BAR_CLOSE }
}

/// The radius Windows 11 rounds a window's corners with, in logical px.
const WINDOW_CORNER_RADIUS: f32 = 8.0;
/// The page's heading. The window is named in its title bar, so the heading names the page.
pub const PAGE_HEADING: Key = text::HEADING;

/// The Segal title bar of a window opened without the system's decorations.
struct TitleBarHost {
    title: String,
    state: TitleBarState,
    /// Lets the window chrome ask for a frame when the pointer moves over the window buttons.
    waker: Option<ChromeWaker>,
}

const UI_SCALING_SLIDER_MIN: u32 = UI_SCALING_MIN as u32;
const UI_SCALING_SLIDER_MAX: u32 = UI_SCALING_MAX as u32;
/// How far one step of the UI size slider goes, in percent.
const UI_SCALING_STEP: u32 = 10;
/// The UI size the app starts with, and the one "back to 100%" gives.
const UI_SCALING_DEFAULT: u32 = 100;

/// Thread-safe wake bridge for `Config::set_unreadable_backup_callback`. A save that fails or works
/// again wakes the UI by the core's own line, and its state is read from
/// `Config::persistence_status()`.
#[derive(Default)]
struct SaveCallbackState {
    waker: Option<Waker>,
    backup_notified: Option<PathBuf>,
}

/// Measured layout rectangles captured during the most recent frame (used by layout tests).
#[derive(Debug, Clone, Copy, Default)]
pub struct LayoutMetrics {
    /// Whether tight height / high scaling switched to a single unified root scroll container.
    pub unified_scroll: bool,
    /// Bounding rectangle of the scrollable settings body.
    pub body_rect: Rect,
    /// Bounding rectangle of the footer action & status container.
    pub footer_rect: Rect,
}

/// Snapshot of the settings currently displayed in [`SettingsApp`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsSnapshot {
    pub llm_instructions: String,
    pub font_family: String,
    pub ui_scaling: u32,
    pub foreground: bool,
    pub compute_device_key: String,
    pub compute_type: String,
    pub auto_clear_message_box: bool,
    pub show_resend_button: bool,
    pub check_software_updates: bool,
    pub save_count: u32,
    pub last_error: Option<String>,
}

/// Entry shown in the virtualized configuration overview list.
#[derive(Debug, Clone)]
struct ConfigRow {
    key: String,
    display: String,
}

/// Apply only a change the core saved. Both language selectors can lose their pending
/// requests when the core stops, and neither should have to undo a preview in that case.
pub fn apply_saved_language(ui: &mut Ui<'_>, config: &Config, applied: &mut String) -> bool {
    let saved: String = config.read(keys::UI_LANGUAGE);
    if saved == *applied {
        return false;
    }
    *applied = saved;
    astarot_i18n::switch_language(ui, applied);
    true
}

/// CPUI application hosting the representative ASTAROT Settings screen.
pub struct SettingsApp {
    config: Arc<Config>,
    platform: Platform,
    /// Shows the file and folder pickers queued for this window in `Platform::dialogs`.
    dialog_pump: crate::dialogs::DialogPump,
    focused_text: Option<focused_text::Draft>,
    theme: SegalTheme,
    font_config: FontConfig,
    appearance_initialized: bool,
    /// Whether the inbox of `Platform::commands` can wake this app yet.
    commands_waker_set: bool,
    /// The visibility hotkey: what it asked for and has not happened yet.
    visibility_hotkey: crate::hotkey_state::VisibilityToggle,
    /// What the translation and reading-aloud hotkeys last asked for, until the core answers.
    language_hotkey: crate::core_link::RequestSlot,
    group_stop: Option<(crate::core_link::project::ProjectStop, Instant)>,
    translation_hotkey: crate::hotkey_state::PendingSwitch,
    tts_hotkey: crate::hotkey_state::PendingSwitch,
    /// What the main window opens with, kept to open it again after it closed to the tray.
    main_window_options: Option<cpui::Options>,
    /// Whether the main window closed and the app stays in the tray.
    closed_to_tray: bool,
    /// The window was hidden in the tray by its host, and not shown again yet.
    hidden_in_tray: bool,
    /// Whether the main window is minimized, as CPUI tells at each turn of the app. Its pages
    /// are not seen meanwhile.
    main_minimized: bool,
    /// Whether the main window had keyboard focus on its last frame. On Wayland `is_window_minimized`
    /// is always false, so focus loss also resumes paused hotkeys once any pending save completes.
    main_focused: bool,
    talk_indicator: talk_ai::Indicator,
    avatar: avatar::Avatar,
    /// The main window, drawn with the keyboard while still read as minimized, has woken the
    /// app once since it was minimized.
    restore_woken: bool,
    close_config_on_exit: bool,
    place_saver: Mutex<PlaceSaver>,
    bench: BenchHooks,
    title_bar: Option<TitleBarHost>,

    // Editable fields synchronized with `astarot_core::config::Config`.
    llm_instructions: String,
    persisted_llm_instructions: String,
    /// The instructions that were saved when the text in the field was first changed; None`n    /// while the field holds no change of its own.
    llm_instructions_edit_base: Option<String>,
    /// Whether the instructions' field had keyboard focus in the last frame: leaving it saves.
    llm_instructions_focused: bool,
    /// What the last frame asked for the instructions' field.
    llm_instructions_request: Option<FieldRequest>,
    /// What is wrong with the instructions typed, said under the field until they change.
    llm_instructions_problem: Option<String>,
    compute_devices: Vec<ComputeDevice>,
    compute_device_options: Vec<(String, String)>,
    selected_compute_device_key: String,
    persisted_compute_device_key: String,
    compute_type: String,
    persisted_compute_type: String,
    compute_type_options: Vec<(String, String)>,
    font_family: String,
    persisted_font_family: String,
    /// The font chosen when the app started: the one it draws with until it starts again.
    startup_font_family: String,
    font_options: Vec<(String, String)>,
    ui_scaling: u32,
    persisted_ui_scaling: u32,
    /// Whether the pointer holds the UI size slider. The size chosen while it does is saved and
    /// applied once the slider is let go, so the screen does not change size under the pointer.
    ui_scaling_held: bool,
    /// The row of the UI size has just applied a new size, which moves the row on the page.
    ui_scaling_applied: bool,
    foreground: bool,
    auto_clear_message_box: bool,
    show_resend_button: bool,
    check_software_updates: bool,

    // Diagnostics & virtualized setting list state.
    save_state: Arc<Mutex<SaveCallbackState>>,
    active_save_failure: Option<String>,
    pending_rows: std::collections::BTreeSet<&'static str>,
    unreadable_backup: Option<PathBuf>,
    save_count: u32,
    status_tone: ReadoutTone,
    status_message: String,
    last_error: Option<String>,
    prev_unified_scroll: Option<bool>,
    last_layout: Option<LayoutMetrics>,
    selected_row: Option<usize>,
    config_rows: Vec<ConfigRow>,
    /// Whether the developer tools are drawn: the list of every core setting, and the buttons
    /// that save now and read the settings again.
    developer_tools: bool,

    // Optional in-process realtime audio pipeline controller (mic -> ASR -> translation -> TTS/OSC/Caption).
    realtime: Option<Arc<RealtimeController>>,
    /// The microphones offered, as (id or name, shown name).
    realtime_mic_options: Vec<(String, String)>,
    /// The microphone the select shows, and the one the core has.
    selected_mic: String,
    persisted_mic: String,
    /// Whether the microphone follows the system's default: the switch, and what the core has.
    auto_mic_select: bool,
    persisted_auto_mic_select: bool,
    realtime_translation: bool,
    realtime_chatbox: bool,
    realtime_tts: bool,
    realtime_caption_overlay: bool,

    // Optional link to the running core: its numbered state and its endpoints, for the screens.
    core_link: Option<Arc<CoreLink>>,
    /// Live CLI IPC host and UI notification bridge (ADR-029).
    live_host: Option<Arc<LiveIpcHost>>,
    live_ui: Option<Arc<LiveUiBridge>>,

    /// The menu of pages, the search and the page open now. It knows nothing of this window.
    frame: SettingsFrame,

    /// The virtual microphone guide: whether a virtual cable is found, and its test sound.
    virtual_mic: VirtualMic,
    /// The one-time notice about usage data, and the setting that changes the choice.
    telemetry: Telemetry,
    /// The first-run setup, over the settings while it is open.
    first_run: FirstRun,
    /// Page-independent onboarding progress monitor (reads core `feature_readiness` and 5 s VRChat presence).
    setup_monitor: SetupMonitor,
    /// The app ends at the end of this frame.
    ending: Option<Ending>,
    stop_question: Option<stop_question::StopQuestion>,
    /// The models offered for download, their review and consent, and the downloads that run.
    downloads: ModelDownloads,
    font_downloads: crate::font_downloads::FontDownloads,
    /// The models of one's own, under the model list.
    user_models: crate::user_models::UserModels,
    runtimes: RuntimeSetup,
    /// Stop speech and Mute, read and pressed the same way from the control panel, the tray
    /// menu and the hotkeys.
    voice: VoiceControls,
    /// What the tray menu was last told its voice items can do.
    tray: tray::Tray,
    /// The control panel's six feature switches.
    switches: FeatureSwitches,
    /// The control panel's message box.
    message: MessageBox,
    /// What the core says by itself: its refusals and failures, and how far its start-up is.
    notices: Notices,
    /// Feedback notices returned asynchronously from resident plugin action triggers (ADR-034).
    plugin_action_notices: Arc<std::sync::Mutex<Vec<Notice>>>,
    /// The last wait for the microphone to open that was said ([`FeatureSwitches::mic_open_wait`]).
    mic_wait_said: Option<String>,
    /// The last failure the control panel's toasts showed: its key and its words.
    failure_shown: Option<(String, String)>,
    /// What was last said to be wrong with the desktop captions' window, until it is over.
    caption_window_said: Option<Key>,
    /// The VRChat page of the settings.
    vrchat: VrchatPage,
    /// The "Captions and VR" page of the settings.
    captions: CaptionsPage,
    /// The Updater page of the settings, and what the check at start found.
    updater: UpdaterPage,
    /// The Resources page: live memory usage, safe-mode budget lines, and holds.
    resources: ResourcesPage,
    /// The Plugins page: registering, updating, inspecting and removing local plugins.
    plugins: PluginsPage,
    /// The "About ASTAROT" page of the settings.
    about: AboutPage,
    advanced: AdvancedPage,
    /// The Device page: the microphone, the speaker, their sensitivity and the voice's route.
    device: DevicePage,
    /// The Hotkeys page: it pauses the hotkeys while the window holds focus on it.
    hotkeys_page: HotkeysPage,
    /// The Chat reading (OCR) page: its status, its models and where it reads.
    talk_ai: crate::talk_ai_page::TalkAiPage,
    ocr: OcrPage,
    translation_page: TranslationPage,
    transcription_page: TranscriptionPage,
    glossary: crate::glossary::Editor,
    tts_page: TtsPage,
    /// The Voice changer (RVC) page.
    rvc: RvcPage,
    /// The Saved phrases page, and what sends a phrase for its hotkey and the control panel.
    saved_phrases: SavedPhrasesPage,
    phrase_sender: PhraseSender,
    /// The hotkey actions bound last, which change with the Saved phrases feature.
    served_bound: Vec<&'static str>,
    /// The Experimental features page, with the avatar link's parts and names.
    experimental: ExperimentalPage,
    /// What the avatar's toggles asked of the switches and the languages.
    avatar_controls: AvatarControls,
    /// The language choices were asked to be read again for the languages an avatar's toggles
    /// asked for, by how many had been asked for then: a later ask reads them again.
    avatar_language_read: Option<u64>,
    /// The page of the settings a row of the page shown asked to open: opened once the frame
    /// has drawn the page.
    page_to_open: Option<PageId>,
    /// The rows of the Appearance page the core keeps, and the font of the headset's captions.
    appearance: AppearancePage,
    /// The saved theme the screen is drawn with: another one saved is taken at the next frame.
    applied_theme: astarot_core::config::Theme,
    /// The saved UI language last applied: another one saved switches the screen at once.
    applied_language: String,
    /// The last stop of the speech told in the bottom bar (`VoiceState::stops`).
    stop_announced: Option<u64>,
    /// The refusal of a press of the voice's controls told there.
    voice_refusal_told: Option<VoiceRefusal>,
    /// The control panel's language settings.
    languages: LanguageSettings,
    io_flow: IoFlow,
    /// Whether the main window currently shows the C-plan node graph canvas instead of Common settings.
    graph_workspace: bool,
    sidebar_dialog: Option<SidebarDialog>,
    /// The C-plan node graph canvas workspace.
    node_graph: NodeGraphView,
    recovery: Option<Box<recovery::Recovery>>,
    /// The inputs that wait for the core's answers since a workflow was turned on.
    input_starts: Option<InputStarts>,
    project_epoch: u64,
    /// Whether the notice of a start-up that failed was shown, and put away, in this run.
    startup_failure_shown: bool,
    startup_failure_closed: bool,
    /// Wakes the app once a second while it has a tray icon, so the tray menu follows the voice
    /// also while no window draws.
    voice_clock: Option<VoiceClock>,
    model_wake: Option<mpsc::Sender<Instant>>,
    /// The control panel's screen, drawn in a window of its own ([control_panel_window]).
    panel: ControlPanel,
    /// The settings that the panel changes by itself: whether messages go to VRChat.
    panel_writes: crate::setting_rows::Writes,
    /// The theme the control panel's window was last given; none while it is closed.
    panel_theme: Option<cpui::Theme>,
    /// When the control panel last drew a frame. While it is open and shown it draws at least
    /// once a second, to read the voice's state.
    panel_drawn: Option<Instant>,
    /// Whether each window was last told to stay above the others (`ENABLE_FOREGROUND`): the
    /// main window, and the control panel, none while it is closed. A window is told again only
    /// when the setting has changed since, whichever screen changed it.
    main_on_top: Option<bool>,
    panel_on_top: Option<bool>,
    /// The Quick Chat window's screen, its own message (apart from the control panel's), the
    /// theme its window was last given, and when its message was sent.
    quick_chat: QuickChat,
    quick_message: MessageBox,
    quick_chat_theme: Option<cpui::Theme>,
    quick_sent_at: Option<Instant>,
    /// The main window closed for good: the app ends, whatever other window is open.
    ended: bool,
}

/// The control panel's window.
pub fn control_panel_window() -> Window {
    Window::named("control_panel")
}

/// How long a notice stays that does not stay until it is closed, as in the shipping app.
const NOTICE_STAYS: Duration = Duration::from_secs(5);
/// The key of the notice of what became of the way back from a stop.
const RECOVERY_NOTICE: &str = "graph_recovery";
/// The change of whether messages go to VRChat, asked for on the panel.
const PANEL_CHAT: &str = "panel.chat";
/// How long after its last frame the control panel still counts as showing its notices.
const PANEL_SHOWS_FOR: Duration = Duration::from_secs(2);
const STARTUP_FAILURE_DIALOG: &str = "startup-failure";

/// The control panel's size when it opens and the smallest it gets, in logical px.
pub const CONTROL_PANEL_SIZE: (f32, f32) = (340.0, 520.0);
const CONTROL_PANEL_MIN_SIZE: (f32, f32) = (280.0, 240.0);
/// How far the control panel's content stays from the right and the bottom edge of the work
/// area, in logical px: a gap of 12, and the system's border and title bar, which the size leaves
/// out.
const CONTROL_PANEL_GAP: (f32, f32) = (28.0, 60.0);

/// One timer for the in-flight model jobs. A minimized window may never repaint.
/// Earlier deadlines win, so unrelated events cannot postpone a pending poll.
fn model_timer(waker: Waker) -> Option<mpsc::Sender<Instant>> {
    let (send, receive) = mpsc::channel::<Instant>();
    std::thread::Builder::new().name("astarot-model-wake".into()).spawn(move || {
        while let Ok(mut deadline) = receive.recv() {
            loop {
                match receive.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(next) => deadline = deadline.min(next),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        waker.wake();
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    }).ok()?;
    Some(send)
}

/// Wakes the app every [POLL_EVERY] from a thread of its own, until dropped or stopped.
struct VoiceClock {
    stopped: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl VoiceClock {
    fn start(wake: impl Fn() + Send + 'static) -> Option<Self> {
        let stopped = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&stopped);
        let thread = std::thread::Builder::new()
            .name("astarot-voice-clock".into())
            .spawn(move || {
                while !seen.load(Ordering::SeqCst) {
                    std::thread::park_timeout(POLL_EVERY);
                    if !seen.load(Ordering::SeqCst) {
                        wake();
                    }
                }
            })
            .ok()?;
        Some(Self { stopped, thread: Some(thread) })
    }

    /// Stops the waking. Does not wait for the thread, which ends on its own.
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

impl Drop for VoiceClock {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn names_mic(name: &str) -> bool {
    !name.trim().is_empty() && name != NO_MIC_DEVICE
}

/// What the core lists and names as the chosen microphone when there is none (`NO_DEVICE` in
/// `astarot-audio-routing`; the default of `SELECTED_MIC_DEVICE`).
const NO_MIC_DEVICE: &str = "NoDevice";

/// How the app ends once the frame is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Quit,
    Restart,
}

/// What a field that saves by itself asks for in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldRequest {
    /// Enter: save what the field shows.
    Save,
    /// Keyboard focus leaving the field: save what was typed in it, if anything was.
    Leave,
    /// Escape: put the saved text back.
    Revert,
}

#[derive(Default)]
struct RealtimeActions {
    start_mic: bool,
    open_mic_model: bool,
    stop_mic: bool,
    refresh_mics: bool,
    translation_toggled: bool,
    chatbox_toggled: bool,
    tts_toggled: bool,
    caption_overlay_toggled: bool,
    open_page: Option<PageId>,
}

impl SettingsApp {
    /// Creates the Settings screen wired directly to `config` and `platform`.
    pub fn new(config: Arc<Config>, platform: Platform, font_config: FontConfig) -> Self {
        let reduced_motion = platform.accessibility.prefers_reduced_motion();
        // The theme drawn with, and the saved value it was made from: a later change is
        // compared with this one, also before the first frame.
        let (theme, applied_theme) = theme_and_saved(&config, reduced_motion);

        let save_state = Arc::new(Mutex::new(SaveCallbackState::default()));
        {
            let on_backup_state = Arc::clone(&save_state);
            config.set_unreadable_backup_callback(Arc::new(move |backup_path| {
                let waker = on_backup_state.lock().ok().and_then(|mut guard| {
                    guard.backup_notified = Some(backup_path.to_path_buf());
                    guard.waker.clone()
                });
                if let Some(waker) = waker {
                    waker.wake();
                }
            }));
        }

        let applied_language = config.read(keys::UI_LANGUAGE);
        let mut node_graph = NodeGraphView::new();
        node_graph.settings.trimasel.data = Some(config.environment().data_dir.clone());

        let mut app = Self {
            font_downloads: crate::font_downloads::FontDownloads::new(&config.environment().data_dir),
            config,
            platform,
            dialog_pump: crate::dialogs::DialogPump::default(),
            focused_text: None,
            theme,
            font_config,
            appearance_initialized: false,
            commands_waker_set: false,
            visibility_hotkey: Default::default(),
            language_hotkey: Default::default(),
            group_stop: None,
            translation_hotkey: Default::default(),
            tts_hotkey: Default::default(),
            main_window_options: None,
            closed_to_tray: false,
            hidden_in_tray: false,
            main_minimized: false,
            main_focused: false,
            talk_indicator: Default::default(),
            avatar: Default::default(),
            restore_woken: false,
            close_config_on_exit: true,
            place_saver: Mutex::new(PlaceSaver::default()),
            bench: BenchHooks::from_env(),
            title_bar: None,
            llm_instructions: String::new(),
            persisted_llm_instructions: String::new(),
            llm_instructions_edit_base: None,
            llm_instructions_focused: false,
            llm_instructions_request: None,
            llm_instructions_problem: None,
            compute_devices: Vec::new(),
            compute_device_options: Vec::new(),
            selected_compute_device_key: String::new(),
            persisted_compute_device_key: String::new(),
            compute_type: String::new(),
            persisted_compute_type: String::new(),
            compute_type_options: Vec::new(),
            font_family: String::new(),
            persisted_font_family: String::new(),
            startup_font_family: String::new(),
            font_options: Vec::new(),
            ui_scaling: 100,
            persisted_ui_scaling: 100,
            ui_scaling_held: false,
            ui_scaling_applied: false,
            foreground: false,
            auto_clear_message_box: true,
            show_resend_button: false,
            check_software_updates: true,
            save_state,
            active_save_failure: None,
            pending_rows: Default::default(),
            unreadable_backup: None,
            save_count: 0,
            status_tone: ReadoutTone::Info,
            status_message: String::new(),
            last_error: None,
            prev_unified_scroll: None,
            last_layout: None,
            selected_row: None,
            config_rows: Vec::new(),
            developer_tools: false,
            realtime: None,
            realtime_mic_options: Vec::new(),
            selected_mic: String::new(),
            persisted_mic: String::new(),
            auto_mic_select: true,
            persisted_auto_mic_select: true,
            realtime_translation: false,
            realtime_chatbox: false,
            realtime_tts: false,
            realtime_caption_overlay: false,
            core_link: None,
            live_host: None,
            live_ui: None,
            frame: {
                let mut frame = SettingsFrame::new();
                // Without the realtime controller there are no desktop captions either: the
                // search leaves their rows out before the first frame too.
                frame.set_absent_sections(&[sections::VOICE_ROUTE, sections::VIRTUAL_MIC, sections::VR_DESKTOP, sections::VR_DESKTOP_LOOK]);
                frame
            },
            virtual_mic: {
                // The text to speech page chooses the output device: the guide leads there.
                let mut virtual_mic = VirtualMic::new();
                virtual_mic.offer_output_setting(true);
                virtual_mic
            },
            telemetry: Telemetry::new(),
            first_run: FirstRun::new(),
            setup_monitor: SetupMonitor::new(),
            ending: None,
            stop_question: None,
            downloads: ModelDownloads::new().with_proposal_key(crate::bundled_asr_proposal::DOWNLOADS_DIALOG_KEY),
            user_models: crate::user_models::UserModels::new(),
            runtimes: RuntimeSetup::new(),
            voice: VoiceControls::new(),
            tray: Default::default(),
            switches: FeatureSwitches::new(),
            message: MessageBox::new(),
            notices: Notices::new(),
            plugin_action_notices: Arc::new(std::sync::Mutex::new(Vec::new())),
            mic_wait_said: None,
            failure_shown: None,
            caption_window_said: None,
            vrchat: {
                // The advanced page sets where OSC is sent, and chat reading has a page of its
                // own: the VRChat page shows the way to both.
                let mut vrchat = VrchatPage::new();
                vrchat.offer_way_to(PageId::AdvancedSettings, true);
                vrchat.offer_way_to(PageId::Ocr, true);
                vrchat.offer_way_to(PageId::Tts, true);
                vrchat
            },
            captions: CaptionsPage::new(),
            updater: UpdaterPage::new(),
            resources: ResourcesPage::new(),
            plugins: PluginsPage::new(),
            about: AboutPage::new(),
            advanced: AdvancedPage::new(),
            device: DevicePage::new(),
            hotkeys_page: HotkeysPage::new(),
            talk_ai: Default::default(),
            ocr: OcrPage::new(),
            translation_page: TranslationPage::new(),
            transcription_page: TranscriptionPage::new(),
            glossary: Default::default(),
            tts_page: TtsPage::new(),
            rvc: RvcPage::new(),
            saved_phrases: SavedPhrasesPage::new(),
            phrase_sender: PhraseSender::new(),
            served_bound: Vec::new(),
            experimental: ExperimentalPage::new(),
            avatar_controls: AvatarControls::new(),
            avatar_language_read: None,
            page_to_open: None,
            appearance: AppearancePage::new(),
            applied_theme,
            applied_language,
            stop_announced: None,
            voice_refusal_told: None,
            languages: LanguageSettings::new(),
            io_flow: IoFlow::new(),
            graph_workspace: false,
            sidebar_dialog: None,
            node_graph,
            recovery: None,
            input_starts: None,
            project_epoch: 0,
            startup_failure_shown: false,
            startup_failure_closed: false,
            voice_clock: None,
            model_wake: None,
            panel: ControlPanel::new(),
            panel_writes: crate::setting_rows::Writes::new(),
            panel_theme: None,
            panel_drawn: None,
            main_on_top: None,
            panel_on_top: None,
            quick_chat: QuickChat::new(),
            quick_message: MessageBox::new(),
            quick_chat_theme: None,
            quick_sent_at: None,
            ended: false,
        };
        if crate::advanced_page::take_folder_interruption(&app.config.path()) {
            app.notices.add(Notice {
                tone: NoticeTone::Warning,
                text: astarot_i18n::keys::cpui::LOG_FOLDER_INTERRUPTED.to_string(),
                key: "log_folder_interrupted".into(),
                sticky: true,
                replaces: None,
            });
        }
        app.sync_from_config();
        app.startup_font_family = app.persisted_font_family.clone();
        let font = font_summary(&app.font_config);
        app.status_message = if app.theme.motion.reduced {
            tr!(text::status::LOADED_MOTION_REDUCED, font = font).to_string()
        } else {
            tr!(text::status::LOADED_MOTION_FULL, font = font).to_string()
        };
        app.poll_persistence_status();
        app
    }

    /// Controls whether the main window opens on the C-plan node graph canvas workspace.
    #[must_use]
    pub fn with_graph_workspace(mut self, enabled: bool) -> Self {
        self.graph_workspace = enabled;
        self
    }

    /// Switches the main window to the C-plan node graph canvas workspace.
    pub fn open_graph_workspace(&mut self) {
        self.sidebar_dialog = None;
        self.graph_workspace = true;
    }

    /// Switches the main window to Common settings (`SettingsFrame`), once unsaved edits of the
    /// open workflow are decided about.
    pub fn open_common_settings(&mut self) {
        self.leave_graph_for(None);
    }

    fn leave_graph_for(&mut self, page: Option<PageId>) {
        if self.may_leave_workflow(NodeGraphAction::OpenCommonSettings(page)) {
            self.graph_workspace = false;
            if let Some(page) = page {
                self.frame.follow_link(page);
            }
        }
    }

    /// Whether `step` can be taken now. With unsaved edits the graph asks what to do with them,
    /// and hands `step` back from its frame if the user goes on.
    fn may_leave_workflow(&mut self, step: NodeGraphAction) -> bool {
        let ends = matches!(step, NodeGraphAction::Quit | NodeGraphAction::Restart);
        let now = self.node_graph.may_leave(step);
        // The question is the graph's to draw.
        self.graph_workspace |= !now;
        if ends {
            // One question at a time: the end of the app stops everything too.
            self.drop_stop_question(AskedIn::Main);
        }
        now
    }

    /// Whether the main window is currently displaying the node graph canvas workspace.
    pub fn is_graph_workspace(&self) -> bool {
        self.graph_workspace
    }

    /// Read-only access to the node graph workspace (used by tests and layout checks).
    pub fn node_graph(&self) -> &NodeGraphView {
        &self.node_graph
    }

    /// Mutable access to the node graph workspace (used by tests).
    pub fn node_graph_mut(&mut self) -> &mut NodeGraphView {
        &mut self.node_graph
    }

    /// Controls whether `Config::close` is invoked on window close (disable in tests that keep
    /// using the shared `Arc<Config>` after driving frames).
    #[must_use]
    pub fn with_close_config_on_exit(mut self, close: bool) -> Self {
        self.close_config_on_exit = close;
        self
    }

    /// Says, once the window shows, that the update the last run installed when it ended could
    /// not be put in place, and that this run is the version that ran before. It stays until it
    /// is closed.
    #[must_use]
    pub fn with_update_not_installed(mut self) -> Self {
        self.notices.add(Notice {
            tone: NoticeTone::Failed,
            text: tr!(text::updater::NOT_INSTALLED).to_string(),
            key: "update_not_installed".to_owned(),
            sticky: true,
            replaces: None,
        });
        self
    }

    /// Takes which saved hotkeys could not be bound at launch, to say so as for those bound later.
    #[must_use]
    pub fn with_unbound_hotkeys(mut self, failed: Vec<(String, HotkeyError)>) -> Self {
        self.hotkeys_page.could_not_bind(&self.config, failed);
        self
    }

    /// Disables opt-in benchmark environment hooks for deterministic unit/offscreen tests.
    #[must_use]
    pub fn with_bench_disabled(mut self) -> Self {
        self.bench = BenchHooks::disabled();
        self
    }

    /// Draws the developer tools under the settings: the list of every core setting with its
    /// saved value, and the buttons that save now and read the settings again. They help while
    /// the screens are being moved over; a user's screen is without them (`astarot-app` turns
    /// them on with `ASTAROT_CPUI_DEV_TOOLS=1`).
    #[must_use]
    pub fn with_developer_tools(mut self, shown: bool) -> Self {
        self.developer_tools = shown;
        self
    }

    /// Whether the developer tools are drawn. The scroll benchmark measures the list, so it
    /// brings them with it.
    pub fn shows_developer_tools(&self) -> bool {
        self.developer_tools || self.bench.measures_the_list()
    }

    /// Draws the Segal title bar titled `title` and the window's border, for a window opened
    /// without the system's decorations. What the bar needs from the OS goes through
    /// `Platform::chrome`.
    #[must_use]
    pub fn with_custom_title_bar(mut self, title: impl Into<String>) -> Self {
        self.title_bar = Some(TitleBarHost {
            title: title.into(),
            state: TitleBarState::default(),
            waker: None,
        });
        self
    }

    /// Gives the app what its main window opens with. Where no window host can hide the window
    /// (Linux), closing to the tray closes it, and the tray opens it again with these.
    #[must_use]
    pub fn with_main_window_options(mut self, options: cpui::Options) -> Self {
        self.main_window_options = Some(options);
        self
    }

    /// Whether the main window closed and the app stays in the tray.
    /// Whether the window is minimized: its pages are not seen. A minimized window may still
    /// draw, and the Hotkeys page then binds the hotkeys again, as when another page is shown.
    fn window_minimized(&self) -> bool {
        self.main_minimized
    }

    pub fn closed_to_tray(&self) -> bool {
        self.closed_to_tray
    }

    /// The main window is open: it is no longer closed to the tray. Told by the app's turn
    /// between frames when it sees the window. Not told from a frame: the frame that closes the
    /// window to the tray may be laid out once more before the window goes.
    pub fn main_window_is_open(&mut self) {
        self.closed_to_tray = false;
    }

    /// Whether closing the window keeps the app running in the tray: only where a tray icon is
    /// shown. Elsewhere closing quits.
    pub fn close_hides_to_tray(&self) -> bool {
        self.platform.tray.is_available()
    }

    /// Closes the window the one way there is: CPUI asks `close_requested`, as for Alt+F4 and the
    /// window menu.
    fn request_close(&mut self, ui: &mut Ui<'_>) {
        ui.request_close();
    }

    /// Tells the window chrome where the title bar is and returns what the pointer did on the
    /// window buttons.
    fn sync_window_chrome(&self, ui: &Ui<'_>, host: &mut TitleBarHost, theme: &SegalTheme) -> ChromeInput {
        let (window_width, _) = ui.window_size();
        let metrics = TitleBarMetrics::new(theme, window_width, ui.window_maximized(), ui.scale_factor());
        let waker = host.waker.get_or_insert_with(|| {
            let waker = ui.waker();
            Arc::new(move || waker.wake())
        });
        self.platform.chrome.sync(
            ChromeMetrics {
                bar_bottom: metrics.bar_bottom() + EDGE,
                button_width: metrics.button_width,
                frame_inset: metrics.frame_inset,
                scale_factor: ui.scale_factor(),
                frame_color: {
                    let color = window_border_color(theme, ui.window_focused());
                    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
                    (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
                },
            },
            waker,
        )
    }

    /// Attaches an in-process [`RealtimeController`] so the screen renders live microphone
    /// enumeration, start/stop controls, pipeline phase/error readouts, and output toggles.
    ///
    /// The controller's core is the screen's one core, as [`SettingsApp::with_core_link`] says of
    /// a link: it is attached only when that core holds the very `Config` this screen was made
    /// with. Make the screen with [`RealtimeController::config`]. Any other controller is left
    /// out, with its link: [`SettingsApp::realtime`] and [`SettingsApp::core_link`] stay as they
    /// were, and the screen neither shows nor stops that controller. The reference handed over
    /// is dropped here, so keep one: a controller nobody holds any more stops, as always.
    #[must_use]
    pub fn with_realtime(mut self, realtime: Arc<RealtimeController>) -> Self {
        if !Arc::ptr_eq(&self.config, realtime.link().backend().core().config()) {
            return self;
        }
        let snap = realtime.snapshot();
        self.sync_realtime_fields(&snap);
        self.font_downloads.connect(realtime.backend().core());
        self.core_link = Some(Arc::clone(realtime.link()));
        self.realtime = Some(realtime);
        self.sync_live_editor_state();
        // As each frame tells it: the desktop captions' rows only where this PC can show them.
        if snap.caption_overlay_available {
            self.frame.set_absent_sections(&[]);
        } else {
            self.frame.set_absent_sections(&[sections::VR_DESKTOP, sections::VR_DESKTOP_LOOK]);
        }
        self
    }

    /// Attaches the live CLI IPC host and UI notice bridge (ADR-029).
    #[must_use]
    pub fn with_live_cli(
        mut self,
        host: Arc<LiveIpcHost>,
        ui_bridge: Arc<LiveUiBridge>,
    ) -> Self {
        self.live_host = Some(host);
        self.live_ui = Some(ui_bridge);
        self.sync_live_editor_state();
        self
    }

    /// Pushes the UI graph editor's `(open_plan_id, dirty)` snapshot into `Core` so live CLI
    /// handlers can enforce `EditorDirty` without blocking on the UI thread (D5).
    pub fn sync_live_editor_state(&self) {
        if let Some(link) = &self.core_link {
            let core = link.backend().core();
            core.live().update_editor_state(
                Some(self.node_graph.current_plan_id()),
                self.node_graph.has_unsaved_changes(),
            );
        }
    }

    /// Re-mutes voice output immediately from the persistent live-unmute warning banner and
    /// dismisses the banner. Returns `true` when output was muted.
    pub fn trigger_live_banner_remute(&mut self) -> bool {
        let Some(link) = self.core_link.clone() else {
            return false;
        };
        let muted = link.backend().core().live_remute_output_as_user();
        self.read_voice();
        if let Some(bridge) = &self.live_ui {
            bridge.dismiss_unmute_banner();
        }
        muted
    }

    fn render_live_unmute_banner(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        let Some(notice) = self.live_ui.as_ref().and_then(|b| b.active_unmute_banner()) else {
            return;
        };
        let message = if notice.user_muted_before {
            astarot_i18n::keys::cpui::settings::advanced::LIVE_CLI_VOICE_UNMUTED_USER_MUTE.to_string()
        } else {
            astarot_i18n::keys::cpui::settings::advanced::LIVE_CLI_VOICE_UNMUTED.to_string()
        };
        let mut remute_clicked = false;
        let mut dismiss_clicked = false;
        ui.row()
            .w_fill()
            .items_center()
            .gap(theme.spacing.small)
            .px(theme.spacing.medium)
            .py(theme.spacing.xsmall)
            .bg(theme.palette.surface)
            .rounded(theme.radii.group)
            .children(|ui| {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={&message} />
                });
                let remute_label =
                    astarot_i18n::keys::cpui::settings::advanced::LIVE_CLI_REMUTE.to_string();
                if ui.button(&remute_label).small().clicked() {
                    remute_clicked = true;
                }
                let dismiss_label =
                    astarot_i18n::keys::cpui::settings::advanced::LIVE_CLI_DISMISS.to_string();
                if ui.button(&dismiss_label).small().outline().clicked() {
                    dismiss_clicked = true;
                }
            });
        if remute_clicked {
            self.trigger_live_banner_remute();
            ui.request_repaint();
        } else if dismiss_clicked {
            if let Some(bridge) = &self.live_ui {
                bridge.dismiss_unmute_banner();
            }
            ui.request_repaint();
        }
    }

    /// Returns the attached [`RealtimeController`], if any.
    pub fn realtime(&self) -> Option<&Arc<RealtimeController>> {
        self.realtime.as_ref()
    }

    /// Attaches the link to a running core, so the screens read the core's state and call its
    /// endpoints through it. [`SettingsApp::with_realtime`] attaches its controller's link itself;
    /// this is for a host that runs the core without the voice pipeline. Attaching sends nothing.
    ///
    /// The screen has one core: the one that holds the settings it edits, and the one it stops
    /// when it closes. So a link is attached only when
    ///
    /// - its core holds the very `Config` this screen was made with. Two `Config`s on one file
    ///   each write every setting they hold, so the one that saves last would take the other's
    ///   changes back. Make the screen with `link.backend().core().config()`.
    /// - no controller is attached, or the link is that controller's own.
    ///
    /// Any other link is left out, and [`SettingsApp::core_link`] stays as it was.
    #[must_use]
    pub fn with_core_link(mut self, link: Arc<CoreLink>) -> Self {
        let same_settings = Arc::ptr_eq(&self.config, link.backend().core().config());
        let same_core = self.realtime.as_ref().is_none_or(|realtime| Arc::ptr_eq(realtime.link(), &link));
        if same_settings && same_core {
            self.font_downloads.connect(link.backend().core());
            self.core_link = Some(link);
        }
        self
    }

    /// The VRChat page, for a test that shows the ways to other pages it does not offer yet.
    #[doc(hidden)]
    pub fn vrchat_page_mut(&mut self) -> &mut VrchatPage {
        &mut self.vrchat
    }

    /// The Saved phrases page, for tests that exercise core-refused writes against send gating.
    #[doc(hidden)]
    pub fn saved_phrases_page_mut(&mut self) -> &mut SavedPhrasesPage {
        &mut self.saved_phrases
    }

    /// Returns the attached [`CoreLink`], if any.
    pub fn core_link(&self) -> Option<&Arc<CoreLink>> {
        self.core_link.as_ref()
    }

    /// The frame of the settings: the page open now, the search and the folds.
    pub fn settings_frame(&self) -> &SettingsFrame {
        &self.frame
    }

    /// The frame of the settings, for opening a page or a setting from outside the screen.
    pub fn settings_frame_mut(&mut self) -> &mut SettingsFrame {
        &mut self.frame
    }

    fn sync_realtime_fields(&mut self, snap: &RealtimeSnapshot) {
        // The microphones, each once. The one in use is always among them, also when the system
        // no longer lists it, so the select can show it.
        let mut options: Vec<(String, String)> = Vec::with_capacity(snap.mic_options.len() + 1);
        for opt in &snap.mic_options {
            let key = if opt.id.is_empty() { opt.label.clone() } else { opt.id.clone() };
            if !key.is_empty() && key != NO_MIC_DEVICE && !options.iter().any(|(known, _)| known == &key) {
                options.push((key, opt.label.clone()));
            }
        }
        let active = if snap.selected_mic_id.is_empty() { snap.selected_mic_name.clone() } else { snap.selected_mic_id.clone() };
        // The core's word for "no microphone" is no microphone to offer or to show.
        let active = if active == NO_MIC_DEVICE { String::new() } else { active };
        let active = options
            .iter()
            .find(|(key, _)| astarot_core::controller::audio_devices::same_device_id(astarot_core::controller::audio_devices::Source::Mic, key, &active))
            .map_or(active, |(key, _)| key.clone());
        if !active.is_empty() && !options.iter().any(|(key, _)| key == &active) {
            let label = if snap.selected_mic_name.is_empty() { active.clone() } else { snap.selected_mic_name.clone() };
            options.push((active.clone(), label));
        }
        // A microphone picked here and not yet answered stays too, under the name it had: the
        // select would otherwise show nothing while the system no longer lists it.
        let asked = snap.mic_selection_pending || self.selected_mic != self.persisted_mic;
        if asked && !self.selected_mic.is_empty() && !options.iter().any(|(key, _)| key == &self.selected_mic) {
            let label = self
                .realtime_mic_options
                .iter()
                .find(|(key, _)| key == &self.selected_mic)
                .map_or_else(|| self.selected_mic.clone(), |(_, label)| label.clone());
            options.push((self.selected_mic.clone(), label));
        }
        if options.is_empty() {
            // A select needs something to show.
            options.push((String::new(), tr!(text::voice_route::NO_MICROPHONE).to_string()));
        }
        self.realtime_mic_options = options;
        // What the core has, unless the user's own change is still on its way to it.
        if !snap.mic_selection_pending {
            if self.selected_mic == self.persisted_mic {
                self.selected_mic = active.clone();
            }
            self.persisted_mic = active;
            if self.auto_mic_select == self.persisted_auto_mic_select {
                self.auto_mic_select = snap.auto_mic_select;
            }
            self.persisted_auto_mic_select = snap.auto_mic_select;
        }
        self.realtime_translation = snap.translation_enabled;
        self.realtime_chatbox = snap.send_to_chatbox;
        self.realtime_tts = snap.tts_enabled;
        // What a hotkey or the screen asked for has arrived once the core reports it.
        self.translation_hotkey.reported(snap.translation_enabled);
        self.tts_hotkey.reported(snap.tts_enabled);
        self.realtime_caption_overlay = snap.caption_overlay_enabled;
    }

    /// Before the core is stopped for the end of the app: what was typed into a field of the
    /// advanced page and not saved yet is saved, as when the page is left, and its answers are
    /// waited for.
    fn save_typed_before_exit(&mut self) {
        if self.close_config_on_exit {
            // What was typed on the pages and not saved yet is sent as on leaving them, and the
            // core's answers are waited for before it stops.
            let link = self.core_link.clone();
            self.device.left(&self.config, link.as_deref());
            self.appearance.left(&self.config, link.as_deref());
            self.talk_ai.left(link.as_deref());
            self.ocr.left(&self.config, link.as_deref());
            self.translation_page.left(&self.config, link.as_deref());
            self.transcription_page.left(&self.config, link.as_deref());
            self.tts_page.left(&self.config, link.as_deref());
            self.saved_phrases.left(&self.config, link.as_deref());
            self.experimental.left(&self.config, link.as_deref());
            self.rvc.left(&self.config, link.as_deref());
            self.advanced.left_at_exit(&self.config, link.as_deref(), EXIT_SAVE_WAIT);
            if let Some(link) = &link {
                let until = Instant::now() + EXIT_QUEUED_SAVE_WAIT;
                let mut folder_done = false;
                loop {
                    if !folder_done {
                        folder_done = !self.advanced.poll_folder_at_exit(&self.config, link, until);
                    }
                    self.panel_writes.poll(link);
                    let others = self.panel_writes.has_pending() || self.device.waits(link) || self.appearance.waits(link) || self.hotkeys_page.waits(link) || self.ocr.waits(link) || self.talk_ai.waits(link) || self.translation_page.waits(link) || self.transcription_page.waits(link) || self.tts_page.waits(link) || self.saved_phrases.waits(link) || self.experimental.waits(link) || self.rvc.waits(&self.config, link);
                    if folder_done && (!others || Instant::now() >= until) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5).min(until.saturating_duration_since(Instant::now())));
                }
            }
        }
    }

    /// Whether a changed setting is not in its file yet, or could not be written.
    fn settings_unsaved(&self) -> bool {
        self.config.holds_unsaved_change() && (!self.pending_rows.is_empty() || self.config.persistence_status().is_failed())
    }

    /// Whether anything is being downloaded or installed.
    fn downloading(&mut self) -> bool {
        self.updater.fetch_progress().is_some()
            || self.runtimes.is_busy()
            || self.font_downloads.busy()
            || self.downloads.busy_on_exit()
            || self.transcription_page.downloads_mut().busy_on_exit()
            || self.tts_page.downloads_mut().busy_on_exit()
            || self.translation_page.downloads_mut().busy_on_exit()
            || self.ocr.downloads_mut().busy_on_exit()
    }

    /// Whether ending the app now would cut something short that does not come back by itself.
    fn work_in_progress(&mut self) -> bool {
        self.settings_unsaved()
            || self.io_flow.files_pending()
            || self.realtime.as_ref().is_some_and(|controller| {
                let status = controller.backend().core().file_status();
                status.active.is_some() || status.stopping || !status.finalizing.is_empty()
            })
            || self.core_link.as_ref().is_some_and(|link| talk_ai::visible(&link.talk_ai()))
            || self.downloading()
    }

    /// Ends the app where a question or the graph has said so.
    fn end_when_asked(&mut self, ui: &mut Ui<'_>) {
        // At the end of the frame: the core stops here, and nothing drawn after it may ask it.
        match self.ending.take() {
            Some(Ending::Quit) => self.finish_quit(),
            Some(Ending::Restart) => self.finish_restart(),
            None => return,
        }
        ui.quit();
    }

    /// Only marks the restart: this screen ends as for a quit. Whatever runs the window loop reads
    /// the mark once the loop has returned and starts the app again.
    fn finish_restart(&mut self) {
        self.platform.commands.mark_restart();
        self.finish_quit();
    }

    fn finish_quit(&mut self) {
        self.save_llm_instructions_on_leaving();
        self.save_typed_before_exit();
        self.shutdown_on_exit();
    }

    fn shutdown_on_exit(&self) {
        if let Some(clock) = &self.voice_clock {
            clock.stop();
        }
        // First: the window's last place must be in before the settings are closed.
        self.place_saver.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).finish();
        if !self.close_config_on_exit {
            return;
        }
        if let Some(ref realtime) = self.realtime {
            realtime.shutdown();
        } else if let Some(ref link) = self.core_link {
            // As long as `RealtimeController::shutdown` waits for the core. The link's core holds
            // the settings this screen edits (`with_core_link`), and saves them as it stops.
            link.shutdown(std::time::Duration::from_secs(3));
        } else {
            self.config.close();
        }
        // A core that ended before the screen closed the settings with it: they still take a
        // change, but save none after that. Asked of the settings, and after the stop: whether the
        // core has ended can turn between a look at it and the stop, and the stop saves nothing
        // once it has. What was changed on the screen since is saved here, as nothing else will,
        // and a key the store has not taken is handed to it once more.
        if self.config.holds_unsaved_change() {
            let _ = self.config.try_save_now();
        }
    }

    /// What is wrong with the instructions typed, as said under their field.
    pub fn llm_instructions_problem(&self) -> Option<&str> {
        self.llm_instructions_problem.as_deref()
    }

    /// The fonts the font select offers, as (saved name, shown name).
    pub fn font_options(&self) -> &[(String, String)] {
        &self.font_options
    }

    /// Returns a snapshot of the current UI state for testing and diagnostics.
    pub fn snapshot(&self) -> SettingsSnapshot {
        let effective_error = self
            .active_save_failure
            .as_deref()
            .map(format_save_failure_message)
            .or_else(|| self.last_error.clone());
        SettingsSnapshot {
            llm_instructions: self.llm_instructions.clone(),
            font_family: self.font_family.clone(),
            ui_scaling: self.ui_scaling,
            foreground: self.foreground,
            compute_device_key: self.selected_compute_device_key.clone(),
            compute_type: self.compute_type.clone(),
            auto_clear_message_box: self.auto_clear_message_box,
            show_resend_button: self.show_resend_button,
            check_software_updates: self.check_software_updates,
            save_count: self.save_count,
            last_error: effective_error,
        }
    }

    /// Returns the measured layout rectangles from the most recently laid-out frame (`None`
    /// before a second frame has read back the previous frame's laid-out rectangles).
    pub fn last_layout(&self) -> Option<LayoutMetrics> {
        self.last_layout
    }

    /// Returns the active Segal theme (reflecting live UI scaling and reduced-motion preference).
    pub fn theme(&self) -> &SegalTheme {
        &self.theme
    }

    /// Returns the compute devices enumerated by core (`SELECTABLE_COMPUTE_DEVICE_LIST`).
    pub fn compute_devices(&self) -> &[ComputeDevice] {
        &self.compute_devices
    }

    fn first_run_found(&self) -> first_run::Found {
        // The microphone speech recognition would open. A chosen one that is unplugged keeps its
        // saved name, so the name alone is asked only until the core has listed the devices.
        let mic = match self.core_link.as_ref().filter(|link| link.is_ready()) {
            Some(link) => link.backend().core().audio_devices().target(MicSource::Mic, true).map(|device| device.name),
            None => Some(self.config.read(keys::SELECTED_MIC_DEVICE)),
        };
        let desktop_captions = self
            .realtime
            .as_ref()
            .map(|realtime| realtime.snapshot())
            .filter(|snap| snap.caption_overlay_available)
            .map(|snap| snap.caption_overlay_enabled);
        first_run::Found {
            mic_level: None,
            mic_chatbox: None,
            mic: mic.filter(|name| names_mic(name)),
            own_mic: self.recognition_has_own_input(crate::device_page::Source::Mic),
            speaker: self.listening_speaker(),
            mic_node: None,
            speaker_node: None,
            virtual_mic: (self.virtual_mic.is_supported() && self.virtual_mic.status().is_some()).then(|| self.virtual_mic.cable().is_some()),
            desktop_captions,
        }
    }

    /// Whether speech recognition hears an input of its own in place of the Device page's.
    fn recognition_has_own_input(&self, source: crate::device_page::Source) -> bool {
        realtime_input_words(&self.config, self.core_link.as_deref(), source, None).is_some()
    }

    /// The speaker Listening would hear. One of speech recognition's own is not looked for here.
    fn listening_speaker(&self) -> Speaker {
        let own_input = self.recognition_has_own_input(crate::device_page::Source::Speaker);
        let Some(link) = self.core_link.as_ref().filter(|link| link.is_ready() && !own_input) else { return Speaker::Unknown };
        let device = link.backend().core().audio_devices().target(MicSource::Speaker, true);
        device.map_or(Speaker::Missing, |device| Speaker::Named(device.name))
    }

    /// Whether a microphone was chosen by hand, connected or not.
    fn mic_is_chosen(&self) -> bool {
        self.core_link.as_ref().is_some_and(|link| {
            let saved = link.backend().core().audio_devices().saved(MicSource::Mic);
            !saved.auto && names_mic(&saved.name)
        })
    }

    /// The node of the applied workflow that chose the device of `kind`, "core.mic" or
    /// "core.speaker", with its workflow.
    fn node_that_chose(&self, kind: &str) -> Option<(Project, GraphNode)> {
        let project = self.core_link.as_ref()?.backend().core().active_project()?;
        let node = project.graph.node_in_use(kind).filter(|node| node.capture_choice().is_some_and(|device| !device.auto))?.clone();
        Some((project, node))
    }

    /// The speech node of the applied workflow, with its workflow, when it reads with the voices of
    /// another engine than the common settings.
    fn node_of_another_voice(&self) -> Option<(Project, GraphNode)> {
        let project = self.core_link.as_ref()?.backend().core().active_project()?;
        let (_, other) = project.node_values().other_engines(&SettingsEngines::read(&self.config));
        let node = project.graph.node_in_use("core.tts").filter(|node| other && voices_of(&node.kind).is_some())?.clone();
        Some((project, node))
    }

    /// Says on a page of the common settings that the applied workflow does not take its values,
    /// where a node holds its own.
    fn tell_node_values(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, body: &mut PageUi<'_>) {
        use astarot_core::controller::messages::plan::node_values::TextSource;
        let page = body.id();
        use astarot_i18n::keys::config_page::{device as device_text, transcription::select_transcription_engine};
        use astarot_i18n::keys::{node_graph::settings as node_text, voice as voice_text, voice_ui};
        if !matches!(page, PageId::Transcription | PageId::Device | PageId::Tts | PageId::Rvc | PageId::Translation) {
            return;
        }
        let Some(project) = self.core_link.as_ref().and_then(|link| link.backend().core().active_project()) else { return };
        let values = project.node_values();
        // An engine is told only where it is not the one shown here: every saved workflow has its own.
        let (recognition, speech) = values.other_engines(&SettingsEngines::read(&self.config));
        let graph = &project.graph;
        let mut nodes = Vec::new();
        let mut add = |node: Option<&GraphNode>| {
            if let Some(node) = node && !nodes.iter().any(|id| id == &node.id) {
                nodes.push(node.id.clone());
            }
        };
        if matches!(page, PageId::Device | PageId::Transcription) && values.mic.is_some() {
            add(graph.node_in_use("core.mic"));
        }
        if page == PageId::Device && (values.speaker.is_some() || values.speaker_app.is_some()) {
            add(graph.node_in_use("core.speaker"));
        }
        if page == PageId::Transcription && recognition {
            let engines = SettingsEngines::read(&self.config);
            let common = engines.recognition.as_deref().unwrap_or(astarot_core::languages::LOCAL_SPEECH_ENGINE);
            for source in [TextSource::Mic, TextSource::Speaker] {
                add(graph.recognition_of(source).filter(|n| n.own_engine().is_some_and(|engine| engine != common)));
            }
        }
        if page == PageId::Tts {
            if speech || values.voice.is_some() || values.engine_voice.is_some() { add(graph.node_in_use("core.tts")); }
            if values.output.is_some() { add(graph.node_in_use("core.output")); }
        }
        if page == PageId::Rvc && (values.pitch.is_some() || values.index_rate.is_some() || values.protect.is_some() || values.filter_radius.is_some() || values.rms_mix_rate.is_some()) {
            add(graph.node_in_use("core.rvc"));
        }
        let mut preset = false;
        let mut instructions = false;
        if page == PageId::Translation {
            for source in TextSource::ALL {
                if let Some(node) = graph.translation_of(source) {
                    preset |= node.own_languages().is_some();
                    instructions |= node.own_translation_instructions().is_some();
                    if node.own_languages().is_some() || node.own_translation_instructions().is_some() { add(Some(node)); }
                }
            }
        }
        let items: &[(bool, astarot_i18n::Key)] = match page {
            PageId::Translation => &[(preset, astarot_i18n::keys::io_flow::LANGUAGE_PRESET), (instructions, astarot_i18n::keys::config_page::translation::llm_translation_instructions::LABEL)],
            PageId::Transcription => &[(recognition, select_transcription_engine::LABEL), (values.mic.is_some(), device_text::SECTION_LABEL_MIC)],
            PageId::Device => &[(values.mic.is_some(), device_text::SECTION_LABEL_MIC), (values.speaker.is_some() || values.speaker_app.is_some(), device_text::SECTION_LABEL_SPEAKER)],
            PageId::Tts => &[(speech, voice_ui::engine::LABEL), (values.output.is_some(), voice_text::OUTPUT_DEVICE), (values.voice.is_some() || values.engine_voice.is_some(), node_text::VOICE)],
            _ => &[(values.pitch.is_some(), voice_text::VC_RVC_PITCH), (values.index_rate.is_some(), voice_text::VC_RVC_INDEX_RATE),
                (values.protect.is_some(), voice_text::VC_RVC_PROTECT),
                (values.filter_radius.is_some(), voice_text::VC_RVC_FILTER_RADIUS),
                (values.rms_mix_rate.is_some(), voice_text::VC_RVC_RMS_MIX_RATE),
            ],
        };
        let items: Vec<String> = items.iter().filter(|(own, _)| *own).map(|(_, label)| label.to_string()).collect();
        if !items.is_empty() {
            let items = items.join(&node_text::ITEM_SEPARATOR.to_string());
            let words = tr!(node_text::PAGE_NOTICE, name = project.name.as_str(), items = items).to_string();
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&words} />
            });
            let titles = crate::node_graph::search::distinct_titles(&project, nodes.iter().map(String::as_str));
            for (id, title) in titles {
                let open = ui.key(("override", id), |ui| crate::node_graph::search::named_node_link(ui, theme, &title));
                body.tab_stop(&open);
                if open.clicked() {
                    self.node_graph.open_node(project.id, id.to_owned());
                }
            }
        }
    }

    /// Evaluates current onboarding progress from the core's `feature_readiness` and existing state sources.
    pub fn setup_progress(&self) -> SetupProgress {
        let found = self.first_run_found();
        self.progress_for(&found)
    }

    /// [`SetupInputs::recognition_coming`](crate::setup_progress::SetupInputs::recognition_coming).
    fn recognition_coming(&self) -> [bool; 2] {
        let lists = [self.transcription_page.downloads(), &self.downloads];
        [Feature::MicInput, Feature::Listening].map(|feature| lists.iter().any(|list| list.complete_recognition(&self.config, feature)))
    }

    fn progress_for(&self, found: &first_run::Found) -> SetupProgress {
        let mut inputs = self.setup_monitor.inputs(&self.config, found);
        inputs.recognition_coming = self.recognition_coming();
        let active = self.realtime.as_ref().and_then(|rt| rt.backend().core().active_project());
        crate::setup_progress::for_workflow(inputs, active.as_ref())
    }

    #[doc(hidden)]
    pub fn setup_monitor_mut(&mut self) -> &mut SetupMonitor {
        &mut self.setup_monitor
    }

    #[doc(hidden)]
    pub fn first_run_mut(&mut self) -> &mut FirstRun {
        &mut self.first_run
    }

    /// Draws the first-run setup and does what it leaves to this window: a page to open, the
    /// virtual microphone's guide, the control panel, readiness retry, and the display settings
    /// "Next" turned on here (the desktop captions through the realtime controller, the window's
    /// size).
    fn show_first_run(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        let mut found = self.first_run_found();
        if self.first_run.is_open() {
            if let Some(rt) = &self.realtime {
                let snap = rt.snapshot();
                let inputs = SwitchInputs { realtime: Some(&snap), muted: self.voice.state().muted() };
                found.mic_level = self.switches.view(Feature::MicInput, &inputs, Instant::now()).level;
                let core = rt.backend().core();
                let default = core.default_project();
                let active = core.active_project();
                found.mic_chatbox = Some(snap.send_to_chatbox
                    && crate::node_graph::route_enabled(&default, active.as_ref().unwrap_or(&default), "mic_chatbox"));
            }
            (found.mic_node, found.speaker_node) = (self.node_that_chose("core.mic"), self.node_that_chose("core.speaker"));
        }
        let progress = self.progress_for(&found);
        let link = self.core_link.clone();
        let outcome = self.first_run.show(ui, theme, &self.config, link.as_deref(), &found, &progress);
        if outcome.create_workflow {
            self.open_graph_workspace();
            self.node_graph.open_templates();
            ui.request_repaint();
        }
        if outcome.restore_setup_card {
            self.set_setup_card_dismissed(ui, false);
            self.open_graph_workspace();
        }
        if outcome.retry_readiness
            && let Some(link) = link.as_deref()
        {
            self.setup_monitor.retry_readiness(link);
            ui.request_repaint();
        }
        if let Some(page) = outcome.open_page {
            self.leave_graph_for(Some(page));
        }
        if let Some((workflow, node)) = outcome.open_node {
            self.node_graph.open_node(workflow, node);
        }
        if outcome.open_virtual_mic_guide {
            self.virtual_mic.open_guide(ui);
        }
        if outcome.open_control_panel {
            self.platform.commands.send(AppCommand::OpenControlPanel);
        }
        if outcome.display.contains(&first_run::DisplayDefault::DesktopCaptions)
            && let Some(realtime) = &self.realtime
        {
            realtime.set_caption_overlay_enabled(true);
            self.realtime_caption_overlay = true;
        }
        if outcome.display.contains(&first_run::DisplayDefault::LargerText) && i64::from(self.ui_scaling) < first_run::LARGER_TEXT_UI_SCALING {
            self.ui_scaling = first_run::LARGER_TEXT_UI_SCALING as u32;
            self.commit_ui_scaling(ui);
        }
    }

    fn set_setup_card_dismissed(&mut self, ui: &mut Ui<'_>, dismissed: bool) {
        let result = self.config.write(keys::WORKFLOW_CARD_DISMISSED, dismissed);
        self.node_graph.setup_card_result(result.is_ok());
        ui.request_repaint();
    }

    /// Renders minimal contextual bridges from unconfigured pages to Device, VRChat, Captions,
    /// and the control panel, driven by core `feature_readiness` and [`SetupProgress`].
    fn render_setup_bridges(&mut self, ui: &mut Ui<'_>, page: &mut PageUi<'_>, theme: &SegalTheme) {
        use astarot_i18n::keys::config_page::device::mic_host_device as device_text;
        use astarot_i18n::keys::config_page::page_link;
        use astarot_i18n::keys::cpui::first_run as fr_text;
        use astarot_i18n::keys::node_graph::settings as node_text;
        use crate::setup_progress::StepDetail;

        let core_ready = self.core_link.as_ref().is_some_and(|link| link.is_ready());
        if !core_ready {
            return;
        }
        let progress = self.setup_progress();
        let suggested = self.first_run.is_suggested();
        let page_bridge = |ui: &mut Ui<'_>, page: &mut PageUi<'_>, target: PageId| -> bool {
            let label = tr!(page_link::OPEN, page = target.label().to_string()).to_string();
            let link = segal_cpui::text_link(ui, theme, &label, None);
            page.tab_stop(&link);
            link.clicked()
        };

        match page.id() {
            PageId::Transcription => {
                let readiness = self.setup_monitor.readiness();
                let [mic_coming, listening_coming] = self.recognition_coming();
                let told = |feature, coming| readiness.block(feature).map(|block| recognition_told(&block, coming));
                let mic_input = told(Feature::MicInput, mic_coming);
                if let Some((tone, words)) = &mic_input {
                    status_readout(ui, theme, *tone, words);
                }
                if let Some((tone, words)) = told(Feature::Listening, listening_coming).filter(|listening| mic_input.as_ref() != Some(listening)) {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={tone} message={&format!("{}: {words}", Feature::Listening.label())} />
                    });
                }
                let mic_missing = matches!(progress.step(SetupStepId::Device).detail, StepDetail::Device { mic: None, mic_required: true, .. })
                    && !self.recognition_has_own_input(crate::device_page::Source::Mic);
                let vrchat_missing = suggested && progress.is_missing(SetupStepId::Vrchat);
                let captions_missing = suggested && progress.is_missing(SetupStepId::Captions);
                if mic_missing || vrchat_missing || captions_missing {
                    let of_node = if mic_missing { self.node_that_chose("core.mic") } else { None };
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full gap-xs">
                            {
                                if mic_missing {
                                    let words = match &of_node {
                                        Some((project, _)) => tr!(node_text::MIC_MISSING, name = project.name.as_str()).to_string(),
                                        None if self.mic_is_chosen() => device_text::DISCONNECTED.to_string(),
                                        None => fr_text::BRIDGE_MIC_MISSING.to_string(),
                                    };
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Warning} message={&words} />
                                    });
                                }
                                ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                                    if let Some((project, node)) = &of_node {
                                        let open = crate::node_graph::search::open_node_link(ui, theme, node);
                                        page.tab_stop(&open);
                                        if open.clicked() {
                                            self.node_graph.open_node(project.id, node.id.clone());
                                        }
                                    } else if mic_missing && page_bridge(ui, page, PageId::Device) {
                                        self.page_to_open = Some(PageId::Device);
                                    }
                                    if vrchat_missing && page_bridge(ui, page, PageId::Vrchat) {
                                        self.page_to_open = Some(PageId::Vrchat);
                                    }
                                    if captions_missing && page_bridge(ui, page, PageId::Vr) {
                                        self.page_to_open = Some(PageId::Vr);
                                    }
                                });
                            }
                        </col>
                    });
                }
            }
            PageId::Device if suggested => {
                let vrchat_missing = progress.is_missing(SetupStepId::Vrchat);
                let captions_missing = progress.is_missing(SetupStepId::Captions);
                if vrchat_missing || captions_missing {
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full gap-xs">
                            {
                                if vrchat_missing {
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Info} message={&tr!(fr_text::BRIDGE_VRCHAT_MISSING).to_string()} />
                                    });
                                } else {
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Info} message={&tr!(fr_text::BRIDGE_CAPTIONS_OFF).to_string()} />
                                    });
                                }
                                ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                                    if vrchat_missing && page_bridge(ui, page, PageId::Vrchat) {
                                        self.page_to_open = Some(PageId::Vrchat);
                                    }
                                    if captions_missing && page_bridge(ui, page, PageId::Vr) {
                                        self.page_to_open = Some(PageId::Vr);
                                    }
                                });
                            }
                        </col>
                    });
                }
            }
            PageId::Tts => {
                // This page lists the voices of its own engine. The node of another one has its own list.
                let block = self.setup_monitor.readiness().block(Feature::Tts);
                let unset = block.is_some_and(|block| std::iter::once(&block.reason).chain(&block.missing).any(|item| item == "tts_engine_voice"));
                if let Some((project, node)) = if unset { self.node_of_another_voice() } else { None } {
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full gap-xs">
                            {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Warning} message={&tr!(node_text::VOICE_UNSET, name = project.name.as_str()).to_string()} />
                                });
                                let open = crate::node_graph::search::open_node_link(ui, theme, &node);
                                page.tab_stop(&open);
                                if open.clicked() {
                                    self.node_graph.open_node(project.id, node.id.clone());
                                }
                            }
                        </col>
                    });
                }
            }
            PageId::Vrchat if suggested => {
                if progress.is_missing(SetupStepId::Captions) {
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full gap-xs">
                            {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Info} message={&tr!(fr_text::BRIDGE_CAPTIONS_OFF).to_string()} />
                                });
                                if page_bridge(ui, page, PageId::Vr) {
                                    self.page_to_open = Some(PageId::Vr);
                                }
                            }
                        </col>
                    });
                }
            }
            _ => {}
        }
    }

}

impl App for SettingsApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.check_project_stop();
        if let Some(imported) = self.io_flow.poll_files() {
            self.node_graph.on_imported_project(&imported);
        }
        let was_pending = self.node_graph.recovery.pending;
        if let Some(wait) = self.poll_project_switch() {
            ui.request_repaint_after(wait);
        }
        if self.io_flow.files_pending() {
            ui.request_repaint_after(Duration::from_millis(30));
        }
        if self.realtime.is_some() {
            ui.request_repaint_after(self.switches.next_poll(Instant::now()).max(Duration::from_millis(16)));
        }
        if self.node_graph.stop_pending || self.node_graph.recovery.message.is_empty() {
            ui.close_toast(RECOVERY_NOTICE);
        }
        if self.node_graph.stop_pending || self.node_graph.recovery.pending {
            self.node_graph.unsay(RECOVERY_NOTICE);
        }
        if was_pending && !self.node_graph.recovery.pending {
            ui.request_repaint();
        }
        if ui.window() == talk_ai::window() {
            self.talk_frame(ui, true);
            return;
        }
        if ui.window() == control_panel_window() {
            self.control_panel_ui(ui);
            return;
        }
        if ui.window() == quick_chat_window() {
            self.quick_chat_ui(ui);
            return;
        }
        // A replacement screen may return without drawing a band.
        self.main_focused = ui.window_focused();
        self.talk_indicator.begin_main_frame();
        // While a hotkey is recorded, F6 is a key of it. The recording ends as its row is drawn.
        let keeps_keys = self.hotkeys_page.recording().is_some() || self.focused_text.is_some()
            || self.graph_workspace && self.node_graph.own_dialog_open();
        let to_area = crate::areas::asked(ui).filter(|_| !keeps_keys);
        let render_start = Instant::now();
        let (is_new_frame, should_quit) = self.bench.begin_frame(ui);
        self.poll_persistence_status();
        if !self.pending_rows.is_empty() && self.active_save_failure.is_none() {
            ui.request_repaint_after(Duration::from_millis(250));
        }

        if !self.appearance_initialized {
            self.appearance_initialized = true;
            let waker = ui.waker();
            if let Ok(mut guard) = self.save_state.lock() {
                guard.waker = Some(waker.clone());
            }
            if let Some(ref link) = self.core_link {
                link.set_waker(waker.clone());
            }
            if let Some(ref realtime) = self.realtime {
                realtime.set_waker(waker);
            }
            // Re-poll after registering the waker so notifications arriving between the start of
            // `ui()` and waker registration are reflected on this first frame.
            self.poll_persistence_status();
            let cpui_theme = self.theme.to_cpui_theme();
            ui.set_themes(cpui_theme, cpui_theme);
            ui.set_appearance(Appearance::Dark);
            ui.set_keymap(crate::areas::keymap());
            // A window made anew (the settings shown again from the tray) has not been told
            // yet, whatever the one before it was told.
            self.main_on_top = None;
        }
        // Always on top as it is saved now: another screen may have changed it.
        let on_top: bool = self.config.read(keys::ENABLE_FOREGROUND);
        if self.main_on_top != Some(on_top) {
            self.main_on_top = Some(on_top);
            self.foreground = on_top;
            ui.set_always_on_top(on_top);
            self.platform.chrome.set_always_on_top(on_top);
        }

        if should_quit {
            self.shutdown_on_exit();
            ui.quit();
            return;
        }

        // A window drawn with the keyboard after it was minimized is back: the app's next turn
        // reads so. CPUI runs `update` on a wake, not when the window comes back. Once for each
        // time it was minimized: a wake also redraws the window, and a minimized window that
        // still draws would otherwise wake the app again and again.
        if self.main_minimized && ui.window_focused() && !std::mem::replace(&mut self.restore_woken, true) {
            ui.waker().wake();
        }
        // The visibility hotkey minimizes here, where there is a window to ask.
        if self.visibility_hotkey.frame() {
            ui.minimize_window();
        }

        let realtime_snap = self.realtime.as_ref().map(|rt| rt.snapshot());
        if let Some(ref snap) = realtime_snap {
            self.sync_realtime_fields(snap);
        }
        // The desktop captions follow their settings, also while the settings page is not shown.
        if let Some(realtime) = &self.realtime {
            realtime.set_desktop_caption_look(DesktopCaptionLook::from_config(&self.config));
        }
        let mut realtime_actions = RealtimeActions::default();

        let theme = self.theme;
        let voice_wait = self.read_voice();
        let voice_ended = self.core_link.as_ref().is_some_and(|link| link.exit_code().is_some());
        if let Some(wait) = voice_wait.filter(|_| !voice_ended) {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let voice_ready = self.core_link.as_deref().is_some_and(CoreLink::is_ready);
        let voice_state = self.voice.state().clone();
        let config_path_text = self.config.path().display().to_string();
        let page_heading = PAGE_HEADING.to_string();
        // The top bar follows a setup even after the user leaves Advanced.
        if let Some(link) = &self.core_link
            && let Some(wait) = self.runtimes.poll(link, Instant::now())
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let waits_for_restart = self.font_waits_for_restart()
            || self.compute_device_waits_for_restart()
            || self.runtimes.waits_for_restart();
        let settings_file = tr!(text::developer::SETTINGS_FILE, path = config_path_text).to_string();
        let mut clicked_save = false;
        let mut clicked_reload = false;
        let mut stop_speech_clicked = false;
        let mut toggle_mute_clicked = false;
        let mut open_graph_clicked = false;
        let mut graph_actions: Vec<NodeGraphAction> = Vec::new();
        if std::mem::take(&mut self.appearance.reload_background) {
            self.node_graph.canvas.background = Default::default();
        }
        self.node_graph.canvas.background.update(ui, &self.applied_theme);
        let graph_workspace = self.graph_workspace;
        let sidebar_dialog = self.sidebar_dialog;
        let settings_dialog = sidebar_dialog == Some(SidebarDialog::Settings);
        if sidebar_dialog.is_some() {
            ui.open_dialog(SIDEBAR_DIALOG);
        } else if ui.is_dialog_open(SIDEBAR_DIALOG) {
            ui.close_dialog(SIDEBAR_DIALOG);
        }
        // The sidebar lists the workflows beside the graph, the resources and the settings alike.
        let projects: Projects = {
            let now = Instant::now();
            let refresh = self.io_flow.library_refresh_due(now);
            ui.request_repaint_after(crate::io_flow::FLOW_EVERY);
            if let Some(controller) = &self.realtime {
                let p = self.io_flow.projects(controller, refresh);
                let state = controller.backend().core().graph_view_state();
                self.node_graph.restore_view_state(state, &p);
                p
            } else {
                let default = astarot_core::controller::messages::plan::Project::from_config(&self.config);
                let p = Projects {
                    default_deleted: false,
                    default,
                    active: None,
                    local_stands_in: false,
                    saved: Vec::new(),
                    recording: false,
                    saving: None,
                    file_updates: Vec::new(),
                    file_finished: None,
                    share_failed: false,
                    saving_notice: None,
                    warning_ids: Vec::new(),
                    incomplete: false,
                    epoch: 0,
                    problems: Vec::new(),
                    file_problems: Vec::new(),
                    preview: None,
                    prepared: None,
                    busy: false,
                    stopping: false,
                    last_stop: None,
                    notice: None,
                };
                let state = astarot_core::controller::messages::plan::view_state::GraphViewState::load(
                    &self.config.environment().state_dir,
                );
                self.node_graph.restore_view_state(state, &p);
                p
            }
        };
        let graph_online = realtime_snap.as_ref().is_some_and(|snap| snap.backend_exit_code.is_none());
        let bar_now = Instant::now();
        let switch_inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: voice_state.muted() };
        if graph_online && let Some(link) = &self.core_link {
            self.switches.poll(link, bar_now, &switch_inputs);
            if self.switches.has_queued() && self.switches.is_known() {
                self.platform.commands.wake();
            }
            self.panel_writes.poll(link);
            if self.panel_writes.has_pending() {
                ui.request_repaint_after(Duration::from_millis(50));
            }
        }
        let graph_audience = if graph_online {
            self.build_live_audience(Some(&projects))
        } else {
            LiveAudienceSummary::default()
        };
        let bar_views = if graph_online && self.core_link.is_some() {
            self.switches.views(&switch_inputs, bar_now)
        } else {
            Vec::new()
        };
        let bar_refusal = graph_online.then(|| self.switch_refusal(realtime_snap.as_ref())).flatten();
        let bar_chat_refusal = graph_online.then(|| self.panel_writes.refusal(PANEL_CHAT).map(str::to_owned)).flatten();
        let bar_chat = (graph_online && voice_ready).then(|| self.chat_view(&projects, bar_chat_refusal.as_deref()));
        let bar_caption_overlay = realtime_snap.as_ref().filter(|snap| snap.caption_overlay_available).map(|snap| snap.caption_overlay_enabled);
        let bar_waiting_for_logs = self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE));
        if bar_waiting_for_logs {
            ui.request_repaint_after(Duration::from_millis(50));
        }
        let mut foreground_changed = false;
        let mut auto_clear_changed = false;
        let mut show_resend_changed = false;
        let mut clicked_row: Option<usize> = None;
        let mut list_response: Option<Response> = None;

        // Every other row of the developer tools' list of settings is raised to the surface, and
        // the chosen one takes the selection's fill, as a navigation rail's does.
        let stripe = theme.palette.surface;
        let selected_bg = theme.palette.selected;
        let row_count = self.config_rows.len();
        let developer_tools = self.shows_developer_tools();
        let scaling_display = format_scaling_label(self.ui_scaling, theme.ui_scaling_percent);
        let (status_tone, status_message) = self.effective_status();
        let show_footer = developer_tools
            || self.active_save_failure.is_some()
            || self.last_error.is_some()
            || matches!(status_tone, ReadoutTone::Warning | ReadoutTone::Failed);

        // Switch to a single unified root scroll container whenever vertical room is tight relative
        // to the active UI scale (for example 400×300 at any 40..=200% scale, or high scaling on
        // compact windows) so the settings body can never collapse to zero height.
        let (win_w, win_h) = ui.window_size();
        // The title bar and the window's border are not room for the settings.
        let mut title_bar = self.title_bar.take();
        // The title bar and both panes stand on one ground, the graph's.
        let backdrop = theme.palette.rail;
        let title_icon = title_bar.as_ref().and_then(|_| self.main_window_options.as_ref()?.icon.clone());
        let chrome_input = title_bar.as_mut().map(|host| self.sync_window_chrome(ui, host, &theme));
        if let Some(rect) = chrome_input.as_ref().and_then(|input| input.moved_to) {
            self.save_window_place(rect);
        }
        let chrome_height = title_bar.as_ref().map_or(0.0, |_| {
            let metrics = TitleBarMetrics::new(&theme, win_w, ui.window_maximized(), ui.scale_factor());
            metrics.content_top() + 2.0 * metrics.frame_inset
        });
        let close_hides_to_tray = self.close_hides_to_tray();
        let win_h = win_h - chrome_height;
        let scale_factor = theme.ui_scaling_percent as f32 / 100.0;
        let panel_size = sidebar_dialog.map(|dialog| dialog.size(win_w, win_h, scale_factor));
        let settings_height = panel_size.filter(|_| settings_dialog).map_or(win_h, |(_, h)| h - 64.);
        let use_unified_scroll = settings_height < (360.0 * scale_factor).max(400.0);

        let mut body_rect = Rect::default();
        let mut footer_rect = Rect::default();

        // The frame draws the menu, the search and the page; this screen draws the page's content.
        let mut frame = std::mem::take(&mut self.frame);
        let frame_config = Arc::clone(&self.config);
        let frame_core = self.core_link.clone();
        // While the microphone can be stopped, keep its page in the menu regardless of the uses
        // picked so the Stop button remains reachable.
        let kept_pages: &[PageId] = if realtime_snap.as_ref().is_some_and(stop_is_offered) {
            &[PageId::Transcription]
        } else {
            &[]
        };
        // Whether a virtual cable is needed here is read once, whichever page is open: the
        // search then finds the guide from any page. Reading it plays nothing.
        if let Some(link) = self.core_link.clone()
            && self.virtual_mic.status().is_none()
        {
            self.virtual_mic.poll(&link, Instant::now());
        }
        // The sections this run does not draw: the search leaves their settings out.
        let mut absent_sections = Vec::new();
        if realtime_snap.is_none() {
            absent_sections.push(sections::VOICE_ROUTE);
        }
        if !self.virtual_mic.is_supported() {
            absent_sections.push(sections::VIRTUAL_MIC);
        }
        // The desktop captions' rows are drawn only where this PC can show them.
        if !realtime_snap.as_ref().is_some_and(|snap| snap.caption_overlay_available) {
            absent_sections.extend([sections::VR_DESKTOP, sections::VR_DESKTOP_LOOK]);
        }
        // "Start with SteamVR" exists only where SteamVR can start the app: asked once, on any
        // page, so that the search leads to the row only where it is drawn.
        if let Some(link) = &self.core_link {
            self.captions.poll_support(link);
        }
        if self.captions.steamvr_supported() != Some(true) {
            absent_sections.push(sections::VR_STEAMVR);
        }
        // A check or a fetch of an update that runs is looked at on any page, and so is what
        // the core's check at start found: the Updater page shows it when it is opened.
        if let Some(wait) = self.updater.poll(self.core_link.as_deref(), &self.config) {
            ui.request_repaint_after(wait);
        }
        // An update that is ready restarts the app, as the user's press on its button asked:
        // the restart, once the core has stopped, puts it in place.
        if self.updater.take_restart() {
            self.platform.commands.send(AppCommand::Restart);
        }
        // The check, the update channel and the check at start exist only for copies that look
        // for updates.
        if !matches!(self.platform.updater.mode(), astarot_platform::UpdateMode::Install | astarot_platform::UpdateMode::Manual) {
            absent_sections.push(sections::UPDATER_CHECK);
            absent_sections.push(sections::UPDATER_SETTINGS);
        }
        // The filter of Whisper's results is drawn only while a Whisper engine is chosen.
        let whisper = self.config.transcription().engine.as_deref().is_some_and(|engine| crate::transcription_page::WHISPER_ENGINES.contains(&engine));
        if !whisper {
            absent_sections.push(sections::TRANSCRIPTION_FILTER);
        }
        // Talk AI screen sharing is unavailable on Windows, and the proxy section needs a live core.
        if self.config.environment().platform == astarot_core::config::Platform::Windows {
            absent_sections.push(sections::TALK_AI_SCREEN);
        }
        if self.core_link.is_none() {
            absent_sections.push(sections::TALK_AI_PROXY);
        }
        // External TTS engine / server settings are drawn only when an installed engine or external server is chosen.
        if !crate::tts_page::has_external_section(&self.config.get("VOICE_SETTINGS")) {
            absent_sections.push(sections::TTS_EXTERNAL);
        }
        if let Some(controller) = &self.realtime {
            self.node_graph.sync_workflows(controller);
        }
        self.sync_live_editor_state();
        let dismissed = self.config.read(keys::WORKFLOW_CARD_DISMISSED);
        let setup = (!dismissed).then(|| self.setup_progress());
        self.node_graph.guidance(setup, self.io_flow.stop_report);
        self.node_graph.sidebar_online(graph_online);
        let (armed_main, refocus_stop) = self.prepare_armed_confirm(ui, &theme, AskedIn::Main);
        self.node_graph.set_armed_confirm(armed_main, refocus_stop);
        let plugin_count = self
            .plugins
            .menu_count(ui, self.core_link.as_ref().map(|link| link.backend().core()));
        frame.set_news(MenuNews {
            update: self.updater.offered().map(|offered| offered.version.clone()),
            usage_data_unanswered: self.telemetry.state().is_some_and(|state| state.pending),
            plugin_count,
        });
        self.tell_voice(&voice_state);
        let current_page = frame.page();
        let workspace_cx = NodeGraphContext {
            theme: &theme,
            projects: &projects,
            voice: &voice_state,
            voice_ready,
            audience: &graph_audience,
            io: graph_online.then_some(BarIo {
                ready: voice_ready,
                switches: &bar_views,
                explained: self.switches.explained(),
                switch_refusal: bar_refusal.as_ref(),
                chat: bar_chat,
                caption_overlay: bar_caption_overlay,
                waiting_for_logs: bar_waiting_for_logs,
                current_page: (!graph_workspace).then_some(current_page),
            }),
            width: win_w,
            height: (win_h - EDGE - FOOT).max(1.0),
        };
        self.node_graph.measure_sidebar(ui, &projects);
        let settings_width = if let Some((width, _)) = panel_size.filter(|_| settings_dialog) {
            width - 2. * theme.spacing.medium
        } else {
            self.node_graph.width_beside_sidebar(&theme, &ui.theme(), win_w, workspace_cx.height)
        };
        let frame_cx = FrameContext {
            theme: &theme,
            config: &frame_config,
            core: frame_core.as_deref(),
            width: settings_width,
            in_scroll: use_unified_scroll,
            absent_sections: &absent_sections,
            kept_pages,
        };

        let wide_mute = settings_width > 860.0 * scale_factor;

        let mut actions = |ui: &mut Ui<'_>| {
            render_voice_actions(ui, &theme, voice_ready, &voice_state, wide_mute, settings_dialog, &mut stop_speech_clicked, &mut toggle_mute_clicked);
        };
        let mut lead = |ui: &mut Ui<'_>| {
            if !settings_dialog {
                render_settings_lead(ui, &theme, &page_heading, waits_for_restart);
            }
        };
        let mut notices = |ui: &mut Ui<'_>| {
            render_settings_notices(ui, &theme, waits_for_restart);
        };
        // The custom title bar already includes the workspace's top margin.
        let top = if title_bar.is_some() { 0.0 } else { EDGE };
        let mut content = |ui: &mut Ui<'_>| {
        // The three screens stand at the same depth, so that the sidebar keeps its list's place
        // and the keyboard's from one to the next.
        ui.column().fill().px(EDGE).pt(top).pb(FOOT).gap(6.0).bg(backdrop).children(|ui| {
        self.render_live_unmute_banner(ui, &theme);
        self.talk_frame(ui, false);
        if !graph_workspace && sidebar_dialog == Some(SidebarDialog::Resources) {
            self.read_graph_resources(ui, graph_online);
        }
        if graph_workspace {
            self.read_node_models(ui, &projects);
            self.device.left(&self.config, self.core_link.as_deref());
            self.experimental.left(&self.config, self.core_link.as_deref());
            self.read_graph_resources(ui, graph_online);
            self.saved_phrases.left(&self.config, self.core_link.as_deref());
            self.hotkeys_page.left(&self.config, self.core_link.as_deref(), self.platform.hotkeys.as_ref());
            self.plugins.left();
            self.node_graph.preview_refusal = self.realtime.as_ref().filter(|_| graph_online)
                .and_then(|controller| controller.backend().core().mic_preview_refusal());
            if let Some(controller) = &self.realtime {
                self.node_graph.plugin_frame(controller.backend().core(), &projects);
            }
            self.node_graph.settings.frame(&self.config, self.core_link.as_deref());
            graph_actions = self.node_graph.show(ui, &workspace_cx);
            if let Some(url) = self.node_graph.settings.take_link() && self.platform.urls.open(&url).is_err() {
                self.node_graph.say_link_failed(&url);
            }
            // The catalog owns its review while open. Never draw a second copy behind it.
            if sidebar_dialog == Some(SidebarDialog::Models) {
                return;
            }
            // The review of a download and its other dialogs, over the graph.
            let mut open_transcription = false;
            self.downloads.after_rows_with_navigation(
                ui,
                &theme,
                Some(&self.config),
                self.core_link.as_deref(),
                self.platform.urls.as_ref(),
                Instant::now(),
                self.node_graph.models.take_pressed(),
                Some(&mut || open_transcription = true),
            );
            let step = NodeGraphAction::OpenCommonSettings(Some(PageId::Transcription));
            if open_transcription && self.node_graph.may_leave(step.clone()) {
                graph_actions.push(step);
            }
            return;
        }
        let settings_sidebar_blocked = self.node_graph.workflow_dialog_open()
            || self.has_page_dialog_open(ui)
            || self.has_global_dialog_open(ui);
        if settings_dialog {
            graph_actions = self.node_graph.show_workspace(ui, &workspace_cx, true);
        }
        let mut settings_body = |ui: &mut Ui<'_>| {
        ui.column().fill().bg(if settings_dialog { theme.palette.canvas } else { backdrop }).children(|ui| {
        ui.stack().fill().children(|ui| {
        ui.row().fill().items_start().gap(theme.spacing.small).children(|ui| {
        if !settings_dialog {
            self.node_graph.settings_sidebar(ui, &workspace_cx, settings_sidebar_blocked, &mut graph_actions);
        }
        if use_unified_scroll {
            let (_, body_resp) = ui.column().fill().children_with_response(|ui| {
                self.first_run.return_button(ui);
                // Keep both voice actions visible while the rest of the page scrolls.
                ui.row().w_fill().pb(6.0).justify_end().children(&mut actions);
                let (_, area) = ui.scroll()
                    .fill()
                    .gap(6.0)
                    .children_with_response(|ui| {
                        if developer_tools {
                            segal_cpui::identifier_label(ui, "settings-path", &settings_file, cpui::Font::mono(theme.typography.description), theme.palette.secondary_text);
                        }

                        frame.set_in_dialog(settings_dialog);
                        let parts = FrameParts { lead: &mut lead, actions: &mut |_| {}, notices: &mut notices };
                        frame.show_with(ui, &frame_cx, parts, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                        self.render_settings_body(
                            ui,
                            page,
                            &theme,
                            &scaling_display,
                            stripe,
                            selected_bg,
                            row_count,
                            developer_tools,
                            realtime_snap.as_ref(),
                            &mut realtime_actions,
                            &mut foreground_changed,
                            &mut auto_clear_changed,
                            &mut show_resend_changed,
                            &mut clicked_row,
                            &mut list_response,
                        );
                        });

                        if show_footer {
                            let (_, f_resp) =
                                ui.column().w_fill().gap(6.0).children_with_response(|ui| {
                                    render_footer_bar(
                                        ui,
                                        &theme,
                                        self.save_count,
                                        &scaling_display,
                                        row_count,
                                        developer_tools,
                                        status_tone,
                                        &status_message,
                                        &mut clicked_save,
                                        &mut clicked_reload,
                                    );
                                });
                            footer_rect = f_resp.rect();
                        }
                    });
                frame.end_host_scroll(ui, &area);
            });
            body_rect = body_resp.rect();
        } else {
            ui.column()
                .fill()
                .gap(6.0)
                .children(|ui| {
                    self.first_run.return_button(ui);
                    let (_, body_resp) = ui.column().fill().children_with_response(|ui| {
                        // The menu and the page scroll on their own inside the frame.
                        ui.column().fill().gap(6.0).children(|ui| {
                            if developer_tools {
                                segal_cpui::identifier_label(ui, "settings-path", &settings_file, cpui::Font::mono(theme.typography.description), theme.palette.secondary_text);
                            }

                            frame.set_in_dialog(settings_dialog);
                            let parts = FrameParts { lead: &mut lead, actions: &mut actions, notices: &mut notices };
                            frame.show_with(ui, &frame_cx, parts, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                            self.render_settings_body(
                                ui,
                                page,
                                &theme,
                                &scaling_display,
                                stripe,
                                selected_bg,
                                row_count,
                                developer_tools,
                                realtime_snap.as_ref(),
                                &mut realtime_actions,
                                &mut foreground_changed,
                                &mut auto_clear_changed,
                                &mut show_resend_changed,
                                    &mut clicked_row,
                                &mut list_response,
                            );
                            });
                        });
                    });
                    body_rect = body_resp.rect();

                    if show_footer && developer_tools {
                        let (_, f_resp) = ui.column().w_fill().gap(6.0).children_with_response(|ui| {
                            render_footer_bar(
                                ui,
                                &theme,
                                self.save_count,
                                &scaling_display,
                                row_count,
                                developer_tools,
                                status_tone,
                                &status_message,
                                &mut clicked_save,
                                &mut clicked_reload,
                            );
                        });
                        footer_rect = f_resp.rect();
                    } else if show_footer && body_rect.w > 0.0 && body_rect.h > 0.0 {
                        // Float transient save-failure/warning status at the bottom of the body
                        // without shrinking `body_rect` or shifting scrolled settings.
                        let bottom_edge = Rect::new(body_rect.x, body_rect.y + body_rect.h, body_rect.w, 0.0);
                        let (_, f_resp) = ui
                            .overlay(cpui::Place::Anchored { anchor: bottom_edge, side: cpui::Side::Top, align: cpui::Align::Start })
                            .w(body_rect.w)
                            .px(theme.spacing.small)
                            .py(theme.spacing.xsmall)
                            .bg(theme.palette.surface_elevated)
                            .border(1.0, theme.palette.border)
                            .rounded(theme.radii.group)
                            .children_with_response(|ui| {
                                render_footer_bar(
                                    ui,
                                    &theme,
                                    self.save_count,
                                    &scaling_display,
                                    row_count,
                                    developer_tools,
                                    status_tone,
                                    &status_message,
                                    &mut clicked_save,
                                    &mut clicked_reload,
                                );
                            });
                        footer_rect = f_resp.rect();
                    }
                });
        }
        });
        });
        let settings_bar_blocked = self.node_graph.workflow_dialog_open()
            || self.has_page_dialog_open(ui)
            || self.has_global_dialog_open(ui);
        for event in self.plugins.take_events() {
            self.node_graph.sync_plugin_event(&event, &projects);
        }
        let bar_cx = NodeGraphContext { width: if settings_dialog { settings_width } else { workspace_cx.width }, ..workspace_cx };
        self.node_graph.status_bar(ui, &bar_cx, settings_dialog, settings_bar_blocked, &mut graph_actions);
        if !settings_dialog {
            open_graph_clicked = self.node_graph.end_settings(ui, &workspace_cx, &mut graph_actions);
        }
        });
        };
        if let Some(size) = panel_size.filter(|_| settings_dialog) {
            show_sidebar_dialog(ui, &theme, SidebarDialog::Settings, size, settings_body);
            // A node link can ask about unsaved edits. Draw that question above Settings.
            self.node_graph.settle_leaving(ui, &workspace_cx, !projects.busy, &mut graph_actions);
        } else {
            settings_body(ui);
        }
        });
        };
        let window_actions = match title_bar.as_mut() {
            Some(host) => {
                let input = chrome_input.unwrap_or_default();
                let button = |button: ChromeButton| match button {
                    ChromeButton::Minimize => TitleBarButton::Minimize,
                    ChromeButton::Maximize => TitleBarButton::Maximize,
                    ChromeButton::Close => TitleBarButton::Close,
                };
                let minimize = TITLE_BAR_MINIMIZE.to_string();
                let maximize = TITLE_BAR_MAXIMIZE.to_string();
                let close = title_bar_close_label(close_hides_to_tray).to_string();
                let config = TitleBarConfig {
                    title: &host.title,
                    workspace_top_padding: EDGE,
                    icon: title_icon.as_ref(),
                    labels: TitleBarLabels { minimize: &minimize, maximize: &maximize, close: &close },
                    native_pointer: input.native_pointer.then(|| TitleBarPointer {
                        hovered: input.hovered.map(button),
                        pressed: input.pressed.map(button),
                    }),
                    corner_radius: if input.rounded_corners { WINDOW_CORNER_RADIUS } else { 0.0 },
                };
                let ((), mut actions) = window_frame(ui, &theme, config, &mut host.state, content);
                // A right click on the caption, which only the OS saw.
                if let Some((x, y)) = input.window_menu {
                    ui.show_window_menu(x, y);
                }
                for clicked in input.clicked {
                    match clicked {
                        ChromeButton::Minimize => actions.minimize = true,
                        // Each click toggles: two since the last frame leave the window as it is.
                        ChromeButton::Maximize => actions.toggle_maximize ^= true,
                        ChromeButton::Close => actions.close = true,
                    }
                }
                actions
            }
            None => {
                content(ui);
                TitleBarActions::default()
            }
        };
        self.title_bar = title_bar;
        self.frame = frame;
        if let (Some(dialog), Some(size)) = (sidebar_dialog, panel_size) {
            if !settings_dialog {
                // Staged Escape for the Models modal: IME preedit -> popover -> search query -> modal.
                if dialog == SidebarDialog::Models
                    && !self.downloads.dialog_open(ui)
                    && !self.downloads.popover_open()
                {
                    if !ui.input().preedit.is_empty() {
                        // Consume Escape while an IME composition is active so CPUI's dialog
                        // does not dismiss the Models modal or clear the search query.
                        let _ = ui.take_key(cpui::Key::Escape);
                    } else if self.downloads.has_active_search_query()
                        && ui.take_key(cpui::Key::Escape)
                    {
                        self.downloads.clear_search_query();
                        ui.request_repaint();
                    }
                }
                if dialog == SidebarDialog::Models {
                    let narrow = size.0 < 680.0 * scale_factor;
                    let pad = theme.spacing.medium;
                    let close_offset = pad + ui.theme().control_height_sm + theme.spacing.small;
                    show_sidebar_dialog(ui, &theme, dialog, size, |ui| {
                        let link = self.core_link.clone();
                        let config = Arc::clone(&self.config);
                        ui.row().absolute().top(pad * 0.5).right(close_offset).items_center().children(|ui| {
                            self.downloads.show_modal_header_controls(
                                ui,
                                &theme,
                                Some(&config),
                                link.as_deref(),
                                &mut |_| {},
                                narrow,
                            );
                        });
                        if self.show_model_catalog_modal(ui, &theme, &mut |_| {}) {
                            let step = NodeGraphAction::OpenSettings(Some(PageId::Transcription));
                            if self.node_graph.may_leave(step.clone()) {
                                graph_actions.push(step);
                            } else {
                                ui.close_dialog(SIDEBAR_DIALOG);
                            }
                        }
                    });
                } else {
                    show_sidebar_dialog(ui, &theme, dialog, size, |ui| {
                        let mut open_hotkeys_settings = false;
                        if dialog == SidebarDialog::Hotkeys {
                            open_hotkeys_settings = self.hotkeys_page.show_list_toolbar(ui, &theme, &self.config, self.platform.hotkeys.as_ref());
                        }
                        ui.stack().fill().children(|ui| {
                            let ((_, rows), area) = ui.scroll().fill().children_with_response(|ui| {
                                ui.column().w_fill().gap(theme.spacing.medium).children_with_response(|ui| match dialog {
                                    SidebarDialog::Resources => {
                                        // A link can leave an edited workflow. Ask the same question as the
                                        // corresponding link in the graph before handing it to the host.
                                        let mut links = Vec::new();
                                        let panel = NodeGraphContext { width: size.0, height: size.1, ..workspace_cx };
                                        self.node_graph.resource_cards(ui, &panel, false, &mut links);
                                        for link in links {
                                            if matches!(link, NodeGraphAction::OpenModelDialog) || self.node_graph.may_leave(link.clone()) {
                                                graph_actions.push(link);
                                            } else {
                                                ui.close_dialog(SIDEBAR_DIALOG);
                                            }
                                        }
                                    }
                                    SidebarDialog::Hotkeys => {
                                        self.hotkeys_page.show_list_body(ui, &theme, &self.config, self.platform.hotkeys.as_ref());
                                    }
                                    SidebarDialog::Settings | SidebarDialog::Models => unreachable!(),
                                })
                            });
                            segal_cpui::setting_surface::scroll_edges(ui, theme.palette.canvas, &area, &rows);
                        });
                        if open_hotkeys_settings {
                            let step = NodeGraphAction::OpenSettings(Some(PageId::Hotkeys));
                            if self.node_graph.may_leave(step.clone()) {
                                graph_actions.push(step);
                            } else {
                                ui.close_dialog(SIDEBAR_DIALOG);
                            }
                        }
                    });
                }
            }
            if !ui.is_dialog_open(SIDEBAR_DIALOG) {
                self.sidebar_dialog = None;
                if settings_dialog {
                    self.graph_workspace = true;
                }
                ui.request_repaint();
            }
        }
        if let Some(way) = to_area.filter(|_| sidebar_dialog.is_none() || settings_dialog) {
            let sidebar = self.node_graph.sidebar_area();
            let [menu, page] = self.frame.areas();
            let graph = [sidebar, self.node_graph.screen_area()];
            let settings = [sidebar, menu, page];
            if let Some(entry) = crate::areas::entry(if settings_dialog { &settings[1..] } else if graph_workspace { &graph } else { &settings }, way) {
                // While the key is there, so that the ring shows.
                ui.focus(&entry);
            }
        }
        if open_graph_clicked {
            self.graph_workspace = true;
            ui.request_repaint();
        }
        let requested = graph_actions.iter().any(|a| matches!(a, NodeGraphAction::ApplyProject(_)));
        for action in graph_actions {
            match action {
                NodeGraphAction::NodeOpened => {
                    if self.sidebar_dialog == Some(SidebarDialog::Settings) {
                        ui.close_dialog(SIDEBAR_DIALOG);
                        self.sidebar_dialog = None;
                        self.graph_workspace = true;
                        ui.request_repaint();
                    }
                }
                NodeGraphAction::OpenHotkeyList => {
                    self.sidebar_dialog = Some(SidebarDialog::Hotkeys);
                    ui.request_repaint();
                }
                NodeGraphAction::OpenModelDialog => {
                    self.sidebar_dialog = Some(SidebarDialog::Models);
                    ui.request_repaint();
                }
                NodeGraphAction::OpenResourceDialog => {
                    self.sidebar_dialog = Some(SidebarDialog::Resources);
                    ui.request_repaint();
                }
                NodeGraphAction::OpenSetting(id) => {
                    if self.sidebar_dialog == Some(SidebarDialog::Resources) {
                        self.sidebar_dialog = Some(SidebarDialog::Settings);
                    }
                    self.graph_workspace = false;
                    if !self.frame.open_setting(id) {
                        // Its section is not on this device: the page says why.
                        self.frame.follow_link(crate::settings_frame::SettingEntry::find(id).map_or(PageId::AdvancedSettings, |entry| entry.page));
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::OpenControlPanel => self.platform.commands.send(AppCommand::OpenControlPanel),
                NodeGraphAction::Checklist => {
                    self.first_run.open_checklist();
                    ui.request_repaint();
                }
                NodeGraphAction::SetupCard(dismissed) => {
                    self.set_setup_card_dismissed(ui, dismissed);
                }
                NodeGraphAction::AutoWidth | NodeGraphAction::SidebarWidth(_) | NodeGraphAction::StartWorkflow(..) | NodeGraphAction::Reorder(_) | NodeGraphAction::DeleteWorkflow(_) | NodeGraphAction::UndoDelete | NodeGraphAction::Collapse(_) => {
                    if let Some(controller) = &self.realtime {
                        self.node_graph.run_workflow_action(ui, action, controller, &mut self.io_flow);
                    }
                }
                NodeGraphAction::ReloadWorkflows => {
                    self.io_flow.refresh_library();
                    ui.request_repaint();
                }
                NodeGraphAction::OpenCommonSettings(page) => {
                    if self.sidebar_dialog == Some(SidebarDialog::Resources) {
                        self.sidebar_dialog = Some(SidebarDialog::Settings);
                    }
                    self.graph_workspace = false;
                    if let Some(p) = page {
                        self.frame.follow_link(p);
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::OpenSettings(page) => {
                    self.sidebar_dialog = Some(SidebarDialog::Settings);
                    self.graph_workspace = false;
                    if let Some(page) = page {
                        self.frame.follow_link(page);
                    } else {
                        self.frame.open_page(PageId::Appearance);
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::SaveProject { draft_id, project } => {
                    if let Some(controller) = &self.realtime
                        && let Some(saved) = self.io_flow.save(controller, *project)
                    {
                        self.node_graph.on_saved_project(draft_id, saved);
                    }
                    self.node_graph.await_answer();
                    ui.request_repaint();
                }
                NodeGraphAction::Files(action) => {
                    if let Some(controller) = &self.realtime {
                        self.io_flow.files(controller, action);
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::ApplyProject(project) => {
                    if let Some(controller) = &self.realtime {
                        self.io_flow.switch(controller, ProjectAction::Apply(project));
                        ui.waker().wake();
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::RestorePrevious => {
                    self.restore_previous();
                    ui.waker().wake();
                    ui.request_repaint();
                }
                NodeGraphAction::StopAll => {
                    self.ask_stop(AskedIn::Main);
                    ui.request_repaint();
                }
                NodeGraphAction::ConfirmStopAll => {
                    self.execute_armed_stop(ui);
                }
                NodeGraphAction::ConfirmQuit => {
                    self.execute_armed_quit(ui);
                }
                NodeGraphAction::ToggleMute => {
                    toggle_mute_clicked = true;
                }
                NodeGraphAction::ToggleFeature(feature) => {
                    if let Some(link) = self.core_link.clone() {
                        let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
                        self.press_switch_with(feature, &link, &inputs, Instant::now());
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::ToggleCaptionOverlay => {
                    if let (Some(realtime), Some(on)) = (&self.realtime, bar_caption_overlay) {
                        realtime.set_caption_overlay_enabled(!on);
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::ToggleChat => {
                    let on = bar_chat.and_then(|chat| chat.on.ok());
                    if let (Some(link), Some(on)) = (self.core_link.clone(), on) {
                        let on = !self.panel_writes.switch_value(PANEL_CHAT, on);
                        self.panel_writes.send_command(
                            &link,
                            PANEL_CHAT,
                            astarot_core::dispatch::CoreCommand::SetSwitch {
                                switch: astarot_core::dispatch::CoreSwitch::SendMessageToVrc,
                                enabled: on,
                            },
                        );
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::OpenFiles => {
                    self.node_graph.ask_for_files();
                    ui.request_repaint();
                }
                NodeGraphAction::OpenFocusedText(project, id) => {
                    self.open_focused_text(ui, project, id);
                }
                NodeGraphAction::TriggerScreenRegionOnce(node_id) => {
                    if let Some(link) = self.core_link.clone() {
                        link.send_command(astarot_core::dispatch::CoreCommand::TriggerScreenRegionCaptureOnce {
                            node_id: Some(node_id),
                        });
                    }
                    ui.request_repaint();
                }
                NodeGraphAction::OpenInGraph(id) => {
                    self.sidebar_dialog = None;
                    self.node_graph.open_workflow(id);
                    self.graph_workspace = true;
                    ui.request_repaint();
                }
                NodeGraphAction::DismissIoReason => {
                    self.switches.clear_explained();
                    self.switches.clear_refusal();
                    ui.request_repaint();
                }
                NodeGraphAction::PersistViewState(state) => {
                    let result = state.save(&self.config.environment().state_dir);
                    self.node_graph.observe_view_state_save(result);
                }
                NodeGraphAction::Quit => self.ending = Some(Ending::Quit),
                NodeGraphAction::Restart => self.ending = Some(Ending::Restart),
                NodeGraphAction::RestartPutOff => {
                    self.updater.put_off_restart();
                    ui.request_repaint();
                }
            }
        }
        if let Some(controller) = &self.realtime {
            self.io_flow.confirm_switch(ui, &theme, controller, requested);
        }
        if stop_speech_clicked {
            if let Some(link) = self.core_link.clone() {
                self.voice.press_stop(&link, Instant::now());
                self.read_voice();
            }
            ui.request_repaint();
        }
        if toggle_mute_clicked {
            self.apply_command(AppCommand::ToggleMute);
            ui.request_repaint();
        }
        let frame_layout = self.frame.layout();
        // Over the page of the settings, clear of what stands left of it.
        let page_left = if self.graph_workspace { 0.0 } else { frame_layout.page.x };
        place_toasts(ui, &theme, ToastPlacement::Settings, page_left, if self.graph_workspace { 0.0 } else { frame_layout.page.y.max(0.0) });
        // A row of the page led to another page: it is shown from the next frame, whichever of
        // the two layouts drew the page.
        if let Some(page) = self.page_to_open.take() {
            if page != PageId::Transcription || self.frame.page() != PageId::TalkAi
                || !self.frame.open_setting(crate::transcription_page::rows::LISTENING_MODEL)
            {
                self.frame.follow_link(page);
            }
            ui.request_repaint();
        }
        if self.frame.take_config_written() {
            self.refresh_config_rows();
        }
        if self.frame.take_open_first_run() {
            self.first_run.open();
            ui.request_repaint();
        }
        // A theme the core saved since the last frame is the one to draw with.
        // The theme and the value it is compared with come from one read: a theme saved
        // between two reads would otherwise be marked as drawn while another is drawn.
        let appearance = self.config.appearance();
        if appearance.theme != self.applied_theme {
            self.theme = theme_of(&appearance, self.platform.accessibility.prefers_reduced_motion());
            self.applied_theme = appearance.theme;
            ui.set_theme(self.theme.to_cpui_theme());
            ui.request_repaint();
        }
        if apply_saved_language(ui, &self.config, &mut self.applied_language) {
            self.platform.tray.set_labels(tray_labels());
            // Only the option labels are cached. Reloading all settings would discard edits.
            self.font_options = build_font_options(&self.font_family, &self.font_config.strategy);
            self.compute_device_options = compute_device_options(&self.compute_devices);
            if let Some(device) = self.compute_devices.iter().find(|device| compute_device_key(device) == self.selected_compute_device_key) {
                self.compute_type_options = build_compute_type_options(&device.compute_types, &self.compute_type);
            }
        }

        if let Some(prev_unified) = self.prev_unified_scroll
            && prev_unified == use_unified_scroll
            && body_rect.h > 0.0
        {
            self.last_layout = Some(LayoutMetrics {
                unified_scroll: prev_unified,
                body_rect,
                footer_rect,
            });
        } else {
            self.last_layout = None;
        }
        self.prev_unified_scroll = Some(use_unified_scroll);

        // Apply mutations directly against `astarot_core::config::Config`.
        self.commit_llm_instructions();
        self.commit_compute_device();
        self.commit_compute_type();
        self.commit_font_family();
        // A slider saves when it is let go (DESIGN.md): a step by the keyboard or by assistive
        // technology holds nothing, and is saved at once.
        let size = self.persisted_ui_scaling;
        if !self.ui_scaling_held {
            self.commit_ui_scaling(ui);
        }
        self.ui_scaling_applied = self.persisted_ui_scaling != size;

        if foreground_changed {
            match self.config.write(keys::ENABLE_FOREGROUND, self.foreground) {
                Ok(stored) => {
                    self.foreground = stored;
                    self.main_on_top = Some(stored);
                    ui.set_always_on_top(stored);
                    self.platform.chrome.set_always_on_top(stored);
                    self.record_row_change("display.foreground", if stored {
                        tr!(text::status::FOREGROUND_ON).to_string()
                    } else {
                        tr!(text::status::FOREGROUND_OFF).to_string()
                    });
                }
                Err(_) => {
                    self.foreground = self.config.read(keys::ENABLE_FOREGROUND);
                    self.record_write_err(&text::display::FOREGROUND.to_string(), text::status::REFUSED_UPDATE);
                }
            }
        }
        if auto_clear_changed {
            match self
                .config
                .write(keys::AUTO_CLEAR_MESSAGE_BOX, self.auto_clear_message_box)
            {
                Ok(stored) => {
                    self.auto_clear_message_box = stored;
                    self.record_row_change("display.auto_clear", if stored {
                        tr!(text::status::AUTO_CLEAR_ON).to_string()
                    } else {
                        tr!(text::status::AUTO_CLEAR_OFF).to_string()
                    });
                }
                Err(_) => {
                    self.auto_clear_message_box = self.config.read(keys::AUTO_CLEAR_MESSAGE_BOX);
                    self.record_write_err(&config_page::others::auto_clear_the_message_box::LABEL.to_string(), text::status::REFUSED_UPDATE)
                }
            }
        }
        if show_resend_changed {
            match self
                .config
                .write(keys::SHOW_RESEND_BUTTON, self.show_resend_button)
            {
                Ok(stored) => {
                    self.show_resend_button = stored;
                    self.record_row_change("display.resend_button", if stored {
                        tr!(text::status::RESEND_BUTTON_ON).to_string()
                    } else {
                        tr!(text::status::RESEND_BUTTON_OFF).to_string()
                    });
                }
                Err(_) => {
                    self.show_resend_button = self.config.read(keys::SHOW_RESEND_BUTTON);
                    self.record_write_err(&config_page::appearance::show_resend_button::LABEL.to_string(), text::status::REFUSED_UPDATE)
                }
            }
        }
        if let Some(i) = clicked_row {
            self.selected_row = Some(i);
        }
        if clicked_save {
            let _ = self.save_now();
        }
        if clicked_reload {
            self.sync_from_config();
            ui.set_theme(self.theme.to_cpui_theme());
            self.record_write_ok(tr!(text::developer::RELOADED).to_string());
        }

        if let Some(target) = realtime_actions.open_page {
            self.frame.follow_link(target);
        }
        if realtime_actions.open_mic_model {
            self.frame.open_setting("transcription.mic_model");
            ui.request_repaint();
        }
        // An explicit press supersedes a queued start.
        if realtime_actions.start_mic || realtime_actions.stop_mic {
            self.switches.forget_queued(Feature::MicInput);
        }
        if let Some(ref realtime) = self.realtime {
            if realtime_actions.start_mic {
                realtime.start_mic_pipeline();
            }
            if realtime_actions.stop_mic {
                realtime.stop_mic_pipeline();
            }
            if realtime_actions.refresh_mics {
                realtime.refresh_mic_devices();
            }
            // The switch first: with it on, the select is disabled and has nothing to say.
            if self.auto_mic_select != self.persisted_auto_mic_select {
                self.persisted_auto_mic_select = self.auto_mic_select;
                realtime.set_auto_mic_select(self.auto_mic_select);
            } else if self.selected_mic != self.persisted_mic {
                self.persisted_mic = self.selected_mic.clone();
                if !self.selected_mic.is_empty() {
                    realtime.select_mic_device(&self.selected_mic);
                }
            }
            // The hotkeys start from what the screen asked for until the core answers it.
            if realtime_actions.translation_toggled {
                self.switches.note_asked(Feature::Translation, self.realtime_translation, Instant::now());
                self.translation_hotkey.ask(self.realtime_translation, Instant::now());
                realtime.set_translation_enabled(self.realtime_translation);
            }
            if realtime_actions.chatbox_toggled {
                realtime.set_send_to_chatbox(self.realtime_chatbox);
            }
            if realtime_actions.tts_toggled {
                self.switches.note_asked(Feature::Tts, self.realtime_tts, Instant::now());
                self.tts_hotkey.ask(self.realtime_tts, Instant::now());
                realtime.set_tts_enabled(self.realtime_tts);
            }
            if realtime_actions.caption_overlay_toggled {
                realtime.set_caption_overlay_enabled(self.realtime_caption_overlay);
            }
        }

        if window_actions.minimize {
            ui.minimize_window();
        }
        if window_actions.toggle_maximize {
            ui.set_window_maximized(!ui.window_maximized());
        }
        if window_actions.close {
            self.request_close(ui);
        }

        // Always keep background polling running, even while a modal is shown.
        if self.virtual_mic.is_open()
            && let Some(link) = self.core_link.clone()
            && let Some(wait) = self.virtual_mic.poll(&link, Instant::now())
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        if let Some(link) = self.core_link.clone() {
            self.telemetry.poll(&link);
            // The first-run setup opens by itself once, after the notice is settled and no other
            // modal is blocking it, so the persisted auto-open flag is never consumed unseen.
            let can_auto_open = self.telemetry.is_settled()
                && !self.has_page_dialog_open(ui)
                && !self.virtual_mic.is_open()
                && !self.startup_failure_pending(&link);
            self.first_run.poll(&link, can_auto_open);
            let poll_vrchat = (self.first_run.is_open() && self.first_run.step() == first_run::Step::Prepare)
                || !self.config.read(keys::WORKFLOW_CARD_DISMISSED);
            if let Some(wait) = self.setup_monitor.poll(&link, &self.config, Instant::now(), poll_vrchat) {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            // What the core says by itself: its notices show here unless the control panel is open
            // and shows them.
            self.hear_notices(&link);
            self.say_mic_wait(ui, &link);
        }
        self.say_caption_window(ui);
        // Leave notices to a recently drawn panel. If it was minimized, settings takes
        // over. Local notices (including an unsuccessful update) need no core link.
        if let Some(wait) = self.panel_drawn.and_then(|drawn| PANEL_SHOWS_FOR.checked_sub(drawn.elapsed())) {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        } else {
            self.tell_notices(ui);
        }

        // Single-modal coordination: render at most one global dialog at a time and
        // never nest it on top of an open page or node-graph modal.
        self.show_focused_text(ui, &theme);
        self.show_active_global_modal(ui, &theme);

        self.end_when_asked(ui);

        // After everything that may have asked for a picker in this frame.
        self.dialog_pump.pump(ui, self.platform.dialogs.as_ref());
        self.node_graph.collect_paths(ui);

        if self
            .bench
            .end_frame(ui, render_start, is_new_frame, list_response.as_ref(), row_count)
        {
            self.shutdown_on_exit();
            ui.quit();
        }
    }

    /// The one place that decides what closing the window does: the close button, Alt+F4, the
    /// system menu and the taskbar all end here. With a tray icon the window hides and the app
    /// keeps running; otherwise it shuts down.
    fn close_requested(&mut self, window: Window) -> bool {
        if window == talk_ai::window() {
            if let Some(link) = &self.core_link {
                link.control_talk_ai(TalkAction::Stop, self.talk_indicator.pill_generation);
            }
            return false;
        }
        if window == quick_chat_window() {
            // Closes by itself, as Esc closes it: what is typed stays for the next time.
            self.quick_chat_closed();
            return true;
        }
        if window != Window::MAIN {
            // The control panel closes by itself: the app and the main window go on. What is
            // typed in its message box stays; VRChat's typing indicator goes with the panel.
            self.panel_theme = None;
            self.panel_drawn = None;
            self.panel_on_top = None;
            self.drop_stop_question(AskedIn::Panel);
            self.io_flow.forget();
            if let Some(link) = self.core_link.clone() {
                self.message.left(&link);
            }
            return true;
        }
        if !self.close_hides_to_tray() {
            if self.work_in_progress() {
                self.ask_to_quit(AskedIn::Main);
                return false;
            }
            if !self.may_leave_workflow(NodeGraphAction::Quit) {
                return false;
            }
        }
        self.drop_stop_question(AskedIn::Main);
        // Closing the window leaves the field too: what is typed is saved, as on leaving it.
        // So is what is typed on the advanced page, also when the app stays in the tray.
        self.save_llm_instructions_on_leaving();
        self.downloads.set_catalog_visible(false);
        self.resources.left();
        self.advanced.left(&self.config, self.core_link.as_deref());
        self.talk_ai.left(self.core_link.as_deref());
        self.ocr.left(&self.config, self.core_link.as_deref());
        self.translation_page.left(&self.config, self.core_link.as_deref());
        self.transcription_page.left(&self.config, self.core_link.as_deref());
        self.tts_page.left(&self.config, self.core_link.as_deref());
        self.rvc.left(&self.config, self.core_link.as_deref());
        self.saved_phrases.left(&self.config, self.core_link.as_deref());
        self.experimental.left(&self.config, self.core_link.as_deref());
        // A volume check stops with the window: no device stays open for a meter nobody sees.
        // What is typed on the Device and Appearance pages is sent as on leaving them.
        self.device.left(&self.config, self.core_link.as_deref());
        self.appearance.left(&self.config, self.core_link.as_deref());
        // The hotkeys paused for their page work again, also while the window is hidden.
        self.hotkeys_page.left(&self.config, self.core_link.as_deref(), self.platform.hotkeys.as_ref());
        if self.close_hides_to_tray() {
            if self.platform.chrome.hide_window() {
                // Hidden in the tray, the window may still draw: its Hotkeys page does not
                // pause the hotkeys again until it is shown.
                self.hidden_in_tray = true;
                return false;
            }
            if self.main_window_options.is_some() {
                // No window host hides it: the window closes, the app stays, and the tray opens
                // the window again. The next window sets itself up as the first one did.
                self.focused_text = None;
                self.closed_to_tray = true;
                self.appearance_initialized = false;
                return true;
            }
        }
        // Closing for good: nothing stays in the tray, and no other window keeps the app.
        self.closed_to_tray = false;
        self.ended = true;
        self.save_typed_before_exit();
        self.shutdown_on_exit();
        true
    }

    /// Runs when the app starts, when it is woken and after a window closes, also while no
    /// window draws: carries out what the OS side left in `Platform::commands`.
    fn update(&mut self, app: &mut AppControl<'_>) {
        // Asked here and not in `ui`: a minimized window draws no frame on Windows.
        let minimized = app.is_window_minimized(Window::MAIN);
        if minimized && !self.main_minimized {
            // Minimized again: its next return asks for a turn again.
            self.restore_woken = false;
        }
        self.main_minimized = minimized;
        self.visibility_hotkey.observe(self.main_minimized);
        if !self.commands_waker_set {
            self.commands_waker_set = true;
            self.advanced.set_folder_waker(app.waker());
            let waker = app.waker();
            self.platform.commands.set_waker(Arc::new(move || waker.wake()));
        }
        // While the window is hidden in the tray, or closed with the app in the tray, no page is
        // seen: a change of a hotkey that was on its way is waited for here, and the hotkeys are
        // bound again once it is answered; a volume check that was being started as the window
        // went is stopped from here once it is answered.
        let away = self.hidden_in_tray || self.closed_to_tray || self.window_minimized();
        let unseen = away || !self.main_focused;
        // The graph has a Resources screen of its own, which measures as the settings' page does:
        // for as long as the window shows, also beside the window of a game that has the keyboard.
        if away || self.graph_workspace && !(self.node_graph.shows_resources() || self.sidebar_dialog == Some(SidebarDialog::Resources)) {
            self.resources.left();
        }
        if !self.graph_workspace {
            self.node_graph.settings.left();
        }
        if unseen || self.graph_workspace {
            self.saved_phrases.left(&self.config, self.core_link.as_deref());
            self.hotkeys_page.left(&self.config, self.core_link.as_deref(), self.platform.hotkeys.as_ref());
        }
        let hidden = self.hidden_in_tray || self.closed_to_tray || self.window_minimized();
        // The detail panel of a node lists models too.
        if hidden || (self.graph_workspace && self.sidebar_dialog != Some(SidebarDialog::Models) && !self.node_graph.models.shows_list()) {
            self.downloads.set_catalog_visible(false);
        }
        if hidden || self.graph_workspace {
            self.device.left(&self.config, self.core_link.as_deref());
            // A name typed on the Experimental features page is saved as on leaving it: no frame
            // of the page notices that it went.
            self.experimental.left(&self.config, self.core_link.as_deref());
        }
        if app.windows().contains(&Window::MAIN) {
            self.main_window_is_open();
        }
        // With a tray icon the voice is read every second, also while no window draws: the
        // tray menu's Stop speech and Mute then say what a press would do now.
        if self.voice_clock.is_none() && self.core_link.is_some() && self.platform.tray.is_available() {
            let waker = app.waker();
            self.voice_clock = VoiceClock::start(move || waker.wake());
        }
        // The voice's answers first, so that a command reads the state as the core has it; the
        // presses that waited are made only after the commands, below.
        self.read_voice();
        self.sync_live_editor_state();
        // Also while no window draws: a stop of the GPU check pressed before the check ran is
        // sent, and a folder of the logs saved with "Open" is opened once it is taken.
        if let Some(link) = self.core_link.clone() {
            let now = Instant::now();
            let _ = self.saved_phrases.waits(&link);
            let _ = self.advanced.poll_away(&link, now);
            let recognition = self.transcription_page.poll_background(&link, &self.config, now);
            let speech = self.tts_page.poll_background(&link, &self.config, now);
            let catalog = if self.downloads.has_workflow() {
                self.downloads.poll_with(&link, Some(&self.config), now)
            } else { None };
            let user_models = self.poll_background_user_models(&link, now);
            let talk = self.update_talk(app);
            let switching = self.poll_project_switch();
            if let Some(wait) = [recognition, speech, catalog, user_models, talk, switching].into_iter().flatten().min() {
                if self.model_wake.is_none() {
                    self.model_wake = model_timer(app.waker());
                }
                if let Some(timer) = &self.model_wake {
                    if timer.send(now + wait.max(Duration::from_millis(16))).is_err() && talk.is_some() {
                        link.stop_talk_ai();
                    }
                } else if talk.is_some() {
                    link.stop_talk_ai();
                }
            } else {
                self.model_wake = None;
            }
        }
        // Also while no window draws (a minimized one draws no frame): an install that has ended
        // woke the app, and a ready one restarts it as the user's press asked, as in a frame.
        self.updater.poll_install();
        if self.updater.take_restart() {
            self.platform.commands.send(AppCommand::Restart);
        }
        for command in self.platform.commands.drain() {
            match self.apply_command(command) {
                CommandEffect::None => {}
                CommandEffect::FocusMainWindow => {
                    self.platform.chrome.request_focus();
                    app.focus_window(Window::MAIN);
                }
                CommandEffect::ReopenMainWindow => {
                    if let Some(options) = &self.main_window_options {
                        app.open_window(Window::MAIN, options.clone());
                    }
                }
                CommandEffect::OpenControlPanel => {
                    let panel = control_panel_window();
                    if app.windows().contains(&panel) {
                        app.focus_window(panel);
                    } else {
                        // The new window has not been told to stay on top. Forgotten here and
                        // not only where the panel closes: a frame drawn after the close was
                        // asked for tells the closing window again.
                        self.panel_on_top = None;
                        app.open_window(panel, self.control_panel_options());
                    }
                }
                CommandEffect::OpenQuickChat => {
                    let window = quick_chat_window();
                    // The field takes the keyboard in the window's next frame, also when the
                    // window was open behind another one.
                    self.quick_chat.opened();
                    if app.windows().contains(&window) {
                        app.focus_window(window);
                    } else {
                        self.quick_chat_theme = None;
                        app.open_window(window, self.quick_chat_options());
                    }
                }
                CommandEffect::Quit => {
                    app.quit();
                    return;
                }
            }
        }
        // After the commands: a press that waited for the core's first answers is carried out
        // here, and a second press already in the inbox takes it back before it is sent.
        self.sync_talk_band(app.is_window_visible(Window::MAIN));
        self.sync_voice();
        // A window closed to the tray leaves no window open and the app running. That holds
        // until the window is seen open again: a window asked for is not open yet when this
        // turn ends, and one that could not be made leaves the tray able to ask again.
        // Once the main window closed for good the core is stopped, so the app ends although
        // the control panel may still be open.
        if self.ended || (app.windows().is_empty() && !self.closed_to_tray) {
            app.quit();
        }
    }
}

/// What is left for CPUI to do after [`SettingsApp::apply_command`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandEffect {
    None,
    /// Bring the main window to the front with the keyboard, restoring it if minimized.
    FocusMainWindow,
    /// Open the main window again after it closed to the tray.
    ReopenMainWindow,
    /// Open the control panel's window, or bring it to the front when it is open.
    OpenControlPanel,
    /// Open the Quick Chat window with the keyboard in its field, or bring it to the front.
    OpenQuickChat,
    /// Close every window and end the window loop.
    Quit,
}

impl SettingsApp {

    /// Reads what the core said by itself since the last look. Why Chat reading did not start
    /// comes that way: it takes the place of the switch's own, vaguer refusal.
    fn hear_notices(&mut self, link: &CoreLink) {
        self.notices.poll(link);
        self.poll_hotkey_actions(link);
        self.node_graph.poll_speaker_names(link, self.realtime.as_deref(), &mut self.notices);
        self.phrase_sender.poll(link, &mut self.notices);
        self.glossary.poll(link, &mut self.notices);
        // The saved phrases' keys are bound while their feature is on, and only then.
        let served = crate::hotkeys_page::served_actions(&self.config);
        let workflow_changed = self.hotkeys_page.follow_workflow(link);
        if workflow_changed || self.served_bound != served {
            if workflow_changed || !self.served_bound.is_empty() {
                self.hotkeys_page.rebind(&self.config, self.platform.hotkeys.as_ref());
            }
            self.served_bound = served;
        }
        for failed in self.hotkeys_page.take_newly_unbound() {
            self.notices.add(crate::notices::unbound_hotkey_notice(&failed));
        }
        if self.notices.heard("/run/enable_ocr_capture") {
            self.switches.dismiss_refusal(Feature::ChatReading);
        }
        self.follow_avatar(link);
        let read = self.notices.seq();
        let talk_ai = self.config.read(keys::EXPERIMENTAL_FEATURES).talk_ai_enabled();
        let stopped = self.voice.state().stopped_from().max(self.realtime.as_ref().and_then(|realtime| realtime.last_stop().silent_from()));
        self.node_graph.hear(link, read, self.notices.take_history().collect(), talk_ai, stopped);
    }

    /// Does what the avatar's toggles asked for: sets the translation switch, the text to speech
    /// switch and the single-line captions to their toggles' values with the same presses as the
    /// control panel's, once each has settled, and chooses the languages asked for.
    fn follow_avatar(&mut self, link: &CoreLink) {
        let allowed = self.realtime.as_ref().is_none_or(|rt| rt.backend().core().avatar_link_enabled());
        self.avatar_controls.hear(link, allowed && crate::avatar_controls::controls_on(&self.config));
        // Dropped languages (another avatar, the controls turned off) take their read with them,
        // also when nothing else waits.
        if !self.avatar_controls.has_language() {
            self.avatar_language_read = None;
        }
        if !self.avatar_controls.is_waiting() || !link.is_ready() {
            return;
        }
        let now = Instant::now();
        let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
        let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
        self.switches.poll(link, now, &inputs);
        // The single-line captions are set as by the captions page's own switch, through its row:
        // one change on its way at a time, whoever asked for it, and a refusal shows under the row
        // as for a press of it.
        let captions_writes = self.captions.writes_mut();
        captions_writes.poll(link);
        let captions_changing = captions_writes.is_pending(crate::captions_page::SMALL_LOG_ROW);
        let captions_on: bool = self.config.read(keys::OVERLAY_SMALL_LOG);
        let switches = &self.switches;
        let presses = self.avatar_controls.presses(|target| match target {
            Target::Translation | Target::Tts => {
                let feature = if target == Target::Translation { Feature::Translation } else { Feature::Tts };
                // Before the core's first answers the switches cannot be pressed for good: the
                // value waits here, where a change of avatar drops it.
                let view = switches.view(feature, &inputs, now);
                SwitchNow { on: view.on, changing: view.pending || !switches.is_known() }
            }
            Target::Captions => SwitchNow { on: captions_on, changing: captions_changing },
        });
        for target in presses {
            match target {
                Target::Translation => { let _ = self.press_switch_with(Feature::Translation, link, &inputs, now); }
                Target::Tts => { let _ = self.press_switch_with(Feature::Tts, link, &inputs, now); }
                Target::Captions => {
                    self.captions.writes_mut().send_command(
                        link,
                        crate::captions_page::SMALL_LOG_ROW,
                        astarot_core::dispatch::CoreCommand::SetSwitch {
                            switch: astarot_core::dispatch::CoreSwitch::OverlaySmallLog,
                            enabled: !captions_on,
                        },
                    );
                }
            }
        }
        // The languages are chosen once their choices are read again: another screen may have
        // changed the preset in use since they were read. A language asked for later is read
        // for again, and an earlier read on its way is dropped.
        let asks = self.avatar_controls.language_asks();
        if self.avatar_controls.has_language() && self.avatar_language_read != Some(asks) {
            self.languages.refresh();
            self.avatar_language_read = Some(asks);
        }
        let _ = self.languages.poll(link, now);
        if self.languages.is_fresh()
            && self.avatar_language_read == Some(asks)
            && let Some((yours, key)) = self.avatar_controls.take_language()
        {
            // The language chosen already is not written again: the core takes a written
            // language as a change, and stops the microphone's speech in progress for it.
            let current = self.languages.view().and_then(|view| if yours { Some(view.yours) } else { view.targets.into_iter().next().map(|(key, _)| key) });
            let unchanged = current.as_deref() == Some(key.as_str());
            let asked = unchanged || if yours { self.languages.set_yours(link, &key) } else { self.languages.set_target(link, 0, &key) };
            // A change still on its way takes no other: this one is asked again next time.
            if !asked && self.languages.view().is_some_and(|view| view.languages.iter().any(|known| known.value == key)) {
                self.avatar_controls.keep_language(yours, key);
            }
            // The next language is chosen from choices read again after this one.
            self.avatar_language_read = None;
        }
    }

    /// Whether any global modal (`STARTUP_FAILURE_DIALOG`, `GUIDE_DIALOG`, `NOTICE_DIALOG`,
    /// `SETUP_DIALOG`) is currently open in CPUI.
    fn has_global_dialog_open(&self, ui: &Ui<'_>) -> bool {
        [
            STARTUP_FAILURE_DIALOG,
            crate::virtual_mic::GUIDE_DIALOG,
            crate::telemetry::NOTICE_DIALOG,
            crate::first_run::SETUP_DIALOG,
        ]
        .iter()
        .any(|key| ui.is_dialog_open(*key))
    }

    /// Whether any page-local or node-graph modal (excluding global overlays and Stop All / Quit)
    /// is open in this window.
    fn has_page_dialog_open(&self, ui: &Ui<'_>) -> bool {
        let dialog_keys = [
            crate::font_downloads::DIALOG,
            focused_text::DIALOG,
            crate::model_downloads::REVIEW_DIALOG,
            crate::model_downloads::CANCEL_DIALOG,
            crate::runtime_setup::REVIEW_DIALOG,
            crate::translation_page::LICENSE_DIALOG,
            crate::talk_ai_page::REVIEW_DIALOG,
            crate::talk_ai_page::transcript::CLEAR,
            crate::stream_servers::TOKEN_DIALOG,
            crate::io_flow::IoFlow::WORKFLOW_SWITCH_DIALOG,
            crate::bundled_asr_proposal::DIALOG_KEY,
            crate::bundled_asr_proposal::DOWNLOADS_DIALOG_KEY,
            crate::bundled_asr_proposal::TRANSCRIPTION_DIALOG_KEY,
            crate::bundled_asr_proposal::USER_MODELS_DIALOG_KEY,
            crate::bundled_asr_proposal::TTS_DIALOG_KEY,
            crate::plugins_page::CONSENT_DIALOG,
        ];
        self.node_graph.any_dialog_open(ui) || dialog_keys.iter().any(|key| ui.is_dialog_open(*key))
    }

    /// Whether the startup-failure modal should currently take over the window.
    fn startup_failure_pending(&self, link: &CoreLink) -> bool {
        link.exit_code().is_some() && !self.notices.was_ready() && !self.startup_failure_closed
    }

    /// Coordinates the independent global modals (`STARTUP_FAILURE_DIALOG`, `GUIDE_DIALOG`,
    /// `NOTICE_DIALOG`, `SETUP_DIALOG`) so at most one displays at a time and never over a
    /// page/graph modal.
    fn show_active_global_modal(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        if !self.telemetry.notice_is_due() && ui.is_dialog_open(crate::telemetry::NOTICE_DIALOG) {
            ui.close_dialog(crate::telemetry::NOTICE_DIALOG);
        }
        if !self.first_run.is_open() && ui.is_dialog_open(crate::first_run::SETUP_DIALOG) {
            ui.close_dialog(crate::first_run::SETUP_DIALOG);
        }

        let startup_link = self.core_link.clone().filter(|link| self.startup_failure_pending(link));
        if let Some(link) = startup_link {
            for key in [
                crate::virtual_mic::GUIDE_DIALOG,
                crate::telemetry::NOTICE_DIALOG,
                crate::first_run::SETUP_DIALOG,
            ] {
                if ui.is_dialog_open(key) {
                    ui.close_dialog(key);
                }
            }
            self.show_startup_failure(ui, theme, &link);
            return;
        }

        if self.has_page_dialog_open(ui) {
            return;
        }

        // Let an already-open global modal finish before handing off to another pending one.
        if ui.is_dialog_open(crate::telemetry::NOTICE_DIALOG) {
            if let Some(link) = self.core_link.clone() {
                self.telemetry.show_notice(ui, theme, Some(&link));
            }
            return;
        }
        if ui.is_dialog_open(crate::first_run::SETUP_DIALOG) {
            self.show_first_run(ui, theme);
            return;
        }

        if self.virtual_mic.is_open() {
            if let Some(link) = self.core_link.clone() {
                let action = self.virtual_mic.show_guide(ui, theme, Some(&link), self.platform.urls.as_ref());
                if action == Some(GuideAction::OpenTtsSettings) {
                    self.leave_graph_for(Some(PageId::Tts));
                }
            }
        } else if self.telemetry.notice_is_due() {
            if let Some(link) = self.core_link.clone() {
                self.telemetry.show_notice(ui, theme, Some(&link));
            }
        } else if self.first_run.is_open() {
            self.show_first_run(ui, theme);
        }
    }

    /// A core that ended before it was ever ready did not start: says how its start-up ended
    /// and what to do, with the two ways on, starting again and quitting. Shown once; put away,
    /// it stays away for this run, and the panel goes on saying that the core is gone.
    fn show_startup_failure(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: &CoreLink) {
        let failed = link.exit_code().filter(|_| !self.notices.was_ready());
        let Some(exit_code) = failed.filter(|_| !self.startup_failure_closed) else {
            return;
        };
        if !ui.is_dialog_open(STARTUP_FAILURE_DIALOG) {
            if self.startup_failure_shown {
                // Closed by Escape or a press outside.
                self.startup_failure_closed = true;
                return;
            }
            self.startup_failure_shown = true;
            ui.open_dialog(STARTUP_FAILURE_DIALOG);
        }
        let (mut retry, mut quit) = (false, false);
        let title = tr!(common_error::BACKEND_STARTUP_TITLE).to_string();
        dialog(ui, theme, STARTUP_FAILURE_DIALOG, &title, |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-sm">
                    <text>{startup_failure_reason(exit_code)}</text>
                    <text class="text-description">{tr!(common_error::BACKEND_STARTUP_NEXT)}</text>
                    <row class="w-full gap-sm justify-end">
                        {
                            quit = ui.button(tr!(common_error::BACKEND_STARTUP_QUIT)).outline().clicked();
                            let again = ui.button(tr!(common_error::BACKEND_STARTUP_RETRY)).primary().response();
                            focus_when_shown(ui, &again);
                            retry = again.clicked();
                        }
                    </row>
                </col>
            });
        });
        // Starting again is a quit followed by a new run, as for a setting that needs one.
        if retry {
            self.platform.commands.send(AppCommand::Restart);
        } else if quit && self.may_leave_workflow(NodeGraphAction::Quit) {
            // The press is an answer to a question already.
            self.ending = Some(Ending::Quit);
        }
    }

    /// Tells the notices that wait in the bottom bar of the main window.
    fn tell_notices(&mut self, ui: &mut Ui<'_>) {
        for notice in self.notices.take() {
            ui.request_repaint();
            if let Some(replaced) = &notice.replaces {
                self.node_graph.unsay(replaced);
            }
            // A success puts away the failure it ends, and is not told by itself unless it answers
            // the user. The graph has why the way back from a stop failed beside its button.
            let recovery = notice.key == RECOVERY_NOTICE;
            let told = if recovery { !(self.graph_workspace && self.node_graph.recovery.available) } else { notice.tone != NoticeTone::Success };
            if told {
                self.node_graph.say(notice);
            }
        }
    }

    /// Tells in the bottom bar what became of the last press of the voice's controls, also of one
    /// from a hotkey or the tray.
    fn tell_voice(&mut self, voice: &VoiceState) {
        if voice.stop_phase() == StopPhase::Stopped && self.stop_announced != Some(voice.stops()) {
            self.stop_announced = Some(voice.stops());
            self.node_graph.say(Notice {
                tone: NoticeTone::Info, text: tr!(voice_ui::TOPBAR_STOPPED_ANNOUNCE).to_string(), key: "voice_stopped".into(),
                sticky: false, replaces: None,
            });
        }
        if self.voice_refusal_told.as_ref() != voice.refusal() {
            self.voice_refusal_told = voice.refusal().cloned();
            match voice.refusal() {
                Some(refusal) => {
                    let notice = Notice { tone: NoticeTone::Failed, text: refusal.words(), key: "voice_refusal".into(), sticky: true, replaces: None };
                    self.node_graph.notify(notice.clone());
                    self.node_graph.say(notice);
                }
                None => self.node_graph.unsay("voice_refusal"),
            }
        }
    }

    /// Says that Mic input's microphone has not opened yet, once for each wait. The notice stays
    /// until the wait ends or the user closes it. Every window that shows notices calls this:
    /// a toast can only be put away in the window it shows in.
    fn say_mic_wait(&mut self, ui: &mut Ui<'_>, link: &CoreLink) {
        let now = Instant::now();
        let snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
        let inputs = SwitchInputs { realtime: snap.as_ref(), muted: self.voice.state().muted() };
        let on = self.switches.follow_mic(link, now, &inputs);
        if on {
            ui.request_repaint_after(self.switches.next_poll(now).max(Duration::from_millis(16)));
        }
        let Some(wait) = self.switches.mic_open_wait().filter(|_| on) else {
            ui.close_toast(MIC_WAIT);
            self.node_graph.unsay(MIC_WAIT);
            return;
        };
        if self.mic_wait_said.as_deref() != Some(wait) {
            self.mic_wait_said = Some(wait.to_owned());
            self.notices.add(mic_wait_notice());
        }
    }

    /// Says what is wrong with the desktop captions' window, once until it is over. Like
    /// [`Self::say_mic_wait`], every window that shows notices calls this. A desktop that cannot
    /// show the window at all is told only while the captions are on.
    fn say_caption_window(&mut self, ui: &mut Ui<'_>) {
        let snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
        let trouble = snap.filter(|snap| snap.caption_overlay_available || snap.caption_overlay_enabled).and_then(|snap| snap.caption_overlay_note);
        let words = trouble.map(|trouble| trouble.words);
        match words {
            None => {
                ui.close_toast(CAPTION_WINDOW);
                self.node_graph.unsay(CAPTION_WINDOW);
            }
            Some(words) if self.caption_window_said != Some(words) => self.notices.add(caption_window_notice(words)),
            Some(_) => {}
        }
        self.caption_window_said = words;
    }

    /// Shows the notices that wait, in the window of the control panel. Each keeps the place of an
    /// earlier one about the same thing; one that tells of a failure that lasts stays until it
    /// is closed. What the panel says at a switch (`at_switch`) is not said again: the notice
    /// would lie over the switches.
    fn show_notices(&mut self, ui: &mut Ui<'_>, at_switch: Option<&str>) {
        if let Ok(mut pending) = self.plugin_action_notices.lock()
            && !pending.is_empty()
        {
            for notice in pending.drain(..) {
                self.notices.add(notice);
            }
        }
        if let Some((key, _)) = self.failure_shown.take_if(|(_, text)| Some(text.as_str()) == at_switch) {
            ui.close_toast(key);
        }
        for Notice { tone, text, key, sticky, replaces } in self.notices.take() {
            if let Some(replaced) = replaces {
                ui.close_toast(replaced);
            }
            if tone == NoticeTone::Failed {
                if Some(text.as_str()) == at_switch {
                    ui.close_toast(key);
                    continue;
                }
                self.failure_shown = Some((key.clone(), text.clone()));
            }
            ui.request_repaint();
            let tone = match tone {
                NoticeTone::Info => ToastTone::Info,
                NoticeTone::Warning => ToastTone::Warning,
                NoticeTone::Failed => ToastTone::Failed,
                NoticeTone::Success => ToastTone::Success,
            };
            let shown = segal_cpui::widgets::compact_toast(ui, tone, text).key(key);
            if sticky {
                shown.persistent();
            } else {
                shown.duration(NOTICE_STAYS);
            }
        }
    }

    /// What the control panel's window opens with: the main window's look, in the panel's size
    /// and with the system's title bar, so it can be moved and closed as any window. It opens in
    /// the bottom right corner of the primary monitor's work area, beside the tray, where that is
    /// known; elsewhere the system places it.
    pub fn control_panel_options(&self) -> cpui::Options {
        let mut options = self.main_window_options.clone().unwrap_or_default();
        options.title = astarot_i18n::keys::cpui::PANEL_WINDOW.to_string();
        options.size = CONTROL_PANEL_SIZE;
        options.min_size = Some(CONTROL_PANEL_MIN_SIZE);
        options.max_size = None;
        options.position = self.platform.chrome.work_area().map(|area| area.bottom_right(CONTROL_PANEL_SIZE, CONTROL_PANEL_GAP));
        options.decorations = true;
        options.integrated_title_bar = false;
        options.fullscreen = false;
        options.resizable = true;
        options
    }

    fn review_after_reconnect(&mut self, link: &CoreLink) -> String {
        use astarot_i18n::keys::message_outputs as words;
        if !link.is_ready() { return words::OFFLINE.to_string(); }
        let running = stop_question::running_now(link.backend().core(), self.downloading());
        format!("{}\n{running}", words::RECONNECTED)
    }

    /// A frame of the control panel's window.
    fn control_panel_ui(&mut self, ui: &mut Ui<'_>) {
        // The panel's window has a theme of its own: it follows the settings also while it is
        // open, so a UI size changed in the settings shows here without opening it again.
        let cpui_theme = self.theme.to_cpui_theme();
        if self.panel_theme != Some(cpui_theme) {
            self.panel_theme = Some(cpui_theme);
            ui.set_themes(cpui_theme, cpui_theme);
            ui.set_appearance(Appearance::Dark);
        }
        // Always on top holds for the panel as for the main window, as it is saved now.
        let on_top: bool = self.config.read(keys::ENABLE_FOREGROUND);
        if self.panel_on_top != Some(on_top) {
            self.panel_on_top = Some(on_top);
            ui.set_always_on_top(on_top);
        }
        // While the panel shows the voice, it reads it: a frame is drawn when the next read or
        // the next change of the stop's words is due.
        let voice_wait = self.read_voice();
        let now = Instant::now();
        self.panel_drawn = Some(now);
        let link = self.core_link.clone();
        let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
        let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
        // The switches read their state while the panel shows them, and only then. A press that
        // waited for the core's first answers is made after the inbox's commands, not here
        // ([`Self::press_waiting`]): a second press there takes it back first.
        let switch_wait = link.as_ref().map(|link| {
            self.switches.poll(link, now, &inputs);
            self.switches.next_poll(now)
        });
        // The answers are in and a press waits for them: the app's next turn makes it.
        if self.switches.has_queued() && self.switches.is_known() {
            self.platform.commands.wake();
        }
        // A core that has ended is read no more: no frame is asked for on its account.
        let ended = link.as_ref().is_some_and(|link| link.exit_code().is_some());
        if let Some(wait) = [voice_wait, switch_wait].into_iter().flatten().min().filter(|_| !ended) {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let theme = self.theme;
        let ready = link.as_ref().is_some_and(|link| link.is_ready());
        let views = if link.is_some() { self.switches.views(&inputs, now) } else { Vec::new() };
        let refusal = self.switch_refusal(realtime_snap.as_ref());
        // The message box sends through the core, by the saved rules for Enter and the button.
        if let Some(link) = &link {
            self.message.observe_link(link);
            self.message.poll(link);
            self.panel.recovery = if self.message.needs_review() {
                Some(self.review_after_reconnect(link))
            } else if self.message.timed_out(now) {
                Some(astarot_i18n::keys::message_outputs::NO_RECEIPT.to_string())
            } else {
                None
            };
            if self.message.is_sending() {
                ui.request_repaint_after(Duration::from_millis(100));
            }
            if let Some(last) = self.message.take_accepted() {
                if self.message.text == last.1 && self.config.read(keys::AUTO_CLEAR_MESSAGE_BOX) {
                    self.message.text.clear();
                }
                self.panel.remember(last);
            }
            self.panel.held_count = link.held_count();
            self.panel.overflow = link.held_overflow();
        }
        // Both rules as the core has them now: another screen may have changed them since.
        let rules = SendRules::from_settings(&self.config.read(keys::SEND_MESSAGE_BUTTON_TYPE), self.config.read(keys::AUTO_CLEAR_MESSAGE_BOX));
        let failure = self.message.failure().map(str::to_owned);
        let waiting_for_logs = self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE));
        if waiting_for_logs {
            ui.request_repaint_after(Duration::from_millis(50));
        }
        let message = link.as_ref().map(|_| MessageView { rules, waiting_for_logs, sending: self.message.is_sending(), failure: failure.as_deref() });
        if let Some(link) = &link {
            self.panel_writes.poll(link);
        }
        let workflows = self.realtime.clone().filter(|_| ready || ended).map(|controller| {
            ui.request_repaint_after(crate::io_flow::FLOW_EVERY);
            let refresh = self.io_flow.library_refresh_due(now);
            let projects = self.io_flow.projects(&controller, refresh);
            let audience = self.build_live_audience(Some(&projects));
            let running = controller.backend().core().running_workflow();
            WorkflowsView { projects, audience, running, offline: ended }
        });
        let caption_overlay = realtime_snap.as_ref().filter(|snap| snap.caption_overlay_available).map(|snap| snap.caption_overlay_enabled);
        // Whether messages go to VRChat, once the workflow is known that decides on it too.
        let chat_refusal = self.panel_writes.refusal(PANEL_CHAT).map(str::to_owned);
        let chat = workflows.as_ref().filter(|_| ready).map(|view| self.chat_view(&view.projects, chat_refusal.as_deref()));
        if self.panel_writes.has_pending() {
            ui.request_repaint_after(Duration::from_millis(50));
        }
        // The saved phrases with words or audio, while their feature is on.
        let phrases: Vec<crate::panel::PhraseButton> = if crate::saved_phrases_page::is_on(&self.config) {
            let modes = self.config.read(keys::SAVED_PHRASES);
            crate::saved_phrases_page::SLOTS
                .iter()
                .zip(crate::saved_phrases_page::slots(&self.config))
                .filter(|(_, slot)| !slot.text.trim().is_empty() || slot.audio.is_some())
                .map(|(id, slot)| crate::panel::PhraseButton { draft: modes.get(id).is_some_and(|s| s.draft && !s.text.trim().is_empty()), waiting_for_logs: waiting_for_logs && !slot.text.trim().is_empty(), slot: *id, label: crate::saved_phrases_page::button_label(&slot), audio: slot.audio.is_some() })
                .collect()
        } else {
            Vec::new()
        };
        let plugin_actions = if ready {
            self.realtime
                .as_ref()
                .map(|c| c.backend().core().active_plugin_actions())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let (armed_panel, escape_consumed) = self.prepare_armed_confirm(ui, &theme, AskedIn::Panel);
        let mut draft = std::mem::take(&mut self.message.text);
        self.panel.destinations = link.as_deref().map(crate::message_box::destinations).unwrap_or_default();
        let actions = self.panel.show(
            ui,
            &PanelContext {
                theme: &theme,
                ready,
                ended,
                startup_step: self.notices.startup_step(),
                talk: link.as_ref().map(|link| link.talk_ai()),
                voice: self.voice.state(),
                switches: &views,
                explained: self.switches.explained(),
                switch_refusal: refusal.as_ref(),
                message,
                chat,
                caption_overlay,
                workflows: workflows.as_ref(),
                phrases: &phrases,
                plugin_actions: &plugin_actions,
                armed_confirm: armed_panel,
                escape_consumed,
            },
            &mut draft,
        );
        self.message.text = draft;
        // The notices show where the user is: on the panel while it is open.
        if let Some(link) = &link {
            self.say_mic_wait(ui, link);
        }
        self.say_caption_window(ui);
        self.show_notices(ui, refusal.as_ref().map(|refusal| refusal.words.as_str()));
        let requested = actions.iter().any(|a| matches!(a, PanelAction::ApplyProject(_)));
        for action in actions {
            match action {
                PanelAction::DismissNotice => {
                    if let Some(controller) = &self.realtime {
                        self.io_flow.files(controller, crate::io_flow::FileAction::DismissNotice);
                    }
                    ui.request_repaint();
                }
                PanelAction::StopAll => {
                    self.ask_stop(AskedIn::Panel);
                    ui.request_repaint();
                }
                PanelAction::ConfirmStopAll => {
                    self.execute_armed_stop(ui);
                }
                PanelAction::ApplyProject(project) => {
                    if let Some(controller) = &self.realtime {
                        self.io_flow.switch(controller, ProjectAction::Apply(project));
                        // Start background polling even if this was the panel's last frame.
                        ui.waker().wake();
                    }
                    ui.request_repaint();
                }
                PanelAction::Toggle(feature) => {
                    if let Some(link) = &link {
                        self.press_switch_with(feature, link, &inputs, now);
                    }
                    ui.request_repaint();
                }
                PanelAction::ToggleCaptionOverlay => {
                    // The same switch as on the speech recognition page, with the core's value.
                    if let (Some(realtime), Some(on)) = (&self.realtime, caption_overlay) {
                        realtime.set_caption_overlay_enabled(!on);
                    }
                    ui.request_repaint();
                }
                PanelAction::ToggleChat => {
                    // The same setting as on the VRChat page. Where the first consent is missing
                    // there is nothing to turn, also when it went away since the press.
                    let on = chat.and_then(|chat| chat.on.ok());
                    if let (Some(link), Some(on)) = (&link, on) {
                        let on = !self.panel_writes.switch_value(PANEL_CHAT, on);
                        self.panel_writes.send_command(
                            link,
                            PANEL_CHAT,
                            astarot_core::dispatch::CoreCommand::SetSwitch {
                                switch: astarot_core::dispatch::CoreSwitch::SendMessageToVrc,
                                enabled: on,
                            },
                        );
                    }
                    ui.request_repaint();
                }
                PanelAction::OpenFiles => {
                    self.node_graph.ask_for_files();
                    self.platform.commands.send(AppCommand::OpenSettings);
                }
                PanelAction::DismissExplained => {
                    self.switches.clear_explained();
                    ui.request_repaint();
                }
                PanelAction::ResumeDraft => {
                    self.message.resume_editing();
                    ui.request_repaint();
                }
                PanelAction::OpenHeld => {
                    if let Some(link) = &link {
                        self.message.receive_held(link);
                    }
                    ui.request_repaint();
                }
                PanelAction::SendMessage => {
                    if let Some(link) = &link {
                        // Keep the draft available even when the link goes away mid-send.
                        self.message.submit(link, SendRules { clear_on_send: false, ..rules });
                    }
                    ui.request_repaint();
                }
                PanelAction::SendPhrase(slot) => {
                    if let Some(link) = &link {
                        self.send_saved_phrase(link, slot);
                    }
                    ui.request_repaint();
                }
                PanelAction::MessageEdited => {
                    if let Some(link) = &link {
                        self.message.edited(link, now);
                    }
                }
                PanelAction::MessageLeft => {
                    if let Some(link) = &link {
                        self.message.left(link);
                    }
                }
                // The settings open on the page that provides what the switch misses.
                PanelAction::OpenSettingsPage(page) => {
                    self.leave_graph_for(Some(page));
                    self.platform.commands.send(AppCommand::ShowMainWindow);
                }
                PanelAction::OpenInGraph(id) => {
                    self.node_graph.open_workflow(id);
                    self.graph_workspace = true;
                    self.platform.commands.send(AppCommand::ShowMainWindow);
                }
                PanelAction::Talk(control, generation) => {
                    self.apply_command(AppCommand::Talk(control, generation));
                }
                PanelAction::ToggleMute => {
                    self.apply_command(AppCommand::ToggleMute);
                    ui.request_repaint();
                }
                PanelAction::TriggerPluginAction { node_id, action_id } => {
                    self.trigger_plugin_action(node_id, action_id);
                    ui.request_repaint();
                }
                // The app's turn between frames carries these out, as it does for the tray.
                PanelAction::Restart => self.platform.commands.send(AppCommand::Restart),
                PanelAction::OpenStartupLogs => {
                    self.panel.logs_failed = astarot_platform::opener::open_startup_logs(&self.config.environment().state_dir).is_err();
                }
                PanelAction::OpenSettings => self.platform.commands.send(AppCommand::OpenSettings),
                PanelAction::Quit => {
                    if self.ask_to_quit(AskedIn::Panel) != CommandEffect::OpenControlPanel {
                        self.platform.commands.send(AppCommand::ShowMainWindow);
                    }
                    ui.request_repaint();
                }
                PanelAction::ConfirmQuit => {
                    self.execute_armed_quit(ui);
                }
                PanelAction::Close => {
                    self.panel_theme = None;
                    self.panel_drawn = None;
                    self.panel_on_top = None;
                    self.drop_stop_question(AskedIn::Panel);
                    self.io_flow.forget();
                    if let Some(link) = &link {
                        self.message.left(link);
                    }
                    ui.close_window();
                }
            }
        }
        if let Some(controller) = &self.realtime {
            self.io_flow.confirm_switch(ui, &theme, controller, requested);
        }
        self.end_when_asked(ui);
    }

    /// Runs one declared safe action on an active resident plugin node off the UI thread so it
    /// never blocks rendering, audio, or Mute/Stop All (ADR-034, Decision 11).
    fn trigger_plugin_action(&self, node_id: String, action_id: String) {
        let Some(controller) = self.realtime.clone() else { return };
        let core = Arc::clone(controller.backend().core());
        let label = core
            .active_plugin_actions()
            .into_iter()
            .find(|a| a.node_id == node_id && a.action_id == action_id)
            .map_or_else(|| action_id.clone(), |a| a.label);
        let inbox = Arc::clone(&self.plugin_action_notices);
        let commands = Arc::clone(&self.platform.commands);
        let _ = std::thread::Builder::new().spawn(move || {
            let notice = match core.trigger_plugin_action(&node_id, &action_id) {
                Ok(Some(message)) => Notice {
                    tone: NoticeTone::Info,
                    text: message,
                    key: format!("plugin_action:{node_id}:{action_id}"),
                    sticky: false,
                    replaces: None,
                },
                Ok(None) => Notice {
                    tone: NoticeTone::Success,
                    text: tr!(astarot_i18n::keys::companion::PLUGIN_ACTION_DONE, label = label.as_str()).to_string(),
                    key: format!("plugin_action:{node_id}:{action_id}"),
                    sticky: false,
                    replaces: None,
                },
                Err(_) => Notice {
                    tone: NoticeTone::Warning,
                    text: tr!(astarot_i18n::keys::companion::PLUGIN_ACTION_FAILED, label = label.as_str()).to_string(),
                    key: format!("plugin_action:{node_id}:{action_id}"),
                    sticky: false,
                    replaces: None,
                },
            };
            if let Ok(mut queue) = inbox.lock() {
                queue.push(notice);
            }
            commands.wake();
        });
    }

    /// A refusal of a switch pressed in the panel or bottom bar, or what the voice pipeline last
    /// failed with. A start the user took back is no failure.
    fn switch_refusal(&self, realtime_snap: Option<&RealtimeSnapshot>) -> Option<PanelRefusal> {
        if let Some(refusal) = self.switches.refusal() {
            Some(PanelRefusal { feature: Some(refusal.feature), words: refusal.words(), page: Some(refusal.page()) })
        } else if let Some(key) = realtime_snap.and_then(|snap| snap.tts_start_error) {
            Some(PanelRefusal { feature: Some(Feature::Tts), words: key.to_string(), page: Some(crate::notices::tts_start_page(key)) })
        } else {
            realtime_snap.filter(|snap| snap.last_error_code.as_deref() != Some("tts_enable_cancelled")).and_then(|snap| {
                Some(PanelRefusal { feature: snap.last_error_switch, words: snap.last_error.clone()?, page: snap.last_error_page })
            })
        }
    }

    fn chat_view<'a>(&self, projects: &Projects, refusal: Option<&'a str>) -> ChatView<'a> {
        let default = &projects.default;
        let on = crate::io_switch::chat(&self.config, default, projects.active.as_ref().unwrap_or(default));
        let asked = self.panel_writes.is_pending(PANEL_CHAT).then(|| self.panel_writes.switch_value(PANEL_CHAT, on.unwrap_or_default()));
        ChatView { on, asked, refusal }
    }

    /// Whether the visibility hotkey waits for a frame to minimize the window.
    pub fn minimize_requested(&self) -> bool {
        self.visibility_hotkey.pending()
    }

    fn build_live_audience(&self, projects: Option<&Projects>) -> LiveAudienceSummary {
        let (Some(controller), Some(p)) = (&self.realtime, projects) else {
            return LiveAudienceSummary::default();
        };
        let mut summary = LiveAudienceSummary::read(
            controller, p.active.as_ref().unwrap_or(&p.default), p.saving,
        );
        let snap = controller.snapshot();
        let inputs = SwitchInputs { realtime: Some(&snap), muted: self.voice.state().muted() };
        for view in self.switches.views(&inputs, Instant::now()) {
            if view.feature == Feature::MicInput { summary.mic_level = view.level; }
            if view.starting { summary.starting.push(view.feature); }
            if view.block.as_ref().is_some_and(|block| block.budget.is_some()) {
                summary.budget_holds.push(view.feature);
            }
            if !view.on && !view.pending {
                summary.off.push((view.feature, view.block));
            }
        }
        // The refusal of a press comes first: it is the newest.
        summary.failed.extend(self.switches.refusal().map(|refusal| (refusal.feature, refusal.words())));
        summary.tell_failures(&snap);
        summary.speaker_level = self.switches.speaker_meter();
        summary
    }

    /// Carries out one command from `Platform::commands` as far as this screen can, and says
    /// what CPUI has to do for the rest.
    pub fn apply_command(&mut self, command: AppCommand) -> CommandEffect {
        self.check_project_stop();
        match command {
            // The settings are in this window, beside the graph.
            AppCommand::OpenSettings => {
                self.leave_graph_for(None);
                self.apply_command(AppCommand::ShowMainWindow)
            }
            AppCommand::ShowMainWindow => {
                // Shown on purpose: a minimize that still waits for its frame is taken back.
                self.visibility_hotkey.shown();
                self.hidden_in_tray = false;
                if self.closed_to_tray {
                    // Still closed until the window is seen open ([`Self::main_window_is_open`]).
                    return CommandEffect::ReopenMainWindow;
                }
                if self.platform.chrome.show_window() {
                    // The window host shows and raises it itself (a window hidden in the tray).
                    CommandEffect::None
                } else {
                    CommandEffect::FocusMainWindow
                }
            }
            AppCommand::MainWindowShown => {
                // Shown by the OS side already: only the minimize that waits is taken back.
                self.visibility_hotkey.shown();
                self.hidden_in_tray = false;
                CommandEffect::None
            }
            AppCommand::Quit => self.ask_to_quit_from_outside(),
            AppCommand::TrayQuitConfirmed => {
                self.stop_question = None;
                if !self.may_leave_workflow(NodeGraphAction::Quit) {
                    return self.apply_command(AppCommand::ShowMainWindow);
                }
                self.finish_quit();
                CommandEffect::Quit
            }
            AppCommand::Restart => {
                if !self.may_leave_workflow(NodeGraphAction::Restart) {
                    return self.apply_command(AppCommand::ShowMainWindow);
                }
                self.finish_restart();
                CommandEffect::Quit
            }
            AppCommand::OpenControlPanel => CommandEffect::OpenControlPanel,
            AppCommand::OpenQuickChat => CommandEffect::OpenQuickChat,
            // Pressed from the tray menu or by a hotkey: the same press as the control panel's
            // button, with the state of this moment. Before the core is ready, or without one,
            // there is nothing to press.
            AppCommand::Talk(action, generation) => {
                if let Some(link) = &self.core_link {
                    link.control_talk_ai(action, generation);
                }
                CommandEffect::None
            }
            AppCommand::StopSpeech => {
                if let Some(link) = self.core_link.clone() {
                    self.voice.press_stop_unseen(&link, Instant::now());
                    self.read_voice();
                }
                CommandEffect::None
            }
            AppCommand::ToggleMute => {
                if let Some(link) = self.core_link.clone() {
                    self.voice.toggle_mute(&link);
                    self.read_voice();
                }
                CommandEffect::None
            }
            AppCommand::SetMicInput(on) => self.set_mic_from_tray(on),
            AppCommand::StopAll => self.ask_stop_from_outside(),
            AppCommand::HotkeyConflict { binding, conflicted } => {
                self.hotkeys_page.keymap_changed(&self.config, binding, conflicted);
                CommandEffect::None
            }
            AppCommand::Hotkey(action) if action.0.starts_with("workflow:") => {
                if let Some(link) = self.core_link.as_deref() {
                    self.hotkeys_page.fire_workflow(link, &action);
                }
                CommandEffect::None
            }
            AppCommand::Hotkey(action) => self.press_hotkey(&action.0),
            AppCommand::TriggerPluginAction { node_id, action_id } => {
                self.trigger_plugin_action(node_id, action_id);
                CommandEffect::None
            }
            AppCommand::LiveCli(cmd) => {
                match cmd {
                    LiveCliUiCommand::WorkflowsChanged | LiveCliUiCommand::WorkflowApplied { .. } => {
                        if let Some(controller) = &self.realtime {
                            self.node_graph.sync_workflows(controller);
                        }
                        self.sync_live_editor_state();
                    }
                    LiveCliUiCommand::FeatureStarted { feature } => {
                        self.notices.add(Notice {
                            tone: NoticeTone::Info,
                            text: tr!(
                                astarot_i18n::keys::cpui::settings::advanced::LIVE_CLI_FEATURE_STARTED,
                                feature = feature.as_str()
                            )
                            .to_string(),
                            key: format!("live_cli_feature_started_{feature}"),
                            sticky: false,
                            replaces: None,
                        });
                    }
                    LiveCliUiCommand::VoiceMuted | LiveCliUiCommand::VoiceUnmuted { .. } => {
                        self.read_voice();
                    }
                }
                CommandEffect::None
            }
        }
    }

    /// The models offered for download, as the advanced page and the graph list them.
    #[doc(hidden)]
    pub fn downloads_mut(&mut self) -> &mut ModelDownloads {
        &mut self.downloads
    }

    /// Both entry points use the same catalog, download state and consent dialogs.
    /// Returns whether a server proposal requested the speech recognition settings.
    fn show_model_catalog(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut dyn FnMut(&cpui::Response)) -> bool {
        let mut open_transcription = false;
        let now = Instant::now();
        let link = self.core_link.clone();
        if let Some(link) = &link
            && let Some(wait) = self.downloads.poll_with(link, Some(&self.config), now)
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        self.downloads.use_devices(&self.config);
        let mut open_page = || { open_transcription = true; };
        self.downloads.show_with_config_and_navigation(
            ui,
            theme,
            Some(&self.config),
            link.as_deref(),
            self.platform.urls.as_ref(),
            now,
            stops,
            Some(&mut open_page),
        );
        open_transcription
    }

    /// Sidebar Models modal entry point: fixed top chrome + dedicated infinite-scroll container.
    fn show_model_catalog_modal(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut dyn FnMut(&cpui::Response)) -> bool {
        let mut open_transcription = false;
        let now = Instant::now();
        let link = self.core_link.clone();
        if let Some(link) = &link
            && let Some(wait) = self.downloads.poll_with(link, Some(&self.config), now)
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        self.downloads.use_devices(&self.config);
        let mut open_page = || { open_transcription = true; };
        self.downloads.show_in_modal(
            ui,
            theme,
            Some(&self.config),
            link.as_deref(),
            self.platform.urls.as_ref(),
            now,
            stops,
            Some(&mut open_page),
        );
        open_transcription
    }

    /// Before a frame of the graph: reads the models and the predictions that the open detail panel
    /// shows. Nothing is downloaded or changed from here.
    fn read_node_models(&mut self, ui: &mut Ui<'_>, projects: &Projects) {
        let unseen = self.hidden_in_tray || self.closed_to_tray || self.window_minimized();
        let (lists, usage) = if unseen { Default::default() } else { self.node_graph.models_shown(projects) };
        let dialog = self.sidebar_dialog == Some(SidebarDialog::Models);
        self.downloads.set_catalog_visible(!unseen && (dialog || !lists.is_empty()));
        let link = self.core_link.clone();
        let now = Instant::now();
        let catalog = if dialog || lists.is_empty() { None } else {
            self.downloads.use_devices(&self.config);
            link.as_ref().and_then(|link| self.downloads.poll_with(link, Some(&self.config), now))
        };
        let core = link.as_ref().filter(|link| usage && link.is_ready()).map(|link| link.backend().core());
        let prediction = self.node_graph.models.poll_usage(core, now);
        if let Some(wait) = [catalog, prediction].into_iter().flatten().min() {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let lists = lists.into_iter().map(|of| of.read(&self.downloads, &self.config, link.as_deref())).collect();
        self.node_graph.models.frame(lists, self.downloads.dialog_open(ui));
    }

    /// Before a frame of the graph: measures the memory while its Resources screen is seen.
    fn read_graph_resources(&mut self, ui: &mut Ui<'_>, online: bool) {
        let seen = online && (self.node_graph.shows_resources() || self.sidebar_dialog == Some(SidebarDialog::Resources)) && !self.hidden_in_tray && !self.closed_to_tray && !self.window_minimized();
        let link = self.core_link.clone().filter(|_| seen);
        if link.is_none() {
            self.resources.left();
        }
        if let Some(link) = &link
            && let Some(wait) = self.resources.poll(link, Instant::now())
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        self.node_graph.resources = if seen { self.resources.snapshot(&self.config, link.as_deref()) } else { Default::default() };
    }

    #[allow(clippy::too_many_arguments)]
    fn render_settings_body(
        &mut self,
        ui: &mut Ui<'_>,
        page: &mut PageUi<'_>,
        theme: &SegalTheme,
        scaling_display: &str,
        stripe: cpui::Color,
        selected_bg: cpui::Color,
        row_count: usize,
        developer_tools: bool,
        realtime_snap: Option<&RealtimeSnapshot>,
        realtime_actions: &mut RealtimeActions,
        foreground_changed: &mut bool,
        auto_clear_changed: &mut bool,
        show_resend_changed: &mut bool,
        clicked_row: &mut Option<usize>,
        list_response: &mut Option<Response>,
    ) {
        let pending_rows = self.pending_rows.clone();
        let save_state = match self.active_save_failure.as_deref() {
            Some("load_failed") => text::status::UNSAVED_FILE,
            Some(_) => text::status::RETRYING_FILE,
            None => text::status::SAVING_FILE,
        };
        // Keep the control's accessible name stable. Its state must also be visible
        // without hovering over the description icon.
        let row_label = |id: &str, label: &str| {
            if !pending_rows.contains(id) {
                return label.to_owned();
            }
            format!("{label} · {save_state}")
        };
        // Surface any unreadable-config backup notice prominently above the form groups.
        if let Some(ref backup_path) = self.unreadable_backup {
            let notice = format_unreadable_backup_message(backup_path);
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&notice} />
            });
        }

        // Contextual setup guidance and bridges, backed exclusively by core `feature_readiness`
        // and the page-independent `SetupProgress` evaluator (no UI-side duplicate readiness rules).
        self.render_setup_bridges(ui, page, theme);

        // Realtime audio pipeline controls & status (only when attached in-process), on the speech
        // recognition page.
        // A node of the applied workflow goes before the same setting of these pages.
        self.tell_node_values(ui, theme, page);

        if let Some(snap) = realtime_snap.filter(|_| page.id() == PageId::Transcription) {
            page.section(ui, sections::VOICE_ROUTE, |ui, page| {
            setting_group(
                ui,
                theme,
                &tr!(text::voice_route::TITLE).to_string(),
                |ui| {
                    use crate::io_switch::{Io, IoState, indicator, on_or_off as switch};
                    use text::voice_route as route;
                    let phase = match snap.phase {
                        RealtimePhase::Listening | RealtimePhase::Translated => IoState::On,
                        RealtimePhase::Error => IoState::Failed,
                        RealtimePhase::Initializing
                        | RealtimePhase::Starting
                        | RealtimePhase::Stopping => IoState::Moving,
                        RealtimePhase::Idle | RealtimePhase::Stopped => IoState::Off,
                    };
                    let on_or_off = |on: bool| {
                        if on { main_page::STATE_TEXT_ENABLED } else { main_page::STATE_TEXT_DISABLED }
                    };
                    let caption_label = if !snap.caption_overlay_available {
                        text::voice_route::CAPTION_UNSUPPORTED
                    } else if snap.caption_overlay_open {
                        text::voice_route::CAPTION_OPEN
                    } else if snap.caption_overlay_enabled {
                        text::voice_route::CAPTION_WAITING
                    } else {
                        on_or_off(false)
                    };
                    let captions = if !snap.caption_overlay_available {
                        IoState::Blocked
                    } else if snap.caption_overlay_enabled && !snap.caption_overlay_open {
                        IoState::Moving
                    } else {
                        switch(snap.caption_overlay_open).0
                    };
                    ui.row().w_fill().flex_wrap().items_center().gap(theme.spacing.small).children(|ui| {
                        for (io, state, label) in [
                            (Some(Io::Mic), phase, tr!(route::INDICATOR_STATE, state = snap.phase.label().to_string())),
                            (None, IoState::Off, tr!(route::INDICATOR_UTTERANCES, utterances = snap.utterance_count)),
                            (Some(Io::Captions), captions, tr!(route::INDICATOR_CAPTIONS, captions = caption_label.to_string())),
                            (Some(Io::Chatbox), switch(snap.send_to_chatbox).0, tr!(route::INDICATOR_CHATBOX, chatbox = on_or_off(snap.send_to_chatbox).to_string())),
                            (Some(Io::Speech), switch(snap.tts_enabled).0, tr!(route::INDICATOR_TTS, tts = on_or_off(snap.tts_enabled).to_string())),
                        ] {
                            let shown = indicator(ui, theme, io, state, label.to_string());
                            page.tab_stop(&shown);
                            if io.is_none() {
                                ui.text(snap.utterance_count.to_string());
                            }
                        }
                    });

                    let changing = self.mic_model_changing();
                    if changing {
                        segal_cpui::loading_readout(ui, theme, &text::translation::APPLYING.to_string(), 0);
                    }
                    if !changing && let Some(ref err) = snap.last_error {
                        let said = tr!(text::voice_route::ERROR, error = err).to_string();
                        let told = |ui: &mut Ui<'_>, to: &str| crate::way_out::told_with_link(ui, theme, ReadoutTone::Failed, &said, to);
                        if matches!(snap.last_error_code.as_deref(), Some("realtime_language_unsupported" | "realtime_language_auto_unsupported")) {
                            let model = told(ui, &tr!(astarot_i18n::keys::source_models::MIC).to_string());
                            page.tab_stop(&model);
                            realtime_actions.open_mic_model = model.clicked();
                        } else if let Some(target) = snap.last_error_page.filter(|target| *target != page.id()) {
                            let button = told(ui, &crate::way_out::open_page(target));
                            page.tab_stop(&button);
                            if button.clicked() {
                                realtime_actions.open_page = Some(target);
                            }
                        } else {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={&said} />
                            });
                        }
                    }
                    if let Some(ref note) = snap.mute_sync_notice {
                        status_readout(
                            ui,
                            theme,
                            ReadoutTone::Warning,
                            &tr!(text::voice_route::MUTE_SYNC_NOTICE, notice = note).to_string(),
                        );
                    }
                    if let Some(ref trouble) = snap.caption_overlay_note {
                        status_readout(
                            ui,
                            theme,
                            ReadoutTone::Warning,
                            &tr!(text::voice_route::CAPTION_OVERLAY_NOTICE, problem = trouble.words.to_string(), detail = &trouble.detail)
                                .to_string(),
                        );
                    }

                    let now = Instant::now();
                    let inputs = SwitchInputs { realtime: Some(snap), muted: self.voice.state().muted() };
                    if let Some(link) = &self.core_link {
                        self.switches.poll(link, now, &inputs);
                        ui.request_repaint_after(self.switches.next_poll(now));
                    }
                    let mic = self.switches.view(Feature::MicInput, &inputs, now);
                    let known = self.core_link.is_none() || self.switches.is_known();
                    let waiting_for_logs = self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE));
                    let desc: &str = &if changing {
                        text::translation::APPLYING.to_string()
                    } else if !known {
                        text::translation::LOADING.to_string()
                    } else if let Some(block) = &mic.block {
                        recognition_told(block, self.recognition_coming()[0]).1
                    } else if waiting_for_logs && !snap.mic_active {
                        astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string()
                    } else {
                        tr!(text::voice_route::START_STOP_DESCRIPTION).to_string()
                    };
                    setting_row_with_focus(
                        ui,
                        theme,
                        &tr!(text::voice_route::START_STOP).to_string(),
                        Some(desc),
                        |ui| {
                            let mut focused = false;
                            segal_cpui::view!(ui, theme, {
                                <row class="w-full justify-end gap-[6.0] items-center">
                                    {
                                        let can_start = !changing && snap.ready && known && mic.block.is_none() && !mic.pending
                                            && !waiting_for_logs
                                            && !snap.mic_active
                                            && !matches!(
                                                snap.phase,
                                                RealtimePhase::Starting | RealtimePhase::Stopping
                                            );
                                        let start = ui.button(tr!(text::voice_route::START));
                                        let start_resp = (if can_start { start.primary() } else { start.ghost() })
                                            .tooltip(desc)
                                            .disabled(!can_start)
                                            .aria_description(desc)
                                            .response();
                                        if can_start && start_resp.clicked() {
                                            realtime_actions.start_mic = true;
                                        }
                                        // Nothing to stop while idle: as the Tauri app's stop button.
                                        // A request still on its way counts as something to stop,
                                        // whatever the phase says: only "stop" takes a start back.
                                        let can_stop = stop_is_offered(snap);
                                        let stop_resp = ui.with_theme(segal_cpui::danger_theme(&ui.theme(), theme), |ui| ui
                                            .button(tr!(text::voice_route::STOP))
                                            .ghost()
                                            .disabled(!can_stop)
                                            .aria_description(desc)
                                            .response());
                                        if stop_resp.clicked() {
                                            realtime_actions.stop_mic = true;
                                        }
                                        // A search result lands on the one of the two that can be pressed
                                        // now. While neither can, it lands on the section's head.
                                        if can_start {
                                            page.reveal_target(ui, "voice_route.start_stop", &start_resp);
                                            if can_stop {
                                                page.tab_stop(&stop_resp);
                                            }
                                        } else if can_stop {
                                            page.reveal_target(ui, "voice_route.start_stop", &stop_resp);
                                        }
                                        focused = start_resp.focused() || stop_resp.focused();
                                    }
                                </row>
                            });
                            focused
                        },
                    );

                    // As on the Tauri app's Device page: a switch of its own for the automatic
                    // choice, and the microphone's select, which cannot be changed while the
                    // switch is on and then shows the microphone in use.
                    let desc: &str = &tr!(text::voice_route::AUTO_MIC_SELECT_DESCRIPTION).to_string();
                    let label: &str = &tr!(text::voice_route::AUTO_MIC_SELECT).to_string();
                    let mut switch_resp = None;
                    let interaction = setting_toggle_row(ui, theme, label, Some(desc), |ui| {
                        let response = scaled_switch(ui, theme, &mut self.auto_mic_select, "", SwitchOptions { name: Some(label), description: Some(desc), at_row_end: true, ..SwitchOptions::default() });
                        page.reveal_target(ui, "voice_route.auto_mic_select", &response);
                        let focused = response.focused();
                        switch_resp = Some(response);
                        focused
                    });
                    if let Some(switch) = switch_resp.as_ref() {
                        interaction.apply_to_switch(ui, switch, &mut self.auto_mic_select, false);
                    }
                    let desc: &str = &tr!(text::voice_route::MICROPHONE_DESCRIPTION).to_string();
                    let label: &str = &tr!(text::voice_route::MICROPHONE).to_string();
                    setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                        let mut focused = false;
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full gap-xs items-center">
                                {
                                    let response = ui
                                        .select(&mut self.selected_mic, &self.realtime_mic_options)
                                        .w_fill()
                                        .disabled(self.auto_mic_select)
                                        .aria_label(label)
                                        .aria_description(desc)
                                        .response();
                                    let again = crate::setting_rows::Again { words: text::voice_route::REFRESH_DEVICES, disabled: false };
                                    // While the automatic choice is on the select takes no keyboard: the
                                    // result then lands on the button beside it.
                                    let refresh = crate::setting_rows::again_icon(ui, label, Some(desc), again);
                                    if self.auto_mic_select {
                                        page.reveal_target(ui, "voice_route.microphone", &refresh);
                                    } else {
                                        page.reveal_target(ui, "voice_route.microphone", &response);
                                        page.tab_stop(&refresh);
                                    }
                                    realtime_actions.refresh_mics |= refresh.clicked();
                                    focused = response.focused() || refresh.focused();
                                }
                            </row>
                        });
                        focused
                    });

                    let desc: &str = &tr!(text::voice_route::OUTPUTS_DESCRIPTION).to_string();
                    setting_row_with_focus(
                        ui,
                        theme,
                        &tr!(text::voice_route::OUTPUTS).to_string(),
                        Some(desc),
                        |ui| {
                            let mut focused = false;
                            let output_switch = |ui: &mut Ui<'_>, on: &mut bool, label_key: astarot_i18n::Key| {
                                let label = label_key.to_string();
                                crate::setting_rows::labeled_trailing_switch(
                                    ui,
                                    theme,
                                    on,
                                    &label,
                                    SwitchOptions { name: Some(&label), description: Some(desc), ..SwitchOptions::default() },
                                )
                            };
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-[4.0]">
                                    {
                                        let r1 = output_switch(ui, &mut self.realtime_translation, text::voice_route::TRANSLATION);
                                        page.reveal_target(ui, "voice_route.outputs", &r1);
                                        if r1.changed() {
                                            realtime_actions.translation_toggled = true;
                                        }
                                        let r2 = output_switch(ui, &mut self.realtime_chatbox, text::voice_route::CHATBOX);
                                        if r2.changed() {
                                            realtime_actions.chatbox_toggled = true;
                                        }
                                        let r3 = output_switch(ui, &mut self.realtime_caption_overlay, text::voice_route::CAPTION_OVERLAY);
                                        if r3.changed() {
                                            realtime_actions.caption_overlay_toggled = true;
                                        }
                                        let r4 = output_switch(ui, &mut self.realtime_tts, main_page::TTS);
                                        if r4.changed() {
                                            realtime_actions.tts_toggled = true;
                                        }
                                        for response in [&r2, &r3, &r4] {
                                            page.tab_stop(response);
                                        }
                                        focused =
                                            r1.focused() || r2.focused() || r3.focused() || r4.focused();
                                    }
                                </col>
                            });
                            focused
                        },
                    );
                    // Live recognition preview stays below the interactive rows so arriving
                    // utterances never shift the controls above it.
                    if !snap.latest_original.is_empty() || !snap.latest_translation.is_empty() {
                        let preview = if snap.latest_translation.is_empty() {
                            tr!(text::voice_route::LATEST_RECOGNITION, text = &snap.latest_original)
                                .to_string()
                        } else {
                            tr!(
                                text::voice_route::LATEST_TRANSLATION,
                                translation = &snap.latest_translation,
                                original = &snap.latest_original,
                            )
                            .to_string()
                        };
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&preview} />
                        });
                    }
                },
            );
            });
        }

        // The rest of the speech recognition page: the engine, the models, the APIs, and how
        // speech becomes messages. Showing it asks no service and turns no microphone on.
        if page.id() == PageId::Transcription {
            let link = self.core_link.clone();
            let now = Instant::now();
            // A window hidden in the tray or minimized may still draw: its page is not seen. It
            // reads nothing then, and reads again once it is seen.
            if self.hidden_in_tray || self.window_minimized() {
                self.transcription_page.left(&self.config, link.as_deref());
            } else if let Some(link) = &link
                && let Some(wait) = self.transcription_page.poll(link, &self.config, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.transcription_page.vad_comes_from_node = self.downloads.coming("vad");
            self.transcription_page.show(ui, theme, page, &self.config, link.as_deref(), self.platform.urls.as_ref(), now);
            self.glossary.show(ui, theme, page, &self.config, link.as_deref());
        } else {
            // Another page is shown: a key or an address that was typed is saved, and any
            // in-flight download/apply workflow keeps progressing in the background.
            self.transcription_page.left(&self.config, self.core_link.as_deref());
        }

        // Set by the "restart now" button of a row whose change waits for a restart.
        let mut restart_clicked = false;

        // Group 1: IME text input, translation prompt & enumerated compute devices, on the translation page
        if page.id() == PageId::Translation {
        // The model that translates on this PC comes first, then its device, then the APIs and
        // servers. Showing the page reads what the core keeps and asks no service.
        let translation_link = self.core_link.clone();
        let translation_now = Instant::now();
        // A window hidden in the tray or minimized may still draw: its page is not seen. It
        // reads nothing then, and reads again once it is seen.
        if self.hidden_in_tray || self.window_minimized() {
            self.translation_page.left(&self.config, translation_link.as_deref());
        } else if let Some(link) = &translation_link
            && let Some(wait) = [self.translation_page.poll(link, translation_now), self.languages.poll(link, translation_now)].into_iter().flatten().min()
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        self.languages.show(ui, theme, page, translation_link.as_deref());
        self.translation_page.show_local(ui, theme, page, &self.config, translation_link.as_deref());
        page.section(ui, sections::TRANSLATION, |ui, page| {
        segal_cpui::view!(ui, theme, {
            <setting_group title={&tr!(text::translation::TITLE).to_string()}>
                {
                    let desc: &str = &tr!(text::translation::COMPUTE_DEVICE_DESCRIPTION).to_string();
                    let label: &str = &tr!(config_page::translation::translation_compute_device::LABEL).to_string();
                    let waits = self.compute_device_waits_for_restart();
                    setting_row_with_focus(ui, theme, &row_label("translation.compute_device", label), Some(desc), |ui| {
                        let mut focused = false;
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-xs">
                                {
                                    let response = ui
                                        .select(&mut self.selected_compute_device_key, &self.compute_device_options)
                                        .w_fill()
                                        .aria_label(label)
                                        .aria_description(desc)
                                        .response();
                                    page.reveal_target(ui, "translation.compute_device", &response);
                                    focused = response.focused();
                                    if waits {
                                        focused |= restart_offer_row(ui, theme, page, desc, &mut restart_clicked);
                                    }
                                }
                            </col>
                        });
                        focused
                    });

                    let desc: &str = &tr!(text::translation::COMPUTE_TYPE_DESCRIPTION).to_string();
                    let label: &str = &tr!(compute_text::LABEL_TYPE).to_string();
                    setting_row_with_focus(ui, theme, &row_label("translation.compute_type", label), Some(desc), |ui| {
                        let response = ui.select(&mut self.compute_type, &self.compute_type_options).w_fill().aria_label(label).aria_description(desc).response();
                        page.reveal_target(ui, "translation.compute_type", &response);
                        response.focused()
                    });
                }
            </setting_group>
        });
        });
        let mut drew_instructions = false;
        self.translation_page.show_rest(ui, theme, page, &self.config, translation_link.as_deref(), self.platform.urls.as_ref(), translation_now, |ui, page| {
            drew_instructions = true;
            let desc: &str = &tr!(text::translation::INSTRUCTIONS_DESCRIPTION).to_string();
            let label: &str = &tr!(config_page::translation::llm_translation_instructions::LABEL).to_string();
            setting_row_with_focus(ui, theme, &row_label(crate::translation_page::rows::INSTRUCTIONS, label), Some(desc), |ui| {
                let mut focused = false;
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-xs">
                        {
                            let response = ui
                                .text_input(&mut self.llm_instructions)
                                .placeholder(tr!(text::translation::INSTRUCTIONS_PLACEHOLDER))
                                .w_fill()
                                .aria_label(label)
                                .aria_description(desc)
                                .response();
                            page.reveal_target(ui, crate::translation_page::rows::INSTRUCTIONS, &response);
                            focused = response.focused();
                            if response.changed() {
                                // A problem is about the text it was said of.
                                self.llm_instructions_problem = None;
                                // Typed back to what is saved, the field holds nothing of its own again.
                                let live = self.config.translation().llm_instructions;
                                if self.llm_instructions == live {
                                    self.llm_instructions_edit_base = None;
                                } else if self.llm_instructions_edit_base.is_none() {
                                    self.llm_instructions_edit_base = Some(live);
                                }
                            }
                            // CPUI takes the keyboard out of the field on Escape, in the same frame.
                            if (focused || response.lost_focus()) && ui.key_pressed(cpui::Key::Escape) {
                                self.llm_instructions_request = Some(FieldRequest::Revert);
                            } else if response.submitted() {
                                self.llm_instructions_request = Some(FieldRequest::Save);
                            } else if self.llm_instructions_focused && !focused {
                                self.llm_instructions_request = Some(FieldRequest::Leave);
                            }
                            if self.llm_instructions_request.is_some() {
                                // The request is carried out after this frame is drawn: draw the next
                                // one at once, so the text put back or the problem said is seen.
                                ui.request_repaint();
                            }
                            self.llm_instructions_focused = focused;
                            if let Some(problem) = &self.llm_instructions_problem {
                                ui.text(problem).text_sm().text_color(theme.palette.state_failed);
                            }
                        }
                    </col>
                });
                focused
            });

        });
        if !drew_instructions && self.llm_instructions_focused {
            self.llm_instructions_focused = false;
            self.llm_instructions_request = Some(FieldRequest::Leave);
        }
        } else if self.llm_instructions_focused {
            self.llm_instructions_focused = false;
            self.llm_instructions_request = Some(FieldRequest::Leave);
            ui.request_repaint();
        }

        if page.id() != PageId::Translation {
            // Another page is shown: what was typed on the Translation page is saved, and
            // nothing more is read.
            self.translation_page.left(&self.config, self.core_link.as_deref());
        }

        // The Appearance page starts with the language of the screen and the theme.
        if page.id() == PageId::Appearance {
            let link = self.core_link.clone();
            if let Some(link) = &link {
                self.appearance.poll(link, false);
            }
            restart_clicked |= self.appearance.show_look(ui, theme, page, &self.config, link.as_deref(), Some(crate::appearance_page::BackgroundControls {
                dialogs: self.platform.dialogs.as_ref(),
                preview: self.node_graph.canvas.background.bitmap.as_ref(),
                failed: self.node_graph.canvas.background.failed(),
            }));
        } else {
            // Also on the captions' page, which shows the caption font: a color typed on the
            // Appearance page is saved as on any other page.
            self.appearance.left(&self.config, self.core_link.as_deref());
        }

        // Group 2: Display, font strategy & behavior, on the appearance page
        if page.id() == PageId::Appearance {
        page.section(ui, sections::DISPLAY, |ui, page| {
        segal_cpui::view!(ui, theme, {
            <setting_group title={&tr!(text::display::TITLE).to_string()}>
                {
                    let desc: &str = &tr!(text::display::FONT_DESCRIPTION).to_string();
                    let label: &str = &tr!(config_page::appearance::font_family::LABEL).to_string();
                    let waits = self.font_waits_for_restart();
                    setting_row_with_focus(ui, theme, &row_label("display.font", label), Some(desc), |ui| {
                        let mut focused = false;
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-xs">
                                {
                                    let response = ui.select(&mut self.font_family, &self.font_options).w_fill().aria_label(label).aria_description(desc).response();
                                    page.reveal_target(ui, "display.font", &response);
                                    focused = response.focused();
                                    if waits {
                                        focused |= restart_offer_row(ui, theme, page, desc, &mut restart_clicked);
                                    }
                                }
                            </col>
                        });
                        focused
                    });

                    let desc: &str = &tr!(text::display::SCALING_DESCRIPTION).to_string();
                    let label: &str = &tr!(config_page::appearance::ui_size::LABEL).to_string();
                    setting_row_with_focus(ui, theme, &row_label("display.scaling", label), Some(desc), |ui| {
                        let mut focused = false;
                        // The track keeps a length to aim at beside the widest value, in any font.
                        let value = ui.font_system().measure(cpui::Font::ui(ui.theme().font_size), "200%").ceil();
                        let min_track_with_value = (88.0 + theme.spacing.small + value).max(160.0);
                        // A sibling can overflow on the first layout pass. Bound the row by the page too.
                        let room = page.width() - 2.0 * theme.spacing.medium;
                        let row = Style::row().w_fill().max_w(room.max(min_track_with_value)).flex_wrap().gap(theme.spacing.small).items_center();
                        let (_, controls) = ui.container(row).children_with_response(|ui| {
                            // Keep the track and its value together. Wrap Reset before it squeezes out the track.
                            let track = Style::row().w_fill().min_w(min_track_with_value).gap(theme.spacing.small).items_center();
                            ui.container(track).children(|ui| {
                                let mut slider_val = self
                                    .ui_scaling
                                    .clamp(UI_SCALING_SLIDER_MIN, UI_SCALING_SLIDER_MAX);
                                let said = format!("{slider_val} %");
                                let slider_resp = ui
                                    .slider(
                                        &mut slider_val,
                                        UI_SCALING_SLIDER_MIN..=UI_SCALING_SLIDER_MAX,
                                    )
                                    // 10% at a time, as the Tauri app's slider and the log's A− and A＋.
                                    .step(UI_SCALING_STEP)
                                    .aria_label(label)
                                    // What a screen reader says for the value: the percentage, as the
                                    // Tauri app's slider says it.
                                    .aria_value(&said)
                                    .aria_description(desc)
                                    .response();
                                page.reveal_target(ui, "display.scaling", &slider_resp);
                                if slider_resp.changed() {
                                    self.ui_scaling = onto_ui_scaling_steps(self.ui_scaling, slider_val);
                                    // The words for the value were made before the slider took the
                                    // change: draw again at once, so that they follow the number.
                                    ui.request_repaint();
                                }
                                self.ui_scaling_held = slider_resp.pressed();
                                // While the slider is held, the size it will give when let go.
                                let held_display = self.ui_scaling_held.then(|| format!("{}%", self.ui_scaling));
                                ui.text(held_display.as_deref().unwrap_or(scaling_display))
                                    .text_align(Align::End)
                                    .text_color(theme.palette.secondary_text);
                                focused = slider_resp.focused();
                            });
                            // The way back from a size too small or too large to work with.
                            let reset_resp = ui
                                .button(tr!(text::display::SCALING_RESET)).ghost()
                                .small()
                                .disabled(self.ui_scaling == UI_SCALING_DEFAULT)
                                .aria_description(desc)
                                .response();
                            if reset_resp.clicked() {
                                self.ui_scaling = UI_SCALING_DEFAULT;
                            }
                            if self.ui_scaling != UI_SCALING_DEFAULT {
                                page.tab_stop(&reset_resp);
                            }
                            focused |= reset_resp.focused();
                        });
                        if self.ui_scaling_applied {
                            page.keep_in_view(&controls);
                        }
                        focused
                    });

                    // Live preview of the current UI font and UI size (updates immediately while dragging
                    // the scaling slider, before the whole window rescales on release).
                    {
                        let p = theme.palette;
                        let ratio = (self.ui_scaling as f32 / theme.ui_scaling_percent.max(40) as f32).clamp(0.4, 2.5);
                        let preview_heading_size = (theme.typography.subheading * ratio).clamp(9.0, 36.0);
                        let preview_body_size = (theme.typography.body * ratio).clamp(8.0, 32.0);
                        let font_label = self
                            .font_options
                            .iter()
                            .find(|(id, _)| id == &self.font_family)
                            .map(|(_, label)| label.as_str())
                            .unwrap_or(self.font_family.as_str());
                        // i18n-exempt: font family name joined with live scaling percentage
                        let meta_text = format!("{font_label}  {}%", self.ui_scaling);

                        ui.column()
                            .w_fill()
                            .py(theme.spacing.xsmall)
                            .children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .p(theme.spacing.medium)
                                    .gap(theme.spacing.small)
                                    .bg(p.rail)
                                    .rounded(theme.radii.control)
                                    .children(|ui| {
                                        ui.row()
                                            .w_fill()
                                            .flex_wrap()
                                            .gap(theme.spacing.small)
                                            .items_center()
                                            .justify_between()
                                            .children(|ui| {
                                                ui.text(tr!(text::display::PREVIEW_TITLE))
                                                    .text_size(theme.typography.description)
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.secondary_text);
                                                segal_cpui::view!(ui, theme, {
                                                    <row class="flex-wrap gap-sm items-center">
                                                        {
                                                            ui.text(&meta_text)
                                                                .text_size(theme.typography.description)
                                                                .text_color(p.description_text);
                                                            if waits {
                                                                ui.row()
                                                                    .px(theme.spacing.small)
                                                                    .py(1.0)
                                                                    .bg(segal_cpui::tint_over(p.warning_tint, p.surface))
                                                                    .rounded(theme.radii.control)
                                                                    .children(|ui| {
                                                                        ui.text(tr!(text::display::PREVIEW_PENDING_FONT))
                                                                            .text_size(theme.typography.description)
                                                                            .font_weight(FontWeight::MEDIUM)
                                                                            .text_color(p.state_warning);
                                                                    });
                                                            }
                                                        }
                                                    </row>
                                                });
                                            });
                                        ui.column()
                                            .w_fill()
                                            .p(theme.spacing.small + 2.0)
                                            .gap(theme.spacing.xsmall)
                                            .rounded(theme.radii.control)
                                            .children(|ui| {
                                                ui.text(tr!(text::display::PREVIEW_HEADING))
                                                    .w_fill()
                                                    .text_size(preview_heading_size)
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.text);
                                                ui.text(tr!(text::display::PREVIEW_SAMPLE))
                                                    .w_fill()
                                                    .text_size(preview_body_size)
                                                    .text_color(p.secondary_text);
                                            });
                                    });
                            });
                    }

                    self.font_downloads.button(ui, astarot_i18n::language());

                    // One row each, the item's name on the left and its switch in the control's place,
                    // in the order of the Tauri app's pages. The switch carries no text of its own, so
                    // it is named for assistive technology by the row.
                    let mut switch_row = |ui: &mut Ui<'_>, id: &str, label: Key, desc: Option<Key>, value: &mut bool, changed: &mut bool| {
                        let label = label.to_string();
                        let desc = desc.map(|desc| desc.to_string());
                        let mut switch_resp = None;
                        let interaction = setting_row_trailing(
                            ui,
                            theme,
                            &row_label(id, &label),
                            desc.as_deref(),
                            TrailingControl::Switch,
                            |ui| {
                                let response = scaled_switch(
                                    ui,
                                    theme,
                                    value,
                                    "",
                                    SwitchOptions { name: Some(&label), description: desc.as_deref(), at_row_end: true, ..SwitchOptions::default() },
                                );
                                page.reveal_target(ui, id, &response);
                                let focused = response.focused();
                                switch_resp = Some(response);
                                focused
                            },
                            |_| {},
                        );
                        if let Some(switch) = switch_resp.as_ref()
                            && interaction.apply_to_switch(ui, switch, value, false)
                        {
                            *changed = true;
                        }
                    };
                    switch_row(ui, "display.foreground", text::display::FOREGROUND, None, &mut self.foreground, foreground_changed);
                    switch_row(
                        ui,
                        "display.resend_button",
                        config_page::appearance::show_resend_button::LABEL,
                        Some(text::display::RESEND_BUTTON_DESCRIPTION),
                        &mut self.show_resend_button,
                        show_resend_changed,
                    );
                    switch_row(
                        ui,
                        "display.auto_clear",
                        config_page::others::auto_clear_the_message_box::LABEL,
                        None,
                        &mut self.auto_clear_message_box,
                        auto_clear_changed,
                    );
                }
            </setting_group>
        });
        });
        } else if self.ui_scaling_held {
            self.ui_scaling_held = false;
            ui.request_repaint();
        }

        // How the message box sends and the reading aids, behind the page's "More settings".
        if page.id() == PageId::Appearance {
            let link = self.core_link.clone();
            self.appearance.show_more(ui, theme, page, &self.config, link.as_deref());
        }

        // The Device page: what the app listens to, and the route of its own voice. It reads
        // the lists of devices; a device is opened only by the page's volume check, on a press.
        if page.id() == PageId::Device {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.device.poll(link, Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            if let Some(open) = self.device.show(ui, theme, page, &self.config, link.as_deref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: a threshold that was typed is saved, and a volume check
            // that runs is stopped.
            self.device.left(&self.config, self.core_link.as_deref());
        }

        // The Hotkeys page: the hotkeys are paused while the window holds focus on it, and bound
        // again as saved when focus leaves, another page is shown or the window closes.
        if page.id() == PageId::Hotkeys && !self.hidden_in_tray && !self.window_minimized() {
            let link = self.core_link.clone();
            if let Some(link) = &link {
                self.hotkeys_page.poll(link);
            }
            self.hotkeys_page.show(ui, theme, page, &self.config, link.as_deref(), self.platform.hotkeys.as_ref());
            // The page's button opens Quick Chat as its hotkey does.
            if self.hotkeys_page.take_open_quick_chat() {
                self.platform.commands.send(AppCommand::OpenQuickChat);
            }
        } else if page.id() == PageId::SavedPhrases && !self.hidden_in_tray && !self.window_minimized() {
            // The Saved phrases page: each phrase, its audio and its key. The hotkeys are paused
            // while the window holds focus on it, as on the Hotkeys page. Handle focus loss before
            // `poll` so a recording queued behind a phrase save is cancelled instead of starting
            // once the window is unfocused.
            let link = self.core_link.clone();
            if !ui.window_focused() {
                self.saved_phrases.left(&self.config, link.as_deref());
                self.hotkeys_page.left(&self.config, link.as_deref(), self.platform.hotkeys.as_ref());
            }
            if let Some(link) = &link {
                self.hotkeys_page.poll(link);
                if let Some(wait) = self.saved_phrases.poll(link, self.platform.dialogs.as_ref(), Instant::now()) {
                    ui.request_repaint_after(wait);
                }
            }
            self.saved_phrases.show(ui, theme, page, &self.config, link.as_deref(), self.platform.dialogs.as_ref(), &mut self.hotkeys_page, self.platform.hotkeys.as_ref());
        } else {
            self.hotkeys_page.left(&self.config, self.core_link.as_deref(), self.platform.hotkeys.as_ref());
        }
        if page.id() != PageId::SavedPhrases {
            // Another page is shown: a phrase typed and not saved yet is saved, as on leaving it.
            self.saved_phrases.left(&self.config, self.core_link.as_deref());
        }

        if page.id() == PageId::TalkAi && !self.hidden_in_tray && !self.window_minimized() {
            if let Some(open) = self.talk_ai.show(ui, theme, page, &self.config, self.core_link.as_deref(), self.platform.dialogs.as_ref(), self.platform.urls.as_ref()) {
                self.page_to_open = Some(open);
            }
        } else {
            self.talk_ai.left(self.core_link.as_deref());
        }

        // The Chat reading (OCR) page: what chat reading does and what keeps it from running,
        // read only while the page is seen. A model is downloaded only from its review. A
        // window hidden in the tray may still draw: its page is not seen, and is not read.
        if page.id() == PageId::Ocr && !self.hidden_in_tray {
            let link = self.core_link.clone();
            let now = Instant::now();
            if let Some(link) = &link
                && let Some(wait) = self.ocr.poll(link, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.ocr.show(ui, theme, page, &self.config, link.as_deref(), self.platform.urls.as_ref(), now);
        } else {
            // Another page is shown: a window name that was typed is saved, and nothing more
            // is read.
            self.ocr.left(&self.config, self.core_link.as_deref());
        }

        // The VRChat page: whether messages can arrive, and how the app works with VRChat.
        if page.id() == PageId::Vrchat {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.vrchat.poll(link, &self.config, Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            if let Some(open) = self.vrchat.show(ui, theme, page, &self.config, link.as_deref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: what was typed into a message format is saved, as when
            // the keyboard leaves its editor.
            self.vrchat.left(&self.config, self.core_link.as_deref());
        }

        // The version that runs, whether a newer one is out, and fetching it.
        if page.id() == PageId::Updater {
            let link = self.core_link.clone();
            self.updater.show(ui, theme, page, &self.config, link.as_deref(), &self.platform.updater, self.platform.urls.as_ref());
        }

        // Live memory usage, safe-mode budget lines, per-feature estimates, and holds.
        let resources_visible =
            page.id() == PageId::Resources && !self.hidden_in_tray && !self.closed_to_tray && !self.window_minimized();
        if resources_visible {
            let link = self.core_link.clone();
            if !self.graph_workspace
                && let Some(link) = &link
                && let Some(wait) = self.resources.poll(link, Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            if let Some(ResourcesAction::OpenPage(target)) = self.resources.show(ui, theme, page, &self.config, link.as_deref()) {
                self.page_to_open = Some(target);
            }
        } else if self.sidebar_dialog != Some(SidebarDialog::Resources) {
            self.resources.left();
        }

        // Managing registered final-text plugins on this PC.
        if page.id() == PageId::Plugins {
            let core = self.core_link.as_ref().map(|link| link.backend().core().clone());
            self.plugins.show(ui, theme, page, core.as_ref(), self.platform.dialogs.as_ref());
        } else {
            self.plugins.left();
        }

        // What the app is, where it comes from, and the notices it owes.
        if page.id() == PageId::AboutVrct {
            self.about.show(ui, theme, page, self.platform.updater.current_version(), self.platform.urls.as_ref(), self.platform.dialogs.as_ref());
        }

        // The captions of the headset, and starting with SteamVR.
        if page.id() == PageId::Vr {
            let link = self.core_link.clone();
            let now = Instant::now();
            if let Some(link) = &link
                && let Some(wait) = self.captions.poll(link, &self.config, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            // The desktop captions, where this PC can show them: their switch goes through the
            // realtime controller, as the voice route's does.
            let desktop = self
                .realtime
                .as_ref()
                .map(|realtime| realtime.snapshot())
                .filter(|snap| snap.caption_overlay_available)
                .map(|snap| snap.caption_overlay_enabled);
            // The font of the headset's captions, among the fonts the app offers.
            if let Some(link) = &link {
                self.appearance.poll(link, true);
            }
            // The app's fonts, with the caption font that is saved: not the app's own font,
            // which may be one no caption was set to.
            let families = build_font_options(&self.config.read(keys::OVERLAY_FONT_FAMILY), &self.font_config.strategy);
            self.captions.show(ui, theme, page, &self.config, link.as_deref(), desktop, now, |ui, page| {
                self.appearance.show_caption_font(ui, theme, page, &self.config, link.as_deref(), &families);
            });
            // Keep the next step reachable from the first-run walkthrough.
            if self.first_run.is_suggested() {
                let label = astarot_i18n::keys::cpui::first_run::OPEN_CONTROL_PANEL.to_string();
                let open_panel = segal_cpui::text_link(ui, theme, &label, None);
                page.tab_stop(&open_panel);
                if open_panel.clicked() {
                    self.platform.commands.send(AppCommand::OpenControlPanel);
                }
            }
            if let Some(on) = self.captions.take_desktop_toggle()
                && let Some(realtime) = &self.realtime
            {
                realtime.set_caption_overlay_enabled(on);
                self.realtime_caption_overlay = on;
            }
        } else {
            self.appearance.left_captions();
            // Shown anew, the page reads again what SteamVR holds.
            self.captions.left();
        }

        // The text to speech page: what is read aloud and where it plays, then the virtual
        // microphone's row, the engines, the models and the monitor. Showing it plays nothing and
        // changes no route; an installed engine is reached only when the user asks.
        if page.id() == PageId::Tts {
            let link = self.core_link.clone();
            let now = Instant::now();
            // A window hidden in the tray or minimized may still draw: its page is not seen. It
            // reads nothing then, and reads again once it is seen.
            if self.hidden_in_tray || self.window_minimized() {
                self.tts_page.left(&self.config, link.as_deref());
            } else if let Some(link) = &link
                && let Some(wait) = self.tts_page.poll(link, &self.config, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.tts_page.show_main(ui, theme, page, &self.config, link.as_deref());
            // The virtual microphone: its row is shown only where a virtual cable is needed
            // (Windows). The row reads the cables; nothing plays before the guide's own button is
            // pressed.
            if let Some(link) = &link {
                if let Some(wait) = self.virtual_mic.poll(link, now) {
                    ui.request_repaint_after(wait.max(Duration::from_millis(16)));
                }
                if self.virtual_mic.is_supported() {
                    page.section(ui, sections::VIRTUAL_MIC, |ui, _| {
                        segal_cpui::view!(ui, theme, {
                            <setting_group title={&tr!(virtual_mic_text::LABEL).to_string()}>
                                {
                                    let label: &str = &tr!(virtual_mic_text::LABEL).to_string();
                                    setting_row_with_focus(ui, theme, label, None, |ui| self.virtual_mic.show_entry(ui, theme));
                                }
                            </setting_group>
                        });
                    });
                }
            }
            self.tts_page.show_engines(ui, theme, page, &self.config, link.as_deref());
            if let Some(open) = self.tts_page.show_rest(ui, theme, page, &self.config, link.as_deref(), self.platform.urls.as_ref(), now) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: a voice name or an address that was typed is saved, and any
            // in-flight download/apply workflow keeps progressing.
            self.tts_page.left(&self.config, self.core_link.as_deref());
        }

        // The advanced page starts with the message logs.
        if page.id() == PageId::AdvancedSettings {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.advanced.poll(link, self.platform.dialogs.as_ref(), Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.advanced.show_head(ui, theme, page, &self.config, link.as_deref(), self.platform.dialogs.as_ref());
        } else {
            // Another page is shown: what was typed into a field is saved, as when the keyboard
            // leaves it. A GPU check whose start or stop waits for the core is still looked after.
            self.advanced.left(&self.config, self.core_link.as_deref());
            if let Some(link) = self.core_link.clone()
                && let Some(wait) = self.advanced.poll_away(&link, Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
        }

        // Keep usage data above the settings folder so its wrapped hint fits below the sentence.
        if page.id() == PageId::AdvancedSettings {
            page.section(ui, sections::TELEMETRY, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(telemetry_text::SECTION_LABEL_TELEMETRY).to_string()}>
                        {
                            let link = self.core_link.clone();
                            // The answers that came are taken before the row is drawn: what was read of
                            // the contents shows in the frame its answer woke, with no other event needed.
                            if let Some(link) = &link {
                                self.telemetry.poll(link);
                            }
                            let label: &str = &tr!(telemetry_text::telemetry::LABEL).to_string();
                            // What is sent stays on screen under the row's name; what each event carries
                            // and what is never sent are the hint after that sentence (DESIGN.md: what
                            // leaves the PC), as the Tauri app's row has them.
                            let lead: &str = &tr!(telemetry_text::telemetry::LEAD).to_string();
                            let details: &str = &tr!(telemetry_text::telemetry::DESC).to_string();
                            let described = lead_description(lead, details);
                            let mut switch_resp = None;
                            let interaction = setting_row_trailing_with_lead(
                                ui,
                                theme,
                                label,
                                lead,
                                details,
                                TrailingControl::Switch,
                                |ui| {
                                    // The switch is a stop of Tab also where it has scrolled out of view,
                                    // and what a search result leads to.
                                    let response = self.telemetry.show_setting_switch(ui, theme, link.as_deref(), &described, &mut |ui, switch| {
                                        page.reveal_target(ui, "usage_data.send", switch);
                                    });
                                    let focused = response.focused();
                                    switch_resp = Some(response);
                                    focused
                                },
                                |_| {},
                            );
                            if let Some(switch) = switch_resp.as_ref() {
                                self.telemetry.apply_setting_row_click(ui, link.as_deref(), interaction, switch);
                            }
                            self.telemetry.show_setting_details(ui, theme, link.as_deref());
                        }
                    </setting_group>
                });
            });
        }

        // The settings folder, the GPU report, where OSC is sent, and the voice changer's block length.
        if page.id() == PageId::AdvancedSettings {
            let link = self.core_link.clone();
            let live_host = self.live_host.clone();
            self.advanced.show_rest_with_live_cli(
                ui,
                theme,
                page,
                &self.config,
                link.as_deref(),
                self.platform.urls.as_ref(),
                self.platform.dialogs.as_ref(),
                live_host.as_deref(),
            );
        }

        // The sidebar and Advanced settings share the catalog. The list only reads the catalog
        // and the state: a download starts from its review alone, after the consent.
        let models_dialog = self.sidebar_dialog == Some(SidebarDialog::Models);
        self.downloads.set_catalog_visible(
            (models_dialog || page.id() == PageId::AdvancedSettings) && !self.hidden_in_tray && !self.closed_to_tray && !self.window_minimized(),
        );
        if page.id() == PageId::AdvancedSettings {
            let mut open_transcription = false;
            if !models_dialog {
                page.section(ui, sections::MODEL_DOWNLOADS, |ui, page| {
                    segal_cpui::view!(ui, theme, {
                        <setting_group title={&tr!(model_text::TITLE).to_string()}>
                            {
                                open_transcription = self.show_model_catalog(ui, theme, &mut |control| page.tab_stop(control));
                                self.downloads.reveal_catalog(ui, page);
                                self.downloads.register_scroll_anchors(page);
                            }
                        </setting_group>
                    });
                });
            }
            // The models of one's own: registered under a name, used next to the catalog's.
            // Showing them only reads the registrations.
            let now = Instant::now();
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.user_models.poll(link, self.platform.dialogs.as_ref(), now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            let uses = self.downloads.uses().to_vec();
            let mut open_page = || { open_transcription = true; };
            self.user_models.show_with_navigation(
                ui,
                theme,
                page,
                &self.config,
                link.as_deref(),
                &uses,
                self.platform.dialogs.as_ref(),
                now,
                Some(&mut open_page),
            );
            if open_transcription {
                self.page_to_open = Some(PageId::Transcription);
            }
            // The runtimes the features run on, in a section of their own under the models, so
            // that the search leads to them and not to the top of the models. The same rule
            // holds: the list only reads, and a setup starts from its review alone.
            page.section(ui, sections::RUNTIME_SETUP, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(runtime_text::WARNING_TITLE).to_string()}>
                        {
                            self.runtimes.show(ui, theme, link.as_deref(), self.platform.urls.as_ref(), now, &mut |control| page.tab_stop(control));
                            self.runtimes.register_scroll_anchors(page);
                        }
                    </setting_group>
                });
            });
        }

        // The Experimental features page: each feature's switch, and the avatar link's parts
        // and names while it is on.
        if page.id() == PageId::ExperimentalFeatures {
            let link = self.core_link.clone();
            if let Some(link) = &link {
                self.experimental.poll(link);
            }
            if let Some(open) = self.experimental.show(ui, theme, page, &self.config, link.as_deref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: a name typed and not saved yet is saved, as on leaving it.
            self.experimental.left(&self.config, self.core_link.as_deref());
        }
        // The Voice changer (RVC) page: its state is read while it is shown, and nothing starts
        // but by its Start.
        if page.id() == PageId::Rvc && !self.hidden_in_tray && !self.window_minimized() {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.rvc.poll(link, &self.config, self.platform.dialogs.as_ref(), Instant::now())
            {
                ui.request_repaint_after(wait);
            }
            if let Some(open) = self.rvc.show(ui, theme, page, &self.config, link.as_deref(), self.platform.dialogs.as_ref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // A change kept while the conversation was starting is sent from here once it can be.
            self.rvc.left(&self.config, self.core_link.as_deref());
            if self.rvc.holds() {
                ui.request_repaint_after(Duration::from_millis(100));
            }
        }
        // The control panel's switch and the hotkey start the voice changer with the input the
        // page chose.
        self.switches.set_rvc_source(self.rvc.chosen_source());

        // A page this screen has nothing for yet says so.
        if !page.has_content() {
            page.pending(ui);
        }

        self.font_downloads.show(ui, theme, self.platform.urls.as_ref());

        // If an ASR model apply completed in the background while viewing another Settings page,
        // surface at most one bundled-server proposal dialog and never over another open dialog.
        let mut open_transcription = false;
        let link = self.core_link.clone();
        let any_other_dialog_open = self.has_page_dialog_open(ui) || self.has_global_dialog_open(ui);
        let can_surface_proposal = |ui: &Ui<'_>, key: &'static str| ui.is_dialog_open(key) || !any_other_dialog_open;
        let tx_key = self.transcription_page.downloads_mut().bundled_proposal().dialog_key();
        let dl_key = self.downloads.bundled_proposal().dialog_key();
        let um_key = self.user_models.bundled_proposal().dialog_key();
        if page.id() != PageId::Transcription
            && self.transcription_page.downloads_mut().bundled_proposal().is_open_or_pending()
            && can_surface_proposal(ui, tx_key)
        {
            let mut open_page = || { open_transcription = true; };
            self.transcription_page.downloads_mut().show_bundled_proposal(
                ui,
                theme,
                link.as_deref(),
                Some(&self.config),
                Some(&mut open_page),
            );
        } else if !models_dialog && page.id() != PageId::AdvancedSettings
            && self.downloads.bundled_proposal().is_open_or_pending()
            && can_surface_proposal(ui, dl_key)
        {
            let mut open_page = || { open_transcription = true; };
            self.downloads.show_bundled_proposal(
                ui,
                theme,
                link.as_deref(),
                Some(&self.config),
                Some(&mut open_page),
            );
        } else if page.id() != PageId::AdvancedSettings
            && self.user_models.bundled_proposal().is_open_or_pending()
            && can_surface_proposal(ui, um_key)
        {
            let mut open_page = || { open_transcription = true; };
            self.user_models.show_bundled_proposal(
                ui,
                theme,
                link.as_deref(),
                Some(&self.config),
                Some(&mut open_page),
            );
        }
        if open_transcription {
            self.page_to_open = Some(PageId::Transcription);
        }

        if restart_clicked {
            // The same request the OS side makes: the app ends as for a quit and starts again.
            // Nothing restarts by itself.
            self.platform.commands.send(AppCommand::Restart);
        }

        // Developer tools: the virtualized list of all real core settings.
        if !developer_tools {
            return;
        }
        let selected = self.selected_row;
        let selected_label = selected
            .and_then(|i| self.config_rows.get(i))
            .map(|r| r.key.clone())
            .unwrap_or_else(|| tr!(text::developer::NONE_SELECTED).to_string());
        ui.text(tr!(
            text::developer::LIST_SUMMARY,
            total = row_count,
            selected = selected_label,
        ))
        .text_size(theme.typography.description)
        .text_color(theme.palette.description_text);

        let resp = ui
            .list(row_count)
            .row_height(28.0)
            .h(170.0)
            .show(|ui, i| {
                let bg = if selected == Some(i) {
                    selected_bg
                } else if i % 2 == 1 {
                    stripe
                } else {
                    theme.palette.canvas
                };
                ui.row()
                    .fill()
                    .px(10.0)
                    .gap(10.0)
                    .items_center()
                    .bg(bg)
                    .children(|ui| {
                        let name = tr!(astarot_i18n::keys::cpui::SELECT_NAMED, name = &self.config_rows[i].key).to_string();
                        if ui.button(tr!(text::developer::SELECT)).small().aria_label(&name).clicked() {
                            *clicked_row = Some(i);
                        }
                        segal_cpui::identifier_label(ui, ("config", i), &self.config_rows[i].display, cpui::Font::mono(theme.typography.readout), theme.palette.text);
                    });
            });
        *list_response = Some(resp);
    }
}

/// Why speech recognition cannot start, for its own page: the engine is chosen there, so the words
/// do not send the user to the page they are on.
fn recognition_words(block: &Block) -> String {
    if block.reason == "asr_engine" {
        return astarot_i18n::keys::cpui::first_run::REASON_ASR_ENGINE.to_string();
    }
    block.words()
}

/// [`recognition_words`], or that what it asks for is being downloaded while that is `coming`.
fn recognition_told(block: &Block, coming: bool) -> (ReadoutTone, String) {
    if coming && crate::setup_progress::asks_for_recognition(block) {
        (ReadoutTone::Info, astarot_i18n::keys::cpui::first_run::REASON_ASR_DOWNLOADING.to_string())
    } else {
        (ReadoutTone::Warning, recognition_words(block))
    }
}

/// Under a row's control while its change waits for the app to start again: the badge and the
/// button that restarts now, in the shipping UI's words. Says whether the button has the
/// keyboard focus, and sets `clicked` when it is pressed.
fn restart_offer_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, description: &str, clicked: &mut bool) -> bool {
    let badge = tr!(restart_text::BADGE).to_string();
    let restart_now = tr!(restart_text::RESTART_NOW).to_string();
    let response = restart_offer(ui, theme, &badge, &restart_now, Some(description));
    page.tab_stop(&response);
    if response.clicked() {
        *clicked = true;
    }
    response.focused()
}

fn render_voice_actions(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    voice_ready: bool,
    voice: &VoiceState,
    wide_mute: bool,
    mute_in_footer: bool,
    stop_speech_clicked: &mut bool,
    toggle_mute_clicked: &mut bool,
) {
    let group_name = voice_ui::STOP_ACTIONS.to_string();
    let group_style = segal_cpui::style!(theme, "flex-row gap-sm items-center");
    group(ui, group_style, &group_name, |ui| {
        if voice.speech_active() {
            // Before the controls, so that they keep their places while something is read.
            segal_cpui::view!(ui, theme, {
                <text class="text-secondary">{voice_ui::SPEECH_ACTIVE}</text>
            });
        }
        let can_stop = voice_ready && voice.can_stop();
        let width = ui.theme().control_height_sm;
        if can_stop {
            let scope = voice.stop_scope().to_string();
            let stop = ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
                ui.button("").icon(cpui::IconName::Stop).icon_only().small().outline()
                    .aria_label(voice.stop_name()).aria_description(&scope).tooltip(&scope).response()
            });
            if stop.clicked() {
                *stop_speech_clicked = true;
            }
        } else {
            // Its place stays free, so that Mute does not move when a stop is offered.
            ui.column().w(width).children(|_| {});
        }

        if mute_in_footer { return; }
        let mute_name = voice_ui::MUTE_ROW.to_string();
        let mute_scope = voice.mute_scope().to_string();
        let mut pressed = voice.muted();
        let words = match (wide_mute, voice.muted()) {
            (true, true) => format!("{mute_name} · {}", voice_ui::TOPBAR_MUTED),
            (true, false) => mute_name.clone(),
            (false, true) => voice_ui::TOPBAR_MUTED.to_string(),
            (false, false) => voice_ui::MUTE_SHORT.to_string(),
        };
        let mute = ui
            .toggle(&mut pressed, words)
            .icon(if voice.muted() { cpui::IconName::VolumeOff } else { cpui::IconName::VolumeHigh })
            .small()
            .disabled(!voice_ready || voice.resume_blocked())
            .aria_label(&mute_name)
            .tooltip(&mute_scope)
            .response();
        if mute.changed() {
            *toggle_mute_clicked = true;
        }
    });
}

/// The settings' heading, above their search. Changes apply immediately by default, so no
/// permanent lead line is shown here; exceptions appear in [`render_settings_notices`].
fn render_settings_lead(ui: &mut Ui<'_>, theme: &SegalTheme, page_heading: &str, _waits_for_restart: bool) {
    // As high as the row with the page's name beside it, so that the two stand on one line.
    let height = ui.theme().control_height_sm;
    ui.row().w_fill().min_h(height).items_center().children(|ui| {
        ui.heading(page_heading)
            .w_fill()
            .text_size(theme.typography.title)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.palette.text);
    });
}

/// Only pending restarts need a page-wide notice. Save instructions belong beside the keys.
fn render_settings_notices(ui: &mut Ui<'_>, theme: &SegalTheme, waits_for_restart: bool) {
    if waits_for_restart {
        let notice = tr!(voice_ui::APPLIES_AFTER_RESTART).to_string();
        ui.text(&notice).w_fill().text_size(theme.typography.description).text_color(theme.palette.state_warning).aria_label(&notice);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_footer_bar(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    save_count: u32,
    scaling_display: &str,
    row_count: usize,
    developer_tools: bool,
    status_tone: ReadoutTone,
    status_message: &str,
    clicked_save: &mut bool,
    clicked_reload: &mut bool,
) {
    if developer_tools {
        ui.row()
            .w_fill()
            .flex_wrap()
            .gap(theme.spacing.small)
            .items_center()
            .children(|ui| {
                if ui.button(tr!(text::developer::SAVE_NOW)).primary().small().clicked() {
                    *clicked_save = true;
                }
                if ui.button(tr!(text::developer::RELOAD)).small().clicked() {
                    *clicked_reload = true;
                }
                ui.text(tr!(
                    text::developer::COUNTERS,
                    saves = save_count,
                    scale = scaling_display,
                    total = row_count,
                ))
                .text_size(theme.typography.readout)
                .text_color(theme.palette.description_text);
            });
    }

    // Always: what was last changed, and a save that failed or a settings file set aside.
    segal_cpui::view!(ui, theme, {
        <status_readout tone={status_tone} message={status_message} />
    });
}

/// Builds the theme the settings name: the colors of `THEME` (a preset or the user's own two),
/// the sizes of `UI_SCALING` and the reduced-motion preference. A `THEME` that names no theme
/// this version knows gives the default one.
pub fn theme_from_config(config: &Config, reduced_motion: bool) -> SegalTheme {
    theme_and_saved(config, reduced_motion).0
}

/// [`theme_from_config`], and the `THEME` it was built from: both from one read, so that what is
/// drawn and what it is compared with are the same.
fn theme_and_saved(config: &Config, reduced_motion: bool) -> (SegalTheme, astarot_core::config::Theme) {
    let appearance = config.appearance();
    (theme_of(&appearance, reduced_motion), appearance.theme)
}

/// The theme of the appearance settings that were read.
fn theme_of(appearance: &astarot_core::config::AppearanceConfig, reduced_motion: bool) -> SegalTheme {
    SegalTheme::for_setting(&appearance.theme.preset, &appearance.theme.custom.base, &appearance.theme.custom.accent)
        .with_ui_scaling(appearance.ui_scaling)
        .with_reduced_motion(reduced_motion)
}

/// Whether "stop" can be pressed: while the microphone runs, is starting or stopping, or a
/// request to start or stop it is still on its way.
pub fn stop_is_offered(snap: &RealtimeSnapshot) -> bool {
    snap.backend_exit_code.is_none()
        && (snap.mic_active
            || snap.mic_request_pending
            || matches!(snap.phase, RealtimePhase::Starting | RealtimePhase::Stopping))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_speech_adds_a_keyboard_stop_without_moving_mute() {
        let _language = astarot_i18n::testing::use_language("ja");
        struct Host(SegalTheme, VoiceState, bool, bool);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render_voice_actions(ui, &self.0, true, &self.1, false, false, &mut self.2, &mut self.3);
            }
        }
        let mut host = Host(SegalTheme::lilac().with_ui_scaling(200), VoiceState::default(), false, false);
        let mut ctx = cpui::Context::new(host.0.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = cpui::Offscreen::new(400., 300., 1.).unwrap();
        let mute = |ctx: &cpui::Context| ctx.accessibility().nodes.iter().find_map(|(_, n)|
            (n.label()? == voice_ui::MUTE_ROW.to_string()).then(|| n.bounds()).flatten()).unwrap();
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        let before = mute(&ctx);
        host.1.apply_status(&serde_json::json!({"queued": 1, "active": false}));
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        assert_eq!(before, mute(&ctx));
        for (back, label) in [(false, host.1.stop_name()), (false, voice_ui::MUTE_ROW.to_string()), (true, host.1.stop_name())] {
            ctx.input.shift = back;
            ctx.input.push_key(cpui::Key::Tab);
            let _ = ctx.frame(&mut target, &mut host);
            let tree = ctx.accessibility();
            assert!(tree.nodes.iter().any(|(id,n)| *id == tree.focus && n.label() == Some(&label)));
            if label == host.1.stop_name() {
                let scope = host.1.stop_scope().to_string();
                assert!(tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.description() == Some(&scope)));
                assert!(tree.nodes.iter().any(|(_, n)| n.role() == cpui::accesskit::Role::Tooltip));
                assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(&scope)));
            }
        }
        ctx.input.shift = false;
        host.1.apply_status(&serde_json::json!({"queued": 0, "active": true}));
        let _ = ctx.frame(&mut target, &mut host);
        assert!(!host.2 && !host.3);
        ctx.input.push_key(cpui::Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert!(host.2, "Enter must request a stop in the same frame");
        assert!(!host.3, "stopping speech must not toggle mute");
    }

    #[test]
    fn a_model_deadline_wakes_the_app_without_a_window_frame() {
        let (send, receive) = mpsc::channel();
        let timer = model_timer(Waker::new(move || { let _ = send.send(()); })).unwrap();
        timer.send(Instant::now() + Duration::from_secs(60)).unwrap();
        timer.send(Instant::now()).unwrap();
        receive.recv_timeout(Duration::from_secs(5)).expect("the earlier deadline woke update");
    }

    use crate::realtime::{MicDeviceOption, RealtimePhase, RealtimeSnapshot};
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Config, Environment, Platform as CorePlatform};

    pub(super) fn settings_for_test() -> (tempfile::TempDir, SettingsApp) {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.8.0-ui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, MemoryStore::new());
        let app = SettingsApp::new(config, Platform::noop("0.8.0-ui-test", false), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        (dir, app)
    }

    #[test]
    fn settings_node_link_closes_only_after_the_graph_finds_the_node() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, mut app) = settings_for_test();
        let project = astarot_core::controller::messages::plan::Project::from_config(&app.config);
        let node = project.graph.nodes[0].id.clone();
        app.graph_workspace = false;
        app.sidebar_dialog = Some(SidebarDialog::Settings);
        let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
        let mut target = cpui::Offscreen::new(1280., 720., 1.).unwrap();
        let mut draw = |app: &mut SettingsApp| {
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, app);
            }
        };
        draw(&mut app);
        app.node_graph.open_node(project.id, "missing".into());
        draw(&mut app);
        assert!(app.sidebar_dialog == Some(SidebarDialog::Settings));
        app.node_graph.open_node(project.id, node.clone());
        draw(&mut app);
        assert!(app.graph_workspace && app.sidebar_dialog.is_none());
        assert_eq!(app.node_graph.selected_node_id(), Some(node.as_str()));
    }

    #[test]
    fn a_failure_said_at_its_switch_is_no_toast_over_the_switches() {
        struct Panel(SettingsApp, Option<&'static str>);
        impl App for Panel {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show_notices(ui, self.1);
            }
        }
        let (_dir, app) = settings_for_test();
        let mut panel = Panel(app, None);
        let mut ctx = cpui::Context::new(panel.0.theme().to_cpui_theme());
        let mut target = cpui::Offscreen::new(340., 520., 1.).unwrap();
        let start = Instant::now();
        let mut ms = 0;
        let mut shown = |panel: &mut Panel, words: &str| {
            // Long enough for a toast that closes to be gone, and not for one to go by itself.
            for _ in 0..60 {
                ms += 16;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let _ = ctx.frame(&mut target, panel);
            }
            ctx.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value()].contains(&Some(words)))
        };
        let failure = |key: &str, text: &str| Notice { tone: NoticeTone::Failed, text: text.into(), key: key.into(), sticky: false, replaces: None };

        // The core's own line comes before the answer that the switch waits for.
        panel.0.notices.add(failure("mic", "No microphone"));
        assert!(shown(&mut panel, "No microphone"));
        panel.1 = Some("No microphone");
        assert!(!shown(&mut panel, "No microphone"), "the switch says it now");
        // Or after it. What else fails is still told.
        panel.0.notices.add(failure("mic", "No microphone"));
        panel.0.notices.add(failure("vrchat", "Not sent"));
        assert!(shown(&mut panel, "Not sent"));
        assert!(!shown(&mut panel, "No microphone"));
    }

    #[test]
    fn settings_keep_a_sticky_failure_until_recovery_replaces_it() {
        let _language = astarot_i18n::testing::use_language("en");
        let (_dir, app) = settings_for_test();
        let mut app = app.with_update_not_installed();
        let failure = tr!(text::updater::NOT_INSTALLED).to_string();
        let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = cpui::Offscreen::new(870., 654., 1.).unwrap();
        let start = Instant::now();
        let visible = |ctx: &cpui::Context, text: &str| ctx.accessibility().nodes.iter()
            .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text));
        let mut draw = |ctx: &mut cpui::Context, app: &mut SettingsApp, ms| {
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let _ = ctx.frame(&mut target, app);
        };
        for ms in (0..=7000).step_by(50) { draw(&mut ctx, &mut app, ms); }
        assert!(visible(&ctx, &failure));
        app.notices.add(Notice {
            tone: NoticeTone::Success, key: "recovered".into(), text: "Recovered".into(),
            sticky: false, replaces: Some("update_not_installed".into()),
        });
        for ms in (7050..=7600).step_by(50) { draw(&mut ctx, &mut app, ms); }
        assert!(!visible(&ctx, &failure));
        assert!(!visible(&ctx, "Recovered"), "settings closes the failure without a success toast");
        app.notices.add(Notice {
            tone: NoticeTone::Warning, key: "temporary".into(), text: "Temporary warning".into(),
            sticky: false, replaces: None,
        });
        for ms in (7650..=8200).step_by(50) { draw(&mut ctx, &mut app, ms); }
        assert!(visible(&ctx, "Temporary warning"));
        for ms in (8250..=17000).step_by(50) { draw(&mut ctx, &mut app, ms); }
        assert!(!visible(&ctx, "Temporary warning"));
    }

    #[test]
    fn the_window_host_gets_the_saved_level_and_each_change_once() {
        use astarot_platform::{ChromeInput, ChromeMetrics, ChromeWaker, WindowChrome};

        #[derive(Default)]
        struct Host(std::sync::Mutex<Vec<bool>>);
        impl WindowChrome for Host {
            fn sync(&self, _: ChromeMetrics, _: &ChromeWaker) -> ChromeInput { ChromeInput::default() }
            fn hide_window(&self) -> bool { false }
            fn show_window(&self) -> bool { false }
            fn set_always_on_top(&self, enabled: bool) {
                self.0.lock().unwrap().push(enabled);
            }
        }

        let (_dir, mut app) = settings_for_test();
        let host = Arc::new(Host::default());
        app.platform.chrome = host.clone();
        let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
        let mut target = cpui::Offscreen::new(870., 654., 1.).unwrap();
        for enabled in [true, false, true] {
            app.config.write(keys::ENABLE_FOREGROUND, enabled).unwrap();
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
        }
        assert_eq!(*host.0.lock().unwrap(), [true, false, true]);
    }

    #[test]
    fn a_file_failure_marks_the_edited_row_until_a_successful_write() {
        let (dir, mut app) = settings_for_test();
        let path = dir.path().join("config.json");
        assert_eq!(app.config.try_save_now(), SaveOutcome::Saved);
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let value = !app.show_resend_button;
        app.config.write(keys::SHOW_RESEND_BUTTON, value).unwrap();
        app.record_row_change("display.resend_button", "changed");
        assert!(matches!(app.save_now(), SaveOutcome::Failed { .. }));
        assert!(app.pending_rows.contains("display.resend_button"));
        assert!(app.active_save_failure.is_some());
        assert!(app.work_in_progress());
        assert_eq!(app.config.read(keys::SHOW_RESEND_BUTTON), value);
        std::fs::remove_dir(&path).unwrap();
        assert_eq!(app.save_now(), SaveOutcome::Saved);
        assert!(app.pending_rows.is_empty());
        assert!(app.active_save_failure.is_none());
        assert!(!app.work_in_progress());
    }

    #[test]
    fn quitting_during_a_download_keeps_the_app_open_until_confirmed() {
        let (_dir, mut app) = settings_for_test();
        app.downloads.set_for_test(&serde_json::json!({}), &serde_json::json!({
            "jobs": {"voice": {"job_id":"one", "phase":"downloading", "action":"download"}}
        }));
        for _ in 0..2 {
            assert_eq!(app.apply_command(AppCommand::Quit), CommandEffect::FocusMainWindow);
            assert!(app.stop_question.is_some());
        }
        assert!(!app.close_requested(Window::MAIN));
        assert!(!app.ended);
        // Closing the window by itself is no question while nothing would be cut short.
        let (_dir, mut idle) = settings_for_test();
        assert!(idle.close_requested(Window::MAIN));
        assert!(idle.ended && idle.stop_question.is_none());
    }

    #[test]
    fn quitting_asks_about_running_work_first_and_then_about_unsaved_edits() {
        use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
        use astarot_i18n::keys::cpui::safeguard;
        use cpui::accesskit::Role;

        let _language = astarot_i18n::testing::use_language("en");
        let (_dir, mut app) = settings_for_test();
        app.graph_workspace = true;
        app.downloads.set_for_test(&serde_json::json!({}), &serde_json::json!({
            "jobs": {"voice": {"job_id":"one", "phase":"downloading", "action":"download"}}
        }));
        let theme = app.theme().to_cpui_theme();
        let mut ctx = cpui::Context::new(theme);
        let mut target = cpui::Offscreen::new(1280.0, 720.0, 1.0).unwrap();
        let mut now = Instant::now();
        let mut frame = |ctx: &mut cpui::Context, app: &mut SettingsApp, now: &mut Instant| {
            let mut quit = false;
            for _ in 0..4 {
                *now += Duration::from_millis(16);
                ctx.input.time = Some(*now);
                quit |= ctx.frame(&mut target, app).quit;
            }
            quit
        };
        let dialogs = |ctx: &cpui::Context| ctx.accessibility().nodes.into_iter()
            .filter(|(_, n)| n.role() == Role::Dialog).map(|(_, n)| n.label().unwrap_or_default().to_owned()).collect::<Vec<_>>();
        frame(&mut ctx, &mut app, &mut now);
        app.node_graph.create_workflow_from_template("New".into(), WorkflowTemplate::CaptionOnly, &crate::node_graph::tests::sample_projects());
        assert!(!app.close_requested(Window::MAIN));
        assert!(!frame(&mut ctx, &mut app, &mut now));
        assert!(dialogs(&ctx).is_empty(), "Quit uses inline confirmation instead of a modal");
        let confirm_quit = safeguard::CONFIRM_QUIT.to_string();
        let quit = ctx.accessibility().nodes.into_iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(&confirm_quit))
            .and_then(|(_, n)| n.bounds()).expect("inline confirm quit button");
        // Double-click guard: pressing within 400 ms does not execute quit.
        ctx.input.pointer = Some((((quit.x0 + quit.x1) / 2.0) as f32, ((quit.y0 + quit.y1) / 2.0) as f32));
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frame(&mut ctx, &mut app, &mut now);
        (ctx.input.pressed, ctx.input.released, ctx.input.down) = (false, true, false);
        assert!(!frame(&mut ctx, &mut app, &mut now));
        ctx.input.released = false;
        assert!(dialogs(&ctx).is_empty(), "press inside double-click guard must not confirm");

        // After the 400 ms guard: confirming opens the unsaved-edits dialog next.
        now += crate::settings::stop_question::CONFIRM_GUARD + Duration::from_millis(50);
        frame(&mut ctx, &mut app, &mut now);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frame(&mut ctx, &mut app, &mut now);
        (ctx.input.pressed, ctx.input.released, ctx.input.down) = (false, true, false);
        assert!(!frame(&mut ctx, &mut app, &mut now));
        assert_eq!(dialogs(&ctx), [tr!(astarot_i18n::keys::node_graph::leave::TITLE_NEW, name = "New").to_string()]);
    }

    #[test]
    fn stale_usage_choices_cannot_replace_a_newer_selection() {
        use crate::settings_frame::usage::{Environment, Purpose, Usage, save_environment, save_purposes};

        let (_dir, app) = settings_for_test();
        let config = &app.config;
        let shown = Usage::read(config);
        let picked = shown.picked().unwrap();
        assert!(save_environment(config, shown.environment, Environment::Vr));
        assert!(save_purposes(config, picked, &[Purpose::Translation, Purpose::Nonverbal]));

        assert!(!save_environment(config, shown.environment, Environment::Desktop));
        assert!(!save_purposes(config, picked, &[Purpose::All]));
        assert_eq!(config.read(keys::USAGE_ENVIRONMENT), "vr");
        assert_eq!(config.read(keys::USAGE_PRESETS), ["translation", "nonverbal"]);
    }

    #[test]
    fn a_language_change_translates_cached_choices_without_reloading_edits() {
        let _language = astarot_i18n::testing::use_language("en");
        let (_dir, mut app) = settings_for_test();
        app.compute_devices[0].restart_required = true;
        app.llm_instructions = "draft".to_string();
        app.font_family = "My font".to_string();
        let mut ctx = cpui::Context::new(app.theme.to_cpui_theme());
        let mut target = cpui::Offscreen::new(900.0, 800.0, 1.0).unwrap();
        app.config.write(keys::UI_LANGUAGE, "ja".to_string()).unwrap();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(app.font_options.iter().any(|(_, label)| label == "My font（現在の設定）"));
        assert!(app.compute_device_options[0].1.contains("再起動後"));
        assert_eq!(app.compute_type_options[0].1, "自動");
        assert_eq!(app.llm_instructions, "draft");
        assert_eq!(app.font_family, "My font");
    }

    #[test]
    fn auto_mic_select_uses_auto_choice_so_saved_device_can_still_be_pinned() {
        let _language = astarot_i18n::testing::use_language("ja");
        let (_dir, mut app) = settings_for_test();

        // Auto mic select is ON while saved SELECTED_MIC_DEVICE_ID is already Mic B (and OS default
        // is Mic A). The dropdown must display Auto so picking Mic B registers as a selection change.
        let snap = RealtimeSnapshot {
            ready: true,
            phase: RealtimePhase::Idle,
            mic_active: false,
            translation_enabled: false,
            translation_pending_target: None,
            send_to_chatbox: false,
            tts_enabled: false,
            tts_server_starting: false,
            tts_pending_target: None,
            tts_generation: 0,
            tts_start_error: None,
            tts_start_refusals: 0,
            caption_overlay_enabled: false,
            caption_overlay_open: false,
            caption_overlay_available: false,
            caption_glyph_rendering: false,
            caption_overlay_note: None,
            caption_updates: 0,
            auto_mic_select: true,
            mic_selection_pending: false,
            mic_request_pending: false,
            selected_mic_id: "mic:b".to_string(),
            selected_mic_name: "Mic B".to_string(),
            mic_options: vec![
                MicDeviceOption {
                    id: "mic:a".to_string(),
                    label: "Mic A".to_string(),
                },
                MicDeviceOption {
                    id: "mic:b".to_string(),
                    label: "Mic B".to_string(),
                },
            ],
            latest_original: String::new(),
            latest_translation: String::new(),
            latest_caption: String::new(),
            utterance_count: 0,
            mute_sync_notice: None,
            last_error: None,
            last_error_code: None,
            last_error_page: None,
            last_error_switch: None,
            backend_exit_code: None,
        };

        // "Stop" is offered while there is something to stop: a running microphone, one that is
        // starting or stopping, and a request still on its way whatever the phase says.
        assert!(!stop_is_offered(&snap), "idle: nothing to stop");
        assert!(stop_is_offered(&RealtimeSnapshot { mic_active: true, ..snap.clone() }));
        assert!(stop_is_offered(&RealtimeSnapshot { phase: RealtimePhase::Starting, ..snap.clone() }));
        assert!(stop_is_offered(&RealtimeSnapshot { phase: RealtimePhase::Stopping, ..snap.clone() }));
        for phase in [RealtimePhase::Error, RealtimePhase::Stopped] {
            assert!(!stop_is_offered(&RealtimeSnapshot { phase, ..snap.clone() }));
            assert!(
                stop_is_offered(&RealtimeSnapshot { phase, mic_request_pending: true, ..snap.clone() }),
                "a start still on its way can be taken back"
            );
        }
        // An ended backend takes no request: there is nothing a press could stop.
        for phase in [RealtimePhase::Starting, RealtimePhase::Stopping] {
            assert!(!stop_is_offered(&RealtimeSnapshot { phase, backend_exit_code: Some(0), ..snap.clone() }));
        }

        app.sync_realtime_fields(&snap);
        // The switch is on, and the select shows the microphone in use, which it also offers.
        assert!(app.auto_mic_select && app.persisted_auto_mic_select);
        assert_eq!((app.selected_mic.as_str(), app.persisted_mic.as_str()), ("mic:b", "mic:b"));
        assert_eq!(
            app.realtime_mic_options,
            [("mic:a".to_string(), "Mic A".to_string()), ("mic:b".to_string(), "Mic B".to_string())],
            "the microphones only: the automatic choice is the switch, not an entry of the list"
        );

        // The user turns the switch off: that differs from what the core has, so it is sent.
        app.auto_mic_select = false;
        assert_ne!(app.auto_mic_select, app.persisted_auto_mic_select);
        // While that change is on its way, what the core still says does not undo it.
        let pending = RealtimeSnapshot { mic_selection_pending: true, ..snap.clone() };
        app.sync_realtime_fields(&pending);
        assert!(!app.auto_mic_select);
        // Once the core has it, the screen follows the core again.
        app.persisted_auto_mic_select = false;
        let manual = RealtimeSnapshot { auto_mic_select: false, ..snap.clone() };
        app.sync_realtime_fields(&manual);
        assert!(!app.auto_mic_select && !app.persisted_auto_mic_select);
        app.selected_mic = "mic:a".to_string();
        assert_ne!(app.selected_mic, app.persisted_mic, "a microphone picked by hand is sent too");
        // A microphone picked and not yet answered stays in the select, under its name, when
        // the system stops listing it.
        let name_a = app.realtime_mic_options.iter().find(|(key, _)| key == "mic:a").expect("mic:a is listed").1.clone();
        let unlisted = RealtimeSnapshot {
            mic_selection_pending: true,
            mic_options: manual.mic_options.iter().filter(|opt| opt.id != "mic:a").cloned().collect(),
            ..manual.clone()
        };
        assert_ne!(unlisted.selected_mic_id, "mic:a", "not the one in use");
        app.sync_realtime_fields(&unlisted);
        assert_eq!(app.selected_mic, "mic:a");
        assert!(app.realtime_mic_options.contains(&("mic:a".to_string(), name_a)), "{:?}", app.realtime_mic_options);

        // A microphone in use that the system no longer lists stays in the select.
        let gone = RealtimeSnapshot {
            selected_mic_id: "mic:z".to_string(),
            selected_mic_name: "Mic Z".to_string(),
            ..manual
        };
        let mut other = SettingsApp::new(app.config.clone(), Platform::noop("0.8.0-ui-test", false), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        other.sync_realtime_fields(&gone);
        assert!(other.realtime_mic_options.contains(&("mic:z".to_string(), "Mic Z".to_string())));
        assert_eq!(other.selected_mic, "mic:z");

        // A legacy beta.1 PipeWire ID matches the stable option without duplicating it.
        let legacy_pw = RealtimeSnapshot {
            selected_mic_id: "mic:PipeWire:3648287801:70:alsa_input.usb".to_string(),
            selected_mic_name: "HyperX SoloCast Analog Stereo".to_string(),
            mic_options: vec![MicDeviceOption {
                id: "pipewire:alsa_input.usb".to_string(),
                label: "HyperX SoloCast Analog Stereo".to_string(),
            }],
            ..gone.clone()
        };
        let mut pw_app = SettingsApp::new(app.config.clone(), Platform::noop("0.8.0-ui-test", false), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        pw_app.sync_realtime_fields(&legacy_pw);
        assert_eq!(pw_app.realtime_mic_options.len(), 1);
        assert_eq!(pw_app.selected_mic, "pipewire:alsa_input.usb");
        // With no microphone at all the select still has an entry to show.
        // As the core says it: one entry and a chosen name that both mean "no device".
        let none = RealtimeSnapshot {
            selected_mic_id: String::new(),
            selected_mic_name: "NoDevice".to_string(),
            mic_options: vec![MicDeviceOption { id: String::new(), label: "NoDevice".to_string() }],
            ..gone
        };
        other.sync_realtime_fields(&none);
        assert_eq!(other.realtime_mic_options, [(String::new(), "マイクが見つかりません".to_string())]);
    }

    #[test]
    fn bundled_asr_proposal_owners_use_distinct_dialog_keys() {
        let (_dir, mut app) = settings_for_test();

        let keys = [
            app.downloads.bundled_proposal().dialog_key(),
            app.user_models.bundled_proposal().dialog_key(),
            app.transcription_page.downloads_mut().bundled_proposal().dialog_key(),
            app.tts_page.downloads_mut().bundled_proposal().dialog_key(),
        ];
        let unique: std::collections::HashSet<&str> = keys.into_iter().collect();
        assert_eq!(unique.len(), keys.len(), "each proposal owner must have a unique dialog key: {keys:?}");

        // Resetting ModelDownloads for a link reconnect preserves its owner-specific key.
        let before = app.downloads.bundled_proposal().dialog_key();
        app.downloads.reset_for_link();
        assert_eq!(app.downloads.bundled_proposal().dialog_key(), before);
    }

    #[test]
    fn a_start_waits_for_a_change_of_the_log_folder() {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.10.0-ui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let mut options = astarot_core::backend::Options::new(env);
        options.logs = false;
        let link = CoreLink::start(options, crate::core_link::Hooks::default());
        let config = Arc::clone(link.backend().core().config());
        config.write(keys::LOGGER_FEATURE, true).unwrap();
        let mut app = SettingsApp::new(config, Platform::noop("0.10.0-ui-test", false), FontConfig::default())
            .with_core_link(Arc::clone(&link))
            .with_close_config_on_exit(false)
            .with_bench_disabled();

        // Simulate a pending log-folder change so `advanced.holds_messages(true)` is active.
        let (_tx, rx) = std::sync::mpsc::channel();
        app.advanced.set_folder_check_for_test(rx);
        assert!(app.advanced.holds_messages(true));

        let now = Instant::now();
        let snap = RealtimeSnapshot {
            ready: true,
            phase: RealtimePhase::Error,
            mic_active: false,
            translation_enabled: false,
            translation_pending_target: None,
            send_to_chatbox: false,
            tts_enabled: false,
            tts_server_starting: false,
            tts_pending_target: None,
            tts_generation: 0,
            tts_start_error: None,
            tts_start_refusals: 0,
            caption_overlay_enabled: false,
            caption_overlay_open: false,
            caption_overlay_available: false,
            caption_glyph_rendering: false,
            caption_overlay_note: None,
            caption_updates: 0,
            auto_mic_select: true,
            mic_selection_pending: false,
            mic_request_pending: false,
            selected_mic_id: String::new(),
            selected_mic_name: String::new(),
            mic_options: Vec::new(),
            latest_original: String::new(),
            latest_translation: String::new(),
            latest_caption: String::new(),
            utterance_count: 0,
            mute_sync_notice: None,
            last_error: Some("stale error".into()),
            last_error_code: Some("realtime_models_unavailable".into()),
            last_error_page: Some(PageId::Transcription),
            last_error_switch: Some(Feature::MicInput),
            backend_exit_code: None,
        };
        let inputs = SwitchInputs { realtime: Some(&snap), muted: false };
        // `press_switch_with` must refuse to send, emit the log-folder warning notice, and return false.
        let sent = app.press_switch_with(Feature::MicInput, &link, &inputs, now);
        assert!(!sent);
        let notices = app.notices.take();
        assert!(
            notices.iter().any(|n| n.key == "log_folder_capture_pending"),
            "expected log_folder_capture_pending notice, got {notices:?}"
        );
        assert_eq!(app.capture_hold(), crate::realtime::CaptureHold { log_folder: true, mic_model: false });
        let _ = link.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn user_models_apply_in_flight_is_polled_in_background_and_opens_proposal() {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.10.0-ui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let asr_file = dir.path().join("custom-asr.gguf");
        std::fs::write(&asr_file, b"GGUFtest").unwrap();

        let mut options = astarot_core::backend::Options::new(env);
        options.logs = false;
        let link = CoreLink::start(options, crate::core_link::Hooks::default());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !link.is_ready() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(link.is_ready(), "core link ready");

        let config = Arc::clone(link.backend().core().config());
        config.update("REALTIME_ASR_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["server"] = serde_json::json!("external");
            next
        });
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-ui-test", false), FontConfig::default())
            .with_core_link(Arc::clone(&link))
            .with_close_config_on_exit(false)
            .with_bench_disabled();

        // Register a user ASR model via the core and load it into `app.user_models`.
        let mut reg_slot = crate::core_link::RequestSlot::new();
        let reg_payload = serde_json::json!({
            "target": "asr",
            "name": "Bg ASR",
            "paths": { "model": asr_file.to_string_lossy() }
        });
        let reg_req = <Result<astarot_core::protocol::input::RegisterUserModelRequest, &'static str> as astarot_core::protocol::input::FromRequest>::from_request(&reg_payload);
        reg_slot.send_command(&link, astarot_core::dispatch::CoreCommand::RegisterUserModel(reg_req));
        let reg_reply = loop {
            if let Some(reply) = reg_slot.poll(&link) {
                break reply;
            }
            assert!(Instant::now() < deadline, "register reply");
            std::thread::sleep(Duration::from_millis(10));
        };
        let asr_id = reg_reply.outcome.unwrap()["models"][0]["id"].as_str().unwrap().to_owned();
        // Wait until `user_models` has loaded the registered row (as on Advanced settings before clicking Use).
        while app.user_models.models().is_empty() && Instant::now() < deadline {
            let _ = app.user_models.poll(&link, app.platform.dialogs.as_ref(), Instant::now());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!app.user_models.models().is_empty(), "user models list loaded");
        assert!(app.user_models.apply(&link, &asr_id, &serde_json::json!({ "model": "" }), Instant::now()));
        assert!(app.user_models.is_busy());
        assert_eq!(app.capture_hold(), crate::realtime::CaptureHold { log_folder: false, mic_model: true });
        assert!(!app.user_models.bundled_proposal().is_switching());

        // Navigate away from Advanced settings: only `poll_background_user_models` runs.
        while Instant::now() < deadline {
            let _ = app.poll_background_user_models(&link, Instant::now());
            if !app.user_models.is_busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!app.user_models.is_busy(), "background poll must drain in-flight apply reply");
        assert_eq!(app.capture_hold(), Default::default());
        assert_eq!(
            app.user_models.bundled_proposal().phase(),
            Some(&crate::bundled_asr_proposal::Phase::Ask),
            "background poll must surface the bundled-server proposal even after leaving Advanced settings"
        );
        let _ = link.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn global_modals_do_not_nest_over_page_dialogs_or_each_other() {
        use cpui::{App, Context, Offscreen};
        let dir = tempfile::tempdir().expect("tempdir");
        let env = Environment {
            version: "0.10.0-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let mut options = astarot_core::backend::Options::new(env);
        options.logs = false;
        let link = CoreLink::start(options, crate::core_link::Hooks::default());
        let config = Arc::clone(link.backend().core().config());
        let mut app = SettingsApp::new(config, Platform::noop("0.10.0-test", true), FontConfig::default())
            .with_core_link(Arc::clone(&link))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        app.telemetry.set_for_test(crate::telemetry::NoticeState { pending: true, enabled: false }, None);

        struct Harness {
            app: SettingsApp,
            open_page_dialog: bool,
            close_page_dialog: bool,
            open_guide: bool,
            close_guide: bool,
            notice_open: bool,
            guide_open: bool,
        }

        impl App for Harness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if std::mem::take(&mut self.open_page_dialog) {
                    ui.open_dialog(crate::model_downloads::REVIEW_DIALOG);
                }
                if std::mem::take(&mut self.close_page_dialog) {
                    ui.close_dialog(crate::model_downloads::REVIEW_DIALOG);
                }
                if std::mem::take(&mut self.open_guide) {
                    self.app.virtual_mic.open_guide(ui);
                }
                if std::mem::take(&mut self.close_guide) {
                    ui.close_dialog(crate::virtual_mic::GUIDE_DIALOG);
                }
                let theme = *self.app.theme();
                self.app.show_active_global_modal(ui, &theme);
                self.notice_open = ui.is_dialog_open(crate::telemetry::NOTICE_DIALOG);
                self.guide_open = ui.is_dialog_open(crate::virtual_mic::GUIDE_DIALOG);
            }
        }

        let font_set = FontConfig::default().to_cpui_font_set();
        let mut target = Offscreen::with_fonts(800.0, 600.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        let mut harness = Harness {
            app,
            open_page_dialog: true,
            close_page_dialog: false,
            open_guide: false,
            close_guide: false,
            notice_open: false,
            guide_open: false,
        };

        // 1. While a page dialog (model review) is open, telemetry notice must stay deferred.
        //    Also verify a stale `models.dialog_open = true` snapshot does not block once the
        //    live CPUI dialog is closed.
        harness.app.node_graph.models.dialog_open = true;
        let _ = ctx.frame(&mut target, &mut harness);
        assert!(!harness.notice_open, "telemetry notice must not nest over an open page dialog");

        // 2. When virtual mic guide is open (after page dialog closes), telemetry notice still waits.
        harness.close_page_dialog = true;
        harness.open_guide = true;
        let _ = ctx.frame(&mut target, &mut harness);
        assert!(harness.guide_open, "virtual mic guide should be open");
        assert!(!harness.notice_open, "telemetry notice must not nest over virtual mic guide");

        // 3. Once virtual mic guide closes, telemetry notice surfaces cleanly even if the
        //    pre-render `models.dialog_open` snapshot is still stale `true`.
        harness.close_guide = true;
        let _ = ctx.frame(&mut target, &mut harness);
        let _ = ctx.frame(&mut target, &mut harness);
        assert!(!harness.guide_open);
        assert!(harness.notice_open, "deferred telemetry notice should open after guide closes");

        let _ = link.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn sidebar_dialogs_share_settings_dimensions_and_balanced_sidebar_padding() {
        let _language = astarot_i18n::testing::use_language("ja");
        let settings_sz = SidebarDialog::Settings.size(1440., 960., 1.0);
        assert_eq!(SidebarDialog::Models.size(1440., 960., 1.0), settings_sz);
        assert_eq!(SidebarDialog::Resources.size(1440., 960., 1.0), settings_sz);
        assert_eq!(SidebarDialog::Hotkeys.size(1440., 960., 1.0), settings_sz);
        assert_eq!(settings_sz, (1000., 800.));

        let (_dir, mut app) = settings_for_test();
        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let mut target = cpui::Offscreen::with_fonts(1280.0, 900.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = cpui::Context::new(app.theme.to_cpui_theme());

        // Render Settings modal and verify left/right balance of the inner sidebar.
        app.graph_workspace = false;
        app.sidebar_dialog = Some(SidebarDialog::Settings);
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);
        let layout = app.frame.layout();
        let left_margin = layout.search.x - layout.pane.x;
        let right_margin = (layout.menu.x + layout.menu.w) - (layout.search.x + layout.search.w);
        assert!(left_margin.abs() <= 1.0, "dialog provides outer left padding; search starts flush with pane left ({left_margin})");
        assert!((right_margin - app.theme.spacing.medium).abs() <= 1.0, "right margin matches dialog outer pad ({right_margin})");
    }
}
