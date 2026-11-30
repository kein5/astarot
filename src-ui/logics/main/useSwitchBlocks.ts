import { getDefaultStore } from "jotai";
import { updateStore_SwitchBlocks, useStore_SwitchBlocks } from "@store";
import { switchBlocksOf } from "./switchBlocks.ts";
import type { FeatureReadiness, SwitchBlockAction } from "./switchBlocks.ts";
import { registerReceivers } from "../state/domainReceivers.ts";
import { registerDomainLifecycle } from "../state/domainLifecycle.ts";
import { useTranslationSetup } from "../translation/useTranslationSetup";
import { OCR_MODELS_SETTING_ID } from "../ocr/useOcrSetup";
import { useOpenSettings } from "../common/useOpenSettings";
import { useFirstRunSetup } from "../setup/useFirstRunSetup";

// Where the TTS page shows the models of the voices on this PC (VoiceSettings.tsx, #1314).
export const TTS_MODELS_SETTING_ID = "local_section";

// Why each main switch cannot be turned on yet, as the core answers it and sends it again when it
// changes (/get/data/feature_readiness, #1333), kept in the SwitchBlocks atom. The main window's
// switches and the VR panel's launcher both read that atom, so the two never disagree. The core
// follows the settings, the downloads and the files as they change, so a switch comes back as soon
// as what it needs is there.
const readiness = {
    updateFeatureReadiness: (answer: FeatureReadiness) => { updateStore_SwitchBlocks(switchBlocksOf(answer)); },
};
registerReceivers(getDefaultStore(), "switchBlocks", { "/get/data/feature_readiness": readiness.updateFeatureReadiness });
// Nothing is blocked while no core answers: a switch then says the core is gone instead.
registerDomainLifecycle(getDefaultStore(), "switchBlocks", { backendStopped: () => { updateStore_SwitchBlocks({}); } });

// The main window's switches: the blocks, and how to start providing what is missing. The
// translation model opens its review (provider, license, size, consent), the speech recognition
// models the first-run setup (the models, their size, consent; #1225), the chat reading models
// their section of the settings (as the dialog shown when chat reading is turned on without them
// does), everything else its settings page. Nothing here downloads or turns a switch on.
export const useSwitchBlocks = () => {
    const { currentSwitchBlocks } = useStore_SwitchBlocks();
    const openSettings = useOpenSettings();
    const translationSetup = useTranslationSetup();
    const { openSetup } = useFirstRunSetup();
    const prepare = (action: SwitchBlockAction | null | undefined) => {
        if (!action) return;
        if (action === "translation") return translationSetup.open(false);
        if (action === "recognition_setup") return openSetup();
        if (action === "translator") return translationSetup.chooseTranslator();
        if (action === "tts_models") return openSettings({ page: "tts", target: TTS_MODELS_SETTING_ID });
        openSettings(action === "ocr_models" ? { page: "ocr", target: OCR_MODELS_SETTING_ID } : { page: action });
    };
    return { blocks: currentSwitchBlocks.data ?? {}, prepare };
};
