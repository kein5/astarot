import type { SpeechServerDevices, SpeechServerSettings, SpeechServerStates } from "../../voice/useSpeechServers.ts";
import { boolean, codec, count, object, isRecord, listOf, mapOf, nullable, oneOf, optional, string } from "./decode.ts";
import type { Check } from "./decode.ts";

// The bundled speech servers (native/core/src/controller/speech.rs, native/speech-server).

// One profile of /get/data/speech_server_settings (native/speech-server/src/settings.rs, to_json):
// the core sends every field of every profile; listening_model is absent from a core before #1242.
const profile = object({
    model: string, vad_model: string, diarization_model: string, listening_model: optional(string),
    voice_file: string, device: string, low_latency: boolean,
});

// /get/data/speech_server_settings, and the answer to its write: one profile for each server.
const settings = object({ profiles: mapOf(profile), profile_order: listOf(string) });

export const speechServerSettings = codec<SpeechServerSettings>((value, at) => {
    const error = settings(value, at);
    if (error || !isRecord(value) || !isRecord(value.profiles) || !Array.isArray(value.profile_order)) return error;
    const rows = value.profiles;
    const order = value.profile_order;
    return order.length === Object.keys(rows).length && new Set(order).size === order.length && order.every(key => Object.hasOwn(rows, key))
        ? null : `${at}.profile_order does not match the profiles`;
});

// One server as the state reports it (state in speech.rs): its phase (State::name in
// native/server-runner/src/state.rs), the count of its starts and stops, why it failed, the
// low-latency mode of the Japanese server, and why it runs other than asked.
const row = object({
    generation: count, state: oneOf(["stopped", "preparing", "ready", "stopping", "failed"], "a phase of a server"),
    base_url: optional(nullable(string)), error_code: optional(nullable(string)),
    low_latency: optional(nullable(object({ state: optional(string), error_code: optional(nullable(string)) }))),
    notice: optional(nullable(string)),
});
const SERVERS: readonly string[] = ["japanese", "multilingual", "asr", "asr_listening"];
// Each server the settings pages know; one a newer core adds is passed over.
const servers: Check = object(Object.fromEntries(SERVERS.map(name => [name, optional(row)])));

// /get/data/speech_server_state, polled, and the answers to a server's start and stop.
export const speechServerState = codec<SpeechServerStates>(servers);

// /get/data/speech_server_devices (devices in speech.rs): the GPUs the page offers, by name, and
// what the CPU and GPU choices run on.
export const speechServerDevices = codec<SpeechServerDevices>(object({
    devices: listOf(object({ kind: string, name: string, label: string })),
    cpu_build: optional(nullable(string)), gpu_build: optional(nullable(string)),
}));
