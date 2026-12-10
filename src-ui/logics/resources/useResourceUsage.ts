import { getDefaultStore } from "jotai";
import { Atom_ResourceUsage, useStore_ResourceUsage } from "@store";
import { RESOURCE_STALE_MS, readResourceUsage, sameReading, staleReading, type ResourceUsage } from "./resourceUsage.ts";
import { registerReceivers } from "../state/domainReceivers.ts";

// A reading is shown until it is as old as an answer the readout no longer shows: with no answer
// after it (the core has stopped answering, or nothing asks any more), it turns to measuring then,
// and the hexagram is sent that it has no figure. Each answer puts the time off again, the same
// reading or not.
let expiry: ReturnType<typeof setTimeout> | null = null;
const expireLater = (usage: ResourceUsage) => {
    if (expiry !== null) clearTimeout(expiry);
    expiry = null;
    if (usage.state !== "ready") return;
    expiry = setTimeout(() => {
        expiry = null;
        getDefaultStore().set(Atom_ResourceUsage, { state: "ok", data: staleReading(null) });
    }, Math.max(0, RESOURCE_STALE_MS - (usage.age_ms ?? 0)));
};

// What the app uses of the PC now (#1924), registered for the readout (domainReceivers.ts, #1326).
const resourceUsage = {
    // Polled every 2 s or 5 s while something shows it (ResourceUsageController). The age changes on
    // every answer, so only the state and the numbers decide whether the readout draws again and the
    // VR panel is sent a change.
    updateResourceUsage: (result: unknown) => {
        const usage = readResourceUsage(result);
        if (!usage) return;
        expireLater(usage);
        const atoms = getDefaultStore();
        const previous = atoms.get(Atom_ResourceUsage);
        if (previous.state === "ok" && sameReading(previous.data, usage)) return;
        atoms.set(Atom_ResourceUsage, { state: "ok", data: usage });
    },
};
registerReceivers(getDefaultStore(), "resourceUsage", { "/get/data/resource_usage": resourceUsage.updateResourceUsage });

// The readout's state lives in a registered atom, so the VR window mirrors it as it is.
export const useResourceUsage = () => {
    const { currentResourceUsage } = useStore_ResourceUsage();
    return { currentResourceUsage, updateResourceUsage: resourceUsage.updateResourceUsage };
};
