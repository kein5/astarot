import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as setupNeeds from "./setupNeeds.ts";

// What the selected engines still need before their switches can turn on, as the first screen and
// the first-run setup list it, and where each need's button leads.
const WEIGHT = "m2m100_418M-ct2-int8";
const CATALOG = { models: [{ id: "m2m100-418m-onnx-int8", target: "translation" }] };
const PATHS = { model: "/models/asr.gguf", vad_model: "/models/vad.gguf" };

interface Selection {
    ready: boolean;
    tab: string;
    engines: Record<string, string>;
    weights: object[];
    weight: string;
    catalog: object | null;
    engine: string | null;
    server: string;
    asr: object | null;
}
const selection = (values: Partial<Selection> = {}): Selection => ({ ready: true, tab: "1", engines: { 1: "CTranslate2", 2: "DeepL" },
    weights: [{ id: WEIGHT, is_downloaded: true }], weight: WEIGHT, catalog: CATALOG, engine: "SpeechCpp", server: "bundled", asr: PATHS, ...values });

async function setup(values: Partial<Selection> = {}) {
    const s = selection(values);
    const runtime = hooks();
    const calls: unknown[] = [];
    const { useSetupNeeds } = await loadModule<typeof import("./useSetupNeeds.ts")>(new URL("./useSetupNeeds.ts", import.meta.url), runtime, {
        "@store": {
            useStore_IsBackendReady: () => ({ currentIsBackendReady: { data: s.ready } }),
            useStore_SelectedPresetTabNumber: () => ({ currentSelectedPresetTabNumber: { data: s.tab } }),
            useStore_SelectedTranslationEngines: () => ({ currentSelectedTranslationEngines: { data: s.engines } }),
        },
        "@logics_configs": {
            useTranslation: () => ({ currentCTranslate2WeightTypeStatus: { data: s.weights }, currentSelectedCTranslate2WeightType: { data: s.weight } }),
            useTranscription: () => ({ currentSelectedTranscriptionEngine: { data: s.engine } }),
        },
        "../common/useOpenSettings": { useOpenSettings: () => (place: unknown) => { calls.push(["settings", place]); } },
        "./setupNeeds": setupNeeds,
        "../translation/useTranslationSetup": { useTranslationSetup: () => ({
            open: (resume: unknown) => { calls.push(["review", resume]); }, chooseTranslator: () => { calls.push(["choose"]); } }) },
        "../voice/useModelDownloads": { useModelDownloads: () => ({ catalog: s.catalog }) },
        "../transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: s.server === "" ? null : { server: s.server } }) },
        "../voice/useSpeechServers": { useSpeechServers: () => ({ settings: s.asr === null ? null : { profiles: { asr: s.asr } } }) },
    });
    return { ...runtime.render(useSetupNeeds), calls };
}

const missing = [{ id: WEIGHT, is_downloaded: false }];

test("nothing is needed before the engine has sent its settings, whatever the lists hold", async () => {
    assert.deepEqual((await setup({ ready: false, weights: missing, asr: { model: "", vad_model: "" } })).needs, []);
    assert.deepEqual((await setup()).needs, []);
});

test("the selected tab's translator and the chosen recognition say what is missing", async () => {
    const both = await setup({ weights: missing, asr: { model: PATHS.model, vad_model: "" } });
    assert.deepEqual(both.needs, [
        { id: "translation", weight: { id: WEIGHT, is_downloaded: false }, action: "review" },
        { id: "transcription", weight: null, action: "settings" }]);
    // Another tab with another translator: its model is not needed.
    assert.deepEqual((await setup({ tab: "2", weights: missing })).needs, []);
    // A recognition that is not the bundled server's, or whose settings have not come.
    assert.deepEqual((await setup({ server: "external", asr: { model: "", vad_model: "" } })).needs, []);
    assert.deepEqual((await setup({ server: "", asr: { model: "", vad_model: "" } })).needs, []);
    assert.deepEqual((await setup({ asr: null })).needs, []);
});

test("the translation's model opens its review, or the translators when it cannot be downloaded", async () => {
    const review = await setup({ weights: missing });
    review.start("translation");
    assert.deepEqual(review.calls, [["review", false]]);
    // The catalog has no such model: another translator is the way forward.
    const choose = await setup({ weights: missing, catalog: { models: [] } });
    assert.equal(choose.needs[0]?.action, "choose");
    choose.start("translation");
    assert.deepEqual(choose.calls, [["choose"]]);
    // Before the catalog came, nothing is hidden: the review opens.
    const unknown = await setup({ weights: missing, catalog: null });
    assert.equal(unknown.needs[0]?.action, "review");
    unknown.start("translation");
    assert.deepEqual(unknown.calls, [["review", false]]);
});

test("the recognition's models open the speech recognition settings, where they are downloaded with consent", async () => {
    const s = await setup({ asr: { model: "", vad_model: "" } });
    s.start("transcription");
    assert.deepEqual(s.calls, [["settings", { page: "transcription" }]]);
});
