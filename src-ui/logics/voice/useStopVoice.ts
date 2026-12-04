import { requestCommand } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { updateError as updateVoiceError } from "./useVoice.ts";
import { sayRefusedVoiceAction } from "./voiceActionNotice.ts";
import { IDLE_STOP, STOPPED_MS, STOP_ANSWER_MS } from "./stopVoice.ts";
import type { StopPress } from "./stopVoice.ts";

// The top bar's stop and the hotkey that presses it (#937). Kept outside the bars: the main page
// and the settings each draw one, and a press made on one is answered on both.
export const stopVoice = createDomainStore<{ stop: StopPress }>("stopVoice", { stop: IDLE_STOP });

// The core's answer to /run/stop_voice (useReceiveRoutes): "stopped" stays a moment, then the
// stop is idle again (unless pressed since).
export const answered = () => {
    const current = stopVoice.get("stop");
    if (current.phase !== "stopping") return;
    const stopped = { phase: "stopped" as const, press: current.press };
    stopVoice.set("stop", stopped);
    setTimeout(() => { if (stopVoice.get("stop") === stopped) stopVoice.set("stop", { phase: "idle", press: stopped.press }); }, STOPPED_MS);
};
// Refused, not sent or not answered in time: idle at once; a refusal is said by a notice.
export const failed = () => {
    if (stopVoice.get("stop").phase === "stopping") stopVoice.set("stop", current => ({ phase: "idle", press: current.press }));
};

const STOP = "/run/stop_voice";
// Sent by the stop of every view, through useVoiceControls.ts (pressStop), which offers it only
// while there is something to stop. A refusal goes to the voice's page and is said where the user
// is (errors/featureRefusal.ts, voiceActionNotice.ts).
export const press = async () => {
    // The store, not this render's value: a second press may come before the next render.
    const current = stopVoice.get("stop");
    if (current.phase === "stopping") return false;
    const pressed = { phase: "stopping" as const, press: current.press + 1 };
    stopVoice.set("stop", pressed);
    // Not answered in time: the request's clock in the tracker says so (ipcClient.ts,
    // RequestOptions.late, #1327), and the request still takes its answer after it.
    const late = { afterMs: STOP_ANSWER_MS, run: () => { if (stopVoice.get("stop") === pressed) failed(); } };
    const reply = await requestCommand(STOP, undefined, { ...SAYS_REFUSAL, late });
    const refusal = refusalOf(reply), sent = wasSent(reply);
    // A reply that comes after its wait ran out and the stop was pressed again is the earlier
    // press's: the press in flight says what came of it, so the earlier one changes nothing and
    // says nothing.
    if (stopVoice.get("stop").press !== pressed.press) return sent;
    if (refusal) {
        const code = refusal.code || "voice_request_failed";
        updateVoiceError(code);
        failed();
        sayRefusedVoiceAction(STOP, code);
    } else if (!sent) failed();
    return sent;
};

// The engine stopped or restarted: nothing waits for an answer any more.
const reset = () => stopVoice.set("stop", current => ({ phase: "idle", press: current.press }));

stopVoice.lifecycle({ backendStopped: reset, backendReady: reset });

export const useStopVoice = () => ({ stop: stopVoice.useValue("stop"), press, answered, failed, reset });
