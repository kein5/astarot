import assert from "node:assert/strict";
import { test } from "vitest";
import { RECOMMENDED_ENGINE, RECOMMENDED_SERVER, RECOMMENDED_TRANSLATION, catalogRecommendations, listeningRecommendation,
    recognitionRecommendation, speechRecommendation, talkAiRecognitionRecommendation, translationCatalogRecommendation } from "./recommendedModels.ts";
import type { SetupCatalog } from "../setup/firstRunSetup.ts";
import { CORE_ANSWERS } from "../test/coreAnswers.ts";
import { recommendedRecognizer, setupSources } from "../setup/firstRunSetup.ts";
import { recommendedSpeech } from "../setup/setupChoices.ts";
import { DEFAULT_TRANSLATION_WEIGHT } from "../setup/translationSetup.ts";

// #1514: every recommendation is one the app already makes (the setup's), with why.

const asr = (id: string, recommended: string[], detects: boolean, extra: object = {}) => ({ id, target: "asr", name: `${id} · Q8_0`, total_bytes: 1,
    profile: { summary: id, languages: ["ja", "en", "ko"], recommended_for: recommended, memory_bytes: null, memory_measured_on: null, tier: null, cpu: "", gpu: "" },
    speech: { name: id, label: id, type: "q8_0", default: true, languages: detects ? ["ja", "en", "ko"] : ["ja"], detects }, ...extra });
const voice = (id: string, target: string, recommended: string[]) => ({ id, target, name: `${id} · F16`, total_bytes: 1,
    profile: { summary: id, languages: [], recommended_for: recommended, memory_bytes: null, memory_measured_on: null, tier: null, cpu: "", gpu: "" } });
const catalog = { catalog_version: "v1", models: [
    asr("reazon", ["ja"], false), asr("qwen", ["en", "ko"], true), asr("qwen-q4", [], true, { speech: { name: "qwen", label: "qwen", type: "q4_k", default: false, languages: ["ja", "en", "ko"], detects: true } }),
    voice("irodori", "japanese", ["ja"]), voice("qwen-tts", "multilingual", ["en", "de"]),
    { id: "m2m100-418m-onnx-int8", target: "translation", name: "M2M100 418M · int8", total_bytes: 1 },
] };

test("Mic input's model is the setup's, for the screen's language and the uses chosen, with why", () => {
    // Both inputs in a Japanese screen: speech.cpp's model for Japanese.
    assert.deepEqual(recognitionRecommendation(catalog, "ja-JP", null), { id: "reazon", reason: { kind: "language", language: "ja", screen: true } });
    assert.deepEqual(recognitionRecommendation(catalog, "en", ["translation"]), { id: "qwen", reason: { kind: "language", language: "en", screen: true } });
    // A language no model is recommended for falls back to English, and says so.
    assert.deepEqual(recognitionRecommendation(catalog, "fr", null), { id: "qwen", reason: { kind: "language", language: "en", screen: false } });
    // One input alone (Listening, with Silent): one model that tells the language; in Japanese
    // that is why.
    assert.deepEqual(recognitionRecommendation(catalog, "ja", ["nonverbal"]), { id: "qwen", reason: { kind: "detects", count: 3 } });
    assert.deepEqual(recognitionRecommendation(catalog, "en", ["nonverbal"]), { id: "qwen", reason: { kind: "language", language: "en", screen: true } });
    // A use that shows neither input (the voice changer) leaves both to the setup, as no use does.
    assert.deepEqual(recognitionRecommendation(catalog, "ja", ["voice_changer"]), recognitionRecommendation(catalog, "ja", null));
    // The same model the setup offers, for every language and use.
    for (const language of ["ja", "en", "fr", undefined]) {
        for (const presets of [null, ["translation"], ["voice_changer"], ["nonverbal"], ["accessibility"]]) {
            assert.equal(recognitionRecommendation(catalog, language, presets)?.id, recommendedRecognizer(catalog, language, setupSources(presets))?.id, `${language} ${presets}`);
        }
    }
    assert.equal(recognitionRecommendation(null, "ja", null), null);
    assert.equal(recognitionRecommendation({ models: [asr("plain", [], false)] }, "ja", null), null, "nothing recommended, nothing marked");
});

