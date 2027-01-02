//! CPUI views and UI state for ASTAROT.
//!
//! Calls `astarot-core` directly in-process with typed configuration APIs rather than serializing
//! requests across a WebView IPC boundary. The core's numbered state and its endpoints reach the
//! screens through [`core_link`].

pub mod about_page;
pub mod advanced_page;
pub mod appearance_page;
mod theme_background;
mod areas;
pub mod avatar_controls;
pub mod bench;
pub mod bundled_asr_proposal;
pub mod caption_look;
pub mod captions_page;
mod conversation;
pub mod desktop_captions;
pub mod core_link;
pub mod device_page;
pub mod dialogs;
mod drawn_button;
pub mod engine_voices;
pub mod experimental_page;
pub mod feature_switches;
mod confirm;
pub mod fetch_flow;
pub mod first_run;
pub mod font_downloads;
pub mod gpu_report;
pub mod hotkey_state;
pub mod hotkeys_page;
pub mod io_flow;
pub mod io_log;
pub mod io_switch;
pub mod language_names;
pub mod language_settings;
pub mod live_cli;
pub mod message_box;
pub mod message_format;
pub mod model_downloads;
pub mod model_hardware;
pub mod node_graph;
pub mod notices;
pub mod ocr_page;
pub mod panel;
pub mod plugins_page;
mod path_picker;
pub mod quick_chat;
pub mod realtime;
mod recognition_language;
pub mod resources_page;
mod role_icon;
pub mod runtime_setup;
pub mod rvc_page;
pub mod saved_phrases_page;
pub mod scroll_anchor;
pub mod setting_rows;
pub mod settings;
mod selection;
pub mod settings_frame;
pub mod setup_progress;
pub mod stream_servers;
pub mod tab_stops;
pub mod talk_ai_page;
pub mod telemetry;
pub mod transcription_page;
mod glossary;
pub mod translation_page;
pub mod tts_page;
pub mod updater_page;
pub mod user_models;
pub mod virtual_mic;
pub mod vrchat_page;
mod way_out;
pub mod voice_controls;
pub mod vr_ui;

pub use core_link::{CoreError, CoreLink, Push, Reply, RequestId, RequestSlot, Watch};
pub use dialogs::DialogPump;
pub use feature_switches::{Feature, FeatureSwitches, SwitchInputs, SwitchView};
pub use node_graph::{BarIo, DetailDrawer, LiveAudienceSummary, NodeGraphAction, NodeGraphContext, NodeGraphView};
pub use panel::{ControlPanel, PanelAction, PanelContext};
pub use realtime::{CaptionWindowTrouble, MicDeviceOption, RealtimeController, RealtimePhase, RealtimeSnapshot};
pub use settings::{LayoutMetrics, SettingsApp, SettingsSnapshot};
pub use settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
pub use setup_progress::{SetupAction, SetupInputs, SetupMonitor, SetupProgress, SetupStep, SetupStepId, StepStatus};
pub use voice_controls::{StopPhase, VoiceControls, VoiceState};
pub use vr_ui::VrUi;

/// Returns a CPUI theme with zero horizontal padding/gap and the square side length for an
/// icon-only button or toggle paired with `segal_cpui::tooltip` (matching `segal_cpui`'s own
/// dialog close button without invoking CPUI's built-in `.icon_only()` tooltip assertion).
pub(crate) fn icon_square(ui: &cpui::Ui<'_>, small: bool) -> (cpui::Theme, f32) {
    let mut style = ui.theme();
    let side = if small { style.control_height_sm } else { style.control_height };
    style.spacing = 0.0;
    (style, side)
}
