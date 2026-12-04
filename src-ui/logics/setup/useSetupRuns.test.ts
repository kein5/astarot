import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import type { SetStateAction } from "react";
import { hooks, isUpdater, loadModule, unchecked } from "../test/hookHarness.ts";
import * as firstRunSetup from "./firstRunSetup.ts";
import * as translationSetup from "./translationSetup.ts";
import * as setupRuns from "./setupRuns.ts";
import * as restrictions from "../voice/modelRestrictions.ts";
import * as license from "../configs/ctranslate2License.ts";
import type { DownloadJob, RunView, SetupEntry, SetupStep } from "./firstRunSetup.ts";
import type { ModelRun } from "./setupRuns.ts";
import type { TranslationOffer } from "./translationSetup.ts";
import type { useModelDownloads } from "../voice/useModelDownloads.ts";
import type { useRealtimeASR } from "../transcription/useRealtimeASR.ts";

// The first-run setup's runners (#1335): each sends its run's next request once, and a request the
// core refused, or a switch it could not make, ends the run there with the reason.
type Downloads = ReturnType<typeof useModelDownloads>;
type Realtime = ReturnType<typeof useRealtimeASR>;

// A run kept as the dialog keeps it in its state: the runner sets it, the next render reads it.
const held = <T>(initial: T) => {
    const box = { value: initial };
    const set = (next: SetStateAction<T>) => { box.value = isUpdater(next) ? next(box.value) : next; };
    return { box, set };
};

// The download state, the realtime recognition and the engine's switch, as far as the runners read them.
interface World {
    jobs: Record<string, DownloadJob>;
    downloadError: string | null;
    realtimeSettings: object | null;
    realtimeError: string | null;
    sent: [string, unknown][];
}
const world = (values: Partial<World> = {}): World =>
    ({ jobs: {}, downloadError: null, realtimeSettings: { version: 1, server: "external" }, realtimeError: null, sent: [], ...values });

async function load(context: TestContext) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const module = await loadModule<typeof import("./useSetupRuns.ts")>(new URL("./useSetupRuns.ts", import.meta.url), runtime, {
        "./firstRunSetup.ts": firstRunSetup, "./translationSetup.ts": translationSetup, "./setupRuns.ts": setupRuns,
        "../voice/modelRestrictions.ts": restrictions, "../configs/ctranslate2License.ts": license,
    });
    return { runtime, module };
}
// Test data: the downloads and the realtime recognition with only what the runners read.
const downloadsOf = (w: World) => unchecked<Downloads>({ state: { jobs: w.jobs }, error: w.downloadError,
    send: async (endpoint: string, data: unknown) => { w.sent.push([endpoint, data]); } });
const realtimeOf = (w: World) => unchecked<Realtime>({ settings: w.realtimeSettings, error: w.realtimeError,
    send: async (endpoint: string, data: unknown) => { w.sent.push([endpoint, data]); return true; } });

const VAD: SetupEntry = { id: "silero-vad-v62", target: "vad", name: "Silero VAD", total_bytes: 1238624 };
const LISTENING: SetupEntry = { id: "qwen3-asr-06b-q8", target: "asr", name: "Qwen3-ASR", total_bytes: 800000000 };

async function recognition(context: TestContext, plan: SetupStep[], w: World, engineSwitch: (engine: string) => unknown = () => true) {
    const { runtime, module } = await load(context);
    const run = held(setupRuns.startedRuns({ version: "2026-11-16.3", recognition: plan, translation: null, speech: null }).recognition);
    const saved = { engine: null as unknown, server: "external" as unknown, paths: { model: "/m/asr.gguf", vad_model: "" } };
    const view = (): RunView => ({ ...saved, jobs: w.jobs, started: run.box.value?.started ?? {}, applied: run.box.value?.applied ?? [] });
    const render = () => runtime.render(() => module.useRunner({ run: run.box.value, setRun: run.set, view: view(), downloads: downloadsOf(w),
        realtime: realtimeOf(w), setSelectedTranscriptionEngine: engine => { w.sent.push(["engine", engine]); return engineSwitch(engine); } }));
    return { run, saved, render };
}
const settle = () => new Promise(resolve => setTimeout(resolve, 0));

