// The servers the speech settings configure, one per profile, the two voices first
// (native/speech-server/src/profiles.rs; catalog.test.ts keeps them equal). The speech recognition
// server may also run Listening's own model on a server of its own (asr_listening, #1242), which has
// no profile of its own. Which profiles run a voice of text to speech is the core's to say, with
// the kinds of model it sends in the catalog (#1579).
//
// No imports and no hooks here, so every part of the UI, its tests and the test harness read the
// same list.

export const SPEECH_SERVER_PROFILES = Object.freeze(["japanese", "multilingual", "asr"] as const);
export type SpeechServerProfile = (typeof SPEECH_SERVER_PROFILES)[number];

export const isSpeechServerProfile = (name: string): name is SpeechServerProfile => SPEECH_SERVER_PROFILES.some(profile => profile === name);
