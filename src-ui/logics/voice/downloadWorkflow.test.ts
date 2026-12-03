import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, unchecked } from "../test/hookHarness.ts";
import * as polledState from "../common/polledState.ts";
import { domainNames, stopDomains } from "../state/domainLifecycle.ts";
import type { ModelDownloadJob } from "./useModelDownloads.ts";
import type { DownloadStep } from "./downloadWorkflow.ts";
import type { IpcReply } from "../common/inFlightRequests.ts";
import { replyOf } from "../test/featureAnswers.ts";

// #1332: what follows a download or a check runs in the logic, after the downloads' state: the
// model is applied once its job is ready, the VAD follows a recognition model's download once that
// is done, and one request goes at a time. #1820: a step follows the job the core accepted for the
// request that asked for it, which that request's answer names, and no other.

type Call = [string, Record<string, unknown> | undefined];
const RUN_START = "/run/start_model_download", RUN_CHECK = "/run/check_model_download";
// The core's answer to a start or a check: the downloads' state, as new as `observation_id`, with
// the job it accepted for the model.
const acceptedBy = (endpoint: string, id: string, job_id: string, observation_id = "10"): IpcReply =>
    ({ ok: true, endpoint, status: 200, result: { observation_id, jobs: { [id]: { job_id, phase: "queued" } } } });
// The answers the requests waited for have come: what was queued after them runs.
const settled = () => new Promise(resolve => setTimeout(resolve, 0));

async function setup(t: TestContext) {
    const runtime = hooks(), calls: Call[] = [];
    t.onTestFinished(() => runtime.unmount());
    // The jobs the core accepts for the starts and checks the workflow sends itself, by model: its
    // answer names that job, in a state newer than every state the tests show before it ("20").
    // Any other request is taken, with no state in its answer.
    const accepts: Record<string, string> = {};
    const answer = (endpoint: string, data?: Record<string, unknown>): IpcReply => {
        const id = String(data?.id ?? ""), job = accepts[id];
        return (endpoint === RUN_START || endpoint === RUN_CHECK) && job ? acceptedBy(endpoint, id, job, "20") : replyOf(endpoint, true);
    };
    const downloads = await loadModule<typeof import("./useModelDownloads.ts")>(new URL("./useModelDownloads.ts", import.meta.url), runtime, {
        "../common/polledState.ts": polledState,
        // Each request waits for its answer (#1328): the core takes it, and its answers come as the routes hand them over.
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, data?: Record<string, unknown>) => { calls.push([endpoint, data]); return answer(endpoint, data); } },
    });
    const workflow = await loadModule<typeof import("./downloadWorkflow.ts")>(new URL("./downloadWorkflow.ts", import.meta.url), runtime, {
        "./useModelDownloads.ts": downloads,
    });
    const store = downloads.modelDownloads;
    // The jobs as the state poll reports them, as new as `observation_id` (the start's answers are
    // "10"). Test data: jobs with only the fields the workflow reads.
    const jobs = (value: Record<string, Partial<ModelDownloadJob>>, observation_id = "11") =>
        store.set("state", previous => ({ ...previous, observation_id, jobs: unchecked<Record<string, ModelDownloadJob>>(value) }));
    // The answer to the requests waiting: none waits any more.
    const answered = () => store.set("pending", null);
    const runs = () => calls.filter(([endpoint]) => endpoint.startsWith("/run/"));
    // A step a page asked for, with the answer of its start (the job the core accepted, or the
    // answer given); then that answer has come.
    const follow = async (step: Omit<DownloadStep, "job">, accepted: string | IpcReply | null, observation_id = "10") => {
        workflow.follow({ ...step, job: null }, Promise.resolve(typeof accepted === "string" ? acceptedBy(RUN_START, step.id, accepted, observation_id) : accepted));
        await settled();
    };
    return { runtime, calls, runs, jobs, answered, store, workflow, follow, accepts };
}

test("a model is applied once the job its start made is ready, not on the job it had before", async t => {
    const s = await setup(t);
    s.jobs({ asr: { job_id: "old", phase: "ready" } }, "9");
    await s.follow({ id: "asr", target: "asr", apply: { model: "C:/saved.bin" } }, "new");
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
        await s.follow({ id: "rvc", target: "rvc", apply: { model: "a.onnx", index: "a.index" } }, "1");
        s.jobs({ rvc: { job_id: "1", phase } });
        assert.deepEqual([s.runs(), s.workflow.downloadWorkflow.get("steps")], [[], {}], phase);
    }
    const s = await setup(t);
    s.workflow.holdApplies("page", ["rvc"], true);
    await s.follow({ id: "rvc", target: "rvc", apply: { model: "a.onnx" } }, "1");
    s.jobs({ rvc: { job_id: "1", phase: "ready" } });
    assert.deepEqual([s.runs(), s.workflow.downloadWorkflow.get("steps")], [[], {}], "the page offers its Apply, with the reason");
    // Let go: what is asked next is applied again.
    s.workflow.holdApplies("page", ["rvc"], false);
    await s.follow({ id: "rvc", target: "rvc", apply: { model: "a.onnx" } }, "2", "12");
    s.jobs({ rvc: { job_id: "2", phase: "ready" } }, "13");
    assert.equal(s.runs().length, 1);
});

