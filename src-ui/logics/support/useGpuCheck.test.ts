import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import * as shapes from "./gpuCheck.ts";
import type { GpuReport } from "./gpuCheck.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { QUIET_REFUSAL, SAYS_REFUSAL } from "../errors/featureRefusal.ts";

// #288: the GPU check runs on the user's press, in the core; the settings take its answers and poll
// its state while it runs.
// reply: how the core answers each request, which waits for it (errors/featureRefusal.ts): taken,
// not sent (false) or refused.
async function setup(reply: FeatureAnswer = true) {
    const runtime = hooks(), sent: string[] = [], options: unknown[] = [];
    const { useGpuCheck } = await loadModule<typeof import("./useGpuCheck.ts")>(new URL("./useGpuCheck.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, _data: unknown, given: unknown) => {
            sent.push(endpoint);
            options.push(given);
            return replyOf(endpoint, reply);
        } },
        "./gpuCheck.ts": shapes,
    });
    // An answer as the receive routes hand it over.
    const answer = (endpoint: string, value: unknown) => receiverOf(runtime.store, endpoint)?.receive(value, endpoint);
    return { gpu: () => runtime.render(useGpuCheck), sent, options, answer };
}

const REPORT: GpuReport = { report: "astarot-gpu-check", schema: 1, devices: [{ device: "cpu", kind: "cpu", name: null }] };

test("a press starts one check, takes the core's answers, and polls and stops it while it runs", async () => {
    const s = await setup();
    assert.equal(await s.gpu().start(), true);
    assert.deepEqual([s.gpu().check.phase, s.sent], ["pending", ["/run/start_gpu_check"]]);
    assert.equal(await s.gpu().start(), false, "a second press while it waits is ignored");
    assert.equal(s.sent.length, 1);
    s.answer("/run/start_gpu_check", { state: "running", run: 4 });
    assert.deepEqual([s.gpu().check.phase, s.gpu().check.run], ["running", 4]);
    assert.equal(await s.gpu().start(), false, "nor one while it runs");
    s.answer("/get/data/gpu_check_state", { state: "running", run: 4, step: "asr" });
    assert.equal(s.gpu().check.step, "asr");
    await s.gpu().poll();
    await s.gpu().stop();
    assert.deepEqual(s.sent, ["/run/start_gpu_check", "/get/data/gpu_check_state", "/run/stop_gpu_check"]);
    // The stop's answer leaves the view to the next poll, which says how the check ended.
    s.answer("/run/stop_gpu_check", { state: "idle", run: 4 });
    assert.equal(s.gpu().check.phase, "running");
    s.answer("/get/data/gpu_check_state", { state: "idle", run: 4, outcome: "stopped", report: REPORT, text: "{}" });
    assert.deepEqual(s.gpu().check, { phase: "idle", run: 4, step: null, outcome: "stopped", error: null, report: REPORT, text: "{}" });
});

test("a press that cannot be sent ends at once and says the core is not there", async () => {
    const s = await setup(false);
    assert.equal(await s.gpu().start(), false);
    assert.deepEqual([s.gpu().check.phase, s.gpu().check.error, s.sent], ["idle", "backend_unavailable", ["/run/start_gpu_check"]]);
    // The next press clears the error while it waits.
    const next = await setup();
    next.gpu().fail("gpu_check_busy");
    await next.gpu().start();
    assert.deepEqual([next.gpu().check.phase, next.gpu().check.error], ["pending", null]);
});

// #1328: the press reads its refusal from its own answer and shows it on the card; a stop or a poll
// says nothing of its own.
test("a press the core refused shows its code on the card, and a stop or a poll says nothing", async () => {
    const s = await setup({ status: 409, result: { error_code: "gpu_check_busy" } });
    assert.equal(await s.gpu().start(), true, "it was sent");
    assert.deepEqual([s.gpu().check.phase, s.gpu().check.error], ["idle", "gpu_check_busy"]);
    assert.equal(await s.gpu().stop(), true);
    assert.equal(await s.gpu().poll(), true);
    assert.deepEqual([s.gpu().check.error, s.options], ["gpu_check_busy", [SAYS_REFUSAL, QUIET_REFUSAL, QUIET_REFUSAL]]);
    const general = await setup({ status: 500, result: "Internal error" });
    await general.gpu().start();
    assert.equal(general.gpu().check.error, "gpu_check_failed");
});

test("a refused check is idle with the core's code, or a general one when the code says nothing", async () => {
    const s = await setup();
    for (const [code, error] of [["gpu_check_busy", "gpu_check_busy"], ["", "gpu_check_failed"], [null, "gpu_check_failed"], [500, "gpu_check_failed"]]) {
        await s.gpu().start();
        s.gpu().fail(code);
        assert.deepEqual([s.gpu().check.phase, s.gpu().check.error], ["idle", error], JSON.stringify(code));
    }
});
