import assert from "node:assert/strict";
import { test } from "vitest";
import { acceptedJob, bindJob, followedJob } from "./acceptedJob.ts";
import type { IpcReply } from "../common/inFlightRequests.ts";

// #517 (decision 5 of PR #1781, decided (a)): the core answers a start or a check with the downloads'
// state made under the lock that made the job, so the job that answer shows for the model is the
// one it accepted. Nothing else names it.
test("the job a start made is the one its answer shows for the model, and only an answer names one", () => {
    const START = "/run/start_model_download";
    const state = { observation_id: "1793857837000123456", jobs: {
        "asr-a": { job_id: "new", phase: "queued", received_bytes: 0, total_bytes: 1 },
        "vad-a": { job_id: "vad", phase: "ready", received_bytes: 1, total_bytes: 1 } } };
    assert.deepEqual(acceptedJob({ ok: true, endpoint: START, status: 200, result: state }, "asr-a"),
        { job_id: "new", observation_id: "1793857837000123456" });
    // Nothing started: the sender did not send it while another request waited (null), it did not
    // leave, the core refused it, or the session ended first.
    const none: (IpcReply | null)[] = [null, { ok: false, reason: "not_sent" }, { ok: false, reason: "stopped" },
        { ok: false, reason: "refused", endpoint: START, status: 409, result: { error_code: "download_busy" } }];
    for (const reply of none) assert.equal(acceptedJob(reply, "asr-a"), "none", JSON.stringify(reply));
    // It may have reached the core, but no answer came: its job cannot be told from another's. So
    // too an answer that shows no job of the model.
    assert.equal(acceptedJob({ ok: false, reason: "unconfirmed" }, "asr-a"), "unknown");
    assert.equal(acceptedJob({ ok: false, reason: "relayed" }, "asr-a"), "unknown");
    assert.equal(acceptedJob({ ok: true, endpoint: START, status: 200, result: state }, "diarization"), "unknown");
    assert.equal(acceptedJob({ ok: true, endpoint: START, status: 200, result: null }, "asr-a"), "unknown");
    assert.equal(acceptedJob({ ok: true, endpoint: START, status: 200, result: { jobs: state.jobs } }, "asr-a"), "unknown", "no observation");
    assert.equal(acceptedJob({ ok: true, endpoint: START, status: 200, result: { ...state, jobs: { "asr-a": { job_id: "" } } } }, "asr-a"), "unknown");
});

test("a wait keeps the job its start's answer named, and what it was waiting with", () => {
    const wait = { id: "asr-a", job: null, target: "asr" };
    assert.deepEqual(bindJob(wait, { job_id: "new", observation_id: "10" }), { id: "asr-a", job: "new", observed: "10", target: "asr" });
    assert.deepEqual(wait, { id: "asr-a", job: null, target: "asr" }, "the wait itself is left as it was");
});

test("a wait follows only the job the core accepted, and ends once a later job of the model took its place", () => {
    const ours = { job_id: "new", phase: "ready" };
    const wait = { job: "new", observed: "10" };
    const state = (observation_id: string, jobs: Record<string, { job_id: string; phase: string }>) => ({ observation_id, jobs });
    // Until the start's answer names its job, no job is this download, however it ends.
    assert.equal(followedJob("asr-a", { job: null }, state("12", { "asr-a": { job_id: "other", phase: "applied" } })), null);
    assert.equal(followedJob("asr-a", null, state("12", { "asr-a": ours })), null);
    assert.equal(followedJob(undefined, wait, state("12", { "asr-a": ours })), null, "no model, no job");
    assert.equal(followedJob("asr-a", wait, state("12", { "asr-a": ours })), ours);
    assert.equal(followedJob("asr-a", wait, state("8", { "asr-a": ours })), ours, "its job, in any state that shows it");
    // A state older than the answer, which shows a job from before.
    assert.equal(followedJob("asr-a", wait, state("9", { "asr-a": { job_id: "earlier", phase: "applied" } })), null);
    assert.equal(followedJob("asr-a", wait, state("9", {})), null);
    // A state as new as the answer that shows another job of the model, or none: a later download
    // or check took its place, which the core starts only once this one is done.
    assert.equal(followedJob("asr-a", wait, state("10", { "asr-a": { job_id: "later", phase: "ready" } })), "gone");
    assert.equal(followedJob("asr-a", wait, state("11", { "vad-a": ours })), "gone");
    // Another model's wait reads its own model's job.
    assert.equal(followedJob("vad-a", wait, state("11", { "vad-a": ours })), ours);
    // The counter outgrows a number: it is read as the decimal it is.
    const big = { ...wait, observed: "1793857837000123456" };
    assert.equal(followedJob("asr-a", big, state("1793857837000123455", { "asr-a": { job_id: "earlier", phase: "applied" } })), null);
    assert.equal(followedJob("asr-a", big, state("1793857837000123457", { "asr-a": { job_id: "later", phase: "ready" } })), "gone");
    // An observation that is not a whole decimal is not read as one.
    for (const observation_id of ["12x", "x12", "1 2"]) assert.equal(followedJob("asr-a", wait, state(observation_id, {})), null, observation_id);
    assert.equal(followedJob("asr-a", { job: "new", observed: "x9" }, state("12", {})), null);
    // A state without an observation is not taken as newer.
    assert.equal(followedJob("asr-a", wait, { jobs: { "asr-a": { job_id: "later", phase: "ready" } } }), null);
    assert.equal(followedJob("asr-a", { job: "new" }, state("12", { "asr-a": { job_id: "later", phase: "ready" } })), null, "nor a wait without one");
});
