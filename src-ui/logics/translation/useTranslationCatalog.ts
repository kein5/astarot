import { sendCommand } from "../common/ipcClient.ts";
import { translationCatalog } from "./translationCatalogState.ts";
import type { TranslationCatalog } from "./translationCatalog.ts";

// What a page sends with a request, as far as it is read here: the entry and its group.
export interface TranslationCatalogRequestData {
    readonly id?: unknown;
    readonly group?: unknown;
    readonly [key: string]: unknown;
}

export type { PendingCatalogChange } from "./translationCatalogState.ts";

// The catalog as the backend sends it. Only the two groups are checked, as before.
const hasGroups = (value: Partial<TranslationCatalog> | null | undefined): value is TranslationCatalog =>
    Array.isArray(value?.engine) && Array.isArray(value?.api);

const updateCatalog = (value: Partial<TranslationCatalog> | null | undefined) => {
    if (hasGroups(value)) translationCatalog.set("catalog", value);
};
// The answer to adding, using or removing an entry: the catalog as it is now.
const acknowledge = (value: Partial<TranslationCatalog> | null | undefined) => {
    updateCatalog(value);
    translationCatalog.set("pending", null);
    translationCatalog.set("error", value?.warning ?? null);
};
export const fail = (code: string | null | undefined) => {
    translationCatalog.set("error", code || "translation_catalog_failed");
    translationCatalog.set("pending", null);
};
const reset = () => translationCatalog.reset();
// One change at a time: the buttons wait for the answer.
export const send = async (endpoint: string, data?: TranslationCatalogRequestData): Promise<void> => {
    if (endpoint.startsWith("/run/")) {
        if (translationCatalog.get("pending")) return;
        translationCatalog.set("error", null);
        translationCatalog.set("pending", { endpoint, id: data?.id ?? null, group: data?.group ?? null });
        translationCatalog.set("changedGroup", data?.group ?? null);
    }
    if (!await sendCommand(endpoint, data)) {
        // A reading that did not go out is the catalog's own, not a group's.
        if (!endpoint.startsWith("/run/")) translationCatalog.set("changedGroup", null);
        fail("backend_unavailable");
    }
};
// The core has started: the catalog is asked for again.
const ready = () => {
    reset();
    void send("/get/data/translation_catalog");
};

translationCatalog.receive({
    "/get/data/translation_catalog": updateCatalog,
    "/run/register_translation_catalog_entry": acknowledge,
    "/run/remove_translation_catalog_entry": acknowledge,
    "/run/use_translation_catalog_entry": acknowledge,
});
// The core stopped: a change that waited for its answer will get none. The buttons work again, and
// the change's group says why (#1326).
const backendStopped = () => {
    if (translationCatalog.get("pending")) fail("backend_unavailable");
};
translationCatalog.lifecycle({ backendStopped, backendReady: ready });

export const useTranslationCatalog = () => {
    const error = translationCatalog.useValue("error"), changedGroup = translationCatalog.useValue("changedGroup");
    // The group a refusal belongs to: the last change's, or none for the catalog's own reading.
    const errorGroup = error ? changedGroup : null;
    return { catalog: translationCatalog.useValue("catalog"), error, errorGroup, pending: translationCatalog.useValue("pending"),
        send, updateCatalog, acknowledge, fail, reset };
};
