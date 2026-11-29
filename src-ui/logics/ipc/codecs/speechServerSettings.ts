import type { SpeechServerSettings } from "../../voice/useSpeechServers.ts";
import { boolean, codec, object, optional, string } from "./decode.ts";

// One profile of /get/data/speech_server_settings (native/speech-server/src/settings.rs, to_json):
// the core sends every field of every profile; listening_model is absent from a core before #1242.
const profile = object({
    model: string, vad_model: string, diarization_model: string, listening_model: optional(string),
    voice_file: string, device: string, low_latency: boolean,
});

// /get/data/speech_server_settings, and the answer to its write: one profile for each server.
export const speechServerSettings = codec<SpeechServerSettings>(object({
    profiles: object({ japanese: profile, multilingual: profile, asr: profile }),
}));