test("Listening's own model is the one that tells the language, only while Mic input's cannot and both inputs are in use", () => {
    assert.deepEqual(listeningRecommendation(catalog, "ja", null), { id: "qwen", reason: { kind: "detects", count: 3 } });
    assert.equal(listeningRecommendation(catalog, "en", null), null, "Mic input's model tells the language: it serves Listening");
    assert.equal(listeningRecommendation(catalog, "ja", ["nonverbal"]), null, "Listening alone uses one model");
    assert.equal(listeningRecommendation(catalog, "ja", ["accessibility"]), null, "Listening alone uses one model");
    assert.deepEqual(listeningRecommendation(catalog, "ja", ["voice_changer"]), listeningRecommendation(catalog, "ja", null),
        "a use that shows neither input leaves both to the setup");
});

// Decided on 2026-12-04 (PR #1800): the talk AI's proxy conversation, which hears through Listening's
// recognition, has a recognizer of its own recommended for the screen's language (the catalog's
// `talk_ai`, on the file the name fetches first). It is not one the setup or the inputs choose.
test("the proxy conversation's recognition model is the catalog's for the screen's language, and changes no other recommendation", () => {
    const dialogue = asr("dialogue", [], false, { profile: { summary: "dialogue", languages: ["ja"], recommended_for: [], talk_ai: ["ja"],
        memory_bytes: null, memory_measured_on: null, tier: null, cpu: "", gpu: "" } });
    const other = asr("dialogue-f16", [], false, { speech: { name: "dialogue", label: "dialogue", type: "f16", default: false, languages: ["ja"], detects: false } });
    const withTalk = { ...catalog, models: [...catalog.models, other, dialogue] };
    assert.deepEqual(talkAiRecognitionRecommendation(withTalk, "ja-JP"), { id: "dialogue", reason: { kind: "talk_ai" } });
    assert.equal(talkAiRecognitionRecommendation(withTalk, "en"), null, "none for the language: nothing marked");
    assert.equal(talkAiRecognitionRecommendation(catalog, "ja"), null, "an older core's answer has no talk_ai");
    assert.equal(talkAiRecognitionRecommendation(null, "ja"), null);
    // The setup's and the inputs' recommendations stay as they were.
    assert.deepEqual(catalogRecommendations(withTalk, "ja", null), catalogRecommendations(catalog, "ja", null));
    assert.deepEqual(recognitionRecommendation(withTalk, "ja", null), recognitionRecommendation(catalog, "ja", null));
    // The core's own catalog: Parakeet TDT-CTC 0.6B ja dialogue for Japanese, the file its name fetches first.
    const core = CORE_ANSWERS["/get/data/model_download_catalog"] as SetupCatalog;
    assert.deepEqual(talkAiRecognitionRecommendation(core, "ja"), { id: "parakeet-tdt-ctc-06b-ja-dialogue-q8", reason: { kind: "talk_ai" } });
    assert.equal(talkAiRecognitionRecommendation(core, "en"), null);
});

test("the text-to-speech model is the setup's for the screen's language, and the translation model is the built-in default", () => {
    assert.deepEqual(speechRecommendation(catalog, "ja"), { id: "irodori", reason: { kind: "language", language: "ja", screen: true } });
    assert.deepEqual(speechRecommendation(catalog, "de"), { id: "qwen-tts", reason: { kind: "language", language: "de", screen: true } });
    assert.deepEqual(speechRecommendation(catalog, "ko"), { id: "qwen-tts", reason: { kind: "language", language: "en", screen: false } });
    assert.equal(speechRecommendation(catalog, "ja")?.id, recommendedSpeech(catalog, "ja")?.id);
    assert.equal(speechRecommendation({ models: [voice("plain", "japanese", [])] }, "ja"), null, "the setup's fallback is not a recommendation");
    assert.deepEqual(RECOMMENDED_TRANSLATION, { id: DEFAULT_TRANSLATION_WEIGHT, reason: { kind: "built_in" } });
    assert.deepEqual(translationCatalogRecommendation(catalog), { id: "m2m100-418m-onnx-int8", reason: { kind: "built_in" } });
    assert.equal(translationCatalogRecommendation({ models: [] }), null);
    assert.deepEqual([RECOMMENDED_ENGINE, RECOMMENDED_SERVER], [{ id: "SpeechCpp", reason: { kind: "setup" } }, { id: "bundled", reason: { kind: "setup" } }]);
});

