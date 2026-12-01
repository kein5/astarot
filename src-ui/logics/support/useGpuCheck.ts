import { requestCommand } from "../common/ipcClient.ts";
import { QUIET_REFUSAL, SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { IDLE_GPU_CHECK, gpuCheckAfterAnswer, gpuCheckAfterState } from "./gpuCheck.ts";
import type { GpuCheckView } from "./gpuCheck.ts";

// The GPU check (#288). It runs only on the user's press, in the core, for a minute or more;
// the settings poll its state while it runs. Nothing is sent anywhere from here.
export const gpuCheck = createDomainStore<{ check: GpuCheckView }>("gpuCheck", { check: IDLE_GPU_CHECK });

export const updateState = (value: unknown) => gpuCheck.set("check", view => gpuCheckAfterState(view, value));
export const updateAnswer = (value: unknown) => gpuCheck.set("check", view => gpuCheckAfterAnswer(view, value));
export const fail = (code: unknown) =>
    gpuCheck.set("check", view => ({ ...view, phase: "idle", error: typeof code === "string" && code ? code : "gpu_check_failed" }));

const start = async () => {
    // The store, not this render's value: a second press may come before the next render.
    if (gpuCheck.get("check").phase !== "idle") return false;
    gpuCheck.set("check", view => ({ ...view, phase: "pending", error: null }));
    const reply = await requestCommand("/run/start_gpu_check", undefined, SAYS_REFUSAL);
    const refusal = refusalOf(reply), sent = wasSent(reply);
    if (refusal) fail(refusal.code);
    else if (!sent) fail("backend_unavailable");
    return sent;
};
// A start's refusal is said on the card (errors/featureRefusal.ts); a failed stop or poll leaves
// the check as it is, and nothing says it.
const quietly = async (endpoint: string) => wasSent(await requestCommand(endpoint, undefined, QUIET_REFUSAL));
const stop = () => quietly("/run/stop_gpu_check");
const poll = () => quietly("/get/data/gpu_check_state");

const reset = () => gpuCheck.reset();
// The engine stopped: a check in progress ended with it.
const backendStopped = () =>
    gpuCheck.set("check", view => view.phase === "idle" ? view : { ...view, phase: "idle", error: "backend_unavailable" });

gpuCheck.receive({
    "/get/data/gpu_check_state": updateState,
    "/run/start_gpu_check": updateAnswer,
    "/run/stop_gpu_check": updateAnswer,
});
gpuCheck.lifecycle({ backendStopped, backendReady: reset });
// Asked only while a GPU check runs, to show its step and, at the end, its report.
gpuCheck.poll({ every: 1000, fields: ["check"], busy: () => gpuCheck.get("check").phase !== "idle", ask: poll });

export const useGpuCheck = () => ({ check: gpuCheck.useValue("check"), start, stop, poll, updateState, updateAnswer, fail, reset, backendStopped });
