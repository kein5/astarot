import type { TFunction } from "i18next";
import { FEATURE_SWITCH_IDS } from "../catalog/index.ts";
import { formatBytes } from "../flow/gpuMemory.ts";
import type { FeatureSwitchId } from "../catalog/index.ts";

export type SwitchBlockId = FeatureSwitchId;

export const SWITCH_BLOCK_REASONS = Object.freeze(["translation_model", "translation_unavailable", "translation_downloading", "asr_models",
    "ocr_language", "ocr_models", "tts_source", "tts_output_device", "tts_model", "rvc_model", "rvc_output_device", "rvc_route", "resource_budget"] as const);
export type SwitchBlockReason = (typeof SWITCH_BLOCK_REASONS)[number];

// "translator" opens the translator list in the sidebar. "translation" opens the translation
// model's review. "recognition_setup" opens the first-run setup, which shows the recommended speech
// recognition models and their size and downloads them after consent (#1225). "ocr_models" and
// "tts_models" open their page at its models (#1314, M-2). The others are settings pages:
// "advanced_settings" is the page with safe mode (#1971).
export const SWITCH_BLOCK_ACTIONS = Object.freeze(["translation", "translator", "transcription", "recognition_setup", "ocr", "ocr_models",
    "tts", "tts_models", "rvc", "device", "advanced_settings"] as const);
export type SwitchBlockAction = (typeof SWITCH_BLOCK_ACTIONS)[number];

export interface SwitchBlock {
    reason: SwitchBlockReason;
    action: SwitchBlockAction | null;
    // Every requirement that is missing when more than one is (#1314, M-2: text to speech); `reason`
    // is the first of them, and `action` leads to it.
    missing?: readonly SwitchBlockReason[];
    // Safe mode's hold (#1971, reason "resource_budget"): the memory, the total the switches are
    // predicted to use with this one on, and the line it would pass.
    budget?: ResourceBudget;
}

export const BUDGET_RESOURCES = Object.freeze(["vram", "ram"] as const);
export interface ResourceBudget {
    resource: (typeof BUDGET_RESOURCES)[number];
    predicted_bytes: number;
    limit_bytes: number;
}

export type SwitchBlocks = Partial<Record<SwitchBlockId, SwitchBlock>>;

// One switch of /get/data/feature_readiness (ipc/codecs/featureReadiness.ts).
export type SwitchReadiness = { ready: true }
    | { ready: false; reason: SwitchBlockReason; action: SwitchBlockAction | null; missing?: readonly SwitchBlockReason[]; budget?: ResourceBudget };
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
        const { reason, action, missing, budget } = switchReadiness;
        blocks[id] = { reason, action, ...(missing && missing.length > 1 && { missing }), ...(budget && { budget }) };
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

// Why a switch cannot be turned on yet, in words: its reason, or everything it misses when more
// than one thing is (#1314, M-2), named in the order the settings page shows them. Safe mode's hold
// says which memory would run short, the predicted total and the limit (#1971). The main window's
// switches and the tray's refusals word a block with this.
export const switchBlockText = (block: SwitchBlock, t: TFunction): string => block.missing && block.missing.length > 1
    // Only text to speech lists what it misses.
    ? t("main_page.switch_blocked.tts_missing", {
        items: block.missing.map(reason => t(`main_page.switch_blocked_items.${reason}`)).join(t("main_page.switch_blocked_items.separator")) })
    : block.reason === "resource_budget" && block.budget
        ? t(`main_page.switch_blocked.resource_budget_${block.budget.resource}`, {
            predicted: formatBytes(block.budget.predicted_bytes), limit: formatBytes(block.budget.limit_bytes) })
        : t(`main_page.switch_blocked.${block.reason}`);