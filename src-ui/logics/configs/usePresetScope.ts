// What the settings pages show for the usage presets picked (#1571): the pure scope
// (presetSurfaces.ts, presetScope) over the saved purposes and environment and the switches that
// are on. It reads only; nothing here changes a setting.
//
// Tests that load a page get EVERYTHING_SCOPE unless they give their own (logics/test/hookHarness.ts),
// so a page draws whole, as with "Everything" picked.

import { useAtomValue } from "jotai";
import { Atom_SwitchStates } from "@store";
import { useSettingValue } from "./config_page_setter/ui_config_setter";
import { rvcSwitchAtom } from "../voice/useVoiceControls.ts";
import { pickedEnvironment, pickedPresets } from "./usagePresets.ts";
import { presetScope } from "./presetSurfaces.ts";
import type { PresetScope } from "./presetSurfaces.ts";

export const usePresetScope = (): PresetScope => {
    const presets = useSettingValue("UsagePresets").data;
    const environment = useSettingValue("UsageEnvironment").data;
    // The main switches the core turns, by the catalog's id (store.ts, #1580).
    const switches = useAtomValue(Atom_SwitchStates);
    const rvc = useAtomValue(rvcSwitchAtom);
    const smallLog = useSettingValue("IsEnabledOverlaySmallLog").data;
    const largeLog = useSettingValue("IsEnabledOverlayLargeLog").data;
    const desktop = useSettingValue("IsEnabledOverlayDesktop").data;
    const hexagram = useSettingValue("TrayCompanionHexagram").data;
    return presetScope(pickedPresets(presets), pickedEnvironment(environment), {
        transcriptionSend: switches.transcription_send.data, transcriptionReceive: switches.transcription_receive.data,
        rvc: rvc.on || rvc.pending, smallLog, largeLog, desktop, hexagram,
    });
};
