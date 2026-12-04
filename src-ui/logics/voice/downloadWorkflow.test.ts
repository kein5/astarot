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
    // Answers a test gives instead, in turn, by endpoint: a reply, or a promise of one that comes
    // when the test says.
    const replies: Record<string, (IpcReply | Promise<IpcReply>)[]> = {};
    const answer = (endpoint: string, data?: Record<string, unknown>): IpcReply | Promise<IpcReply> => {
        const given = replies[endpoint]?.shift();
        if (given) return given;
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
    return { runtime, calls, runs, jobs, answered, store, workflow, follow, accepts, replies };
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
    assert.equal(s.runs().length, 1, "the Apply's own answer is still on its way");
    await settled();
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

// #517 (on a real PC, 2026-12-04): the VAD's start went while the recognition model's Apply still
// verified its file (about 11 s), and the core refused it as busy; it was never sent again, and
// nothing said so. The requests stop waiting for their answer after 10 s, and the state did not show
// the Apply. The VAD now waits for the Apply's own answer, is sent again when the core still finds a
// download under way, and its card says why when it could not start.
const busy: IpcReply = { ok: false, reason: "refused", endpoint: RUN_START, status: 409, result: { error_code: "download_busy" } };

test("the VAD waits for the recognition model's Apply to answer, though the requests stopped waiting and the state shows it ready", async t => {
    const s = await setup(t);
    let applied!: (reply: IpcReply) => void;
    s.replies["/run/apply_model_download"] = [new Promise<IpcReply>(resolve => { applied = resolve; })];
    s.accepts.vad = "v1";
    await s.follow({ id: "asr", target: "asr", apply: { model: "" }, companion: { id: "vad", version: "7", onPc: false } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "ready" } });
    assert.deepEqual(s.runs(), [["/run/apply_model_download", { id: "asr", job_id: "a1", expected: { model: "" } }]]);
    // No answer after 10 s: the requests stop waiting (useModelDownloads' expireUnconfirmed), and the
    // state, which has not shown the Apply verifying, still shows the job ready.
    s.store.set("pending", null);
    s.jobs({ asr: { job_id: "a1", phase: "ready" } }, "12");
    await settled();
    assert.equal(s.runs().length, 1, "the core refuses any start while the Apply verifies");
    applied({ ok: true, endpoint: "/run/apply_model_download", status: 200, result: { observation_id: "13", jobs: {} } });
    await settled();
    assert.deepEqual(s.runs().at(-1), [RUN_START, { id: "vad", consent: true, catalog_version: "7" }]);
});

test("a VAD start the core refuses as busy is sent again once a read made after it has its answer, and its card is told after the last", async t => {
    // Refused once, then taken: the VAD is followed as it would have been.
    const s = await setup(t);
    s.replies[RUN_START] = [busy];
    s.accepts.vad = "v1";
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await settled();
    await settled();
    assert.deepEqual(s.calls.map(([endpoint]) => endpoint), [RUN_START, "/get/data/model_download_state", RUN_START],
        "the downloads are read again, and the start sent again once that answer has come");
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, vad: { job_id: "v1", phase: "ready" } }, "21");
    assert.deepEqual(s.runs().at(-1), ["/run/apply_model_download", { id: "vad", job_id: "v1", expected: { model: "" } }]);
    assert.deepEqual(s.workflow.downloadWorkflow.get("missed"), {});

    // Still busy when the read answers: it waits for the download under way, then goes.
    const waits = await setup(t);
    waits.replies[RUN_START] = [busy];
    let read!: (reply: IpcReply) => void;
    waits.replies["/get/data/model_download_state"] = [new Promise<IpcReply>(resolve => { read = resolve; })];
    await waits.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    waits.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await settled();
    waits.jobs({ asr: { job_id: "a1", phase: "ready" }, rvc: { job_id: "r1", phase: "downloading" } });
    read({ ok: true, endpoint: "/get/data/model_download_state", status: 200, result: null });
    await settled();
    assert.equal(waits.runs().length, 1, "another download is under way");
    waits.jobs({ asr: { job_id: "a1", phase: "ready" }, rvc: { job_id: "r1", phase: "ready" } });
    assert.equal(waits.runs().length, 2);

    // Busy every time: after the last try, the recognition model's card says why, with the VAD's job
    // from before, until the VAD has one of its own.
    const last = await setup(t);
    last.replies[RUN_START] = Array.from({ length: last.workflow.COMPANION_BUSY_TRIES }, () => busy);
    await last.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    last.jobs({ asr: { job_id: "a1", phase: "ready" }, vad: { job_id: "v0", phase: "failed" } });
    for (let i = 0; i < last.workflow.COMPANION_BUSY_TRIES * 2; i++) await settled();
    assert.equal(last.runs().length, last.workflow.COMPANION_BUSY_TRIES);
    assert.deepEqual(last.workflow.downloadWorkflow.get("missed"), { asr: { id: "vad", code: "download_busy", before: "v0" } });
    assert.deepEqual(last.workflow.downloadWorkflow.get("steps"), {});
    // A new download of the recognition model with its VAD starts over.
    await last.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a2", "30");
    assert.deepEqual(last.workflow.downloadWorkflow.get("missed"), {});
});