test("a refusal of the bundled server's settings stops the recognition's run at that step with its reason", async context => {
    const w = world();
    const s = await recognition(context, [{ kind: "server" }, { kind: "engine" }], w);
    s.render();
    assert.deepEqual(w.sent, [["/set/data/realtime_asr_settings", { version: 1, server: "bundled" }]]);
    assert.equal(s.run.box.value?.sentServer, true);
    s.render();
    w.realtimeError = "realtime_settings_invalid";
    s.render();
    assert.deepEqual([s.run.box.value?.phase, s.run.box.value?.failure], ["failed", { step: 0, code: "realtime_settings_invalid" }]);
    assert.equal(w.sent.length, 1, "nothing else is asked for");
});

test("an error of the realtime recognition before its request is sent is not the run's", async context => {
    const w = world({ realtimeError: "realtime_settings_invalid" });
    const s = await recognition(context, [{ kind: "server" }, { kind: "engine" }], w);
    s.render();
    s.render();
    assert.equal(s.run.box.value?.phase, "running");
    assert.equal(w.sent.length, 1);
});

test("the engine's switch that could not be sent stops the run at the engine", async context => {
    const w = world();
    const s = await recognition(context, [{ kind: "engine" }], w, () => false);
    s.render();
    await settle();
    assert.deepEqual(w.sent, [["engine", "SpeechCpp"]]);
    assert.deepEqual([s.run.box.value?.phase, s.run.box.value?.failure], ["failed", { step: 0, code: "backend_unavailable" }]);
    // A switch that was sent waits for the saved engine to come back.
    const sent = world();
    const ok = await recognition(context, [{ kind: "engine" }], sent);
    ok.render();
    await settle();
    assert.equal(ok.run.box.value?.phase, "running");
    ok.saved.engine = "SpeechCpp";
    ok.render();
    assert.equal(ok.run.box.value?.phase, "done");
});

test("Listening's own model is applied for the speaker", async context => {
    const w = world({ jobs: { [LISTENING.id]: { job_id: "job-7", phase: "ready" } } });
    const s = await recognition(context, [{ kind: "model", target: "listening", entry: LISTENING }, { kind: "model", target: "vad", entry: VAD }], w);
    s.render();
    assert.deepEqual(w.sent, [["/run/apply_model_download", { id: LISTENING.id, job_id: "job-7", expected: { model: "" }, source: "speaker" }]]);
    assert.deepEqual(s.run.box.value?.applied, ["job-7"]);
});

test("the bundled server waits for the realtime settings: nothing is sent without them, and the request goes when they arrive", async context => {
    const w = world({ realtimeSettings: null });
    const s = await recognition(context, [{ kind: "server" }, { kind: "engine" }], w);
    s.render();
    assert.deepEqual([w.sent, s.run.box.value?.sentServer, s.run.box.value?.phase], [[], false, "running"]);
    // The run is already at the server step when the settings arrive (#1648): it sends the request then, once.
    w.realtimeSettings = { version: 1, server: "external" };
    s.render();
    assert.deepEqual(w.sent, [["/set/data/realtime_asr_settings", { version: 1, server: "bundled" }]]);
    assert.equal(s.run.box.value?.sentServer, true);
    s.render();
    assert.equal(w.sent.length, 1, "the request is sent once");
});

// A one-model run: the translation's, as the setup's section starts it.
const TRANSLATION: SetupEntry = { id: "nllb-200-distilled-600m-onnx-int8", target: "translation", name: "NLLB-200 600M", total_bytes: 900000000,
    restrictions: ["non_commercial"] };
