import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "@logics_configs";
import { useVcRuntimes } from "../voice/useVcRuntimes";
import { restartReasons } from "./restartNeeded.ts";

// The changes waiting for ASTAROT to start again (restartNeeded.ts, #1533), read from the settings
// and the runtimes' setup.
export const useRestartNeeded = () => {
    const { currentSelectedTranslationComputeDevice } = useTranslation();
    const { state } = useVcRuntimes();
    return restartReasons({ translationDevice: currentSelectedTranslationComputeDevice.data, vcJobs: state.jobs });
};

// Starts ASTAROT again (src-tauri app_restart): the run ends as a quit does and the app opens again.
// Resolves with null when the restart was asked for, or the reason it was refused.
export const restartApp = async (): Promise<string | null> => {
    try {
        await invoke("app_restart");
        return null;
    } catch (error) {
        return typeof error === "string" ? error : "app_restart_failed";
    }
};