test("a catalog's recommended rows are found by id: the recognition models, the voice and the translation model", () => {
    const marks = catalogRecommendations(catalog, "ja", null);
    assert.deepEqual([...marks.keys()], ["reazon", "qwen", "irodori", "m2m100-418m-onnx-int8"]);
    assert.deepEqual(marks.get("qwen")?.reason, { kind: "detects", count: 3 });
    assert.equal(marks.has("qwen-q4"), false, "only the recommended file of a model");
    assert.deepEqual([...catalogRecommendations(catalog, "en", null).keys()], ["qwen", "qwen-tts", "m2m100-418m-onnx-int8"]);
    assert.equal(catalogRecommendations(undefined, "ja", null).size, 0);
});

// #517: a model recommended in place of speech.cpp's says why: its model card measured it more
// accurate than speech.cpp's, and, when it is larger, the GPU has room for it.
test("a model recommended in place of speech.cpp's says it was measured more accurate", async () => {
    const { CORE_ANSWERS } = await import("../test/coreAnswers.ts");
    const core = CORE_ANSWERS["/get/data/model_download_catalog"] as Parameters<typeof recognitionRecommendation>[0];
    const GiB = 1024 ** 3;
    const pc = { hardware: { phase: "ready" as const, measured_at_ms: 1, devices: [
        { name: "Vulkan0", description: "GPU", kind: "gpu" as const, memory_total: 12 * GiB, memory_free: 12 * GiB }] }, deviceMode: "auto" };
    assert.deepEqual(recognitionRecommendation(core, "ja", null), { id: "parakeet-tdt-ctc-06b-ja-q8", reason: { kind: "accuracy", model: "ReazonSpeech v2", gpu: false } });
    // Its dialogue fine-tune (decided on 2026-12-04, PR #1800) takes more memory on its card: with room on the GPU.
    assert.deepEqual(recognitionRecommendation(core, "ja", null, pc),
        { id: "parakeet-tdt-ctc-06b-ja-dialogue-q8", reason: { kind: "accuracy", model: "ReazonSpeech v2", gpu: true } });
    assert.deepEqual(recognitionRecommendation(core, "ja", ["nonverbal"], pc), { id: "qwen3-asr-17b-q8", reason: { kind: "accuracy", model: "Qwen3-ASR 0.6B", gpu: true } });
    // Without room for it, speech.cpp's own, for telling the language.
    assert.deepEqual(recognitionRecommendation(core, "ja", ["nonverbal"]), { id: "qwen3-asr-06b-q8", reason: { kind: "detects", count: 30 } });
    assert.deepEqual(listeningRecommendation(core, "ja", null, pc), { id: "qwen3-asr-17b-q8", reason: { kind: "accuracy", model: "Qwen3-ASR 0.6B", gpu: true } });
    assert.deepEqual(listeningRecommendation(core, "ja", null), { id: "qwen3-asr-06b-q8", reason: { kind: "detects", count: 30 } });
    // The catalog's marks are the same models.
    const marked = catalogRecommendations(core, "ja", null, pc);
    assert.deepEqual(marked.get("parakeet-tdt-ctc-06b-ja-dialogue-q8")?.reason, { kind: "accuracy", model: "ReazonSpeech v2", gpu: true });
    assert.equal(marked.has("parakeet-tdt-ctc-06b-ja-q8"), false);
    assert.equal(marked.get("qwen3-asr-17b-q8")?.reason.kind, "accuracy");
    assert.equal(marked.has("reazonspeech-v2-q8"), false);
});