async function model(context: TestContext, offer: TranslationOffer, w: World, values: { acknowledged?: string[];
    modelReady?: boolean; select?: (request: unknown) => unknown } = {}) {
    const { runtime, module } = await load(context);
    const run = held<ModelRun | null>(setupRuns.startedRuns({ version: "2026-11-16.3", recognition: null,
        translation: { offer, acknowledged: values.acknowledged ?? [] }, speech: null }).translation);
    const state = { modelReady: values.modelReady ?? false };
    const render = () => runtime.render(() => module.useModelRunner({ run: run.box.value, setRun: run.set, ready: false, modelReady: state.modelReady,
        downloads: downloadsOf(w), select: values.select, expected: {} }));
    return { run, state, render };
}
const offer = (values: Partial<TranslationOffer> = {}): TranslationOffer =>
    ({ weight: "nllb-200-distilled-600M-ct2-int8", name: TRANSLATION.name, license: "", entry: TRANSLATION, switches: true, restrictions: ["non_commercial"], ...values });

test("a refused download ends the translation's run with the refusal", async context => {
    const w = world();
    const s = await model(context, offer(), w, { acknowledged: ["non_commercial"] });
    s.render();
    assert.deepEqual(w.sent, [["/run/start_model_download", { id: TRANSLATION.id, consent: true, catalog_version: "2026-11-16.3",
        acknowledged: ["non_commercial"] }]]);
    s.render();
    w.downloadError = "download_busy";
    s.render();
    assert.deepEqual([s.run.box.value?.phase, s.run.box.value?.failure], ["failed", "download_busy"]);
});

test("the model on the PC is selected once, with the restricted license's consent only when it was given", async context => {
    for (const [acknowledged, request] of [
        [["non_commercial"], { weight_type: "nllb-200-distilled-600M-ct2-int8", accept_non_commercial_license: true }],
        [[], "nllb-200-distilled-600M-ct2-int8"],
    ] as const) {
        const selected: unknown[] = [];
        const s = await model(context, offer(), world(), { acknowledged: [...acknowledged], modelReady: true,
            select: value => { selected.push(value); return true; } });
        s.render();
        await settle();
        s.render();
        assert.deepEqual([selected, s.run.box.value?.switched, s.run.box.value?.phase], [[request], true, "running"], JSON.stringify(acknowledged));
    }
    // A model with no restriction is selected by its id.
    const plain: unknown[] = [];
    const free = await model(context, offer({ restrictions: [] }), world(), { modelReady: true, select: value => { plain.push(value); } });
    free.render();
    await settle();
    assert.deepEqual([plain, free.run.box.value?.phase], [["nllb-200-distilled-600M-ct2-int8"], "running"]);
});

test("a selection that could not be sent ends the run", async context => {
    const s = await model(context, offer(), world(), { modelReady: true, select: () => false });
    s.render();
    await settle();
    assert.deepEqual([s.run.box.value?.phase, s.run.box.value?.failure], ["failed", "backend_unavailable"]);
});

// #1676: one run ends, and the effect that starts the next runs after that drawing. Stop pressed on
// the drawing in between finds no run going; it holds the next one, which then asks for nothing,
// and "Try again" goes on with it.
test("Stop pressed between two runs holds the next one before it starts", async context => {
    const { runtime, module } = await load(context);
    const w = world();
    const view: RunView = { engine: null, server: "bundled", paths: {}, jobs: {}, started: {}, applied: [] };
    const render = () => runtime.render(module.useSetupRuns);
    render().begin({ version: "2026-11-16.3", recognition: [{ kind: "engine" }], translation: { offer: offer(), acknowledged: [] }, speech: null });
    assert.deepEqual([render().run?.phase, render().translationRun?.phase], ["running", "queued"]);
    render().setRun(previous => previous && { ...previous, phase: "done", failure: null });
    // The drawing where the recognition's run is done; its effect has started the translation's run.
    const between = render();
    assert.deepEqual([between.run?.phase, between.translationRun?.phase, between.underWay], ["done", "queued", true]);
    between.stop(downloadsOf(w), view);
    const stopped = render();
    assert.deepEqual([stopped.translationRun?.phase, stopped.translationRun?.failure, stopped.failed, w.sent], ["failed", "stopped", true, []]);
    stopped.retry();
    assert.equal(render().translationRun?.phase, "running");
});
