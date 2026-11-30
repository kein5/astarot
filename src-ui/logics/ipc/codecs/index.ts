import type { Codec, Decoded } from "./decode.ts";
import { vcRuntimeCatalog } from "./vcRuntimeCatalog.ts";
import { featureReadiness } from "./featureReadiness.ts";
import { modelDownloadCatalog } from "./modelDownloadCatalog.ts";
import { realtimeAsrSettings } from "./realtimeAsrSettings.ts";
import { speechServerSettings } from "./speechServerSettings.ts";
import { directVoiceState, voiceSettings } from "./voiceSettings.ts";

export type { Codec, Decoded } from "./decode.ts";
export { directVoiceState, featureReadiness, modelDownloadCatalog, realtimeAsrSettings, speechServerSettings, voiceSettings };

// The answers the UI checks before it uses them (#1334), by the endpoint that answers. A write
// that answers with what it saved shares its read's codec. An answer of another shape is not
// applied: the UI keeps what it had, where it would otherwise have stopped on a field it read.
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
};

// The answer of an endpoint, checked when the UI has a codec for it, as it is otherwise.
export const decodeAnswer = (endpoint: string, value: unknown): Decoded<unknown> =>
    Object.hasOwn(ANSWER_CODECS, endpoint) ? ANSWER_CODECS[endpoint].decode(value) : { ok: true, value };
