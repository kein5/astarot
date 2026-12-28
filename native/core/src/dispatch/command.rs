//! Typed in-process commands dispatched through [`super::Dispatcher`].
//!
//! Each variant carries the validated Rust input for one core operation (the same types decoded
//! at the legacy wire boundary by [`crate::protocol::input`]). Keeping endpoint metadata,
//! [`LockKey`], `WAIT` gating, CT-20 immediate classification, and safe log summaries on the enum
//! lets in-process callers (`CoreLink`, `DispatcherFeatureStarter`) skip Base64 + JSON framing
//! while sharing the exact same locks, queues, and serialization rules as legacy wire requests.

use super::{CredentialProvider, LockKey};
use crate::protocol::input::{
    AvatarParametersChange, CaptureRegionInput, DesktopCaptions, DeviceIdInput, DeviceNameInput,
    DirectStart, ExperimentalFeaturesChange, HotkeysChange, HotkeysExtraChange, Int, KeyAndUrl,
    KeyAndUrlError, LogWindow, MessageFormatInput, MicHostInput, ObsNumericInput,
    OcrBubbleMinTextLengthInput, OcrMinConfidenceInput, OcrPollIntervalMsInput, OverlayFontFamily,
    OverlaySampleText, PortNumber, RealtimeSettingsChange, RealtimeSource, RealtimeStart,
    SendMessageBoxRequest, SendMessageButtonTypeInput, SpeakerNamesRequest, SpeechRemoteAuthKey,
    SpeechRemoteAuthKeyError, SpeechServerStop, TelemetryAnswer, Text, ThemeInput,
    TranscriptionOff, TranscriptionOn, Trimmed, TtsOn, UiLanguageInput, VirtualMicTestRequest,
    VoiceSettingsChange, WebSocketHostInput, WebSocketTlsFiles,
};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::fmt;

/// Redacted wrapper for a credential string so secrets are never printed in `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretKeyInput(pub Option<String>);

impl fmt::Debug for SecretKeyInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SecretKeyInput")
            .field(&self.0.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Target for external speech.cpp Bearer API key operations (`remote_secret_row`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RemoteSecretTarget {
    RealtimeAsr,
    TtsJapanese,
    TtsMultilingual,
}

impl RemoteSecretTarget {
    pub const ALL: [Self; 3] = [Self::RealtimeAsr, Self::TtsJapanese, Self::TtsMultilingual];

    pub fn from_endpoint_name(name: &str) -> Option<Self> {
        match name {
            "realtime_asr_auth_key" => Some(Self::RealtimeAsr),
            "tts_japanese_auth_key" => Some(Self::TtsJapanese),
            "tts_multilingual_auth_key" => Some(Self::TtsMultilingual),
            _ => None,
        }
    }

    pub const fn get_endpoint(self) -> &'static str {
        match self {
            Self::RealtimeAsr => "/get/data/realtime_asr_auth_key",
            Self::TtsJapanese => "/get/data/tts_japanese_auth_key",
            Self::TtsMultilingual => "/get/data/tts_multilingual_auth_key",
        }
    }

    pub const fn set_endpoint(self) -> &'static str {
        match self {
            Self::RealtimeAsr => "/set/data/realtime_asr_auth_key",
            Self::TtsJapanese => "/set/data/tts_japanese_auth_key",
            Self::TtsMultilingual => "/set/data/tts_multilingual_auth_key",
        }
    }

    pub const fn delete_endpoint(self) -> &'static str {
        match self {
            Self::RealtimeAsr => "/delete/data/realtime_asr_auth_key",
            Self::TtsJapanese => "/delete/data/tts_japanese_auth_key",
            Self::TtsMultilingual => "/delete/data/tts_multilingual_auth_key",
        }
    }
}

/// Which VR overlay log surface a settings write targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayLogKind {
    Small,
    Large,
}

impl OverlayLogKind {
    pub const fn endpoint(self) -> &'static str {
        match self {
            Self::Small => "/set/data/overlay_small_log_settings",
            Self::Large => "/set/data/overlay_large_log_settings",
        }
    }
}

/// Which OBS Browser Source numeric setting a write targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObsNumericField {
    MaxMessages,
    DisplayDuration,
    FadeoutDuration,
    FontSize,
    FontOutlineThickness,
}

impl ObsNumericField {
    pub const ALL: [Self; 5] = [
        Self::MaxMessages,
        Self::DisplayDuration,
        Self::FadeoutDuration,
        Self::FontSize,
        Self::FontOutlineThickness,
    ];

    pub const fn endpoint(self) -> &'static str {
        match self {
            Self::MaxMessages => "/set/data/obs_browser_source_max_messages",
            Self::DisplayDuration => "/set/data/obs_browser_source_display_duration",
            Self::FadeoutDuration => "/set/data/obs_browser_source_fadeout_duration",
            Self::FontSize => "/set/data/obs_browser_source_font_size",
            Self::FontOutlineThickness => "/set/data/obs_browser_source_font_outline_thickness",
        }
    }
}

/// Which OBS Browser Source color setting a write targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObsColorField {
    FontColor,
    FontOutlineColor,
}

impl ObsColorField {
    pub const fn endpoint(self) -> &'static str {
        match self {
            Self::FontColor => "/set/data/obs_browser_source_font_color",
            Self::FontOutlineColor => "/set/data/obs_browser_source_font_outline_color",
        }
    }
}

/// Which message format parts list a write targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessageFormatKind {
    Send,
    Received,
}

impl MessageFormatKind {
    pub const fn endpoint(self) -> &'static str {
        match self {
            Self::Send => "/set/data/send_message_format_parts",
            Self::Received => "/set/data/received_message_format_parts",
        }
    }
}

