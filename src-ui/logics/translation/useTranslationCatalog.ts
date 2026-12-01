import { requestCommand } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { translationCatalog } from "./translationCatalogState.ts";
import type { TranslationCatalog } from "./translationCatalog.ts";

// What a page sends with a request, as far as it is read here: the entry and its group.
export interface TranslationCatalogRequestData {
    readonly id?: unknown;
    readonly group?: unknown;
    readonly [key: string]: unknown;
}

export type { PendingCatalogChange } from "./translationCatalogState.ts";

const updateCatalog = (value: Partial<TranslationCatalog> | null | undefined) => {
    if (!Array.isArray(value?.engine) || !Array.isArray(value.api)) return;
    translationCatalog.set("catalog", {
        ...value,
        engine: value.engine,
        api: value.api,
        runtimes: value.runtimes ?? [],
        protocols: value.protocols ?? [],
    });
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
const CATALOG = "/get/data/translation_catalog";
// One change at a time: the buttons wait for the answer. The catalog says a refusal of any of its
// requests, the reading too (errors/featureRefusal.ts).
export const send = async (endpoint: string, data?: TranslationCatalogRequestData): Promise<void> => {
    const change = endpoint.startsWith("/run/");
    if (change) {
        if (translationCatalog.get("pending")) return;
        translationCatalog.set("error", null);
        translationCatalog.set("pending", { endpoint, id: data?.id ?? null, group: data?.group ?? null });
        translationCatalog.set("changedGroup", data?.group ?? null);
    }
    const reply = await requestCommand(endpoint, data, SAYS_REFUSAL);
    const refusal = refusalOf(reply);
    if (refusal) {
        fail(refusal.code);
        // A change that failed in the core may have been made in part: the catalog is read again.
        if (change && refusal.status === 500) void send(CATALOG);
    } else if (!wasSent(reply)) {
        // A reading that did not go out is the catalog's own, not a group's.
        if (!change) translationCatalog.set("changedGroup", null);
        fail("backend_unavailable");
    }
};
// The core has started: the catalog is asked for again.
const ready = () => {
    reset();
    void send(CATALOG);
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
