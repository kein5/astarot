import { requestCommand } from "../common/ipcClient.ts";
import { QUIET_REFUSAL, SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { IDLE_AUDITION, RVC_AUDITION_SECONDS, RVC_AUDITION_SOURCE, auditionAfterFailure, auditionAfterState, auditionSentence } from "./voiceAudition.ts";
import type { AuditionProfile, AuditionView, RvcAuditionValues } from "./voiceAudition.ts";

// The voice auditions of the TTS and RVC catalogs (#415). One plays at a time in the core; the
// page shows the press waiting for its answer at once, and ignores repeat presses until it is
// answered.
export const voiceAudition = createDomainStore<{ audition: AuditionView }>("voiceAudition", { audition: IDLE_AUDITION });
// How long a press waits for the core's answer before it says it got none. The request's clock in
// the tracker counts it (ipcClient.ts, RequestOptions.late, #1327); the request still takes the
// answer after it.
const ANSWER_TIMEOUT_MS = 5000;

export const updateState = (value: unknown) => voiceAudition.set("audition", view => auditionAfterState(view, value));
export const fail = (code: unknown) =>
    voiceAudition.set("audition", view => auditionAfterFailure(view, typeof code === "string" && code ? code : "voice_audition_failed"));

// Only on the user's press: nothing here plays by itself.
const begin = async (card: Pick<AuditionView, "kind" | "profile" | "entry">, body: Record<string, unknown>) => {
    // The store, not this render's value: a second press may come before the next render.
    if (voiceAudition.get("audition").phase === "pending") return false;
    const pending: AuditionView = { ...IDLE_AUDITION, ...card, phase: "pending", run: voiceAudition.get("audition").run };
    voiceAudition.set("audition", pending);
    const late = { afterMs: ANSWER_TIMEOUT_MS, run: () => { if (voiceAudition.get("audition") === pending) fail("voice_audition_unconfirmed"); } };
    const reply = await requestCommand("/run/start_voice_audition", body, { ...SAYS_REFUSAL, late });
    const refusal = refusalOf(reply), sent = wasSent(reply);
    // Only on this press's own card, as the wait's end: a press made after that wait ran out is not
    // failed by this one's late refusal.
    if (voiceAudition.get("audition") !== pending) return sent;
    if (refusal) fail(refusal.code);
    else if (!sent) fail("backend_unavailable");
    return sent;
};
// A TTS card: the profile's fixed sentence.
const start = (profile: AuditionProfile) =>
    begin({ kind: "tts", profile, entry: null }, { kind: "tts", profile, sentence: auditionSentence(profile) });
// An RVC card: its model by id, the user's voice recorded from `input` (the RVC page's input),
// with the form's pitch and index rate. The microphone opens in the core on this press only.
const startRvc = (entry: string, values: RvcAuditionValues, input: unknown) =>
    begin({ kind: "rvc", profile: null, entry }, { kind: "rvc", entry, source: RVC_AUDITION_SOURCE, input, seconds: RVC_AUDITION_SECONDS,
        pitch: values.pitch, index_rate: values.index_rate });
// A press's refusal is said on its card (errors/featureRefusal.ts); a failed stop or poll leaves the
// card as it is, and nothing says it.
const quietly = async (endpoint: string) => wasSent(await requestCommand(endpoint, undefined, QUIET_REFUSAL));
const stop = () => quietly("/run/stop_voice_audition");
const poll = () => quietly("/get/data/voice_audition_state");

const reset = () => voiceAudition.reset();
// The engine stopped: an audition in progress ended with it.
const backendStopped = () =>
    voiceAudition.set("audition", view => view.phase === "idle" ? view : { ...view, phase: "idle", stage: null, error: "backend_unavailable" });

voiceAudition.receive({
    "/get/data/voice_audition_state": updateState,
    "/run/start_voice_audition": updateState,
    "/run/stop_voice_audition": updateState,
});
voiceAudition.lifecycle({ backendStopped, backendReady: reset });
// Asked only while an audition plays, to show when it has ended.
voiceAudition.poll({ every: 300, fields: ["audition"], busy: () => voiceAudition.get("audition").phase === "playing", ask: poll });

export const useVoiceAudition = () =>
    ({ audition: voiceAudition.useValue("audition"), start, startRvc, stop, poll, updateState, fail, reset, backendStopped });
