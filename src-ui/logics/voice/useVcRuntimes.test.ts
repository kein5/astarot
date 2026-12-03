import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";

// The voice conversion runtimes (#1326): what the core can prepare, the setups it runs, and the one
// setup request at a time the setup page sends.
async function setup() {
    const runtime = hooks(), sent: string[] = [];
    // How the core answers each request, which waits for it (errors/featureRefusal.ts).
    let answer: FeatureAnswer = true;
    const { useVcRuntimes } = await loadModule<typeof import("./useVcRuntimes.ts")>(new URL("./useVcRuntimes.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string) => { sent.push(endpoint); return replyOf(endpoint, answer); } },
    });
    // An answer as the receive routes hand it over.
    const receive = (endpoint: string, value: unknown) => receiverOf(runtime.store, endpoint)?.receive(value, endpoint);
    return { runtimes: () => runtime.render(useVcRuntimes), sent, receive, answer: (value: FeatureAnswer) => { answer = value; } };
}

const job = (phase: string) => ({ job_id: "setup", phase, step: 2, steps: 6, received_bytes: 0, total_bytes: 0 });

test("the catalog and the setups are kept as the core sends them; an older, equal or malformed state changes nothing", async () => {
    const s = await setup();
    const catalog = { runtimes: [{ id: "rvc", name: "RVC", version: "1", license: "MIT", licenses: [], notice: "rvc", download_bytes: 1,
        disk_bytes: 2, destination: "C:/runtimes/rvc", gpu_ready: false, requires_gpu: false, device: "cpu" }] };
    s.receive("/get/data/vc_runtime_catalog", catalog);
    assert.deepEqual(s.runtimes().catalog, catalog);
    s.receive("/get/data/vc_runtime_state", { observation_id: "5", jobs: { rvc: job("packages") }, installed: {} });
    const state = s.runtimes().state;
    assert.equal(state.jobs.rvc?.phase, "packages");
    // The same setups in a newer poll keep the state as it was.
    s.receive("/get/data/vc_runtime_state", { observation_id: "6", jobs: { rvc: job("packages") }, installed: {} });
    assert.equal(s.runtimes().state, state);
    // A poll the core answered before the last one, or one without the setups, is not taken.
    s.receive("/get/data/vc_runtime_state", { observation_id: "4", jobs: {}, installed: {} });
    s.receive("/get/data/vc_runtime_state", { observation_id: "7", installed: {} });
    assert.equal(s.runtimes().state, state);
});

test("one setup request at a time; its answer releases it, and one that cannot be sent says why", async () => {
    const s = await setup();
    await s.runtimes().send("/run/start_vc_runtime_setup", { id: "rvc" });
    assert.equal(s.runtimes().pending, true);
    await s.runtimes().send("/run/cancel_vc_runtime_setup", { id: "rvc", job_id: "setup" });
    assert.deepEqual(s.sent, ["/run/start_vc_runtime_setup"], "the second request waits for the first one's answer");
    s.receive("/run/start_vc_runtime_setup", { observation_id: "1", jobs: { rvc: job("queued") }, installed: {} });
    assert.deepEqual([s.runtimes().pending, s.runtimes().state.jobs.rvc?.phase], [false, "queued"]);
    s.answer(false);
    await s.runtimes().send("/run/cancel_vc_runtime_setup", { id: "rvc", job_id: "setup" });
    assert.deepEqual([s.runtimes().pending, s.runtimes().error], [false, "backend_unavailable"]);
    // A poll that cannot be sent waits for nothing and says nothing.
    s.runtimes().updateError(null);
    await s.runtimes().send("/get/data/vc_runtime_state");
    assert.deepEqual([s.runtimes().pending, s.runtimes().error], [false, null]);
});

// #1328: the setup page reads a refusal from the request's own answer, a read's too.
test("a refused setup request or read says why on the page, and the buttons work again", async () => {
    const s = await setup();
    s.answer({ status: 409, result: { error_code: "vc_runtime_busy" } });
    await s.runtimes().send("/run/start_vc_runtime_setup", { id: "rvc" });
    assert.deepEqual([s.runtimes().pending, s.runtimes().error], [false, "vc_runtime_busy"]);
    s.answer({ status: 500, result: "Internal error" });
    await s.runtimes().send("/get/data/vc_runtime_catalog");
    assert.equal(s.runtimes().error, "vc_runtime_failed");
    assert.deepEqual(s.sent, ["/run/start_vc_runtime_setup", "/get/data/vc_runtime_catalog"], "a refused read asks nothing again");
});

// A start or a cancel the core failed (500), or answered in another shape, which the receive routes
// take as a failed answer (logics/ipc/codecs, #1334), may have been done: the state is read again, so
// that a setup the core started is followed and can be cancelled. A refusal of another status
// changed nothing.
test("a setup request the core failed reads the setups again", async () => {
    const s = await setup();
    s.answer({ status: 500, result: null });
    await s.runtimes().send("/run/start_vc_runtime_setup", { id: "rvc" });
    await s.runtimes().send("/run/cancel_vc_runtime_setup", { id: "rvc", job_id: "setup" });
    assert.deepEqual(s.sent, ["/run/start_vc_runtime_setup", "/get/data/vc_runtime_state", "/run/cancel_vc_runtime_setup",
        "/get/data/vc_runtime_state"]);
    assert.equal(s.runtimes().error, "vc_runtime_failed");
    s.sent.length = 0;
    s.answer({ status: 400, result: { error_code: "vc_runtime_request_invalid" } });
    await s.runtimes().send("/run/start_vc_runtime_setup", { id: "rvc" });
    assert.deepEqual(s.sent, ["/run/start_vc_runtime_setup"]);
});

// The read after a failed command may come after the next command was sent: its refusal is said,
// and the next command still waits for its own answer, one at a time.
test("a refused read leaves a command that waits for its answer waiting", async () => {
    const s = await setup();
    s.answer(true);
    await s.runtimes().send("/run/cancel_vc_runtime_setup", { id: "rvc", job_id: "setup" });
    assert.equal(s.runtimes().pending, true);
    s.answer({ status: 500, result: null });
    await s.runtimes().send("/get/data/vc_runtime_state");
    assert.deepEqual([s.runtimes().pending, s.runtimes().error], [true, "vc_runtime_failed"]);
    await s.runtimes().send("/run/start_vc_runtime_setup", { id: "rvc" });
    assert.deepEqual(s.sent, ["/run/cancel_vc_runtime_setup", "/get/data/vc_runtime_state"], "the next command waits");
});

test("a stopped core fails only the setups under way", async () => {
    const s = await setup();
    s.receive("/get/data/vc_runtime_state", { observation_id: "3", installed: { "onnxruntime-cuda": "C:/runtimes/onnxruntime-cuda" },
        jobs: { rvc: job("engine"), "onnxruntime-cuda": job("ready"), "llamacpp-vulkan": { ...job("failed"), error_code: "download_failed" } } });
    s.runtimes().backendStopped();
    const { jobs } = s.runtimes().state;
    assert.deepEqual([jobs.rvc?.phase, jobs.rvc?.error_code], ["failed", "backend_unavailable"]);
    assert.deepEqual(jobs["onnxruntime-cuda"], job("ready"));
    assert.deepEqual(jobs["llamacpp-vulkan"], { ...job("failed"), error_code: "download_failed" });
    assert.equal(s.runtimes().error, "backend_unavailable");
});
