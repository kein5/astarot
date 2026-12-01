import type { TFunction } from "i18next";

// A main switch that waits for a bundled server it started (#1393): text to speech, Mic input and
// Listening. The core says how far the start has come, the least advanced of the servers the switch
// waits for (`tts_server_stage` of /get/data/voice_status, `server_stage` of a source in
// /get/data/realtime_asr_state): the server's process does not run yet, it loads its model (and
// warms up), or it is ready and the switch is about to use it.
export type ServerStage = "launching" | "loading" | "connecting";
export const SERVER_STAGES: readonly ServerStage[] = ["launching", "loading", "connecting"];

export const serverStageOf = (value: unknown): ServerStage | null => SERVER_STAGES.find(stage => stage === value) ?? null;

// How long a wait usually takes and how long a first one may, as the switch's line says them, and
// when its words change, in seconds from the moment the window saw the wait begin.
// - usual: a start whose GPU driver has its shaders cached took 2.6 to 7.3 s on Windows (TTS 5.3 and
//   7.3 s, captions 2.6 and 3.5 s; docs/voice-stack/windows-voice-report.md and
//   speaker-diarization-2026-11-13.md).
// - first: with an empty driver cache (the first start, or one after a driver update), the TTS
//   switch took 41 s and captions 19 s on an RTX 3060 Ti (windows-voice-report.md).
// - firstFrom: the usual time and half of it again, after which the line names the first start's.
// - long: well past the first start's minute and before the server's own start timeout (120 s,
//   native/speech-server/src/server.rs), after which the start fails on the switch's error state.
export const SERVER_WAIT_SECONDS = { usual: 10, first: 60, firstFrom: 15, long: 90 } as const;

// The part of a wait its words follow: the usual time, past it (a first start may take a minute),
// or much longer than usual.
export type ServerWaitPhase = "usual" | "first" | "long";

export const serverWaitPhase = (waitedMs: number): ServerWaitPhase =>
    waitedMs >= SERVER_WAIT_SECONDS.long * 1000 ? "long" : waitedMs >= SERVER_WAIT_SECONDS.firstFrom * 1000 ? "first" : "usual";

// How long after `waitedMs` the phase changes next, or null once it is "long".
export const nextServerWaitChange = (waitedMs: number): number | null => {
    const next = [SERVER_WAIT_SECONDS.firstFrom, SERVER_WAIT_SECONDS.long].map(seconds => seconds * 1000).find(at => at > waitedMs);
    return next === undefined ? null : next - waitedMs;
};

// The line under the switch's name while it waits, on two lines: what the start does now, then how
// long it usually takes, or past that, how long a first start may take. A wait much longer than usual
// says so instead, and that pressing the switch stops it, after which it can be turned on again.
export const serverWaitWords = (stage: ServerStage, phase: ServerWaitPhase, t: TFunction): string => {
    if (phase === "long") return `${t("main_page.server_wait.long")}\n${t("main_page.server_wait.long_action")}`;
    const hint = phase === "usual"
        ? t("main_page.server_wait.usual", { seconds: SERVER_WAIT_SECONDS.usual })
        : t("main_page.server_wait.first", { minutes: SERVER_WAIT_SECONDS.first / 60 });
    return `${t(`main_page.server_wait.${stage}`)}\n${hint}`;
};

// Every line a wait may show, so that the switch's row keeps the room of the longest (#1364).
export const serverWaitAllWords = (t: TFunction): string[] => [
    ...SERVER_STAGES.flatMap(stage => (["usual", "first"] as const).map(phase => serverWaitWords(stage, phase, t))),
    serverWaitWords("launching", "long", t),
];
