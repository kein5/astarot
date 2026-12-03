import assert from "node:assert/strict";
import { test } from "vitest";
import { recommendedListening, recommendedRecognizer, setupPlan, strongestRecognizer } from "./firstRunSetup.ts";
import type { RecognizerFit, SetupCatalog } from "./firstRunSetup.ts";
import { CORE_ANSWERS } from "../test/coreAnswers.ts";
import type { HardwareDevice, HardwareState } from "../voice/modelHardwareAdvice.ts";

// #517: the setup recommends the most accurate recognition model the PC can use, of those the
// catalog's model cards measured more accurate than the one speech.cpp suggests. The catalog is the
// core's own (core_payloads.json), so the reviewed list and the measured memory are the real ones.
const catalog = CORE_ANSWERS["/get/data/model_download_catalog"] as SetupCatalog;
const GB = 1000 ** 3, GiB = 1024 ** 3;
const ready = (devices: HardwareDevice[]): HardwareState => ({ phase: "ready", measured_at_ms: 1, devices });
const gpu = (total: number, kind: HardwareDevice["kind"] = "gpu"): HardwareDevice =>
    ({ name: "Vulkan0", description: "GPU", kind, memory_total: total, memory_free: total });
const cpu: HardwareDevice = { name: "CPU", description: "CPU", kind: "cpu", memory_total: 32 * GiB, memory_free: 16 * GiB };
const pcWith = (devices: HardwareDevice[], deviceMode = "auto"): RecognizerFit => ({ hardware: ready(devices), deviceMode });
const MIC_ONLY = { mic: true, speaker: false };
const id = (entry: { id: string } | null) => entry?.id ?? null;

test("for Japanese, the most accurate model is recommended where the engine's GPU has room for it, and the one no heavier elsewhere", () => {
    // ReazonSpeech v2 is speech.cpp's for Japanese. Parakeet TDT-CTC 0.6B ja made fewer mistakes on
    // its card's test set and takes no more memory, so no GPU is needed for it, on any PC.
    for (const pc of [{}, pcWith([cpu]), pcWith([cpu, gpu(4 * GiB)]), pcWith([cpu, gpu(16 * GiB, "igpu")]), pcWith([cpu, gpu(24 * GiB)], "cpu")]) {
        assert.equal(id(recommendedRecognizer(catalog, "ja", undefined, pc)), "parakeet-tdt-ctc-06b-ja-q8");
    }
    // Its dialogue fine-tune made fewer mistakes still (decided on 2026-12-04, PR #1800), but its
    // card measured 0.76 GiB, more than ReazonSpeech v2's 0.79 GB: it is recommended where the
    // engine's GPU has room for it, with the 25% allowance and VRChat's 4 GiB, about 4.95 GiB.
    assert.equal(id(recommendedRecognizer(catalog, "ja", undefined, pcWith([cpu, gpu(4.9 * GiB)]))), "parakeet-tdt-ctc-06b-ja-q8");
    for (const total of [Math.ceil(0.76 * GiB * 1.25 + 4 * GiB), 6 * GiB, 24 * GiB]) {
        assert.equal(id(recommendedRecognizer(catalog, "ja", undefined, pcWith([cpu, gpu(total)]))), "parakeet-tdt-ctc-06b-ja-dialogue-q8", `${total}`);
    }
});

test("a larger model measured more accurate is recommended only where the engine's GPU has room for it", () => {
    // One input alone: a model that tells the language, Qwen3-ASR 0.6B as speech.cpp suggests.
    const recommended = (pc: RecognizerFit) => id(recommendedRecognizer(catalog, "ja", MIC_ONLY, pc));
    assert.equal(recommended({}), "qwen3-asr-06b-q8", "the PC not known yet");
    assert.equal(recommended(pcWith([cpu])), "qwen3-asr-06b-q8", "no GPU");
    assert.equal(recommended(pcWith([cpu, gpu(16 * GiB, "igpu")])), "qwen3-asr-06b-q8", "an integrated GPU shares the PC's memory");
    assert.equal(recommended(pcWith([cpu, gpu(16 * GiB)], "cpu")), "qwen3-asr-06b-q8", "the engine set to the CPU");
    // Qwen3-ASR 1.7B takes 2.34 GB: with the 25% allowance and VRChat's 4 GiB, about 7.2 GB.
    assert.equal(recommended(pcWith([cpu, gpu(6 * GiB)])), "qwen3-asr-06b-q8");
    assert.equal(recommended(pcWith([cpu, gpu(8 * GiB)])), "qwen3-asr-17b-q8");
    assert.equal(recommended(pcWith([cpu, gpu(2.34 * GB * 1.25 + 4 * GiB)])), "qwen3-asr-17b-q8", "exactly enough");
    // English: the same.
    assert.equal(id(recommendedRecognizer(catalog, "en", undefined, pcWith([cpu, gpu(12 * GiB)]))), "qwen3-asr-17b-q8");
    assert.equal(id(recommendedRecognizer(catalog, "en", undefined, {})), "qwen3-asr-06b-q8");
});