/// A typed boolean toggle handled through [`CoreCommand::SetSwitch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoreSwitch {
    AutoMicSelect,
    AutoSpeakerSelect,
    SendMessageToVrc,
    SendOnlyTranslatedMessages,
    SendReceivedMessageToVrc,
    NotificationVrcSfx,
    VrcMicMuteSync,
    VrchatPresenceCheck,
    OverlayDesktop,
    OverlaySmallLog,
    OverlayLargeLog,
    OverlayShowOnlyTranslatedMessages,
    VrLauncher,
    SteamvrAutoLaunch,
    Clipboard,
    CheckMicThreshold,
    CheckSpeakerThreshold,
    MicAutomaticThreshold,
    SpeakerAutomaticThreshold,
    MicVadFilter,
    SpeakerVadFilter,
    MicConfirmBeforeSend,
    ManagedRouteRenameNotice,
    ConvertMessageToHiragana,
    ConvertMessageToRomaji,
    OcrChatboxFilter,
    OcrUseChatboxDetector,
    WebSocketServer,
    WebSocketSpeakerNames,
    ObsBrowserSource,
    CheckSoftwareUpdates,
    FirstRunSetup,
    FirstRunSetupAutoOpen,
    Telemetry,
    StartSpeechServersAtLaunch,
    TalkAiLocalVision,
    TalkAiAvatarOverlay,
}

impl CoreSwitch {
    /// All defined switch variants, for exhaustive lock-key and route tests.
    pub const ALL: [Self; 37] = [
        Self::AutoMicSelect,
        Self::AutoSpeakerSelect,
        Self::SendMessageToVrc,
        Self::SendOnlyTranslatedMessages,
        Self::SendReceivedMessageToVrc,
        Self::NotificationVrcSfx,
        Self::VrcMicMuteSync,
        Self::VrchatPresenceCheck,
        Self::OverlayDesktop,
        Self::OverlaySmallLog,
        Self::OverlayLargeLog,
        Self::OverlayShowOnlyTranslatedMessages,
        Self::VrLauncher,
        Self::SteamvrAutoLaunch,
        Self::Clipboard,
        Self::CheckMicThreshold,
        Self::CheckSpeakerThreshold,
        Self::MicAutomaticThreshold,
        Self::SpeakerAutomaticThreshold,
        Self::MicVadFilter,
        Self::SpeakerVadFilter,
        Self::MicConfirmBeforeSend,
        Self::ManagedRouteRenameNotice,
        Self::ConvertMessageToHiragana,
        Self::ConvertMessageToRomaji,
        Self::OcrChatboxFilter,
        Self::OcrUseChatboxDetector,
        Self::WebSocketServer,
        Self::WebSocketSpeakerNames,
        Self::ObsBrowserSource,
        Self::CheckSoftwareUpdates,
        Self::FirstRunSetup,
        Self::FirstRunSetupAutoOpen,
        Self::Telemetry,
        Self::StartSpeechServersAtLaunch,
        Self::TalkAiLocalVision,
        Self::TalkAiAvatarOverlay,
    ];

