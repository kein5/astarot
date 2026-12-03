import { requestCommand } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { sameSnapshot } from "../common/polledState.ts";
import type { ObservedSnapshot } from "../common/polledState.ts";
import { createDomainStore } from "../state/createDomainStore.ts";

// The voice conversion runtime replies of the core, as far as this hook reads them. They are
// checked in this shape where they come in (logics/ipc/codecs, #1334); the setup page reads the
// other fields.

// One runtime the backend can prepare (native/voice-conversion/src/runtime.rs, catalog): the sizes are
// in bytes, `destination` is the folder it goes to and `notice` names its own wording.
export interface VcRuntimeEntry {
    readonly id: string;
    readonly name: string;
    readonly version: string;
    readonly license: string;
    readonly licenses: readonly string[];
    readonly notice: string;
    readonly download_bytes: number;
    readonly disk_bytes: number;
    readonly destination: string;
    readonly gpu_ready: boolean;
    readonly requires_gpu: boolean;
    readonly device: string;
}

// /get/data/vc_runtime_catalog.
export interface VcRuntimeCatalog {
    readonly roles: { readonly onnx_cuda: string; readonly onnx_directml: string; readonly translation_llm: string };
    readonly runtimes: readonly VcRuntimeEntry[];
    readonly [key: string]: unknown;
}

// One setup of a runtime (runtime.rs): phase is one of activeSetupPhases while it runs; step counts
// its steps, and the bytes count the download of the step that downloads.
export interface VcRuntimeJob {
    readonly job_id: string;
    readonly phase: string;
    readonly step: number;
    readonly steps: number;
    readonly received_bytes: number;
    readonly total_bytes: number;
    readonly error_code?: string | null;
    readonly warning_code?: string | null;
    readonly [key: string]: unknown;
}

// /get/data/vc_runtime_state, polled. installed: the folder of each runtime that is ready.
export interface VcRuntimeState extends ObservedSnapshot {
    readonly jobs: Readonly<Record<string, VcRuntimeJob>>;
    readonly installed: Readonly<Record<string, string>>;
    readonly [key: string]: unknown;
}

export const activeSetupPhases: readonly string[] = ["queued", "tools", "python", "packages", "engine", "libraries", "assets", "verifying", "cancelling"];
const emptyState: VcRuntimeState = { observation_id: "0", jobs: {}, installed: {} };
export const vcRuntimes = createDomainStore<{ catalog: VcRuntimeCatalog | null; state: VcRuntimeState; error: string | null; pending: boolean }, "state">(
    "vcRuntimes", { catalog: null, state: emptyState, error: null, pending: false }, { observed: ["state"] });

const updateCatalog = (value: VcRuntimeCatalog | null) => vcRuntimes.set("catalog", value);
const updateState = (value: VcRuntimeState | null | undefined) => {
    if (!value?.jobs || !vcRuntimes.accept("state", value)) return;
    vcRuntimes.set("state", previous => sameSnapshot(previous, value) ? previous : value);
};
const acknowledge = (value: VcRuntimeState | null | undefined) => { updateState(value); vcRuntimes.set("pending", false); };
export const updateError = (value: string | null) => { vcRuntimes.set("error", value); vcRuntimes.set("pending", false); };
const STATE = "/get/data/vc_runtime_state";
// The setup page says a refusal of any of these requests, the reads too (errors/featureRefusal.ts).
const send = async (endpoint: string, data?: unknown): Promise<void> => {
    const command = endpoint.startsWith("/run/");
    if (command) {
        if (vcRuntimes.get("pending")) return;
        vcRuntimes.set("error", null); vcRuntimes.set("pending", true);
    }
    const reply = await requestCommand(endpoint, data, SAYS_REFUSAL);
    const refusal = refusalOf(reply);
    if (refusal && !command) {
        // A read's refusal is said, and leaves a command that waits for its own answer waiting: the
        // read after a failed command may come after the next command was sent.
        vcRuntimes.set("error", refusal.code || "vc_runtime_failed");
    } else if (refusal) {
        updateError(refusal.code || "vc_runtime_failed");
        // A command the core failed (500), or answered in another shape (logics/ipc/codecs, #1334),
        // may have been done: the state is read again, so that a setup it started is followed and
        // can be cancelled.
        if (refusal.status === 500) void send(STATE);
    } else if (!wasSent(reply) && command) updateError("backend_unavailable");
};
const reset = () => vcRuntimes.reset();
const backendStopped = () => {
    updateError("backend_unavailable");
    vcRuntimes.set("state", value => ({ ...value, jobs: Object.fromEntries(Object.entries(value.jobs).map(([id, job]) =>
        [id, activeSetupPhases.some(phase => phase === job.phase) ? { ...job, phase: "failed", error_code: "backend_unavailable" } : job])) }));
};

vcRuntimes.receive({
    "/get/data/vc_runtime_catalog": updateCatalog,
    "/get/data/vc_runtime_state": updateState,
    "/run/start_vc_runtime_setup": acknowledge,
    "/run/cancel_vc_runtime_setup": acknowledge,
});
vcRuntimes.lifecycle({ backendStopped, backendReady: reset });
// Asked while a setup is asked for or runs.
vcRuntimes.poll({ every: 750, fields: ["pending", "state"], ask: () => send(STATE),
    busy: () => vcRuntimes.get("pending") || Object.values(vcRuntimes.get("state").jobs).some(job => activeSetupPhases.some(phase => phase === job.phase)) });

export const useVcRuntimes = () => ({
    catalog: vcRuntimes.useValue("catalog"), state: vcRuntimes.useValue("state"), error: vcRuntimes.useValue("error"),
    pending: vcRuntimes.useValue("pending"), send, updateCatalog, updateState, acknowledge, updateError, reset, backendStopped,
});