test("Listening's own model is the strongest that fits beside Mic input's", () => {
    const mic = recommendedRecognizer(catalog, "ja", undefined, {});
    // Parakeet TDT-CTC 0.6B ja (0.77 GB) beside Qwen3-ASR 1.7B (2.34 GB): about 8.2 GB with the allowance and VRChat's share.
    assert.equal(id(recommendedListening(catalog, mic, pcWith([cpu, gpu(7 * GiB)]))), "qwen3-asr-06b-q8");
    assert.equal(id(recommendedListening(catalog, mic, pcWith([cpu, gpu(8 * GiB)]))), "qwen3-asr-17b-q8");
    assert.equal(id(recommendedListening(catalog, mic, {})), "qwen3-asr-06b-q8");
});

test("a model with no stronger one, or a catalog without the list, is recommended as it is", () => {
    const qwen17 = catalog?.models?.find(entry => entry.id === "qwen3-asr-17b-q8") ?? null;
    assert.equal(id(strongestRecognizer(catalog, qwen17, pcWith([cpu, gpu(48 * GiB)]))), "qwen3-asr-17b-q8");
    assert.equal(strongestRecognizer(catalog, null), null);
    // An older core's answer has no `stronger`: speech.cpp's suggestion stays.
    const older = { ...catalog, models: (catalog?.models ?? []).map(entry => entry.profile ? { ...entry, profile: { ...entry.profile, stronger: undefined } } : entry) };
    assert.equal(id(recommendedRecognizer(older, "ja", undefined, pcWith([cpu, gpu(24 * GiB)]))), "reazonspeech-v2-q8");
    // A name the catalog does not offer is passed over.
    const unknown = { ...catalog, models: (catalog?.models ?? []).map(entry => entry.id === "reazonspeech-v2-q8" && entry.profile
        ? { ...entry, profile: { ...entry.profile, stronger: ["not-offered", "parakeet-tdt_ctc-0.6b-ja"] } } : entry) };
    assert.equal(id(recommendedRecognizer(unknown, "ja", undefined, {})), "parakeet-tdt-ctc-06b-ja-q8");
});

test("the setup's plan takes the strongest model the PC runs, and Listening's beside it", () => {
    const plan = setupPlan({ catalog, language: "ja", engine: null, server: "bundled", paths: { model: "", vad_model: "", listening_model: "" },
        pc: pcWith([cpu, gpu(12 * GiB)]) });
    assert.deepEqual(plan?.flatMap(step => step.kind === "model" ? [[step.target, step.entry.id]] : [step.kind]),
        [["asr", "parakeet-tdt-ctc-06b-ja-dialogue-q8"], ["listening", "qwen3-asr-17b-q8"], ["vad", "silero-vad-v62"], "engine"]);
    // A model chosen in the setup is kept as it is.
    const chosen = catalog?.models?.find(entry => entry.id === "reazonspeech-v2-q8") ?? null;
    const kept = setupPlan({ catalog, language: "ja", engine: null, server: "bundled", paths: { model: "", vad_model: "", listening_model: "" },
        asr: chosen, pc: pcWith([cpu, gpu(4 * GiB)]) });
    assert.deepEqual(kept?.flatMap(step => step.kind === "model" ? [step.entry.id] : []), ["reazonspeech-v2-q8", "qwen3-asr-06b-q8", "silero-vad-v62"]);
});
