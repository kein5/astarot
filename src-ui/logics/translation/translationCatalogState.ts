import { atom } from "jotai";
import { createDomainStore } from "../state/createDomainStore.ts";
import { isUsersWeight } from "./translationCatalog.ts";
import type { TranslationCatalog } from "./translationCatalog.ts";

// A change waiting for its answer.
export interface PendingCatalogChange {
    readonly endpoint: string;
    readonly id: unknown;
    readonly group: unknown;
}

// The translation catalog's state (#413). Its actions and what it registers are in
// useTranslationCatalog.ts; the VR panel's sync reads only the names below, so it does not load them.
export const translationCatalog = createDomainStore<{
    catalog: TranslationCatalog | null; error: string | null; pending: PendingCatalogChange | null; changedGroup: unknown;
}>("translationCatalog", {
    // The catalog as the backend sends it, null until the first answer.
    catalog: null,
    // The fixed code of the last refusal, and the request waiting for its answer.
    error: null,
    pending: null,
    // The group of the last change sent: a refusal is said in that group's part of the page (#1266).
    changedGroup: null,
});

export const catalogAtom = translationCatalog.atoms.catalog;

// Only the fields the VR settings display are mirrored through the panel channel.
export const vrCustomTranslationModelNamesAtom = atom(get => {
    const data: Partial<Record<string, string>> = {};
    for (const { origin, weight, name } of get(catalogAtom)?.engine ?? []) {
        if (origin === "user" && isUsersWeight(weight)) data[weight] = name;
    }
    return { state: "ok", data } as const;
});
