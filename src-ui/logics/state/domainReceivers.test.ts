import assert from "node:assert/strict";
import { test } from "vitest";
import { allReceivers, receiverName, receiverOf, registerReceivers } from "./domainReceivers.ts";

test("each endpoint's answer goes to the function its domain registered, with the endpoint", () => {
    const store = {}, taken: unknown[][] = [];
    const updateState = (value: { phase: string }, endpoint: string) => taken.push(["state", value.phase, endpoint]);
    const updateAnswer = (value: string) => taken.push(["answer", value]);
    registerReceivers(store, "gpuCheck", { "/get/data/gpu_check_state": updateState, "/run/start_gpu_check": updateAnswer });
    const state = receiverOf(store, "/get/data/gpu_check_state");
    assert.ok(state);
    assert.equal(state.owner, "gpuCheck");
    assert.equal(state.handler, updateState);
    state.receive({ phase: "running" }, "/get/data/gpu_check_state");
    receiverOf(store, "/run/start_gpu_check")?.receive("started", "/run/start_gpu_check");
    assert.deepEqual(taken, [["state", "running", "/get/data/gpu_check_state"], ["answer", "started"]]);
    assert.equal(receiverOf(store, "/run/stop_gpu_check"), undefined);
    assert.deepEqual([...allReceivers(store).keys()], ["/get/data/gpu_check_state", "/run/start_gpu_check"]);
});

test("a domain made again takes its endpoints back; another domain cannot take them", () => {
    const store = {};
    const first = () => {}, again = () => {};
    registerReceivers(store, "voiceAudition", { "/get/data/voice_audition_state": first });
    registerReceivers(store, "voiceAudition", { "/get/data/voice_audition_state": again });
    assert.equal(receiverOf(store, "/get/data/voice_audition_state")?.handler, again);
    assert.throws(() => registerReceivers(store, "gpuCheck", { "/get/data/voice_audition_state": first }),
        { name: "TypeError", message: "/get/data/voice_audition_state is received by voiceAudition already" });
    assert.equal(receiverOf(store, "/get/data/voice_audition_state")?.handler, again);
});

test("the receivers of one store are not another's", () => {
    const first = {}, second = {};
    registerReceivers(first, "gpuCheck", { "/get/data/gpu_check_state": () => {} });
    assert.equal(receiverOf(second, "/get/data/gpu_check_state"), undefined);
    assert.deepEqual([...allReceivers(second)], []);
    // Another store may give the endpoint to another domain.
    registerReceivers(second, "other", { "/get/data/gpu_check_state": () => {} });
    assert.equal(receiverOf(second, "/get/data/gpu_check_state")?.owner, "other");
    assert.equal(receiverOf(first, "/get/data/gpu_check_state")?.owner, "gpuCheck");
});

// The IPC reference names a receiver by the hook that gives its domain and the function's name.
test("a receiver is named by its domain's hook and its function", () => {
    const updateState = () => {};
    assert.equal(receiverName("voiceAudition", updateState), "useVoiceAudition.updateState");
    assert.equal(receiverName("gpuCheck", { name: "fail" }), "useGpuCheck.fail");
    assert.equal(receiverName("realtimeASR", { name: "updateState" }), "useRealtimeASR.updateState");
});