test("a use is held while any page holds it", async t => {
    const s = await setup(t);
    s.workflow.holdApplies("one", ["asr", "vad"], true);
    s.workflow.holdApplies("two", ["asr"], true);
    s.workflow.holdApplies("one", ["asr", "vad"], false);
    await s.follow({ id: "asr", target: "asr", apply: { model: "m" } }, "1");
    await s.follow({ id: "vad", target: "vad", apply: { model: "v" } }, "2");
    s.jobs({ asr: { job_id: "1", phase: "ready" }, vad: { job_id: "2", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "vad", job_id: "2", expected: { model: "v" } }]]);
});

test("one request goes at a time: a ready model waits for the answer to another", async t => {
    const s = await setup(t);
    await s.follow({ id: "a", target: "asr", apply: { model: "a" } }, "1");
    await s.follow({ id: "b", target: "rvc", apply: { model: "b" } }, "2");
    s.jobs({ a: { job_id: "1", phase: "ready" }, b: { job_id: "2", phase: "ready" } });
    assert.equal(s.runs().length, 1, "the second waits for the first's answer");
    s.answered();
    assert.deepEqual(s.runs().map(([, data]) => data?.id).sort(), ["a", "b"]);
});

test("a recognition model's VAD follows once its download is applied, with the review's consent, and is applied in turn", async t => {
    const s = await setup(t);
    s.jobs({ asr: { job_id: "a0", phase: "failed" }, vad: { job_id: "v0", phase: "failed" } }, "9");
    await s.follow({ id: "asr", target: "asr", apply: { model: "" },
        companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } }, "a1");
    assert.deepEqual(s.workflow.downloadWorkflow.get("paired"), { asr: "vad" }, "its card shows the VAD's download");
    // The core accepts the VAD's download the workflow starts as v1.
    s.accepts.vad = "v1";
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, vad: { job_id: "v0", phase: "failed" } });
    // The recognition model is applied first; the VAD waits for that answer.
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "asr", job_id: "a1", expected: { model: "" } }]]);
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v0", phase: "failed" } }, "9");
    assert.deepEqual(s.runs().at(-1), ["/run/start_model_download", { id: "vad", consent: true, catalog_version: "7" }]);
    assert.equal(s.runs().length, 2);
    // The VAD's own old job is not its download; its new one is applied once ready.
    await settled();
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v0", phase: "failed" } }, "9");
    assert.equal(s.runs().length, 2, "a state older than the VAD's start shows its job from before");
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "downloading" } });
    assert.equal(s.runs().length, 2);
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "ready" } });
    assert.deepEqual(s.runs().at(-1), ["/run/apply_model_download", { id: "vad", job_id: "v1", expected: { model: "" } }]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
});

test("the VAD on the PC is checked instead of downloaded, and waits for every other download", async t => {
    const s = await setup(t);
    s.accepts.vad = "v1";
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: true } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, rvc: { job_id: "r1", phase: "downloading" } });
    assert.deepEqual(s.runs(), [], "another download is under way");
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, rvc: { job_id: "r1", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/check_model_download", { id: "vad", catalog_version: "7" }]]);
    // Without saved paths for it, the VAD is not applied by itself.
    await settled();
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, vad: { job_id: "v1", phase: "ready" } });
    assert.equal(s.runs().length, 1);
});

test("a recognition model whose download failed takes no VAD with it", async t => {
    const s = await setup(t);
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "failed" } });
    assert.deepEqual([s.runs(), s.workflow.downloadWorkflow.get("steps")], [[], {}]);
});

test("what was asked of the downloads goes when the core stops, and a step with nothing to do is not kept", async t => {
    const s = await setup(t);
    await s.follow({ id: "asr", target: "asr" }, "a1");
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
    s.workflow.holdApplies("page", ["asr"], true);
    let answer!: (reply: IpcReply) => void;
    s.workflow.follow({ id: "asr", job: null, target: "asr", apply: { model: "m" }, companion: { id: "vad", version: "1", onPc: true } },
        new Promise<IpcReply>(resolve => { answer = resolve; }));
    stopDomains(s.runtime.store);
    // The start's answer comes once the core has stopped: the step is gone with it.
    answer(acceptedBy(RUN_START, "asr", "a2"));
    await settled();
    assert.deepEqual([s.workflow.downloadWorkflow.get("steps"), s.workflow.downloadWorkflow.get("paired")], [{}, {}]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("held"), { asr: { page: true } }, "a page's hold is the page's");
});

test("a recognition model applied by other means still takes its VAD, which a held page keeps from being applied", async t => {
    const s = await setup(t);
    s.accepts.vad = "v1";
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "downloading" } });
    s.jobs({ asr: { job_id: "a1", phase: "applied" } });
    assert.deepEqual(s.runs(), [["/run/start_model_download", { id: "vad", consent: true, catalog_version: "7" }]]);
    await settled();
    // The poll after the start's answer shows the VAD's job, which the step follows.
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "downloading" } });
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), { vad: { id: "vad", job: "v1", observed: "20", target: "vad", apply: { model: "" } } });
    s.answered();
    s.workflow.holdApplies("page", ["vad"], true);
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "ready" } });
    assert.equal(s.runs().length, 1, "the VAD's use is held");
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
});

