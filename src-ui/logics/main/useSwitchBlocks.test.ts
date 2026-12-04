import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeStore } from "../test/bridgeHarness.ts";
import { loadModule } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import { allDomainLifecycles } from "../state/domainLifecycle.ts";
import { switchBlocksOf } from "./switchBlocks.ts";
import type { FeatureReadiness } from "./switchBlocks.ts";

const ENDPOINT = "/get/data/feature_readiness";
const READY = { ready: true } as const;
const readiness = (values: Partial<FeatureReadiness> = {}): FeatureReadiness => ({
    translation: READY, transcription_send: READY, transcription_receive: READY, ocr: READY, tts: READY, rvc: READY, ...values,
});

const load = async () => {
    const { runtime, stores } = await loadBridgeStore();
    const calls: unknown[] = [];
    const subject = await loadModule<typeof import("./useSwitchBlocks.ts")>(new URL("./useSwitchBlocks.ts", import.meta.url), runtime, {
        "@store": { ...stores,
            useStore_IsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: (value: unknown) => calls.push(["opened", value]) }),
            useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (value: unknown) => calls.push(["tab", value]) }) },
        "./switchBlocks.ts": { switchBlocksOf },
        "../translation/useTranslationSetup": { useTranslationSetup: () => ({ open: (resume: unknown) => calls.push(["review", resume]),
            chooseTranslator: () => calls.push("translators") }) },
        "../ocr/useOcrSetup": { OCR_MODELS_SETTING_ID: "ocr_models", focusOcrModels: () => calls.push("focus") },
        "../setup/useFirstRunSetup": { useFirstRunSetup: () => ({ openSetup: () => calls.push("setup") }) },
    });
    const receive = (value: FeatureReadiness) => receiverOf(runtime.store, ENDPOINT)?.receive(value, ENDPOINT);
    const blocks = () => runtime.store.get(stores.Atom_SwitchBlocks).data;
    return { runtime, subject, calls, receive, blocks, read: () => runtime.render(subject.useSwitchBlocks) };
};

// #1333: the core answers why each main switch cannot be turned on yet, at start-up and again when it
// changes; the blocks follow it without a restart.
test("the blocks follow the core's answer as it is sent again", async () => {
    const s = await load();
    assert.deepEqual(s.blocks(), {});
    s.receive(readiness({ ocr: { ready: false, reason: "ocr_models", action: "ocr_models" } }));
    assert.deepEqual(s.blocks(), { ocr: { reason: "ocr_models", action: "ocr_models" } });
    assert.deepEqual(s.read().blocks.ocr, { reason: "ocr_models", action: "ocr_models" });
    s.receive(readiness({ tts: { ready: false, reason: "tts_source", action: "tts" } }));
    assert.deepEqual(s.blocks(), { tts: { reason: "tts_source", action: "tts" } });
    s.receive(readiness());
    assert.deepEqual(s.read().blocks, {});
});

test("nothing is blocked once the core has stopped", async () => {
    const s = await load();
    s.receive(readiness({ rvc: { ready: false, reason: "rvc_model", action: "rvc" } }));
    allDomainLifecycles(s.runtime.store).get("switchBlocks")?.backendStopped?.();
    assert.deepEqual(s.blocks(), {});
});

test("each action opens its place and never downloads or turns a switch on", async () => {
    const s = await load();
    const { prepare } = s.read();
    prepare("translation");
    prepare("ocr_models");
    prepare("transcription");
    // The speech recognition models: the setup, which reviews them before anything is downloaded (#1225).
    prepare("recognition_setup");
    prepare("translator");
    prepare(null);
    assert.deepEqual(s.calls, [["review", false], ["tab", "ocr"], ["opened", true], "focus",
        ["tab", "transcription"], ["opened", true], "setup", "translators"]);
    // The text to speech models: the TTS page, at its models (#1314, M-2).
    s.calls.length = 0;
    prepare("tts_models");
    assert.deepEqual(s.calls.slice(0, 2), [["tab", "tts"], ["opened", true]]);
});