test("a VAD start refused for another reason is not sent again, and its card is told why", async t => {
    const s = await setup(t);
    s.replies[RUN_START] = [{ ok: false, reason: "refused", endpoint: RUN_START, status: 409, result: { error_code: "insufficient_space" } }];
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "applied" } });
    await settled();
    await settled();
    assert.equal(s.runs().length, 1);
    assert.deepEqual(s.workflow.downloadWorkflow.get("missed"), { asr: { id: "vad", code: "insufficient_space", before: null } });
    // The core stopped or started again: what was asked of it goes, and so does what it said.
    stopDomains(s.runtime.store);
    assert.deepEqual(s.workflow.downloadWorkflow.get("missed"), {});
});

test("an answer that comes once the step has gone or another took its place changes nothing", async t => {
    // The VAD's start is answered after the core stopped: nothing is followed, and nothing is said.
    const s = await setup(t);
    let started!: (reply: IpcReply) => void;
    s.replies[RUN_START] = [new Promise<IpcReply>(resolve => { started = resolve; })];
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "ready" } });
    stopDomains(s.runtime.store);
    started(acceptedBy(RUN_START, "vad", "v1", "20"));
    await settled();
    assert.deepEqual([s.workflow.downloadWorkflow.get("steps"), s.workflow.downloadWorkflow.get("missed")], [{}, {}]);

    // The read after a busy refusal is answered after the core stopped: nothing is sent, nothing is said.
    const read = await setup(t);
    let reread!: (reply: IpcReply) => void;
    read.replies[RUN_START] = [busy];
    read.replies["/get/data/model_download_state"] = [new Promise<IpcReply>(resolve => { reread = resolve; })];
    await read.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    read.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await settled();
    stopDomains(read.runtime.store);
    reread({ ok: false, reason: "stopped" });
    await settled();
    assert.equal(read.runs().length, 1);
    assert.deepEqual([read.workflow.downloadWorkflow.get("steps"), read.workflow.downloadWorkflow.get("missed")], [{}, {}]);

    // A new download of the recognition model took the step's place: the old start's refusal is not its.
    const replaced = await setup(t);
    let refused!: (reply: IpcReply) => void;
    replaced.replies[RUN_START] = [new Promise<IpcReply>(resolve => { refused = resolve; })];
    await replaced.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    replaced.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await replaced.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a2", "30");
    refused({ ok: false, reason: "refused", endpoint: RUN_START, status: 409, result: { error_code: "insufficient_space" } });
    await settled();
    assert.deepEqual(replaced.workflow.downloadWorkflow.get("missed"), {});
    assert.equal(replaced.workflow.downloadWorkflow.get("steps").asr?.job, "a2");

    // The Apply's answer comes once the core stopped: the step it would free is gone.
    const late = await setup(t);
    let applied!: (reply: IpcReply) => void;
    late.replies["/run/apply_model_download"] = [new Promise<IpcReply>(resolve => { applied = resolve; })];
    await late.follow({ id: "asr", target: "asr", apply: { model: "" }, companion: { id: "vad", version: "7", onPc: false } }, "a1");
    late.jobs({ asr: { job_id: "a1", phase: "ready" } });
    stopDomains(late.runtime.store);
    applied({ ok: true, endpoint: "/run/apply_model_download", status: 200, result: null });
    await settled();
    assert.deepEqual(late.workflow.downloadWorkflow.get("steps"), {});
});

