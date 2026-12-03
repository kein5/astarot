import type { Codec, Decoded } from "./decode.ts";
import { transcriptionCatalog, translationCatalog } from "./catalogs.ts";
import { vcRuntimeCatalog, vcRuntimeState } from "./vcRuntimeCatalog.ts";
import { featureReadiness } from "./featureReadiness.ts";
import { ioFlow } from "./ioFlow.ts";
import { bothSelectedLanguages, selectableLanguageList, selectedTabNo, selectedTargetLanguages, selectedTranslationEngines,
    selectedYourLanguages, translationEngineIds } from "./languageSettings.ts";
import { logNotice, newMessage, sentMessage } from "./messages.ts";
import { modelDownloadCatalog, modelDownloadHardware, modelDownloadState, userModels } from "./modelDownloadCatalog.ts";
import { realtimeAsrEndpoints, realtimeAsrModels, realtimeAsrSettings } from "./realtimeAsrSettings.ts";
import { speechServerDevices, speechServerSettings, speechServerState } from "./speechServerSettings.ts";
import { directVoiceSources, directVoiceState, ttsEngineVoices, ttsModelOptions, voiceOutputDevices, voiceRoute, voiceSettings, voiceStatus }
    from "./voiceSettings.ts";
import { vrPanelLayout } from "./vrPanelLayout.ts";
import { settingCodecs } from "./settings.ts";
import type { CheckedSetting } from "./settings.ts";

export type { Codec, Decoded } from "./decode.ts";
export type { CheckedSetting } from "./settings.ts";
export { isRecord } from "./decode.ts";
// The messages the main window and the VR panel send each other.
export { MIRRORED_CHECKED, logUpdate, mirroredState, vrPanelPointer, vrPanelRequest } from "./vrPanel.ts";
export { bothSelectedLanguages, directVoiceState, featureReadiness, ioFlow, modelDownloadCatalog, newMessage, realtimeAsrSettings,
    selectableLanguageList, selectedTabNo, selectedTargetLanguages, selectedTranslationEngines, selectedYourLanguages, sentMessage,
    speechServerSettings, translationEngineIds, voiceSettings, vrPanelLayout };

