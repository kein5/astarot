import { useEffect } from "react";
import { useExperimentalFeature, useHotkeys } from "@logics_configs";
import { useIsBackendReady, useIsSoftwareUpdating, useIsOpenedConfigPage } from "@logics_common";
import { useStore_IsHotkeysPageOpen } from "@store";

export const GlobalHotKeyController = () => {
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    const { currentIsOpenedConfigPage } = useIsOpenedConfigPage();
    // The settings window pauses them only while it shows the Hotkeys page (#1236).
    const { currentIsHotkeysPageOpen } = useStore_IsHotkeysPageOpen();
    const { currentHotkeys, registerShortcuts, unregisterAll } = useHotkeys();
    // Pending saves retain the acknowledged data. Compare content so status-only
    // updates do not rebind, but a reply arriving after Settings closes does.
    const hotkeys = JSON.stringify(currentHotkeys.data);
    // The saved phrases' keys come and go with their experimental feature (#445).
    const savedPhrasesOn = useExperimentalFeature("saved_phrases");

    useEffect(() => {
        const is_backend_ready = currentIsBackendReady.data;
        const is_software_updating = currentIsSoftwareUpdating.data;

        // Both take their own failures (useHotkeys.ts): a registration tells what it could not
        // bind, and a failed unregistration is logged.
        if (is_backend_ready && !is_software_updating && !currentIsOpenedConfigPage.data && !currentIsHotkeysPageOpen.data) {
            void registerShortcuts();
        } else {
            void unregisterAll();
        }
        return () => { void unregisterAll(); };
    }, [currentIsBackendReady.data, currentIsSoftwareUpdating.data, currentIsOpenedConfigPage.data, currentIsHotkeysPageOpen.data, hotkeys, savedPhrasesOn]);

    return null;
};