test("why a VAD start made no job is said in the cards' words", async t => {
    const cases: [string, IpcReply, string][] = [
        ["refused without a code", { ok: false, reason: "refused", endpoint: RUN_START, status: 500, result: {} }, "download_failed"],
        ["no answer", { ok: false, reason: "unconfirmed" }, "request_unconfirmed"],
        ["handed to another window", { ok: false, reason: "relayed" }, "request_unconfirmed"],
        ["not sent", { ok: false, reason: "not_sent" }, "backend_unavailable"],
    ];
    for (const [label, reply, code] of cases) {
        const s = await setup(t);
        s.replies[RUN_START] = [reply];
        await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
        s.jobs({ asr: { job_id: "a1", phase: "applied" } });
        await settled();
        await settled();
        assert.deepEqual(s.workflow.downloadWorkflow.get("missed"), { asr: { id: "vad", code, before: null } }, label);
        assert.equal(s.runs().length, 1, label);
    }
});

// Each answer is its own request's: an answer that comes once a later download of the model took the
// step's place, with a request of its own on its way, leaves that one to its own answer.
test("a later download of the model waits for its own answers, not the earlier one's", async t => {
    const held = () => { let answer!: (reply: IpcReply) => void; const reply = new Promise<IpcReply>(resolve => { answer = resolve; }); return { reply, answer }; };
    const later = async (s: Awaited<ReturnType<typeof setup>>, step: Omit<DownloadStep, "job" | "id" | "target">) => {
        await s.follow({ id: "asr", target: "asr", ...step }, "a2", "30");
        s.store.set("pending", null);
        s.jobs({ asr: { job_id: "a2", phase: "ready" } }, "31");
    };

    // The earlier VAD start's refusal comes while the later one's start waits.
    const starts = await setup(t);
    const [first, second] = [held(), held()];
    starts.replies[RUN_START] = [first.reply, second.reply];
    await starts.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    starts.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await later(starts, { companion: { id: "vad", version: "7", onPc: false } });
    assert.equal(starts.runs().length, 2);
    first.answer({ ok: false, reason: "refused", endpoint: RUN_START, status: 409, result: { error_code: "insufficient_space" } });
    await settled();
    assert.deepEqual(starts.workflow.downloadWorkflow.get("missed"), {});
    assert.equal(starts.workflow.downloadWorkflow.get("steps").asr?.starting, true);

    // The earlier read after a busy refusal answers while the later one's read waits.
    const reads = await setup(t);
    const [read1, read2] = [held(), held()];
    reads.replies[RUN_START] = [busy, busy];
    reads.replies["/get/data/model_download_state"] = [read1.reply, read2.reply];
    await reads.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
    reads.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await settled();
    await later(reads, { companion: { id: "vad", version: "7", onPc: false } });
    await settled();
    assert.equal(reads.runs().length, 2);
    read1.answer({ ok: true, endpoint: "/get/data/model_download_state", status: 200, result: null });
    await settled();
    assert.equal(reads.runs().length, 2, "the later start waits for its own read");
    read2.answer({ ok: true, endpoint: "/get/data/model_download_state", status: 200, result: null });
    await settled();
    assert.equal(reads.runs().length, 3);

    // The earlier Apply answers, late, while the later one's Apply waits.
    const applies = await setup(t);
    const [apply1, apply2] = [held(), held()];
    applies.replies["/run/apply_model_download"] = [apply1.reply, apply2.reply];
    await applies.follow({ id: "asr", target: "asr", apply: { model: "" }, companion: { id: "vad", version: "7", onPc: false } }, "a1");
    applies.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await later(applies, { apply: { model: "" }, companion: { id: "vad", version: "7", onPc: false } });
    assert.deepEqual(applies.runs().map(([, data]) => data?.job_id), ["a1", "a2"]);
    applies.store.set("pending", null);
    apply1.answer({ ok: true, endpoint: "/run/apply_model_download", status: 200, result: null });
    await settled();
    assert.equal(applies.runs().length, 2, "the VAD waits for the later model's own Apply");
    apply2.answer({ ok: true, endpoint: "/run/apply_model_download", status: 200, result: null });
    await settled();
    assert.equal(applies.runs().at(-1)?.[0], RUN_START);
});

