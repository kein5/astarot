import { sendCommand } from "../common/ipcClient.ts";
import { createDomainStore } from "../state/createDomainStore.ts";

// The first-run setup (#557).
export const firstRunSetup = createDomainStore<{ notice: boolean | null; opened: boolean; settled: boolean }>("firstRunSetup", {
    // Whether it may still open by itself at start-up (null: not known yet).
    notice: null,
    // It was opened by hand (from the first screen), whatever the notice says.
    opened: false,
    // For this run it has been put away, or it will not open by itself. The virtual microphone
    // guide, which may also open by itself, waits for this: one dialog at a time.
    settled: false,
});

const updateNotice = (value: unknown) => firstRunSetup.set("notice", value === true);
// Finished, or "do not show again": it does not open by itself any more.
const dismissNotice = () => {
    firstRunSetup.set("notice", false);
    return sendCommand("/set/disable/first_run_setup");
};
const openSetup = () => firstRunSetup.set("opened", true);
const closeSetup = () => { firstRunSetup.set("opened", false); firstRunSetup.set("settled", true); };
const markSettled = () => firstRunSetup.set("settled", true);
const reset = () => firstRunSetup.reset();

firstRunSetup.receive({
    "/get/data/first_run_setup": updateNotice,
    "/set/disable/first_run_setup": updateNotice,
});
firstRunSetup.lifecycle({ backendReady: reset });

export const useFirstRunSetup = () => ({
    notice: firstRunSetup.useValue("notice"), opened: firstRunSetup.useValue("opened"), settled: firstRunSetup.useValue("settled"),
    updateNotice, dismissNotice, openSetup, closeSetup, markSettled, reset,
});
