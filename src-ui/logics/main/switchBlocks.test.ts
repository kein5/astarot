import assert from "node:assert/strict";
import { test } from "vitest";
import { activeSwitchBlock, switchBlockText, switchBlocksOf } from "./switchBlocks.ts";
import type { FeatureReadiness, SwitchBlocks, SwitchReadiness } from "./switchBlocks.ts";
import { decodeAnswer } from "../ipc/codecs/index.ts";
import { CORE_ANSWERS } from "../test/coreAnswers.ts";
import { localeAt, readLocale } from "../test/locales.ts";
import { unchecked } from "../test/hookHarness.ts";
import { featureReadiness } from "../ipc/codecs/featureReadiness.ts";

// The blocks the main switches show are the core's answer (/get/data/feature_readiness, #1333); the
// rule itself is the core's (native/core/src/controller/readiness.rs, with its tests). Here: how the
// UI reads the answer, and which block a switch shows now.

const READY: SwitchReadiness = { ready: true };
const answer = (values: Partial<Record<keyof FeatureReadiness, SwitchReadiness>> = {}): FeatureReadiness => ({
    translation: READY, transcription_send: READY, transcription_receive: READY, ocr: READY, tts: READY, rvc: READY, ...values,
});

test("a switch the core finds ready blocks nothing", () => {
    assert.deepEqual(switchBlocksOf(answer()), {});
});

test("each held-off switch keeps its reason and where it is provided", () => {
    const blocks = switchBlocksOf(answer({
        translation: { ready: false, reason: "translation_downloading", action: null },
        transcription_send: { ready: false, reason: "asr_models", action: "recognition_setup" },
        transcription_receive: { ready: false, reason: "asr_models", action: "recognition_setup" },
        ocr: { ready: false, reason: "ocr_models", action: "ocr_models" },
        rvc: { ready: false, reason: "rvc_route", action: "device" },
    }));
    assert.deepEqual(blocks, {
        translation: { reason: "translation_downloading", action: null },
        transcription_send: { reason: "asr_models", action: "recognition_setup" },
        transcription_receive: { reason: "asr_models", action: "recognition_setup" },
        ocr: { reason: "ocr_models", action: "ocr_models" },
        rvc: { reason: "rvc_route", action: "device" },
    });
});

// #1314 (M-2): text to speech names everything it misses at once, and leads to the first.
test("text to speech keeps the list of what it misses when more than one thing is", () => {
    const all = switchBlocksOf(answer({ tts: { ready: false, reason: "tts_source", action: "tts", missing: ["tts_source", "tts_output_device", "tts_model"] } }));
    assert.deepEqual(all.tts, { reason: "tts_source", action: "tts", missing: ["tts_source", "tts_output_device", "tts_model"] });
    const one = switchBlocksOf(answer({ tts: { ready: false, reason: "tts_model", action: "tts_models", missing: ["tts_model"] } }));
    assert.deepEqual(one.tts, { reason: "tts_model", action: "tts_models" });
});

test("the core's answer on a fresh configuration is read as the switches show it", () => {
    const decoded = decodeAnswer("/get/data/feature_readiness", CORE_ANSWERS["/get/data/feature_readiness"]);
    assert.ok(decoded.ok, decoded.ok ? "" : decoded.error);
    const blocks = switchBlocksOf(decoded.value as FeatureReadiness);
    // A new install has no translation model, no chat reading model, nothing to read aloud with no
    // output device and no voice, and no voice changer model; speech recognition works out its own.
    assert.deepEqual(Object.keys(blocks), ["translation", "ocr", "tts", "rvc"]);
    assert.deepEqual(blocks.tts?.missing, ["tts_source", "tts_output_device", "tts_model"]);
});

