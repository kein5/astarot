import { getDefaultStore } from "jotai";
import { Atom_ResourceUsage, useStore_ResourceUsage } from "@store";
import { readResourceUsage, sameReading } from "./resourceUsage.ts";
import { registerReceivers } from "../state/domainReceivers.ts";

// What the app uses of the PC now (#1924), registered for the readout (domainReceivers.ts, #1326).
const resourceUsage = {
    // Polled every 2 s or 5 s while something shows it (ResourceUsageController). The age changes on
    // every answer, so only the state and the numbers decide whether the readout draws again and the
    // VR panel is sent a change.
    updateResourceUsage: (result: unknown) => {
        const usage = readResourceUsage(result);
        if (!usage) return;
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
