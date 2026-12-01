import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, unchecked } from "../test/hookHarness.ts";
import * as polledState from "../common/polledState.ts";
import { domainNames, stopDomains } from "../state/domainLifecycle.ts";
import type { ModelDownloadJob } from "./useModelDownloads.ts";
import { replyOf } from "../test/featureAnswers.ts";

// #1332: what follows a download or a check runs in the logic, after the downloads' state: the
// model is applied once a newer job of it is ready, the VAD follows a recognition model's download
// once that is done, and one request goes at a time.

type Call = [string, Record<string, unknown> | undefined];

async function setup(t: TestContext) {
    const runtime = hooks(), calls: Call[] = [];
    t.onTestFinished(() => runtime.unmount());
    const downloads = await loadModule<typeof import("./useModelDownloads.ts")>(new URL("./useModelDownloads.ts", import.meta.url), runtime, {
        "../common/polledState.ts": polledState,
        // Each request waits for its answer (#1328): the core takes it, and its answers come as the routes hand them over.
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, data?: Record<string, unknown>) => { calls.push([endpoint, data]); return replyOf(endpoint, true); } },
    });
    const workflow = await loadModule<typeof import("./downloadWorkflow.ts")>(new URL("./downloadWorkflow.ts", import.meta.url), runtime, {
        "./useModelDownloads.ts": downloads,
    });
    const store = downloads.modelDownloads;
    // The jobs as the state poll reports them. Test data: jobs with only the fields the workflow reads.
    const jobs = (value: Record<string, Partial<ModelDownloadJob>>) =>
        store.set("state", previous => ({ ...previous, jobs: unchecked<Record<string, ModelDownloadJob>>(value) }));
    // The answer to the requests waiting: none waits any more.
    const answered = () => store.set("pending", null);
    const runs = () => calls.filter(([endpoint]) => endpoint.startsWith("/run/"));
    return { runtime, calls, runs, jobs, answered, store, workflow };
}

test("a model is applied once a newer job of it is ready, not on the job it had before", async t => {
    const s = await setup(t);
    s.jobs({ asr: { job_id: "old", phase: "ready" } });
    s.workflow.follow({ id: "asr", before: "old", target: "asr", apply: { model: "C:/saved.bin" } });
    assert.deepEqual(s.runs(), [], "the job from before is not this download");
    s.jobs({ asr: { job_id: "new", phase: "downloading" } });
    assert.deepEqual(s.runs(), []);
    s.jobs({ asr: { job_id: "new", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "asr", job_id: "new", expected: { model: "C:/saved.bin" } }]]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {}, "applied once");
    s.answered();
    s.jobs({ asr: { job_id: "new", phase: "applied" } });
    assert.equal(s.runs().length, 1);
});

test("a download that failed or was stopped is not applied, and a held use keeps its Apply for the page", async t => {
    for (const phase of ["failed", "cancelled"]) {
        const s = await setup(t);
        s.workflow.follow({ id: "rvc", before: null, target: "rvc", apply: { model: "a.onnx", index: "a.index" } });
        s.jobs({ rvc: { job_id: "1", phase } });
        assert.deepEqual([s.runs(), s.workflow.downloadWorkflow.get("steps")], [[], {}], phase);
    }
    const s = await setup(t);
    s.workflow.holdApplies("page", ["rvc"], true);
    s.workflow.follow({ id: "rvc", before: null, target: "rvc", apply: { model: "a.onnx" } });
    s.jobs({ rvc: { job_id: "1", phase: "ready" } });
    assert.deepEqual([s.runs(), s.workflow.downloadWorkflow.get("steps")], [[], {}], "the page offers its Apply, with the reason");
    // Let go: what is asked next is applied again.
    s.workflow.holdApplies("page", ["rvc"], false);
    s.workflow.follow({ id: "rvc", before: "1", target: "rvc", apply: { model: "a.onnx" } });
    s.jobs({ rvc: { job_id: "2", phase: "ready" } });
    assert.equal(s.runs().length, 1);
});

test("a use is held while any page holds it", async t => {
    const s = await setup(t);
    s.workflow.holdApplies("one", ["asr", "vad"], true);
    s.workflow.holdApplies("two", ["asr"], true);
    s.workflow.holdApplies("one", ["asr", "vad"], false);
    s.workflow.follow({ id: "asr", before: null, target: "asr", apply: { model: "m" } });
    s.workflow.follow({ id: "vad", before: null, target: "vad", apply: { model: "v" } });
    s.jobs({ asr: { job_id: "1", phase: "ready" }, vad: { job_id: "2", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "vad", job_id: "2", expected: { model: "v" } }]]);
});

test("one request goes at a time: a ready model waits for the answer to another", async t => {
    const s = await setup(t);
    s.workflow.follow({ id: "a", before: null, target: "asr", apply: { model: "a" } });
    s.workflow.follow({ id: "b", before: null, target: "rvc", apply: { model: "b" } });
    s.jobs({ a: { job_id: "1", phase: "ready" }, b: { job_id: "2", phase: "ready" } });
    assert.equal(s.runs().length, 1, "the second waits for the first's answer");
    s.answered();
    assert.deepEqual(s.runs().map(([, data]) => data?.id).sort(), ["a", "b"]);
});