test("an answer the switches could not read is refused", () => {
    const broken: [unknown, string][] = [
        [{ ...answer(), tts: { ready: false, reason: "tts_voice", action: "tts" } }, "answer.tts.reason is not a reason a switch is held off for"],
        [{ ...answer(), ocr: { ready: false, reason: "ocr_models", action: "ocr_page" } }, "answer.ocr.action is not a place that provides what a switch needs"],
        [{ ...answer(), tts: { ready: false, reason: "tts_source", action: "tts", missing: ["tts_source", 1] } }, "answer.tts.missing[1] is not a reason a switch is held off for"],
        [{ ...answer(), rvc: { ready: "no" } }, "answer.rvc.ready is not true or false"],
        [{ translation: READY }, "answer.transcription_send is not an object"],
        [{ ...answer(), rvc: { ready: false, reason: "resource_budget", action: "advanced_settings", budget: { resource: "gpu", predicted_bytes: 1, limit_bytes: 0 } } },
            "answer.rvc.budget.resource is not a memory safe mode watches"],
        [{ ...answer(), rvc: { ready: false, reason: "resource_budget", action: "advanced_settings", budget: { resource: "vram", predicted_bytes: -1, limit_bytes: 0 } } },
            "answer.rvc.budget.predicted_bytes is not a number of bytes"],
    ];
    for (const [value, error] of broken) assert.deepEqual(decodeAnswer("/get/data/feature_readiness", value), { ok: false, error });
    assert.equal(decodeAnswer("/get/data/feature_readiness", null).ok, false);
});

test("only a switch that is off and waits for nothing is held off", () => {
    const blocks: SwitchBlocks = { ocr: { reason: "ocr_models", action: "ocr_models" } };
    assert.deepEqual(activeSwitchBlock(blocks, "ocr", { state: "ok", data: false }), blocks.ocr);
    assert.equal(activeSwitchBlock(blocks, "ocr", { state: "ok", data: true }), undefined);
    assert.equal(activeSwitchBlock(blocks, "ocr", { state: "pending", data: false }), undefined);
    assert.equal(activeSwitchBlock(blocks, "translation", { state: "ok", data: false }), undefined);
    assert.equal(activeSwitchBlock(undefined, "ocr", { state: "ok", data: false }), undefined);
});

// #1971: safe mode holds a switch whose predicted memory would pass the limit. The answer carries the
// memory, the predicted total and the limit; the switch says them in sizes as the flow panel writes
// them, and leads to the advanced settings, where safe mode is.
test("safe mode's hold keeps the memory, the predicted total and the limit, and says them", () => {
    const GB = 1024 ** 3;
    const budget = { resource: "vram", predicted_bytes: 5.5 * GB, limit_bytes: 5 * GB } as const;
    // The codec of the answer, which gives the readiness its type once it has checked it.
    const decoded = featureReadiness.decode(answer({ rvc: { ready: false, reason: "resource_budget", action: "advanced_settings", budget } }));
    assert.ok(decoded.ok, decoded.ok ? "" : decoded.error);
    const blocks = switchBlocksOf(decoded.value);
    assert.deepEqual(blocks.rvc, { reason: "resource_budget", action: "advanced_settings", budget });
    const said: [string, Record<string, unknown> | undefined][] = [];
    // Test data: a stand-in with only what the wording calls (the key and its values), recorded.
    const t = unchecked<Parameters<typeof switchBlockText>[1]>((key: string, values?: Record<string, unknown>) => { said.push([key, values]); return key; });
    const held = blocks.rvc;
    assert.ok(held);
    switchBlockText(held, t);
    switchBlockText({ ...held, budget: { ...budget, resource: "ram", limit_bytes: 512 * 1024 ** 2 } }, t);
    switchBlockText({ reason: "resource_budget", action: "advanced_settings" }, t);
    assert.deepEqual(said, [
        ["main_page.switch_blocked.resource_budget_vram", { predicted: "5.5 GB", limit: "5.0 GB" }],
        ["main_page.switch_blocked.resource_budget_ram", { predicted: "5.5 GB", limit: "512 MB" }],
        ["main_page.switch_blocked.resource_budget", undefined],
    ]);
    // Each text is there in both languages, with the sizes it names.
    for (const language of ["en", "ja"]) {
        const tree = readLocale(language);
        for (const key of ["resource_budget", "resource_budget_vram", "resource_budget_ram"]) {
            const text = localeAt(tree, `main_page.switch_blocked.${key}`);
            assert.equal(typeof text, "string", `${language}: ${key}`);
            if (key !== "resource_budget") assert.match(String(text), /\{\{predicted\}\}[\s\S]*\{\{limit\}\}/, `${language}: ${key}`);
        }
    }
});