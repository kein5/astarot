import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

// How far the engine's start has come, as the start-up list reads it: the step the engine last
// reported (/run/initialization_progress), in whole steps from 0 to 4.
const progressOf = async (reported: unknown) => {
    const { useStartupProgress, STARTUP_STEPS } = await loadModule<typeof import("./useStartupProgress.ts")>(new URL("./useStartupProgress.ts", import.meta.url), hooks(), {
        "@store": { useStore_InitProgress: () => ({ currentInitProgress: { data: reported } }) },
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