    /// Resolves a switch name suffix (after `/set/enable/` or `/set/disable/`) to its variant.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|switch| switch.name() == name)
    }

    /// The canonical switch name suffix (after `/set/enable/` or `/set/disable/`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::AutoMicSelect => "auto_mic_select",
            Self::AutoSpeakerSelect => "auto_speaker_select",
            Self::SendMessageToVrc => "send_message_to_vrc",
            Self::SendOnlyTranslatedMessages => "send_only_translated_messages",
            Self::SendReceivedMessageToVrc => "send_received_message_to_vrc",
            Self::NotificationVrcSfx => "notification_vrc_sfx",
            Self::VrcMicMuteSync => "vrc_mic_mute_sync",
            Self::VrchatPresenceCheck => "vrchat_presence_check",
            Self::OverlayDesktop => "overlay_desktop",
            Self::OverlaySmallLog => "overlay_small_log",
            Self::OverlayLargeLog => "overlay_large_log",
            Self::OverlayShowOnlyTranslatedMessages => "overlay_show_only_translated_messages",
            Self::VrLauncher => "vr_launcher",
            Self::SteamvrAutoLaunch => "steamvr_auto_launch",
            Self::Clipboard => "clipboard",
            Self::CheckMicThreshold => "check_mic_threshold",
            Self::CheckSpeakerThreshold => "check_speaker_threshold",
            Self::MicAutomaticThreshold => "mic_automatic_threshold",
            Self::SpeakerAutomaticThreshold => "speaker_automatic_threshold",
            Self::MicVadFilter => "mic_vad_filter",
            Self::SpeakerVadFilter => "speaker_vad_filter",
            Self::MicConfirmBeforeSend => "mic_confirm_before_send",
            Self::ManagedRouteRenameNotice => "managed_route_rename_notice",
            Self::ConvertMessageToHiragana => "convert_message_to_hiragana",
            Self::ConvertMessageToRomaji => "convert_message_to_romaji",
            Self::OcrChatboxFilter => "ocr_chatbox_filter",
            Self::OcrUseChatboxDetector => "ocr_use_chatbox_detector",
            Self::WebSocketServer => "websocket_server",
            Self::WebSocketSpeakerNames => "websocket_speaker_names",
            Self::ObsBrowserSource => "obs_browser_source",
            Self::CheckSoftwareUpdates => "check_software_updates",
            Self::FirstRunSetup => "first_run_setup",
            Self::FirstRunSetupAutoOpen => "first_run_setup_auto_open",
            Self::Telemetry => "telemetry",
            Self::StartSpeechServersAtLaunch => "start_speech_servers_at_launch",
            Self::TalkAiLocalVision => "talk_ai_local_vision",
            Self::TalkAiAvatarOverlay => "talk_ai_avatar_overlay",
        }
    }

    /// The canonical `/set/enable/<name>` or `/set/disable/<name>` endpoint.
    pub const fn endpoint(self, enabled: bool) -> &'static str {
        match (self, enabled) {
            (Self::AutoMicSelect, true) => "/set/enable/auto_mic_select",
            (Self::AutoMicSelect, false) => "/set/disable/auto_mic_select",
            (Self::AutoSpeakerSelect, true) => "/set/enable/auto_speaker_select",
            (Self::AutoSpeakerSelect, false) => "/set/disable/auto_speaker_select",
            (Self::SendMessageToVrc, true) => "/set/enable/send_message_to_vrc",
            (Self::SendMessageToVrc, false) => "/set/disable/send_message_to_vrc",
            (Self::SendOnlyTranslatedMessages, true) => "/set/enable/send_only_translated_messages",
            (Self::SendOnlyTranslatedMessages, false) => "/set/disable/send_only_translated_messages",
            (Self::SendReceivedMessageToVrc, true) => "/set/enable/send_received_message_to_vrc",
            (Self::SendReceivedMessageToVrc, false) => "/set/disable/send_received_message_to_vrc",
            (Self::NotificationVrcSfx, true) => "/set/enable/notification_vrc_sfx",
            (Self::NotificationVrcSfx, false) => "/set/disable/notification_vrc_sfx",
            (Self::VrcMicMuteSync, true) => "/set/enable/vrc_mic_mute_sync",
            (Self::VrcMicMuteSync, false) => "/set/disable/vrc_mic_mute_sync",
            (Self::VrchatPresenceCheck, true) => "/set/enable/vrchat_presence_check",
            (Self::VrchatPresenceCheck, false) => "/set/disable/vrchat_presence_check",
            (Self::OverlayDesktop, true) => "/set/enable/overlay_desktop",
            (Self::OverlayDesktop, false) => "/set/disable/overlay_desktop",
            (Self::OverlaySmallLog, true) => "/set/enable/overlay_small_log",
            (Self::OverlaySmallLog, false) => "/set/disable/overlay_small_log",
            (Self::OverlayLargeLog, true) => "/set/enable/overlay_large_log",
            (Self::OverlayLargeLog, false) => "/set/disable/overlay_large_log",
            (Self::OverlayShowOnlyTranslatedMessages, true) => "/set/enable/overlay_show_only_translated_messages",
            (Self::OverlayShowOnlyTranslatedMessages, false) => "/set/disable/overlay_show_only_translated_messages",
            (Self::VrLauncher, true) => "/set/enable/vr_launcher",
            (Self::VrLauncher, false) => "/set/disable/vr_launcher",
            (Self::SteamvrAutoLaunch, true) => "/set/enable/steamvr_auto_launch",
            (Self::SteamvrAutoLaunch, false) => "/set/disable/steamvr_auto_launch",
            (Self::Clipboard, true) => "/set/enable/clipboard",
            (Self::Clipboard, false) => "/set/disable/clipboard",
            (Self::CheckMicThreshold, true) => "/set/enable/check_mic_threshold",
            (Self::CheckMicThreshold, false) => "/set/disable/check_mic_threshold",
            (Self::CheckSpeakerThreshold, true) => "/set/enable/check_speaker_threshold",
            (Self::CheckSpeakerThreshold, false) => "/set/disable/check_speaker_threshold",
            (Self::MicAutomaticThreshold, true) => "/set/enable/mic_automatic_threshold",
            (Self::MicAutomaticThreshold, false) => "/set/disable/mic_automatic_threshold",
            (Self::SpeakerAutomaticThreshold, true) => "/set/enable/speaker_automatic_threshold",
            (Self::SpeakerAutomaticThreshold, false) => "/set/disable/speaker_automatic_threshold",
            (Self::MicVadFilter, true) => "/set/enable/mic_vad_filter",
            (Self::MicVadFilter, false) => "/set/disable/mic_vad_filter",
            (Self::SpeakerVadFilter, true) => "/set/enable/speaker_vad_filter",
            (Self::SpeakerVadFilter, false) => "/set/disable/speaker_vad_filter",
            (Self::MicConfirmBeforeSend, true) => "/set/enable/mic_confirm_before_send",
            (Self::MicConfirmBeforeSend, false) => "/set/disable/mic_confirm_before_send",
            (Self::ManagedRouteRenameNotice, true) => "/set/enable/managed_route_rename_notice",
            (Self::ManagedRouteRenameNotice, false) => "/set/disable/managed_route_rename_notice",
            (Self::ConvertMessageToHiragana, true) => "/set/enable/convert_message_to_hiragana",
            (Self::ConvertMessageToHiragana, false) => "/set/disable/convert_message_to_hiragana",
            (Self::ConvertMessageToRomaji, true) => "/set/enable/convert_message_to_romaji",
            (Self::ConvertMessageToRomaji, false) => "/set/disable/convert_message_to_romaji",
            (Self::OcrChatboxFilter, true) => "/set/enable/ocr_chatbox_filter",
            (Self::OcrChatboxFilter, false) => "/set/disable/ocr_chatbox_filter",
            (Self::OcrUseChatboxDetector, true) => "/set/enable/ocr_use_chatbox_detector",
            (Self::OcrUseChatboxDetector, false) => "/set/disable/ocr_use_chatbox_detector",
            (Self::WebSocketServer, true) => "/set/enable/websocket_server",
            (Self::WebSocketServer, false) => "/set/disable/websocket_server",
            (Self::WebSocketSpeakerNames, true) => "/set/enable/websocket_speaker_names",
            (Self::WebSocketSpeakerNames, false) => "/set/disable/websocket_speaker_names",
            (Self::ObsBrowserSource, true) => "/set/enable/obs_browser_source",
            (Self::ObsBrowserSource, false) => "/set/disable/obs_browser_source",
            (Self::CheckSoftwareUpdates, true) => "/set/enable/check_software_updates",
            (Self::CheckSoftwareUpdates, false) => "/set/disable/check_software_updates",
            (Self::FirstRunSetup, true) => "/set/enable/first_run_setup",
            (Self::FirstRunSetup, false) => "/set/disable/first_run_setup",
            (Self::FirstRunSetupAutoOpen, true) => "/set/enable/first_run_setup_auto_open",
            (Self::FirstRunSetupAutoOpen, false) => "/set/disable/first_run_setup_auto_open",
            (Self::Telemetry, true) => "/set/enable/telemetry",
            (Self::Telemetry, false) => "/set/disable/telemetry",
            (Self::StartSpeechServersAtLaunch, true) => "/set/enable/start_speech_servers_at_launch",
            (Self::StartSpeechServersAtLaunch, false) => "/set/disable/start_speech_servers_at_launch",
            (Self::TalkAiLocalVision, true) => "/set/enable/talk_ai_local_vision",
            (Self::TalkAiLocalVision, false) => "/set/disable/talk_ai_local_vision",
            (Self::TalkAiAvatarOverlay, true) => "/set/enable/talk_ai_avatar_overlay",
            (Self::TalkAiAvatarOverlay, false) => "/set/disable/talk_ai_avatar_overlay",
        }
    }

    /// The typed [`LockKey`] this switch serializes under.
    pub const fn lock_key(self) -> LockKey {
        match self {
            Self::WebSocketServer | Self::ObsBrowserSource => LockKey::ObsWebSocketLifecycle,
            other => LockKey::Toggle(Cow::Borrowed(other.name())),
        }
    }

    /// Whether toggling this switch waits for start-up (`WAIT`) before running.
    pub const fn wait_for_init(self) -> bool {
        matches!(self, Self::WebSocketServer | Self::ObsBrowserSource)
    }
}