test("a recognition model's VAD follows once its download is applied, with the review's consent, and is applied in turn", async t => {
    const s = await setup(t);
    s.jobs({ asr: { job_id: "a0", phase: "failed" }, vad: { job_id: "v0", phase: "failed" } });
    s.workflow.follow({ id: "asr", before: "a0", target: "asr", apply: { model: "" },
        companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } });
    assert.deepEqual(s.workflow.downloadWorkflow.get("paired"), { asr: "vad" }, "its card shows the VAD's download");
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, vad: { job_id: "v0", phase: "failed" } });
    // The recognition model is applied first; the VAD waits for that answer.
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "asr", job_id: "a1", expected: { model: "" } }]]);
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v0", phase: "failed" } });
    assert.deepEqual(s.runs().at(-1), ["/run/start_model_download", { id: "vad", consent: true, catalog_version: "7" }]);
    assert.equal(s.runs().length, 2);
    // The VAD's own old job is not its download; its new one is applied once ready.
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "downloading" } });
    assert.equal(s.runs().length, 2);
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "ready" } });
    assert.deepEqual(s.runs().at(-1), ["/run/apply_model_download", { id: "vad", job_id: "v1", expected: { model: "" } }]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
});

test("the VAD on the PC is checked instead of downloaded, and waits for every other download", async t => {
    const s = await setup(t);
    s.workflow.follow({ id: "asr", before: null, target: "asr", companion: { id: "vad", version: "7", onPc: true } });
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, rvc: { job_id: "r1", phase: "downloading" } });
    assert.deepEqual(s.runs(), [], "another download is under way");
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, rvc: { job_id: "r1", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/check_model_download", { id: "vad", catalog_version: "7" }]]);
    // Without saved paths for it, the VAD is not applied by itself.
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, vad: { job_id: "v1", phase: "ready" } });
    assert.equal(s.runs().length, 1);
});

test("a recognition model whose download failed takes no VAD with it", async t => {
    const s = await setup(t);
    s.workflow.follow({ id: "asr", before: null, target: "asr", companion: { id: "vad", version: "7", onPc: false } });
    s.jobs({ asr: { job_id: "a1", phase: "failed" } });
    assert.deepEqual([s.runs(), s.workflow.downloadWorkflow.get("steps")], [[], {}]);
});

test("what was asked of the downloads goes when the core stops, and a step with nothing to do is not kept", async t => {
    const s = await setup(t);
    s.workflow.follow({ id: "asr", before: null, target: "asr" });
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
    s.workflow.holdApplies("page", ["asr"], true);
    s.workflow.follow({ id: "asr", before: null, target: "asr", apply: { model: "m" }, companion: { id: "vad", version: "1", onPc: true } });
    stopDomains(s.runtime.store);
    assert.deepEqual([s.workflow.downloadWorkflow.get("steps"), s.workflow.downloadWorkflow.get("paired")], [{}, {}]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("held"), { asr: { page: true } }, "a page's hold is the page's");
});

test("a recognition model applied by other means still takes its VAD, which a held page keeps from being applied", async t => {
    const s = await setup(t);
    s.workflow.follow({ id: "asr", before: null, target: "asr", companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } });
    s.jobs({ asr: { job_id: "a1", phase: "downloading" } });
    s.jobs({ asr: { job_id: "a1", phase: "applied" } });
    assert.deepEqual(s.runs(), [["/run/start_model_download", { id: "vad", consent: true, catalog_version: "7" }]]);
    s.answered();
    s.workflow.holdApplies("page", ["vad"], true);
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "ready" } });
    assert.equal(s.runs().length, 1, "the VAD's use is held");
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
});

test("one change moves every step it lets move", async t => {
    const s = await setup(t);
    s.workflow.holdApplies("page", ["rvc"], true);
    s.workflow.follow({ id: "held", before: null, target: "rvc", apply: { model: "h" } });
    s.workflow.follow({ id: "free", before: null, target: "asr", apply: { model: "f" } });
    s.jobs({ held: { job_id: "1", phase: "ready" }, free: { job_id: "2", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "free", job_id: "2", expected: { model: "f" } }]]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
});

test("the pages read what follows from the hook, and the workflow is a domain of its own", async t => {
    const s = await setup(t);
    s.workflow.follow({ id: "asr", before: null, target: "asr", companion: { id: "vad", version: "7", onPc: true } });
    const hook = s.runtime.render(s.workflow.useDownloadWorkflow);
    assert.deepEqual(hook.paired, { asr: "vad" });
    assert.equal(hook.follow, s.workflow.follow);
    assert.equal(hook.holdApplies, s.workflow.holdApplies);
    assert.ok(domainNames(s.runtime.store).includes("downloadWorkflow"));
});
