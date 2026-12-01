import assert from "node:assert/strict";
import { test } from "vitest";
import { failedAt, promoted, retried, retriedRecognition, runToStart, startedRuns, stoppedBeforeStart } from "./setupRuns.ts";
import type { ModelRun, SetupRun } from "./setupRuns.ts";
import type { RunView, SetupStep } from "./firstRunSetup.ts";
import type { TranslationOffer } from "./translationSetup.ts";
import { unchecked } from "../test/hookHarness.ts";

// Test data: a plan of the server and the engine, which need no model, and an offer with no file.
const plan: SetupStep[] = [{ kind: "server" }, { kind: "engine" }];
const offer: TranslationOffer = { weight: "m2m100", name: "M2M100", license: "", entry: null, switches: true, restrictions: [] };
const view = unchecked<RunView>({ engine: null, server: "bundled", paths: {}, jobs: {}, started: {}, applied: [] });

// #1335 (from the first-run setup's dialog): the one consent starts the first run with something to
// do, and the others wait for it, in the order recognition, translation, text to speech.
test("the one consent starts the first run and queues the others, each with its own id", () => {
    const runs = startedRuns({ version: "v1", recognition: null, translation: { offer, acknowledged: ["non_commercial"] },
        speech: { offer, acknowledged: [] } });
    assert.equal(runs.recognition, null);
    assert.deepEqual([runs.translation?.phase, runs.speech?.phase], ["running", "queued"]);
    assert.deepEqual(runs.translation?.acknowledged, ["non_commercial"]);
    assert.equal(runs.translation?.version, "v1");
    assert.notEqual(runs.translation?.id, runs.speech?.id);
    const all = startedRuns({ version: "v1", recognition: plan, translation: { offer, acknowledged: [] }, speech: null });
    assert.deepEqual([all.recognition?.phase, all.translation?.phase, all.speech], ["running", "queued", null]);
    assert.deepEqual(all.recognition && [all.recognition.plan, all.recognition.started, all.recognition.applied, all.recognition.failure],
        [plan, {}, [], null]);
});

test("the next run starts once none runs, and a failed or stopped run holds the rest", () => {
    const at = (phase: SetupRun["phase"]) => unchecked<SetupRun>({ phase });
    const model = (phase: ModelRun["phase"]) => unchecked<ModelRun>({ phase });
    assert.equal(runToStart({ recognition: at("running"), translation: model("queued"), speech: null }), null);
    assert.equal(runToStart({ recognition: at("done"), translation: model("queued"), speech: model("queued") }), "translation");
    assert.equal(runToStart({ recognition: at("done"), translation: model("done"), speech: model("queued") }), "speech");
    assert.equal(runToStart({ recognition: at("failed"), translation: model("queued"), speech: null }), null);
    assert.equal(runToStart({ recognition: null, translation: null, speech: null }), null);
});

test("a queued run starts, and a failed one starts again, each with a new id and what it asked for cleared", () => {
    const { recognition, translation } = startedRuns({ version: "v1", recognition: plan, translation: { offer, acknowledged: [] }, speech: null });
    assert.ok(recognition && translation);
    const started = promoted(translation);
    assert.equal(started?.phase, "running");
    assert.notEqual(started?.id, translation.id);
    assert.equal(promoted(recognition), recognition, "a run already going is left as it is");
    assert.equal(promoted(null), null);
    const failedModel: ModelRun = { ...translation, phase: "failed", started: "job-1", applied: ["job-1"], switched: true, failure: "stopped" };
    assert.deepEqual(retried(failedModel) && { ...retried(failedModel), id: 0 },
        { ...failedModel, id: 0, phase: "running", started: undefined, applied: [], switched: false, failure: null });
    const failedRecognition: SetupRun = { ...recognition, phase: "failed", started: { model: "job-2" }, applied: ["job-2"], sentServer: true,
        failure: { step: 1, code: "stopped" } };
    assert.deepEqual(retriedRecognition(failedRecognition) && { ...retriedRecognition(failedRecognition), id: 0 },
        { ...failedRecognition, id: 0, phase: "running", started: {}, applied: [], sentServer: false, failure: null });
    assert.equal(retried(null), null);
    assert.equal(retriedRecognition(null), null);
});

// #1676: Stop between one run's end and the next one's start holds the next run, queued or just
// started, as a stop does; a run that has ended is left as it is.
test("a run stopped before it starts is held as stopped, and an ended one is left as it is", () => {
    const { translation } = startedRuns({ version: "v1", recognition: plan, translation: { offer, acknowledged: [] }, speech: null });
    const started = promoted(translation);
    assert.ok(translation && started);
    for (const run of [translation, started]) {
        assert.deepEqual(stoppedBeforeStart(run), { ...run, phase: "failed", failure: "stopped" }, run.phase);
    }
    const done: ModelRun = { ...translation, phase: "done", failure: null };
    assert.equal(stoppedBeforeStart(done), done);
    assert.equal(stoppedBeforeStart(null), null);
});

test("a recognition run that a request stopped fails at its first step not done", () => {
    const { recognition } = startedRuns({ version: "v1", recognition: plan, translation: null, speech: null });
    // The server is the bundled one already; the engine is not chosen yet.
    assert.deepEqual(failedAt(recognition, view, "busy")?.failure, { step: 1, code: "busy" });
    assert.equal(failedAt(recognition, view, "busy")?.phase, "failed");
    assert.equal(failedAt(null, view, "busy"), null);
});