/// A typed command handled by [`super::Dispatcher`].
#[derive(Clone, Debug, PartialEq)]
pub enum CoreCommand {
    // Feature toggles and starters
    EnableTranslation,
    DisableTranslation,
    EnableTranscriptionSend(TranscriptionOn),
    DisableTranscriptionSend(TranscriptionOff),
    EnableTranscriptionReceive(TranscriptionOn),
    DisableTranscriptionReceive(TranscriptionOff),
    EnableOcrCapture,
    DisableOcrCapture,
    EnableTts(TtsOn),
    StartDirectVoice(DirectStart),
    StartRealtimeAsr(RealtimeStart),
    DisableTalkAi,

    // Typed boolean switches
    SetSwitch { switch: CoreSwitch, enabled: bool },

    // Credentials and remote speech.cpp secrets
    SetCredential { provider: CredentialProvider, key: SecretKeyInput },
    SetCredentialWithUrl { provider: CredentialProvider, input: Result<KeyAndUrl, KeyAndUrlError> },
    DeleteCredential(CredentialProvider),
    GetRemoteSecretStatus(RemoteSecretTarget),
    SetRemoteSecret { target: RemoteSecretTarget, request: Result<SpeechRemoteAuthKey, SpeechRemoteAuthKeyError> },
    DeleteRemoteSecret(RemoteSecretTarget),

    // Voice, device, and message actions
    SetVoiceSettings(Option<VoiceSettingsChange>),
    SetSelectedMicDeviceId(Option<DeviceIdInput>),
    SetSelectedMicDevice(Option<DeviceNameInput>),
    SetSelectedSpeakerDeviceId(Option<DeviceIdInput>),
    SetSelectedMicHost(MicHostInput),
    SetMicThreshold(Int),
    SetSpeakerThreshold(Int),
    SetRealtimeAsrSettings(Option<RealtimeSettingsChange>),
    SendMessageBox(SendMessageBoxRequest),
    RunVirtualMicTest(VirtualMicTestRequest),

    // Appearance, captions, OCR, hotkeys, updater, experimental, stream servers, telemetry, GPU
    SetTheme(Option<ThemeInput>),
    SetUiLanguage(Option<UiLanguageInput>),
    SetSendMessageButtonType(Option<SendMessageButtonTypeInput>),
    SetOverlayFontFamily(Option<OverlayFontFamily>),
    SendTextOverlay(OverlaySampleText),
    SetOverlayLogSettings { kind: OverlayLogKind, settings: Option<LogWindow> },
    SetOverlayDesktopSettings(Option<DesktopCaptions>),
    SetOcrWindowTitle(Trimmed),
    SetOcrSourceLanguage(Text),
    SetOcrCaptureRegion(Option<CaptureRegionInput>),
    SetOcrVrCaptureRegion(Option<CaptureRegionInput>),
    SetOcrPollIntervalMs(Option<OcrPollIntervalMsInput>),
    SetOcrMinConfidence(Option<OcrMinConfidenceInput>),
    SetOcrBubbleMinTextLength(Option<OcrBubbleMinTextLengthInput>),
    SetHotkeys(Option<HotkeysChange>),
    SetHotkeysExtra(Option<HotkeysExtraChange>),
    SetReleaseChannel(Text),
    SetAvatarParameters(Option<AvatarParametersChange>),
    SetExperimentalFeatures(Option<ExperimentalFeaturesChange>),
    SetWebSocketTls(Option<WebSocketTlsFiles>),
    SetWebSocketHost(Option<WebSocketHostInput>),
    SetWebSocketPort(Option<PortNumber>),
    SetObsBrowserSourcePort(Option<PortNumber>),
    SetObsNumeric { field: ObsNumericField, value: ObsNumericInput },
    SetObsColor { field: ObsColorField, color: Trimmed },
    RegenerateWebSocketAuthToken,
    SetTelemetryNotice(Option<TelemetryAnswer>),
    StartGpuCheck,
    StopGpuCheck,
    SetMessageFormatParts { kind: MessageFormatKind, format: Option<MessageFormatInput> },
    SetSpeakerNames(Option<SpeakerNamesRequest>),

    // CT-20 immediate stop, mute, and resume controls
    StopVoice,
    DisableTts,
    MuteVoice,
    ResumeVoice,
    StopDirectVoice,
    StopRealtimeAsr(RealtimeSource),
    StopSpeechServer(SpeechServerStop),
    StopVoiceAudition,
    StopSavedPhrasesRecording,

