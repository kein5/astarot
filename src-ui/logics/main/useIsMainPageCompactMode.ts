import { useEffect } from "react";
import { getDefaultStore } from "jotai";
import { createDomainStore } from "../state/createDomainStore.ts";
import { updateStore_IsMainPageCompactMode, useStore_IsMainPageCompactMode, useStore_IsBreakPoint, useStore_IsOpenedTranslatorSelector } from "@store";
import { useStdoutToPython } from "@useStdoutToPython";
import { registerReceivers } from "../state/domainReceivers.ts";

const rail = createDomainStore("mainPageRail", {
    // Shared by the rail and its toggle; never persisted to the backend.
    expandedWhileNarrow: false,
    // The full rail shown for the translator list in a wide window whose icon rail is the saved
    // choice (#562): while the list is open, and never saved, so the choice stays as the user left it.
    expandedForList: false,
});

// Whether the saved rail is the icon rail, as the core keeps it, registered for the rail's choice
// (domainReceivers.ts, #1326).
const compactMode = {
    updateIsMainPageCompactMode: (compact: boolean) => { updateStore_IsMainPageCompactMode(compact); },
};
registerReceivers(getDefaultStore(), "isMainPageCompactMode", {
    "/get/data/main_window_sidebar_compact_mode": compactMode.updateIsMainPageCompactMode,
    "/set/enable/main_window_sidebar_compact_mode": compactMode.updateIsMainPageCompactMode,
    "/set/disable/main_window_sidebar_compact_mode": compactMode.updateIsMainPageCompactMode,
});

export const useIsMainPageCompactMode = () => {
    const { currentIsBreakPoint } = useStore_IsBreakPoint();
    const isAutomaticCompact = currentIsBreakPoint.data;
    const { asyncStdoutToPython } = useStdoutToPython();
    const { currentIsMainPageCompactMode, updateIsMainPageCompactMode } = useStore_IsMainPageCompactMode();
    const isExpandedWhileNarrow = rail.useValue("expandedWhileNarrow"), setExpandedWhileNarrow = rail.setters.expandedWhileNarrow;
    const isExpandedForList = rail.useValue("expandedForList"), setExpandedForList = rail.setters.expandedForList;
    const { currentIsOpenedTranslatorSelector } = useStore_IsOpenedTranslatorSelector();
    const listOpen = currentIsOpenedTranslatorSelector.data === true;

    useEffect(() => {
        if (!isAutomaticCompact) setExpandedWhileNarrow(false);
        else setExpandedForList(false);
    }, [isAutomaticCompact, setExpandedWhileNarrow, setExpandedForList]);
    // The list closed (an engine chosen, or closed): the saved icon rail again.
    useEffect(() => {
        if (!listOpen) setExpandedForList(false);
    }, [listOpen, setExpandedForList]);

    const getIsMainPageCompactMode = () => {
        asyncStdoutToPython("/get/data/main_window_sidebar_compact_mode");
    };

    const toggleIsMainPageCompactMode = () => {
        if (isAutomaticCompact) {
            setExpandedWhileNarrow(expanded => !expanded);
            return;
        }
        // The rail widened for the list goes back to the saved icon rail, which stays saved.
        if (isExpandedForList) {
            setExpandedForList(false);
            return;
        }
        if (currentIsMainPageCompactMode.data) {
            asyncStdoutToPython("/set/disable/main_window_sidebar_compact_mode");
        } else {
            asyncStdoutToPython("/set/enable/main_window_sidebar_compact_mode");
        }
    };

    // The rail opened over the conversation in a narrow window closes; nothing is saved.
    const closeOverlay = () => {
        if (isAutomaticCompact) setExpandedWhileNarrow(false);
    };

    // Shows the full rail when something in it has to open (the translator list): over
    // the conversation in a narrow window; in a wide window whose icon rail is the saved choice,
    // for as long as the list is open, without saving (#562).
    const expandSidebar = () => {
        if (isAutomaticCompact) {
            setExpandedWhileNarrow(true);
        } else if (currentIsMainPageCompactMode.data) {
            setExpandedForList(true);
        }
    };

    return {
        currentIsMainPageCompactMode: { ...currentIsMainPageCompactMode,
            data: isAutomaticCompact ? !isExpandedWhileNarrow : currentIsMainPageCompactMode.data === true && !isExpandedForList },
        isAutomaticCompact,
        getIsMainPageCompactMode,
        toggleIsMainPageCompactMode,
        closeOverlay,
        expandSidebar,
        updateIsMainPageCompactMode,
    };
};
