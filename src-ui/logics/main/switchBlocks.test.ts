import assert from "node:assert/strict";
import { test } from "vitest";
import { activeSwitchBlock, switchBlocksOf } from "./switchBlocks.ts";
import type { FeatureReadiness, SwitchBlocks, SwitchReadiness } from "./switchBlocks.ts";
import { decodeAnswer } from "../ipc/codecs/index.ts";
import { CORE_ANSWERS } from "../test/coreAnswers.ts";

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
