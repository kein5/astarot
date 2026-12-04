import type { RealtimeAsrEndpoint, RealtimeAsrModels, RealtimeAsrSettings } from "../../transcription/useRealtimeASR.ts";
import { boolean, codec, isRecord, listOf, nullable, number, object, oneOf, optional, string } from "./decode.ts";
import type { Check } from "./decode.ts";

// A capture endpoint as the core names it (SourceId::to_json in native/audio-routing/src/graph.rs):
// an object the pages key by its four fields, or null to follow the default device.
const endpointId: Check = (value, at) => isRecord(value) ? null : `${at} is not an endpoint`;
const endpoint: Check = (value, at) => value === null ? null : endpointId(value, at);
const source = object({ language: string, endpoint, follow_default: optional(boolean), follow_devices: optional(boolean) });

// /get/data/realtime_asr_settings (native/core/src/controller/realtime_asr.rs), and the answer to
// its write, in the shape the core saves it.
export const realtimeAsrSettings = codec<RealtimeAsrSettings>(object({
    version: optional(number), server: optional(string), base_url: optional(string), model: optional(string),
    mic: source, speaker: source,
    vocabulary: optional(object({ builtin: optional(boolean), terms: listOf(string), removed: optional(listOf(string)) })),
    silence_duration_ms: optional(number), vad_threshold: optional(number),
}));

// /get/data/realtime_asr_models (realtime_models in realtime_asr.rs): the models of the server a
// source uses (speechcpp::Model::to_json in native/transcription/src/speechcpp.rs), and the server
// and URL they were read from. The settings page lists each model by its id and its languages, and
// the settings search finds them by those languages.
export const realtimeAsrModels = codec<RealtimeAsrModels>(object({
    models: listOf(object({ id: string, languages: optional(listOf(string)), detects_language: optional(boolean) })),
    server: optional(string), configured_url: optional(string), base_url: optional(nullable(string)),
    server_generation: optional(nullable(number)), error_code: optional(nullable(string)),
}));

const CAPTION_SOURCES: readonly string[] = ["mic", "speaker"];
// The inputs of one source the pages list (realtime_endpoints in realtime_asr.rs), each keyed by its
// endpoint and shown by its label.
const sourceEndpoints = object({
    source: oneOf(CAPTION_SOURCES, "a caption source"),
    endpoints: listOf(object({ endpoint: endpointId, label: optional(string) })),
    error_code: optional(nullable(string)),
});
// The core's refusal (docs/spec/cross-cutting.md): what the start-up snapshot holds for this read,
// which it makes without a source.
const refusal = object({ error_code: string });

// /get/data/realtime_asr_endpoints, asked for each source; the receiver passes over the refusal.
export const realtimeAsrEndpoints = codec<RealtimeAsrEndpoint>((value, at) =>
    isRecord(value) && value.source === undefined ? refusal(value, at) : sourceEndpoints(value, at));