    // Read queries
    GetVoiceStatus,
    GetVoiceAuditionState,
    GetVoiceRoute,
    GetDirectVoiceSources,
    GetDirectVoiceState,
    GetRealtimeAsrState,
    GetFeatureReadiness,
    GetRecorderLevel,
    GetVirtualMicStatus,
    GetOverlayFontMissingLanguages,
    GetSelectableMicHostList,
    GetSelectableMicDeviceOptions,
    GetSelectableSpeakerDeviceOptions,
    GetVadAvailable,
    GetRealtimeAsrEndpoints(Option<RealtimeSource>),
    GetVrchatOscPresence,
    GetSteamvrAutoLaunchSupported,
    GetSteamvrAutoLaunch,
    GetOcrReadiness,
    GetOcrCaptureStatus,
    GetFirstRunSetup,
    GetFirstRunSetupAutoOpen,
    GetTelemetryNotice,
    GetTelemetryPreview,
    GetGpuCheckState,
}

impl CoreCommand {
    /// The canonical endpoint name for logging, notifications, and wire compatibility.
    pub const fn endpoint(&self) -> &'static str {
        match self {
            Self::EnableTranslation => "/set/enable/translation",
            Self::DisableTranslation => "/set/disable/translation",
            Self::EnableTranscriptionSend(_) => "/set/enable/transcription_send",
            Self::DisableTranscriptionSend(_) => "/set/disable/transcription_send",
            Self::EnableTranscriptionReceive(_) => "/set/enable/transcription_receive",
            Self::DisableTranscriptionReceive(_) => "/set/disable/transcription_receive",
            Self::EnableOcrCapture => "/set/enable/ocr_capture",
            Self::DisableOcrCapture => "/set/disable/ocr_capture",
            Self::EnableTts(_) => "/run/enable_tts",
            Self::StartDirectVoice(_) => "/run/start_direct_voice",
            Self::StartRealtimeAsr(_) => "/run/start_realtime_asr",
            Self::DisableTalkAi => "/set/disable/talk_ai",
            Self::SetSwitch { switch, enabled } => switch.endpoint(*enabled),
            Self::SetCredential { provider, .. } => provider.set_auth_key_endpoint(),
            Self::SetCredentialWithUrl { provider, .. } => provider.set_auth_key_and_url_endpoint(),
            Self::DeleteCredential(provider) => provider.delete_auth_key_endpoint(),
            Self::GetRemoteSecretStatus(target) => target.get_endpoint(),
            Self::SetRemoteSecret { target, .. } => target.set_endpoint(),
            Self::DeleteRemoteSecret(target) => target.delete_endpoint(),
            Self::SetVoiceSettings(_) => "/set/data/voice_settings",
            Self::SetSelectedMicDeviceId(_) => "/set/data/selected_mic_device_id",
            Self::SetSelectedMicDevice(_) => "/set/data/selected_mic_device",
            Self::SetSelectedSpeakerDeviceId(_) => "/set/data/selected_speaker_device_id",
            Self::SetSelectedMicHost(_) => "/set/data/selected_mic_host",
            Self::SetMicThreshold(_) => "/set/data/mic_threshold",
            Self::SetSpeakerThreshold(_) => "/set/data/speaker_threshold",
            Self::SetRealtimeAsrSettings(_) => "/set/data/realtime_asr_settings",
            Self::SendMessageBox(_) => "/run/send_message_box",
            Self::RunVirtualMicTest(_) => "/run/virtual_mic_test",
            Self::SetTheme(_) => "/set/data/theme",
            Self::SetUiLanguage(_) => "/set/data/ui_language",
            Self::SetSendMessageButtonType(_) => "/set/data/send_message_button_type",
            Self::SetOverlayFontFamily(_) => "/set/data/overlay_font_family",
            Self::SendTextOverlay(_) => "/run/send_text_overlay",
            Self::SetOverlayLogSettings { kind, .. } => kind.endpoint(),
            Self::SetOverlayDesktopSettings(_) => "/set/data/overlay_desktop_settings",
            Self::SetOcrWindowTitle(_) => "/set/data/ocr_window_title",
            Self::SetOcrSourceLanguage(_) => "/set/data/ocr_source_language",
            Self::SetOcrCaptureRegion(_) => "/set/data/ocr_capture_region",
            Self::SetOcrVrCaptureRegion(_) => "/set/data/ocr_vr_capture_region",
            Self::SetOcrPollIntervalMs(_) => "/set/data/ocr_poll_interval_ms",
            Self::SetOcrMinConfidence(_) => "/set/data/ocr_min_confidence",
            Self::SetOcrBubbleMinTextLength(_) => "/set/data/ocr_bubble_min_text_length",
            Self::SetHotkeys(_) => "/set/data/hotkeys",
            Self::SetHotkeysExtra(_) => "/set/data/hotkeys_extra",
            Self::SetReleaseChannel(_) => "/set/data/release_channel",
            Self::SetAvatarParameters(_) => "/set/data/avatar_parameters",
            Self::SetExperimentalFeatures(_) => "/set/data/experimental_features",
            Self::SetWebSocketTls(_) => "/set/data/websocket_tls",
            Self::SetWebSocketHost(_) => "/set/data/websocket_host",
            Self::SetWebSocketPort(_) => "/set/data/websocket_port",
            Self::SetObsBrowserSourcePort(_) => "/set/data/obs_browser_source_port",
            Self::SetObsNumeric { field, .. } => field.endpoint(),
            Self::SetObsColor { field, .. } => field.endpoint(),
            Self::RegenerateWebSocketAuthToken => "/run/regenerate_websocket_auth_token",
            Self::SetTelemetryNotice(_) => "/set/data/telemetry_notice",
            Self::StartGpuCheck => "/run/start_gpu_check",
            Self::StopGpuCheck => "/run/stop_gpu_check",
            Self::SetMessageFormatParts { kind, .. } => kind.endpoint(),
            Self::SetSpeakerNames(_) => "/set/data/speaker_names",
            Self::StopVoice => "/run/stop_voice",
            Self::DisableTts => "/run/disable_tts",
            Self::MuteVoice => "/run/mute_voice",
            Self::ResumeVoice => "/run/resume_voice",
            Self::StopDirectVoice => "/run/stop_direct_voice",
            Self::StopRealtimeAsr(_) => "/run/stop_realtime_asr",
            Self::StopSpeechServer(_) => "/run/stop_speech_server",
            Self::StopVoiceAudition => "/run/stop_voice_audition",
            Self::StopSavedPhrasesRecording => "/run/stop_saved_phrases_recording",
            Self::GetVoiceStatus => "/get/data/voice_status",
            Self::GetVoiceAuditionState => "/get/data/voice_audition_state",
            Self::GetVoiceRoute => "/get/data/voice_route",
            Self::GetDirectVoiceSources => "/get/data/direct_voice_sources",
            Self::GetDirectVoiceState => "/get/data/direct_voice_state",
            Self::GetRealtimeAsrState => "/get/data/realtime_asr_state",
            Self::GetFeatureReadiness => "/get/data/feature_readiness",
            Self::GetRecorderLevel => "/get/data/recorder_level",
            Self::GetVirtualMicStatus => "/get/data/virtual_mic_status",
            Self::GetOverlayFontMissingLanguages => "/get/data/overlay_font_missing_languages",
            Self::GetSelectableMicHostList => "/get/data/selectable_mic_host_list",
            Self::GetSelectableMicDeviceOptions => "/get/data/selectable_mic_device_options",
            Self::GetSelectableSpeakerDeviceOptions => "/get/data/selectable_speaker_device_options",
            Self::GetVadAvailable => "/get/data/vad_available",
            Self::GetRealtimeAsrEndpoints(_) => "/get/data/realtime_asr_endpoints",
            Self::GetVrchatOscPresence => "/get/data/vrchat_osc_presence",
            Self::GetSteamvrAutoLaunchSupported => "/get/data/steamvr_auto_launch_supported",
            Self::GetSteamvrAutoLaunch => "/get/data/steamvr_auto_launch",
            Self::GetOcrReadiness => "/get/data/ocr_readiness",
            Self::GetOcrCaptureStatus => "/get/data/ocr_capture_status",
            Self::GetFirstRunSetup => "/get/data/first_run_setup",
            Self::GetFirstRunSetupAutoOpen => "/get/data/first_run_setup_auto_open",
            Self::GetTelemetryNotice => "/get/data/telemetry_notice",
            Self::GetTelemetryPreview => "/get/data/telemetry_preview",
            Self::GetGpuCheckState => "/get/data/gpu_check_state",
        }
    }

    /// The typed [`LockKey`] this command serializes under.
    pub fn lock_key(&self) -> LockKey {
        match self {
            Self::EnableTranslation | Self::DisableTranslation => {
                LockKey::Toggle(Cow::Borrowed("translation"))
            }
            Self::EnableTranscriptionSend(_) | Self::DisableTranscriptionSend(_) => {
                LockKey::Toggle(Cow::Borrowed("transcription_send"))
            }
            Self::EnableTranscriptionReceive(_) | Self::DisableTranscriptionReceive(_) => {
                LockKey::Toggle(Cow::Borrowed("transcription_receive"))
            }
            Self::EnableOcrCapture | Self::DisableOcrCapture => {
                LockKey::Toggle(Cow::Borrowed("ocr_capture"))
            }
            Self::DisableTalkAi => LockKey::Toggle(Cow::Borrowed("talk_ai")),
            Self::SetSwitch { switch, .. } => switch.lock_key(),
            Self::SetCredential { provider, .. }
            | Self::SetCredentialWithUrl { provider, .. }
            | Self::DeleteCredential(provider) => LockKey::Credential(*provider),
            Self::SetWebSocketTls(_)
            | Self::SetWebSocketHost(_)
            | Self::SetWebSocketPort(_)
            | Self::SetObsBrowserSourcePort(_)
            | Self::RegenerateWebSocketAuthToken => LockKey::ObsWebSocketLifecycle,
            other => LockKey::Endpoint(Cow::Borrowed(other.endpoint())),
        }
    }

    /// Whether this command waits for start-up (`WAIT`) before running.
    pub const fn wait_for_init(&self) -> bool {
        match self {
            Self::EnableTranslation
            | Self::DisableTranslation
            | Self::EnableTranscriptionSend(_)
            | Self::DisableTranscriptionSend(_)
            | Self::EnableTranscriptionReceive(_)
            | Self::DisableTranscriptionReceive(_)
            | Self::EnableOcrCapture
            | Self::DisableOcrCapture
            | Self::SendMessageBox(_)
            | Self::SetCredential { .. }
            | Self::SetCredentialWithUrl { .. }
            | Self::DeleteCredential(_)
            | Self::SetWebSocketTls(_)
            | Self::SetWebSocketHost(_)
            | Self::SetWebSocketPort(_)
            | Self::SetObsBrowserSourcePort(_)
            | Self::RegenerateWebSocketAuthToken => true,
            Self::SetSwitch { switch, .. } => switch.wait_for_init(),
            _ => false,
        }
    }

    /// Whether this command skips the worker queue and runs immediately on receipt (CT-20).
    pub const fn is_immediate(&self) -> bool {
        matches!(
            self,
            Self::StopVoice
                | Self::DisableTts
                | Self::MuteVoice
                | Self::ResumeVoice
                | Self::StopDirectVoice
                | Self::StopRealtimeAsr(_)
                | Self::StopSpeechServer(_)
                | Self::StopVoiceAudition
                | Self::StopSavedPhrasesRecording
        )
    }

    /// Whether this command is a main transcription disable that must preserve FIFO order
    /// without converting a long enable into a 423 busy refusal.
    pub const fn is_transcription_disable(&self) -> bool {
        matches!(self, Self::DisableTranscriptionSend(_) | Self::DisableTranscriptionReceive(_))
    }

    /// Optional row identity echoed in 404/423/500 error results without echoing private text.
    pub fn error_identity(&self) -> Option<Value> {
        match self {
            Self::SendMessageBox(
                SendMessageBoxRequest::Text { id, .. }
                | SendMessageBoxRequest::AvatarPhrase { id, .. },
            ) => id.as_str().map(|id| json!({ "id": id })),
            _ => None,
        }
    }

    /// Safe non-secret payload summary for `Output::received` (`process.log`).
    pub fn log_payload(&self) -> Value {
        match self {
            Self::EnableTranscriptionSend(on) | Self::EnableTranscriptionReceive(on) => {
                if on.settings_resume {
                    json!({ "reason": "settings_resume" })
                } else {
                    json!({})
                }
            }
            Self::DisableTranscriptionSend(off) | Self::DisableTranscriptionReceive(off) => {
                if off.settings_pause {
                    json!({ "reason": "settings_pause" })
                } else {
                    json!({})
                }
            }
            Self::EnableTts(on) => json!({ "generation": on.generation }),
            Self::StartDirectVoice(start) => json!({ "mode": start.mode.as_str() }),
            Self::StartRealtimeAsr(start) => json!({ "source": start.source.as_str() }),
            Self::StopRealtimeAsr(RealtimeSource(source)) => json!({ "source": source.as_str() }),
            Self::StopSpeechServer(SpeechServerStop(profile)) => json!({ "profile": profile.name() }),
            Self::SendMessageBox(SendMessageBoxRequest::Text { id, .. }) => json!({ "id": id }),
            Self::SendMessageBox(SendMessageBoxRequest::AvatarPhrase { slot, id, .. }) => {
                json!({ "avatar_phrase": slot, "id": id })
            }
            Self::SetSelectedMicDeviceId(Some(DeviceIdInput(id)))
            | Self::SetSelectedSpeakerDeviceId(Some(DeviceIdInput(id))) => json!(id),
            Self::SetSelectedMicDevice(Some(DeviceNameInput(name))) => json!(name),
            Self::SetSelectedMicHost(MicHostInput::Name(host)) => json!(host),
            Self::RunVirtualMicTest(VirtualMicTestRequest { playback }) => json!({ "playback": playback }),
            Self::GetRealtimeAsrEndpoints(Some(RealtimeSource(source))) => json!({ "source": source.as_str() }),
            Self::SetUiLanguage(Some(UiLanguageInput(code))) => json!(code),
            Self::SetReleaseChannel(Text(channel)) => json!(channel),
            Self::SetOcrSourceLanguage(Text(lang)) => json!(lang),
            Self::SetTelemetryNotice(Some(TelemetryAnswer { send })) => json!({ "send": send }),
            _ => Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::{IMMEDIATE_ENDPOINTS, LockKey};
    use crate::voice_settings::DirectMode;
    use astarot_audio_routing::graph::Endpoint;
    use astarot_audio_routing::selection::Source;
    use astarot_speech_server::Profile;
    use std::collections::HashSet;

    fn all_sample_commands() -> Vec<CoreCommand> {
        let mut commands = vec![
            CoreCommand::EnableTranslation,
            CoreCommand::DisableTranslation,
            CoreCommand::EnableTranscriptionSend(TranscriptionOn::plain()),
            CoreCommand::DisableTranscriptionSend(TranscriptionOff::default()),
            CoreCommand::EnableTranscriptionReceive(TranscriptionOn::plain()),
            CoreCommand::DisableTranscriptionReceive(TranscriptionOff::default()),
            CoreCommand::EnableOcrCapture,
            CoreCommand::DisableOcrCapture,
            CoreCommand::EnableTts(TtsOn { generation: 1 }),
            CoreCommand::StartDirectVoice(DirectStart {
                source: Endpoint {
                    cookie: 1,
                    serial: 2,
                    name: "mic".into(),
                    media_class: "Audio/Source".into(),
                },
                generation: 0,
                mode: DirectMode::Converted,
                options: json!({}),
            }),
            CoreCommand::StartRealtimeAsr(RealtimeStart {
                source: Source::Mic,
                generation: crate::protocol::input::RealtimeGeneration::Unstamped,
            }),
            CoreCommand::DisableTalkAi,
            CoreCommand::SetVoiceSettings(VoiceSettingsChange::from_value(&json!({ "routing": "managed" }))),
            CoreCommand::SetSelectedMicDeviceId(Some(DeviceIdInput("mic-1".into()))),
            CoreCommand::SetSelectedMicDevice(Some(DeviceNameInput("Mic 1".into()))),
            CoreCommand::SetSelectedSpeakerDeviceId(Some(DeviceIdInput("spk-1".into()))),
            CoreCommand::SetSelectedMicHost(MicHostInput::Name("WASAPI".into())),
            CoreCommand::SetMicThreshold(Int(Some(300))),
            CoreCommand::SetSpeakerThreshold(Int(Some(300))),
            CoreCommand::SetRealtimeAsrSettings(None),
            CoreCommand::SendMessageBox(SendMessageBoxRequest::Text {
                id: json!("msg-1"),
                message: "hello".into(),
                voice_generation: None,
                saved_phrase: None,
            }),
            CoreCommand::RunVirtualMicTest(VirtualMicTestRequest {
                playback: Some("VB-Cable".into()),
            }),
            CoreCommand::SetTheme(None),
            CoreCommand::SetUiLanguage(Some(UiLanguageInput("en"))),
            CoreCommand::SetSendMessageButtonType(None),
            CoreCommand::SetOverlayFontFamily(None),
            CoreCommand::SendTextOverlay(OverlaySampleText { text: "hi".into(), echo: json!("hi") }),
            CoreCommand::SetOverlayLogSettings { kind: OverlayLogKind::Small, settings: None },
            CoreCommand::SetOverlayLogSettings { kind: OverlayLogKind::Large, settings: None },
            CoreCommand::SetOverlayDesktopSettings(None),
            CoreCommand::SetOcrWindowTitle(Trimmed("VRChat".into())),
            CoreCommand::SetOcrSourceLanguage(Text("en".into())),
            CoreCommand::SetOcrCaptureRegion(None),
            CoreCommand::SetOcrVrCaptureRegion(None),
            CoreCommand::SetOcrPollIntervalMs(Some(OcrPollIntervalMsInput(500))),
            CoreCommand::SetOcrMinConfidence(None),
            CoreCommand::SetOcrBubbleMinTextLength(Some(OcrBubbleMinTextLengthInput(3))),
            CoreCommand::SetHotkeys(None),
            CoreCommand::SetHotkeysExtra(None),
            CoreCommand::SetReleaseChannel(Text("stable".into())),
            CoreCommand::SetAvatarParameters(None),
            CoreCommand::SetExperimentalFeatures(None),
            CoreCommand::SetWebSocketTls(None),
            CoreCommand::SetWebSocketHost(Some(WebSocketHostInput("127.0.0.1".into()))),
            CoreCommand::SetWebSocketPort(Some(PortNumber(11401))),
            CoreCommand::SetObsBrowserSourcePort(Some(PortNumber(11402))),
            CoreCommand::SetObsColor { field: ObsColorField::FontColor, color: Trimmed("#ffffff".into()) },
            CoreCommand::SetObsColor { field: ObsColorField::FontOutlineColor, color: Trimmed("#000000".into()) },
            CoreCommand::RegenerateWebSocketAuthToken,
            CoreCommand::SetTelemetryNotice(Some(TelemetryAnswer { send: false })),
            CoreCommand::StartGpuCheck,
            CoreCommand::StopGpuCheck,
            CoreCommand::SetMessageFormatParts { kind: MessageFormatKind::Send, format: None },
            CoreCommand::SetMessageFormatParts { kind: MessageFormatKind::Received, format: None },
            CoreCommand::SetSpeakerNames(None),
            CoreCommand::StopVoice,
            CoreCommand::DisableTts,
            CoreCommand::MuteVoice,
            CoreCommand::ResumeVoice,
            CoreCommand::StopDirectVoice,
            CoreCommand::StopRealtimeAsr(RealtimeSource(Source::Mic)),
            CoreCommand::StopSpeechServer(SpeechServerStop(Profile::Japanese)),
            CoreCommand::StopVoiceAudition,
            CoreCommand::StopSavedPhrasesRecording,
            CoreCommand::GetVoiceStatus,
            CoreCommand::GetVoiceAuditionState,
            CoreCommand::GetVoiceRoute,
            CoreCommand::GetDirectVoiceSources,
            CoreCommand::GetDirectVoiceState,
            CoreCommand::GetRealtimeAsrState,
            CoreCommand::GetFeatureReadiness,
            CoreCommand::GetRecorderLevel,
            CoreCommand::GetVirtualMicStatus,
            CoreCommand::GetOverlayFontMissingLanguages,
            CoreCommand::GetSelectableMicHostList,
            CoreCommand::GetSelectableMicDeviceOptions,
            CoreCommand::GetSelectableSpeakerDeviceOptions,
            CoreCommand::GetVadAvailable,
            CoreCommand::GetRealtimeAsrEndpoints(Some(RealtimeSource(Source::Mic))),
            CoreCommand::GetVrchatOscPresence,
            CoreCommand::GetSteamvrAutoLaunchSupported,
            CoreCommand::GetSteamvrAutoLaunch,
            CoreCommand::GetOcrReadiness,
            CoreCommand::GetOcrCaptureStatus,
            CoreCommand::GetFirstRunSetup,
            CoreCommand::GetFirstRunSetupAutoOpen,
            CoreCommand::GetTelemetryNotice,
            CoreCommand::GetTelemetryPreview,
            CoreCommand::GetGpuCheckState,
        ];
        for switch in CoreSwitch::ALL {
            commands.push(CoreCommand::SetSwitch { switch, enabled: true });
            commands.push(CoreCommand::SetSwitch { switch, enabled: false });
        }
        for provider in CredentialProvider::ALL {
            if !matches!(provider, CredentialProvider::LmStudio | CredentialProvider::Ollama) {
                commands.push(CoreCommand::SetCredential {
                    provider,
                    key: SecretKeyInput(Some("synthetic".into())),
                });
                commands.push(CoreCommand::DeleteCredential(provider));
            }
        }
        for provider in [CredentialProvider::OpenAiCompatible, CredentialProvider::CustomWhisper] {
            commands.push(CoreCommand::SetCredentialWithUrl {
                provider,
                input: Err(KeyAndUrlError::InvalidShapeOrKey),
            });
        }
        for target in RemoteSecretTarget::ALL {
            commands.push(CoreCommand::GetRemoteSecretStatus(target));
            commands.push(CoreCommand::SetRemoteSecret {
                target,
                request: Ok(SpeechRemoteAuthKey::KeyOnly(None)),
            });
            commands.push(CoreCommand::DeleteRemoteSecret(target));
        }
        for field in ObsNumericField::ALL {
            commands.push(CoreCommand::SetObsNumeric {
                field,
                value: ObsNumericInput::Int(1),
            });
        }
        commands
    }

    #[test]
    fn every_command_lock_key_matches_canonical_endpoint_lock_key() {
        for command in all_sample_commands() {
            assert_eq!(
                command.lock_key(),
                LockKey::for_endpoint(command.endpoint()),
                "lock key mismatch for {}",
                command.endpoint()
            );
        }
    }

    #[test]
    fn immediate_commands_match_immediate_endpoints_set() {
        let immediate: HashSet<&str> = all_sample_commands()
            .into_iter()
            .filter(CoreCommand::is_immediate)
            .map(|c| c.endpoint())
            .collect();
        let expected: HashSet<&str> = IMMEDIATE_ENDPOINTS.into_iter().collect();
        assert_eq!(immediate, expected);
    }

    #[test]
    fn core_switch_names_round_trip() {
        for switch in CoreSwitch::ALL {
            assert_eq!(CoreSwitch::from_name(switch.name()), Some(switch));
        }
    }
}
