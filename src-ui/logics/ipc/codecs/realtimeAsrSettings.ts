import type { RealtimeAsrSettings } from "../../transcription/useRealtimeASR.ts";
import { boolean, codec, isRecord, listOf, number, object, optional, string } from "./decode.ts";
import type { Check } from "./decode.ts";

// A capture endpoint as the core names it: an object, or null to follow the default device.
const endpoint: Check = (value, at) => value === null || isRecord(value) ? null : `${at} is not an endpoint`;
const source = object({ language: string, endpoint, follow_default: optional(boolean), follow_devices: optional(boolean) });

// /get/data/realtime_asr_settings (native/core/src/controller/realtime_asr.rs), and the answer to
// its write, in the shape the core saves it.
export const realtimeAsrSettings = codec<RealtimeAsrSettings>(object({
    version: optional(number), server: optional(string), base_url: optional(string), model: optional(string),
    mic: source, speaker: source,
    vocabulary: optional(object({ builtin: optional(boolean), terms: listOf(string), removed: optional(listOf(string)) })),
    silence_duration_ms: optional(number), vad_threshold: optional(number),
}));
