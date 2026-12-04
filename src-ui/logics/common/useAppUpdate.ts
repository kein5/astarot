import { invoke, Channel } from "@tauri-apps/api/core";
import { createDomainStore } from "../state/createDomainStore.ts";
import { createAppUpdate, INITIAL_APP_UPDATE } from "./appUpdate.ts";
import type { AppUpdateInstallProgress, AppUpdateState } from "./appUpdate.ts";

// One state for the whole window: the top bar and the update page show the same check.
const updates = createDomainStore<{ state: Readonly<AppUpdateState> }>("appUpdate", { state: INITIAL_APP_UPDATE });

const appUpdate = createAppUpdate({
    invoke,
    // The installer's progress, as src-tauri/src/app_update.rs sends it.
    createChannel: onmessage => {
        const channel = new Channel<AppUpdateInstallProgress>();
        channel.onmessage = onmessage;
        return channel;
    },
    get: () => updates.get("state"),
    set: value => updates.set("state", value),
    log: (what, detail) => console.warn(what, detail),
});

export const useAppUpdate = () => {
    const state = updates.useValue("state");
    return {
        appUpdate: state,
        loadAppUpdateInfo: appUpdate.loadInfo,
        checkAppUpdate: appUpdate.check,
        installAppUpdate: appUpdate.install,
        switchAppUpdateChannel: appUpdate.switchChannel,
    };
};
