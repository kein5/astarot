import { useEffect } from "react";

import {
    useVolume,
    useIsOpenedConfigPage,
} from "@logics_common";

import {
    useMainFunction,
} from "@logics_main";

import { useStore_MainFunctionsStateMemory } from "@store";
import { TOGGLED_SWITCHES } from "../../../logics/catalog/index.ts";
import type { SwitchIntent } from "../../../logics/main/useMainFunction";

// The switches the settings pause while they are open, and bring back on leaving (the catalog's
// settingsPause, #1580). Those that say why tell the core it is the settings' pause and resume, so
// the core can decline a resume that something since has overridden.
const PAUSED = TOGGLED_SWITCHES.filter(feature => feature.toggle.settingsPause !== null);
const intentOf = (feature: (typeof PAUSED)[number], reason: SwitchIntent["reason"]): SwitchIntent | undefined =>
    feature.toggle.settingsPause === "say_why" ? { reason } : undefined;

export const ConfigPageCloseTriggerController = () => {
    const { currentIsOpenedConfigPage } = useIsOpenedConfigPage();
    const {
        currentMainFunctionsStateMemory,
        updateMainFunctionsStateMemory,
    } = useStore_MainFunctionsStateMemory();

    const { switches } = useMainFunction();
    const {
        currentMicThresholdCheckStatus,
        volumeCheckStop_Mic,
        currentSpeakerThresholdCheckStatus,
        volumeCheckStop_Speaker,
    } = useVolume();

    const memorizeLatestMainFunctionsState = () => {
        updateMainFunctionsStateMemory(Object.fromEntries(PAUSED.map(feature => [feature.id, switches[feature.id].current.data])));
    };

    const restoreMainFunctionState = () => {
        const resumed = PAUSED.filter(feature => currentMainFunctionsStateMemory.data[feature.id] === true);
        // First, set loading status all before waiting a backend process.
        for (const feature of resumed) switches[feature.id].pending();

        // Then, restore them.
        // The engine declines this resume if the user stopped the bundled ASR
        // server while settings were open: leaving settings must not start again
        // what they stopped. Mic input's resume is declined too when VRChat mute
        // sync was lost since Mic input was last turned on: the loss stopped it
        // (#1999). It answers "off" and the switch shows it.
        for (const feature of resumed) switches[feature.id].set(true, intentOf(feature, "settings_resume"));
    };

    useEffect(() => {
        if (currentIsOpenedConfigPage.data === true) { // When config page is opened.
            memorizeLatestMainFunctionsState();
            for (const feature of PAUSED) {
                if (switches[feature.id].current.data === true) switches[feature.id].set(false, intentOf(feature, "settings_pause"));
            }
        } else { // When config page is closed.
            if (currentMicThresholdCheckStatus.data === true) volumeCheckStop_Mic();
            if (currentSpeakerThresholdCheckStatus.data === true) volumeCheckStop_Speaker();
            restoreMainFunctionState();
        }
    }, [currentIsOpenedConfigPage.data]);
    return null;
};
