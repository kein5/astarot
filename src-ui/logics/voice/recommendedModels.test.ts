import assert from "node:assert/strict";
import { test } from "vitest";
import { RECOMMENDED_ENGINE, RECOMMENDED_SERVER, RECOMMENDED_TRANSLATION, catalogRecommendations, listeningRecommendation,
    recognitionRecommendation, speechRecommendation, talkAiRecognitionRecommendation, translationCatalogRecommendation } from "./recommendedModels.ts";
import { CORE_SETUP_CATALOG } from "../test/coreAnswers.ts";
import { planModels, recommendedRecognizer, setupPlan, setupSources } from "../setup/firstRunSetup.ts";
import { recommendedSpeech } from "../setup/setupChoices.ts";
import { requiredMemory } from "./modelHardwareWarning.ts";
import { DEFAULT_TRANSLATION_WEIGHT, translationEntry } from "../setup/translationSetup.ts";
import { USAGE_PRESET_IDS } from "../configs/usagePresets.ts";
import { restrictionsOf } from "./modelRestrictions.ts";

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
    const core = CORE_SETUP_CATALOG;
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
test("a model recommended in place of speech.cpp's says it was measured more accurate", () => {
    const core = CORE_SETUP_CATALOG;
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

// Decided on 2026-12-11 in PR #2135: in a Japanese screen, Irodori-TTS v5 Small MF is recommended in
// place of v4.1 Small MF, which speech.cpp's own measurements heard with more mistakes, where the
// voice's GPU has room for it beside the recognition models recommended for the uses: each with the
// 25% allowance, and VRChat's 4 GiB kept back once, as safe mode adds them up.
test("a voice heard with fewer mistakes is recommended where the GPU has room for it beside the recognition models", () => {
    const core = CORE_SETUP_CATALOG;
    const GiB = 1024 ** 3;
    const memory = (id: string) => requiredMemory(core?.models?.find(entry => entry.id === id) ?? {}) ?? NaN;
    const gpu = (total: number, kind: "gpu" | "igpu" = "gpu", deviceMode = "auto") => ({ hardware: { phase: "ready" as const, measured_at_ms: 1,
        devices: [{ name: "Vulkan0", description: "GPU", kind, memory_total: total, memory_free: total }] }, deviceMode });
    // Both inputs: Parakeet TDT-CTC 0.6B ja dialogue for Mic input and Qwen3-ASR 1.7B for Listening,
    // which fit first, then the voice; about 12.4 GB with the GPU measurements of v5 Small MF.
    const both = Math.ceil((memory("parakeet-tdt-ctc-06b-ja-dialogue-q8") + memory("qwen3-asr-17b-q8") + memory("irodori-v5-mf-q8")) * 1.25 + 4 * GiB);
    const voice = (presets: unknown, pc: object) => recommendedSpeech(core, "ja", presets, pc)?.id;
    assert.equal(voice(null, gpu(both)), "irodori-v5-mf-q8", "exactly enough");
    assert.equal(voice(null, gpu(16 * GiB)), "irodori-v5-mf-q8");
    assert.equal(voice(null, gpu(both - 1)), "irodori-v41-f16");
    // Listening alone: Qwen3-ASR 1.7B, one model, beside it.
    const one = Math.ceil((memory("qwen3-asr-17b-q8") + memory("irodori-v5-mf-q8")) * 1.25 + 4 * GiB);
    assert.equal(voice(["nonverbal"], gpu(one)), "irodori-v5-mf-q8");
    assert.equal(voice(["nonverbal"], gpu(one - 1)), "irodori-v41-f16");
    // Not known to have room: the PC not read yet, no separate GPU, or the voice set to the CPU.
    for (const pc of [{}, gpu(24 * GiB, "igpu"), gpu(24 * GiB, "gpu", "cpu")]) assert.equal(voice(null, pc), "irodori-v41-f16");
    // The reason names the voice it stands in for; the catalog marks the same one.
    assert.deepEqual(speechRecommendation(core, "ja", null, gpu(16 * GiB)),
        { id: "irodori-v5-mf-q8", reason: { kind: "voice_accuracy", model: "Irodori-TTS v4.1 Small MF", gpu: true } });
    assert.deepEqual(speechRecommendation(core, "ja", null), { id: "irodori-v41-f16", reason: { kind: "language", language: "ja", screen: true } });
    const marked = catalogRecommendations(core, "ja", null, gpu(16 * GiB));
    assert.equal(marked.get("irodori-v5-mf-q8")?.reason.kind, "voice_accuracy");
    assert.equal(marked.has("irodori-v41-f16"), false);
    // The other languages' voice has none measured more accurate.
    assert.equal(recommendedSpeech(core, "en", null, gpu(96 * GiB))?.id, recommendedSpeech(core, "en")?.id);
    // An older core's answer names no voice in its profiles: the voice suggested stays.
    const older = { ...core, models: (core?.models ?? []).map(entry => entry.profile ? { ...entry, profile: { ...entry.profile, name: undefined } } : entry) };
    assert.equal(recommendedSpeech(older, "ja", null, gpu(96 * GiB))?.id, "irodori-v41-f16");
});

// CT-11 (docs/spec/contracts.md): no model under a restricted license is made the default. Every
// model the app picks or recommends on its own (the setup's plan, the catalogs' marks, the talk
// AI's recognizer, the voice and the translation model) in the core's own catalog, for every
// language the catalog recommends a model for, every use and a PC with or without a large GPU,
// carries no restriction the user must acknowledge, and its license is one that allows any use.
// A new license here is a decision about the license, not a test to update.
const UNRESTRICTED = new Set(["MIT", "Apache-2.0", "MIT + Apache-2.0", "CC BY 4.0"]);
test("every model the app picks or recommends by itself is under a license that allows any use", () => {
    const core = CORE_SETUP_CATALOG;
    const rows = new Map((core?.models ?? []).map(entry => [entry.id, entry]));
    const languages = new Set<string | undefined>(["ja", "en", "xx", undefined]);
    for (const entry of core?.models ?? []) for (const code of [...entry.profile?.recommended_for ?? [], ...entry.profile?.talk_ai ?? []]) languages.add(code);
    const GiB = 1024 ** 3;
    const pcs = [{}, { hardware: { phase: "ready" as const, measured_at_ms: 1, devices: [
        { name: "Vulkan0", description: "GPU", kind: "gpu" as const, memory_total: 96 * GiB, memory_free: 96 * GiB }] }, deviceMode: "auto" }];
    const picked = new Map<string, string>();
    const pick = (entry: { id: string } | null | undefined, why: string) => { if (entry && !picked.has(entry.id)) picked.set(entry.id, why); };
    for (const language of languages) {
        pick(talkAiRecognitionRecommendation(core, language), `the talk AI's recognizer for ${language}`);
        pick(recommendedSpeech(core, language), `the voice for ${language}`);
        for (const presets of [null, ...USAGE_PRESET_IDS.map(id => [id])]) {
            for (const pc of pcs) {
                const where = `${language} ${presets} ${Object.keys(pc).length ? "large GPU" : "no GPU known"}`;
                for (const id of catalogRecommendations(core, language, presets, pc).keys()) pick({ id }, `marked for ${where}`);
                const plan = setupPlan({ catalog: core, language, engine: null, server: null, paths: {}, sources: setupSources(presets), pc });
                for (const entry of planModels(plan)) pick(entry, `the setup's plan for ${where}`);
            }
        }
    }
    pick(translationEntry(core, DEFAULT_TRANSLATION_WEIGHT), "the built-in translation model");
    // Each kind of default is there, so a pick that stopped finding anything fails here.
    const targets = new Set([...picked.keys()].map(id => rows.get(id)?.target));
    for (const target of ["asr", "vad", "japanese", "multilingual", "translation"]) assert.ok(targets.has(target), `no ${target} model picked`);
    for (const [id, why] of picked) {
        const row = rows.get(id);
        assert.ok(row, `${id} (${why}) is not in the core's catalog`);
        assert.deepEqual(restrictionsOf(row), [], `${id} (${why}) carries restrictions`);
        assert.ok(UNRESTRICTED.has(String(row.license)), `${id} (${why}) is under ${row.license}`);
    }
});
