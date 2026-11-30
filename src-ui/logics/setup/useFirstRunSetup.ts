import { sendCommand } from "../common/ipcClient.ts";
import { createDomainStore } from "../state/createDomainStore.ts";

// The first-run setup (#557). Its first step asks the UI language, where the app is used and what
// for (#1572); the second prepares what those uses need.
export type FirstRunSetupStep = "uses" | "prepare";

export const firstRunSetup = createDomainStore<{
    notice: boolean | null; autoOpen: boolean | null; opened: boolean; step: FirstRunSetupStep; settled: boolean;
}>("firstRunSetup", {
    // Whether it is still suggested: the first screen's line to it stands out (null: not known yet).
    notice: null,
    // Whether it still opens by itself once, after the usage data notice: a new install until it
    // has (#1572, decision ★6 (a); null: not known yet).
    autoOpen: null,
    // It is open, by hand (from the first screen) or by itself.
    opened: false,
    // The step it shows: it opens on the uses.
    step: "uses",
    // For this run it has been put away, or it will not open by itself. The virtual microphone
    // guide, which may also open by itself, waits for this: one dialog at a time.
    settled: false,
});

const updateNotice = (value: unknown) => firstRunSetup.set("notice", value === true);
const updateAutoOpen = (value: unknown) => firstRunSetup.set("autoOpen", value === true);
// Finished, or "do not show again": the first screen's line no longer stands out.
const dismissNotice = () => {
    firstRunSetup.set("notice", false);
    return sendCommand("/set/disable/first_run_setup");
};
const openSetup = () => { firstRunSetup.set("step", "uses"); firstRunSetup.set("opened", true); };
// Opened by itself, once: it does not open by itself again, also when it is put away with "Later".
const openByItself = () => {
    firstRunSetup.set("autoOpen", false);
    openSetup();
    return sendCommand("/set/disable/first_run_setup_auto_open");
};
const showStep = (step: FirstRunSetupStep) => firstRunSetup.set("step", step);
const closeSetup = () => { firstRunSetup.set("opened", false); firstRunSetup.set("settled", true); };
const markSettled = () => firstRunSetup.set("settled", true);
const reset = () => firstRunSetup.reset();

firstRunSetup.receive({
    "/get/data/first_run_setup": updateNotice,
    "/set/disable/first_run_setup": updateNotice,
    "/get/data/first_run_setup_auto_open": updateAutoOpen,
    "/set/disable/first_run_setup_auto_open": updateAutoOpen,
});
firstRunSetup.lifecycle({ backendReady: reset });

export const useFirstRunSetup = () => ({
    notice: firstRunSetup.useValue("notice"), autoOpen: firstRunSetup.useValue("autoOpen"), opened: firstRunSetup.useValue("opened"),
    step: firstRunSetup.useValue("step"), settled: firstRunSetup.useValue("settled"),
    updateNotice, updateAutoOpen, dismissNotice, openSetup, openByItself, showStep, closeSetup, markSettled, reset,
});