// A read after a busy refusal that failed does not show that nothing is under way: the start is not
// sent again on the state the UI held before, and the card says why.
test("a VAD start is not sent again when the read after a busy refusal fails", async t => {
    const cases: [string, IpcReply, string][] = [
        ["refused", { ok: false, reason: "refused", endpoint: "/get/data/model_download_state", status: 423, result: { error_code: "request_locked" } }, "request_locked"],
        ["no answer", { ok: false, reason: "unconfirmed" }, "request_unconfirmed"],
        ["not sent", { ok: false, reason: "not_sent" }, "backend_unavailable"],
    ];
    for (const [label, read, code] of cases) {
        const s = await setup(t);
        s.replies[RUN_START] = [busy];
        s.replies["/get/data/model_download_state"] = [read];
        await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false } }, "a1");
        s.jobs({ asr: { job_id: "a1", phase: "ready" } });
        await settled();
        await settled();
        assert.equal(s.runs().length, 1, label);
        assert.deepEqual(s.workflow.downloadWorkflow.get("missed"), { asr: { id: "vad", code, before: null } }, label);
        assert.deepEqual(s.workflow.downloadWorkflow.get("steps"), {}, label);
    }
});

// The review's consent covered the VAD: a start the core took is followed, and applied once ready,
// even when a later download of the recognition model took the step's place before its answer came.
test("a VAD start the core took is followed though a later download of the recognition model took the step's place", async t => {
    const s = await setup(t);
    let started!: (reply: IpcReply) => void;
    s.replies[RUN_START] = [new Promise<IpcReply>(resolve => { started = resolve; })];
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "ready" } });
    await s.follow({ id: "asr", target: "asr", apply: { model: "" } }, "a2", "30");
    started(acceptedBy(RUN_START, "vad", "v1", "31"));
    await settled();
    assert.equal(s.workflow.downloadWorkflow.get("steps").asr?.job, "a2", "the later download keeps its step");
    s.answered();
    s.jobs({ asr: { job_id: "a2", phase: "downloading" }, vad: { job_id: "v1", phase: "ready" } }, "32");
    assert.deepEqual(s.runs().at(-1), ["/run/apply_model_download", { id: "vad", job_id: "v1", expected: { model: "" } }]);
});

// The VAD's start waits for its answer past the requests' 10 s; meanwhile the VAD is downloaded from its
// own card, which asks for its own step. The earlier start's answer, when it comes, does not take that
// step's place: the later download is applied as its page asked.
test("a late answer to the VAD's start leaves a later step of the VAD its own job", async t => {
    const s = await setup(t);
    let started!: (reply: IpcReply) => void;
    s.replies[RUN_START] = [new Promise<IpcReply>(resolve => { started = resolve; })];
    await s.follow({ id: "asr", target: "asr", companion: { id: "vad", version: "7", onPc: false, expected: { model: "" } } }, "a1");
    s.jobs({ asr: { job_id: "a1", phase: "ready" } });
    s.store.set("pending", null);
    await s.follow({ id: "vad", target: "vad", apply: { model: "/mine.gguf" } }, "v2", "40");
    started(acceptedBy(RUN_START, "vad", "v1", "30"));
    await settled();
    assert.equal(s.workflow.downloadWorkflow.get("steps").vad?.job, "v2");
    s.answered();
    s.jobs({ asr: { job_id: "a1", phase: "ready" }, vad: { job_id: "v2", phase: "ready" } }, "41");
    assert.deepEqual(s.runs().at(-1), ["/run/apply_model_download", { id: "vad", job_id: "v2", expected: { model: "/mine.gguf" } }]);
});
