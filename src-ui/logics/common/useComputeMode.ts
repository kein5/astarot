import { getDefaultStore } from "jotai";
import { updateStore_ComputeMode } from "@store";
import { registerReceivers } from "../state/domainReceivers.ts";

// The core's compute mode (/get/data/compute_mode), registered for the compute mode
// (domainReceivers.ts, #1326).
export const computeMode = {
    updateComputeMode: (mode: string) => { updateStore_ComputeMode(mode); },
};
registerReceivers(getDefaultStore(), "computeMode", { "/get/data/compute_mode": computeMode.updateComputeMode });
