//! CPUI views and UI state for ASTAROT.
//!
//! Calls `astarot-core` directly in-process with typed configuration APIs rather than serializing
//! requests across a WebView IPC boundary. The core's numbered state and its endpoints reach the
//! screens through [`core_link`].

pub mod about_page;
pub mod advanced_page;
pub mod appearance_page;
mod areas;
pub mod avatar_controls;
pub mod bench;
pub mod bundled_asr_proposal;
pub mod caption_look;
pub mod captions_page;
pub mod desktop_captions;
pub mod core_link;
pub mod device_page;
pub mod dialogs;
mod drawn_button;
pub mod experimental_page;
pub mod feature_switches;
mod confirm;
pub mod fetch_flow;
pub mod first_run;
pub mod gpu_report;
pub mod hotkey_state;
pub mod hotkeys_page;
pub mod io_flow;
pub mod io_log;
pub mod language_names;
pub mod language_settings;
pub mod message_box;
pub mod message_format;
pub mod model_downloads;
pub mod model_hardware;
pub mod node_graph;
pub mod notices;
pub mod ocr_page;
pub mod panel;
pub mod quick_chat;
pub mod quick_settings;
pub mod realtime;
mod recognition_language;
pub mod resources_page;
pub mod runtime_setup;
pub mod rvc_page;
pub mod saved_phrases_page;
pub mod scroll_anchor;
pub mod setting_rows;
pub mod settings;
pub mod settings_frame;
pub mod setup_progress;
pub mod stream_servers;
pub mod tab_stops;
pub mod talk_ai_page;
pub mod telemetry;
pub mod transcription_page;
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
pub use node_graph::{DetailDrawer, LiveAudienceSummary, NodeGraphAction, NodeGraphContext, NodeGraphView};
pub use panel::{ControlPanel, PanelAction, PanelContext};
pub use realtime::{CaptionWindowTrouble, MicDeviceOption, RealtimeController, RealtimePhase, RealtimeSnapshot};
pub use settings::{LayoutMetrics, SettingsApp, SettingsSnapshot};
pub use settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
pub use setup_progress::{SetupAction, SetupInputs, SetupMonitor, SetupProgress, SetupStep, SetupStepId, StepStatus};
pub use voice_controls::{StopPhase, VoiceControls, VoiceState};
pub use vr_ui::VrUi;
