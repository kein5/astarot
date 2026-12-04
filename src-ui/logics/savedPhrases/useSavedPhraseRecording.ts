import { requestCommand, sendCommand } from "../common/ipcClient.ts";
import { QUIET_REFUSAL, SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { IDLE_RECORDING, recordingAfterFailure, recordingAfterState } from "./savedPhraseRecording.ts";
import type { RecordingView } from "./savedPhraseRecording.ts";
import type { SavedPhraseId } from "./savedPhrases.ts";

// Recording a saved phrase's speech into its audio (#1746), on the Saved phrases page. One runs at
// a time in the core; the page shows the press waiting for its answer at once, asks the core's
// state while it runs, and reads the phrases again once one kept its audio.
export const savedPhraseRecording = createDomainStore<{ recording: RecordingView }>("savedPhraseRecording", { recording: IDLE_RECORDING });
// How long a press waits for the core's answer before it says it got none. The request's clock in
// the tracker counts it (ipcClient.ts, RequestOptions.late, #1327); the request still takes the
// answer after it.
const ANSWER_TIMEOUT_MS = 5000;

export const updateState = (value: unknown) => {
    const before = savedPhraseRecording.get("recording");
    const after = recordingAfterState(before, value);
    savedPhraseRecording.set("recording", after);
    // The slot's audio changed in the core: the page shows it.
    if (after.completed !== before.completed) void sendCommand("/get/data/saved_phrases");
};

// Only on the user's press: nothing here records by itself.
const record = async (slot: SavedPhraseId) => {
    const now = savedPhraseRecording.get("recording");
    if (now.phase !== "idle") return false;
    const pending: RecordingView = { ...now, phase: "pending", slot, stage: null, error: null };
    savedPhraseRecording.set("recording", pending);
    const late = { afterMs: ANSWER_TIMEOUT_MS, run: () => {
        if (savedPhraseRecording.get("recording") === pending) {
            savedPhraseRecording.set("recording", view => recordingAfterFailure(view, slot, "saved_phrase_recording_unconfirmed"));
        }
    } };
    const reply = await requestCommand("/run/record_saved_phrases_audio", { slot }, { ...SAYS_REFUSAL, late });
    const refusal = refusalOf(reply), sent = wasSent(reply);
    if (savedPhraseRecording.get("recording") !== pending) return sent;
    if (refusal) savedPhraseRecording.set("recording", view => recordingAfterFailure(view, slot, refusal.code ?? "failed"));
    else if (!sent) savedPhraseRecording.set("recording", view => recordingAfterFailure(view, slot, "backend_unavailable"));
    return sent;
};
// A failed stop or poll leaves the page as it is, and nothing says it.
const quietly = async (endpoint: string) => wasSent(await requestCommand(endpoint, undefined, QUIET_REFUSAL));
const stop = () => quietly("/run/stop_saved_phrases_recording");
const poll = () => quietly("/get/data/saved_phrases_recording");

// The engine stopped: a recording in progress ended with it, and kept nothing.
const backendStopped = () => savedPhraseRecording.set("recording", view =>
    view.phase === "idle" ? view : { ...view, phase: "idle", stage: null, error: "backend_unavailable" });

savedPhraseRecording.receive({
    "/get/data/saved_phrases_recording": updateState,
    "/run/record_saved_phrases_audio": updateState,
    "/run/stop_saved_phrases_recording": updateState,
});
const reset = () => savedPhraseRecording.reset();
savedPhraseRecording.lifecycle({ backendStopped, backendReady: reset });
// Asked only while a recording runs, to show its stage and when it has ended.
savedPhraseRecording.poll({ every: 500, fields: ["recording"], busy: () => savedPhraseRecording.get("recording").phase === "recording", ask: poll });

export const useSavedPhraseRecording = () => ({ recording: savedPhraseRecording.useValue("recording"), record, stop, updateState });