test("one change moves every step it lets move", async t => {
    const s = await setup(t);
    s.workflow.holdApplies("page", ["rvc"], true);
    await s.follow({ id: "held", target: "rvc", apply: { model: "h" } }, "1");
    await s.follow({ id: "free", target: "asr", apply: { model: "f" } }, "2");
    s.jobs({ held: { job_id: "1", phase: "ready" }, free: { job_id: "2", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "free", job_id: "2", expected: { model: "f" } }]]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
});

test("the pages read what follows from the hook, and the workflow is a domain of its own", async t => {
    const s = await setup(t);
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: true } }, "a1");
    const hook = s.runtime.render(s.workflow.useDownloadWorkflow);
    assert.deepEqual(hook.paired, { asr: "vad" });
    assert.equal(hook.follow, s.workflow.follow);
    assert.equal(hook.holdApplies, s.workflow.holdApplies);
    assert.ok(domainNames(s.runtime.store).includes("downloadWorkflow"));
});

// #1820: a step follows the job the core accepted for its start or check, as the recognition fix's
// wait does (#517, PR #1806), and no other.
test("a step waits for its start's answer, and a job of the model from elsewhere is not applied for it", async t => {
    const s = await setup(t);
    let answer!: (reply: IpcReply) => void;
    s.workflow.follow({ id: "asr", job: null, target: "asr", apply: { model: "m" } }, new Promise<IpcReply>(resolve => { answer = resolve; }));
    // Before the answer names its job, a ready job of the model, started elsewhere, is not this one.
    s.jobs({ asr: { job_id: "elsewhere", phase: "ready" } }, "9");
    assert.deepEqual(s.runs(), []);
    answer(acceptedBy(RUN_START, "asr", "mine", "10"));
    await settled();
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), { asr: { id: "asr", job: "mine", observed: "10", target: "asr", apply: { model: "m" } } });
    s.jobs({ asr: { job_id: "elsewhere", phase: "ready" } }, "9");
    assert.deepEqual(s.runs(), [], "a state older than the answer shows a job from before");
    s.jobs({ asr: { job_id: "mine", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "asr", job_id: "mine", expected: { model: "m" } }]]);
});

test("a start that made no job, or whose answer never came, ends the step: nothing is applied or taken with it", async t => {
    const refused: IpcReply = { ok: false, reason: "refused", endpoint: RUN_START, status: 409, result: { error_code: "download_busy" } };
    for (const answer of [refused, null, { ok: false, reason: "unconfirmed" } as const, replyOf(RUN_START, true)]) {
        const s = await setup(t);
        s.jobs({ asr: { job_id: "elsewhere", phase: "downloading" } });
        await s.follow({ id: "asr", target: "asr", apply: { model: "m" }, companion: { id: "vad", version: "7", onPc: true } }, answer);
        assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {}, JSON.stringify(answer));
        s.jobs({ asr: { job_id: "elsewhere", phase: "ready" } });
        assert.deepEqual(s.runs(), [], JSON.stringify(answer));
    }
});

test("a later download or check of the model that took the step's place ends it", async t => {
    const s = await setup(t);
    await s.follow({ id: "asr", target: "asr", apply: { model: "m" }, companion: { id: "vad", version: "7", onPc: true } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "downloading" } });
    s.jobs({ asr: { job_id: "later", phase: "ready" } }, "12");
    assert.deepEqual([s.runs(), s.workflow.downloadWorkflow.get("steps")], [[], {}]);
});

test("an answer that comes once another step of the model took its place is not that step's", async t => {
    const s = await setup(t);
    let answer!: (reply: IpcReply) => void;
    s.workflow.follow({ id: "asr", job: null, target: "asr", apply: { model: "old" } }, new Promise<IpcReply>(resolve => { answer = resolve; }));
    await s.follow({ id: "asr", target: "asr", apply: { model: "new" } }, "a2");
    answer(replyOf(RUN_START, false));
    await settled();
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), { asr: { id: "asr", job: "a2", observed: "10", target: "asr", apply: { model: "new" } } });
});

test("the VAD the workflow starts follows the job the core accepted for it, and its start without an answer takes none", async t => {
    const s = await setup(t);
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } }, "a1");
    // No job named in the answer to the VAD's start.
    s.jobs({ asr: { job_id: "a1", phase: "applied" } });
    assert.deepEqual(s.runs(), [["/run/start_model_download", { id: "vad", consent: true, catalog_version: "7" }]]);
    await settled();
    s.answered();
    assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {});
    s.jobs({ asr: { job_id: "a1", phase: "applied" }, vad: { job_id: "v1", phase: "ready" } });
    assert.equal(s.runs().length, 1, "the VAD is left for its card's Apply");
});
