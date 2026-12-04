import { FEATURE_SWITCH_IDS } from "../catalog/index.ts";
import type { FeatureSwitchId } from "../catalog/index.ts";

export type SwitchBlockId = FeatureSwitchId;

export const SWITCH_BLOCK_REASONS = Object.freeze(["translation_model", "translation_unavailable", "translation_downloading", "asr_models",
    "ocr_language", "ocr_models", "tts_source", "tts_output_device", "tts_model", "rvc_model", "rvc_output_device", "rvc_route"] as const);
export type SwitchBlockReason = (typeof SWITCH_BLOCK_REASONS)[number];

// "translator" opens the translator list in the sidebar. "translation" opens the translation
// model's review. "recognition_setup" opens the first-run setup, which shows the recommended speech
// recognition models and their size and downloads them after consent (#1225). "ocr_models" and
// "tts_models" open their page at its models (#1314, M-2). The others are settings pages.
export const SWITCH_BLOCK_ACTIONS = Object.freeze(["translation", "translator", "transcription", "recognition_setup", "ocr", "ocr_models",
    "tts", "tts_models", "rvc", "device"] as const);
export type SwitchBlockAction = (typeof SWITCH_BLOCK_ACTIONS)[number];

export interface SwitchBlock {
    reason: SwitchBlockReason;
    action: SwitchBlockAction | null;
    // Every requirement that is missing when more than one is (#1314, M-2: text to speech); `reason`
    // is the first of them, and `action` leads to it.
    missing?: readonly SwitchBlockReason[];
}

export type SwitchBlocks = Partial<Record<SwitchBlockId, SwitchBlock>>;

// One switch of /get/data/feature_readiness (ipc/codecs/featureReadiness.ts).
export type SwitchReadiness = { ready: true } | { ready: false; reason: SwitchBlockReason; action: SwitchBlockAction | null; missing?: readonly SwitchBlockReason[] };
export type FeatureReadiness = Readonly<Record<SwitchBlockId, SwitchReadiness>>;

// A switch's state as the store holds it.
export interface SwitchStatus {
    data?: unknown;
    state?: unknown;
}

// Why each main switch cannot be turned on yet, as the core answers it (#1333): the core reads the
// setup the selected engines need (the translation model, the speech recognition models), the chat
// reading models of the selected language, the saved speech settings and the saved direct voice
// settings, and sends the answer again whenever it changes
// (native/core/src/controller/readiness.rs). Each block names its reason and the place that provides
// it (`action`; null when there is nothing to do but wait).
//
// Only what is known blocks a switch: the core blocks nothing it does not know, and before its
// first answer nothing is blocked, so a switch that could start is never greyed out. The switch's
// own error and the setup dialogs still answer anything the answer does not see.
export const switchBlocksOf = (readiness: FeatureReadiness): SwitchBlocks => {
    const blocks: SwitchBlocks = {};
    for (const id of FEATURE_SWITCH_IDS) {
        const switchReadiness = readiness[id];
        if (switchReadiness.ready) continue;
        const { reason, action, missing } = switchReadiness;
        blocks[id] = { reason, action, ...(missing && missing.length > 1 && { missing }) };
    }
    return blocks;
};

// The block a switch shows now. A switch that is off and waits for nothing stays off while its
// setup is missing. One that is on, or on its way, stays as it is so it can be turned off; losing
// the setup afterwards is told by the switch's own error. The main window and the VR panel both
// decide with this.
export const activeSwitchBlock = (blocks: Readonly<Record<string, SwitchBlock | undefined>> | null | undefined,
    id: string, status: SwitchStatus | null | undefined): SwitchBlock | undefined =>
    status?.data !== true && status?.state !== "pending" ? blocks?.[id] : undefined;
