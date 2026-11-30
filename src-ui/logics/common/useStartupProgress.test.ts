import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as startupPhase from "./startupPhase.ts";

// How far the engine's start has come, as the start-up list and its announcer read it: the step the
// engine last reported (/run/initialization_progress), in whole steps from 0 to 4, and the models it
// fetches before it is ready.
const progressOf = async (reported: unknown, translationWeights: unknown = []) => {
    const { useStartupProgress, STARTUP_STEPS } = await loadModule<typeof import("./useStartupProgress.ts")>(new URL("./useStartupProgress.ts", import.meta.url), hooks(), {
        "@store": { useStore_InitProgress: () => ({ currentInitProgress: { data: reported } }) },
        "@logics_configs": { useTranslation: () => ({ currentCTranslate2WeightTypeStatus: { data: translationWeights } }) },
        "./startupPhase.ts": startupPhase,
    });
    return { ...useStartupProgress(), steps: STARTUP_STEPS };
};

test("the step is the engine's last report, in whole steps and never past the four it has", async () => {
    const steps: number[] = [];
    for (const reported of [0, 1, 2.9, 4, 7, -1, "3"]) steps.push((await progressOf(reported)).step);
    assert.deepEqual(steps, [0, 1, 2, 4, 4, 0, 3]);
    assert.equal((await progressOf(1)).steps, 4);
});

test("before the first report, or with one that is not a number, the step is 0", async () => {
    for (const reported of [undefined, "starting", Number.NaN, Number.POSITIVE_INFINITY]) {
        assert.equal((await progressOf(reported)).step, 0, String(reported));
    }
});

test("the models being fetched are the translation weights with a download under way, in order", async () => {
    const weights = [
        { id: "m2m100_418M-ct2-int8", is_pending: true },
        { id: "nllb-200-distilled-600M-ct2-int8", progress: 42.7 },
        { id: "m2m100_1.2B-ct2-int8", is_downloaded: true },
    ];
    assert.deepEqual((await progressOf(2, weights)).downloads, [
        { kind: "translation", id: "m2m100_418M-ct2-int8", progress: "pending" },
        { kind: "translation", id: "nllb-200-distilled-600M-ct2-int8", progress: 42 },
    ]);
    // The weight list has not arrived: nothing is being fetched.
    assert.deepEqual((await progressOf(2, null)).downloads, []);
});
