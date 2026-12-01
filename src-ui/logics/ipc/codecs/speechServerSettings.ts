import type { SpeechServerSettings } from "../../voice/useSpeechServers.ts";
import { boolean, codec, object, isRecord, listOf, mapOf, optional, string } from "./decode.ts";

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