// The answers the UI checks before it uses them (#1334), by the endpoint that answers. A write
// that answers with what it saved, and a change the core sends itself, share the read's codec, and
// the messages the core sends for the log share one. An answer of another shape is not applied:
// the UI keeps what it had, where it would otherwise have stopped on a field it read, and what
// waits for the answer takes it as a failed one (useReceiveRoutes.ts).
export const ANSWER_CODECS: Readonly<Record<string, Codec<unknown>>> = {
    "/get/data/vc_runtime_catalog": vcRuntimeCatalog,
    "/get/data/vc_runtime_state": vcRuntimeState,
    "/run/start_vc_runtime_setup": vcRuntimeState,
    "/run/cancel_vc_runtime_setup": vcRuntimeState,
    "/get/data/model_download_catalog": modelDownloadCatalog,
    "/get/data/model_download_state": modelDownloadState,
    "/run/start_model_download": modelDownloadState,
    "/run/check_model_download": modelDownloadState,
    "/run/verify_model_download": modelDownloadState,
    "/run/cancel_model_download": modelDownloadState,
    "/run/apply_model_download": modelDownloadState,
    "/get/data/model_download_hardware": modelDownloadHardware,
    "/run/refresh_model_download_hardware": modelDownloadHardware,
    "/get/data/user_models": userModels,
    "/run/register_user_model": userModels,
    "/run/remove_user_model": userModels,
    "/run/apply_user_model": userModels,
    "/get/data/translation_catalog": translationCatalog,
    "/run/register_translation_catalog_entry": translationCatalog,
    "/run/remove_translation_catalog_entry": translationCatalog,
    "/run/use_translation_catalog_entry": translationCatalog,
    "/get/data/transcription_catalog": transcriptionCatalog,
    "/run/register_transcription_catalog_entry": transcriptionCatalog,
    "/run/remove_transcription_catalog_entry": transcriptionCatalog,
    "/run/use_transcription_catalog_entry": transcriptionCatalog,
    "/get/data/voice_settings": voiceSettings,
    "/set/data/voice_settings": voiceSettings,
    "/get/data/voice_status": voiceStatus,
    "/run/enable_tts": voiceStatus,
    "/run/disable_tts": voiceStatus,
    "/run/stop_voice": voiceStatus,
    "/get/data/voice_route": voiceRoute,
    "/run/mute_voice": voiceRoute,
    "/run/resume_voice": voiceRoute,
    "/set/disable/managed_route_rename_notice": voiceRoute,
    "/get/data/voice_output_devices": voiceOutputDevices,
    "/get/data/tts_model_options": ttsModelOptions,
    "/get/data/tts_engine_voices": ttsEngineVoices,
    "/get/data/speech_server_settings": speechServerSettings,
    "/set/data/speech_server_settings": speechServerSettings,
    "/get/data/speech_server_state": speechServerState,
    "/run/start_speech_server": speechServerState,
    "/run/stop_speech_server": speechServerState,
    "/get/data/speech_server_devices": speechServerDevices,
    "/get/data/direct_voice_sources": directVoiceSources,
    "/get/data/direct_voice_state": directVoiceState,
    "/set/data/direct_voice_settings": directVoiceState,
    "/run/start_direct_voice": directVoiceState,
    "/run/stop_direct_voice": directVoiceState,
    "/get/data/realtime_asr_settings": realtimeAsrSettings,
    "/set/data/realtime_asr_settings": realtimeAsrSettings,
    "/get/data/realtime_asr_models": realtimeAsrModels,
    "/get/data/realtime_asr_endpoints": realtimeAsrEndpoints,
    "/get/data/feature_readiness": featureReadiness,
    "/get/data/io_flow": ioFlow,
    "/get/data/selected_tab_no": selectedTabNo,
    "/set/data/selected_tab_no": selectedTabNo,
    "/get/data/selected_your_languages": selectedYourLanguages,
    "/set/data/selected_your_languages": selectedYourLanguages,
    "/run/selected_your_languages": selectedYourLanguages,
    "/get/data/selected_target_languages": selectedTargetLanguages,
    "/set/data/selected_target_languages": selectedTargetLanguages,
    "/run/selected_target_languages": selectedTargetLanguages,
    "/run/swap_your_language_and_target_language": bothSelectedLanguages,
    "/get/data/selected_translation_engines": selectedTranslationEngines,
    "/set/data/selected_translation_engines": selectedTranslationEngines,
    "/run/selected_translation_engines": selectedTranslationEngines,
    "/get/data/selectable_translation_engines": translationEngineIds,
    "/run/translation_engines": translationEngineIds,
    "/get/data/selectable_language_list": selectableLanguageList,
    "/run/selectable_language_list": selectableLanguageList,
    "/get/data/vr_panel_layout": vrPanelLayout,
    "/run/vr_panel_layout": vrPanelLayout,
    "/run/send_message_box": sentMessage,
    "/run/transcription_send_mic_message": newMessage,
    "/run/transcription_receive_speaker_message": newMessage,
    "/run/transcription_ocr_message": newMessage,
    "/run/word_filter": logNotice,
    "/run/transcription_recognition_error": logNotice,
};

// Every answer the UI checks: those above, and those of the settings whose value is an object
// (settings.ts), made from the settings list the caller reads (SETTINGS_ARRAY).
export const answerCodecs = (settings: readonly CheckedSetting[]): Readonly<Record<string, Codec<unknown>>> =>
    ({ ...settingCodecs(settings), ...ANSWER_CODECS });

// The answer of an endpoint, checked when the UI has a codec for it, as it is otherwise.
export const decodeAnswer = (endpoint: string, value: unknown, codecs: Readonly<Record<string, Codec<unknown>>> = ANSWER_CODECS): Decoded<unknown> =>
    Object.hasOwn(codecs, endpoint) ? codecs[endpoint].decode(value) : { ok: true, value };
