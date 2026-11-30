import { getDefaultStore } from "jotai";
import { updateStore_InitProgress } from "@store";
import { registerReceivers } from "../state/domainReceivers.ts";

// How far the core's start has come (/run/initialization_progress), registered for the start's
// progress (domainReceivers.ts, #1326).
export const initProgress = {
    updateInitProgress: (progress: number) => { updateStore_InitProgress(progress); },
};
registerReceivers(getDefaultStore(), "initProgress", { "/run/initialization_progress": initProgress.updateInitProgress });
