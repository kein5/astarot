import type { DirectVoiceSources, DirectVoiceState, EngineVoices, ModelOptions, VoiceOutputDevices, VoiceSettings, VoiceStatus }
    from "../../voice/useVoice.ts";
import type { RouteSnapshot } from "../../voice/routeState.ts";
import { boolean, codec, count, isRecord, listOf, mapOf, nullable, number, object, oneOf, optional, string } from "./decode.ts";
import type { Check } from "./decode.ts";

// The voice: text to speech, the route to VRChat and direct voice (native/core/src/controller/voice).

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

// A polled snapshot: the decimal counter that orders the answers (routeState.ts).
const observation = optional(nullable(string));

// /get/data/direct_voice_state, polled, and the answer to /set/data/direct_voice_settings, which
// is the same state (native/core/src/controller/voice).
export const directVoiceState = codec<DirectVoiceState>(object({
    observation_id: observation, generation: optional(number),
    conversion_latency_ms: optional(nullable(number)), conversion_block_ms: optional(nullable(number)), round_trip_ms: optional(nullable(number)),
    settings: optional(nullable(directVoiceSettings)),
}));

// /get/data/voice_status, polled, and the answers to the text to speech switch and to the stop
// (the scheduler's status, native/tts): the switch's generation, the sentences waiting and those
// that waited too long, counted.
export const voiceStatus = codec<VoiceStatus>(object({
    observation_id: observation, tts_generation: optional(count), queued: optional(count), expired: optional(count),
}));

// /get/data/voice_route, polled, and the answers to the mute, the resume and the rename notice
// (route_status in voice/mod.rs): the route's phase, which routeState.ts reads.
export const voiceRoute = codec<RouteSnapshot>(object({ observation_id: observation, phase: optional(string) }));

// /get/data/voice_output_devices (output_devices in voice/mod.rs): the devices the page lists, by
// id and name, and why there are none.
export const voiceOutputDevices = codec<VoiceOutputDevices>(object({
    devices: listOf(object({ id: string, label: string })), error: nullable(string),
}));

// An input as the core names it (SourceId::to_json in native/audio-routing): an object the page
// keys by its four fields.
const sourceId: Check = (value, at) => isRecord(value) ? null : `${at} is not an input`;

// /get/data/direct_voice_sources (sources in voice/mod.rs): the inputs of direct voice, each keyed
// by its id and shown by its label, and the microphone chosen on the Device page.
export const directVoiceSources = codec<DirectVoiceSources>(object({
    sources: listOf(object({ id: sourceId, label: optional(string) })), error: nullable(string),
    preferred: optional(nullable(sourceId)),
}));

// The core's refusal (docs/spec/cross-cutting.md): what the start-up snapshot holds for a read that
// takes what it is asked about, which it makes with nothing.
const refusal = object({ error_code: string });
const orRefusal = (check: Check, field: string): Check => (value, at) =>
    isRecord(value) && value[field] === undefined ? refusal(value, at) : check(value, at);

// What the model of a speech server takes (ModelOptions in native/tts/src/model_options.rs): its
// name, the range of a fixed seed, whether it takes instructions, a voice caption and tags
// (Irodori-TTS v5, #1998), and its voices, which the generation options list by name.
const voice = object({ name: string, language: optional(string), gender: optional(string), description: optional(string) });
const capabilities = object({
    model: optional(nullable(string)), seed: optional(nullable(object({ minimum: number, maximum: number }))),
    instructions: optional(boolean), voice_caption: optional(boolean), tags: optional(boolean), voices: optional(listOf(voice)),
});

// /get/data/tts_model_options for one role (model_options in voice/mod.rs), with the server and URL
// it was asked of; the receiver passes over the refusal.
export const ttsModelOptions = codec<ModelOptions>(orRefusal(object({
    request_id: optional(string), role: oneOf(["japanese", "multilingual"], "a role of a speech model"),
    options: optional(nullable(capabilities)), error_code: optional(nullable(string)),
}), "role"));

// /get/data/tts_engine_voices (engine_voices in voice/mod.rs, voices_answer in voice/voicevox.rs):
// the check of an installed speech engine and the voices it lists, each a style of one of its
// speakers.
export const ttsEngineVoices = codec<EngineVoices>(object({
    request_id: optional(string), engine: optional(string), connected: optional(boolean), version: optional(nullable(string)),
    error_code: optional(nullable(string)), voices: optional(listOf(object({ id: string, speaker: string, style: string }))),
}));
