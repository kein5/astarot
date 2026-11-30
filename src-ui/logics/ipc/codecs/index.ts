import type { Codec, Decoded } from "./decode.ts";
import { vcRuntimeCatalog } from "./vcRuntimeCatalog.ts";
import { featureReadiness } from "./featureReadiness.ts";
import { ioFlow } from "./ioFlow.ts";
import { bothSelectedLanguages, selectableLanguageList, selectedTabNo, selectedTargetLanguages, selectedTranslationEngines,
    selectedYourLanguages, translationEngineIds } from "./languageSettings.ts";
import { newMessage, sentMessage } from "./messages.ts";
import { modelDownloadCatalog } from "./modelDownloadCatalog.ts";
import { realtimeAsrSettings } from "./realtimeAsrSettings.ts";
import { speechServerSettings } from "./speechServerSettings.ts";
import { directVoiceState, voiceSettings } from "./voiceSettings.ts";
import { vrPanelLayout } from "./vrPanelLayout.ts";

export type { Codec, Decoded } from "./decode.ts";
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
    "/get/data/model_download_catalog": modelDownloadCatalog,
    "/get/data/voice_settings": voiceSettings,
    "/set/data/voice_settings": voiceSettings,
    "/get/data/speech_server_settings": speechServerSettings,
    "/set/data/speech_server_settings": speechServerSettings,
    "/get/data/direct_voice_state": directVoiceState,
    "/set/data/direct_voice_settings": directVoiceState,
    "/get/data/realtime_asr_settings": realtimeAsrSettings,
    "/set/data/realtime_asr_settings": realtimeAsrSettings,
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
};

// The answer of an endpoint, checked when the UI has a codec for it, as it is otherwise.
export const decodeAnswer = (endpoint: string, value: unknown): Decoded<unknown> =>
    Object.hasOwn(ANSWER_CODECS, endpoint) ? ANSWER_CODECS[endpoint].decode(value) : { ok: true, value };
