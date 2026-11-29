import { sendCommand } from "../common/ipcClient.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { isTranscriptionCatalog } from "./transcriptionCatalog.ts";
import type { TranscriptionCatalog } from "./transcriptionCatalog.ts";

// A change waiting for its answer.
export interface PendingAsrCatalogChange {
    readonly endpoint: string;
    readonly id: unknown;
}

export const transcriptionCatalog = createDomainStore<{
    catalog: TranscriptionCatalog | null; error: string | null; pending: PendingAsrCatalogChange | null;
}>("transcriptionCatalog", {
    // The speech recognition APIs the user added (#414) as the backend sends them, null until the
    // first answer.
    catalog: null,
    // The fixed code of the last refusal, and the request waiting for its answer.
    error: null,
    pending: null,
});

const updateCatalog = (value: Partial<TranscriptionCatalog> | null | undefined) => {
    if (isTranscriptionCatalog(value)) transcriptionCatalog.set("catalog", value);
};
// The answer to adding, using or removing an entry: the entries as they are now.
const acknowledge = (value: Partial<TranscriptionCatalog> | null | undefined) => {
    updateCatalog(value);
    transcriptionCatalog.set("pending", null);
    transcriptionCatalog.set("error", value?.warning ?? null);
};
export const fail = (code: string | null | undefined) => {
    transcriptionCatalog.set("error", code || "transcription_catalog_failed");
    transcriptionCatalog.set("pending", null);
};
const reset = () => transcriptionCatalog.reset();
// One change at a time: the buttons wait for the answer.
export const send = async (endpoint: string, data?: { readonly id?: unknown; readonly [key: string]: unknown }): Promise<void> => {
    if (endpoint.startsWith("/run/")) {
        if (transcriptionCatalog.get("pending")) return;
        transcriptionCatalog.set("error", null); transcriptionCatalog.set("pending", { endpoint, id: data?.id ?? null });
    }
    if (!await sendCommand(endpoint, data)) fail("backend_unavailable");
};
// The core has started: the entries are asked for again.
const ready = () => {
    reset();
    void send("/get/data/transcription_catalog");
};

transcriptionCatalog.receive({
    "/get/data/transcription_catalog": updateCatalog,
    "/run/register_transcription_catalog_entry": acknowledge,
    "/run/remove_transcription_catalog_entry": acknowledge,
    "/run/use_transcription_catalog_entry": acknowledge,
});
// The core stopped: a change that waited for its answer will get none. The buttons work again, and
// the page says why (#1326).
const backendStopped = () => {
    if (transcriptionCatalog.get("pending")) fail("backend_unavailable");
};
transcriptionCatalog.lifecycle({ backendStopped, backendReady: ready });

export const useTranscriptionCatalog = () => ({
    catalog: transcriptionCatalog.useValue("catalog"), error: transcriptionCatalog.useValue("error"),
    pending: transcriptionCatalog.useValue("pending"), send, updateCatalog, acknowledge, fail, reset,
});
