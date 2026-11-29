import type { DirectVoiceState, VoiceSettings } from "../../voice/useVoice.ts";
import { boolean, codec, mapOf, nullable, number, object, optional, string } from "./decode.ts";

// /get/data/voice_settings (native/tts/src/settings.rs): the core keeps every field as a string,
// and a field saved before it existed is missing.
export const voiceSettings = codec<VoiceSettings>(mapOf(string));

// The saved direct voice settings inside its state: what the direct voice page drafts from and
// what the main switch starts RVC with (rvcStartOptions.ts).
const directVoiceSettings = object({
    mode: optional(string), engine: optional(string), runtime: optional(string), reference: optional(string),
    rvc_runtime: optional(string), rvc_model: optional(string), rvc_index: optional(string),
    rvc_pitch: optional(number), rvc_index_rate: optional(number),
    rvc_device: optional(nullable(string)), rvc_threads: optional(nullable(number)), rvc_highpass: optional(nullable(boolean)),
});

// /get/data/direct_voice_state, polled, and the answer to /set/data/direct_voice_settings, which
// is the same state (native/core/src/controller/voice).
export const directVoiceState = codec<DirectVoiceState>(object({
    observation_id: optional(nullable(string)), generation: optional(number),
    conversion_latency_ms: optional(nullable(number)), conversion_block_ms: optional(nullable(number)), round_trip_ms: optional(nullable(number)),
    settings: optional(nullable(directVoiceSettings)),
}));
