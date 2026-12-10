import assert from "node:assert/strict";
import { test } from "vitest";
import { createLanguageMutationCoordinator } from "./languageMutationCoordinator.ts";
import type { LanguageMutationResponse, LanguageMutationWrite } from "./languageMutationCoordinator.ts";
import { unchecked } from "../test/hookHarness.ts";

const snapshot = { tab: "1", your: { 1: "Japanese" }, target: { 1: "English" }, selectedEngines: { 1: "CTranslate2" } };
const request = (requestId: string, source = "vr"): LanguageMutationWrite => ({ requestId, source, endpoint: "/set/data/selected_target_languages", expectedSnapshot: snapshot });
const setup = () => createLanguageMutationCoordinator(() => {});

// CT-42 (docs/spec/contracts.md): only the answer to the change completes it.
test("push notifications and GETs cannot complete a language save", () => {
    const coordinator = setup();
    const write = request("vr-1");
    assert.equal(coordinator.begin(write, snapshot), true);
    for (const endpoint of ["/run/selected_target_languages", "/get/data/selected_target_languages"]) {
        assert.equal(coordinator.complete({ endpoint, status: 200 }), null);
        assert.equal(coordinator.getState().inFlight?.requestId, "vr-1");
    }
    assert.equal(coordinator.complete({ endpoint: write.endpoint, status: 200 })?.requestId, "vr-1");
    assert.equal(coordinator.getState().lastVrResult?.kind, "success");
});

// CT-42 (docs/spec/contracts.md): each change is matched to its request.
// #1327: the core repeats the write's requestId as request_id, so the answer to another write to
// the same endpoint (the settings window's) does not end this one. A line without one is matched
// by its endpoint, as before.
test("only the answer that names the write's requestId completes it", () => {
    const coordinator = setup();
    const write = request("vr-1");
    assert.equal(coordinator.begin(write, snapshot), true);
    assert.equal(coordinator.complete({ endpoint: write.endpoint, status: 200, request_id: "settings-window" }), null);
    assert.equal(coordinator.getState().inFlight?.requestId, "vr-1");
    assert.equal(coordinator.complete({ endpoint: write.endpoint, status: 400, request_id: "vr-1" })?.requestId, "vr-1");
    assert.equal(coordinator.getState().lastVrResult?.kind, "failure");
    assert.equal(coordinator.begin(request("vr-2"), snapshot), true);
    assert.equal(coordinator.complete({ endpoint: write.endpoint, status: 200 })?.requestId, "vr-2");
});

test("PC and VR writes are admitted one at a time; rejection retains the owner", () => {
    const coordinator = setup();
    assert.equal(coordinator.begin(request("pc-1", "pc"), snapshot), true);
    assert.equal(coordinator.begin(request("vr-2"), snapshot), false);
    assert.equal(coordinator.getState().inFlight?.requestId, "pc-1");
    assert.equal(coordinator.getState().lastVrResult?.requestId, "vr-2");
    coordinator.complete({ endpoint: request("pc-1").endpoint, status: 200 });
    assert.equal(coordinator.getState().lastVrResult?.kind, "rejected");
});

test("stale preset or dictionaries cannot overwrite the main snapshot", () => {
    for (const field of Object.keys(snapshot)) {
        const coordinator = setup();
        const current = { ...snapshot, [field]: "changed on PC" };
        assert.equal(coordinator.begin(request("stale"), current), false);
        assert.equal(coordinator.getState().lastVrResult?.reason, "stale");
        assert.equal(coordinator.getState().inFlight, null);
    }
});

test("a log line or another non-final status keeps the write in flight", () => {
    for (const status of [348, 100, 302, undefined]) {
        const coordinator = setup();
        const write = request(String(status));
        coordinator.begin(write, snapshot);
        // On purpose: a status the backend may also leave out (undefined).
        assert.equal(coordinator.complete(unchecked<LanguageMutationResponse>({ endpoint: write.endpoint, status })), null);
        assert.equal(coordinator.getState().inFlight?.requestId, String(status));
    }
});

test("every final error, 403 and 409 among them, releases pending ownership as a failure", () => {
    for (const status of [400, 403, 404, 409, 423, 500]) {
        const coordinator = setup();
        const write = request(String(status));
        coordinator.begin(write, snapshot);
        coordinator.complete({ endpoint: write.endpoint, status });
        assert.equal(coordinator.getState().inFlight, null);
        assert.equal(coordinator.getState().lastVrResult?.kind, "failure");
        assert.equal(coordinator.getState().lastVrResult?.status, status);
    }
});

test("timeout retains ownership, blocks retry, and attributes the late ACK to its original request", () => {
    const coordinator = setup();
    coordinator.begin(request("old"), snapshot);
    assert.equal(coordinator.markUnconfirmed("old", "timeout"), true);
    assert.equal(coordinator.begin(request("retry"), snapshot), false);
    assert.equal(coordinator.getState().inFlight?.requestId, "old");
    coordinator.complete({ endpoint: request("old").endpoint, status: 200 });
    assert.equal(coordinator.getState().lastVrResult?.requestId, "old");
    assert.equal(coordinator.getState().lastVrResult?.kind, "success");
});

test("late write errors cannot replace an already received success", () => {
    const coordinator = setup();
    coordinator.begin(request("saved"), snapshot);
    coordinator.complete({ endpoint: request("saved").endpoint, status: 200 });
    assert.equal(coordinator.markUnconfirmed("saved", "write-unconfirmed"), false);
    assert.equal(coordinator.failBeforeSend("saved", "missing"), null);
    assert.equal(coordinator.getState().lastVrResult?.kind, "success");
});

test("config rejection and backend restart do not falsely finish another request", () => {
    const coordinator = setup();
    coordinator.begin(request("first"), snapshot);
    coordinator.reject(request("locked"), "config-open");
    assert.equal(coordinator.getState().inFlight?.requestId, "first");
    coordinator.reset();
    assert.equal(coordinator.getState().inFlight, null);
    assert.equal(coordinator.getState().lastVrResult?.requestId, "first");
    assert.equal(coordinator.getState().lastVrResult?.reason, "backend-restarted");
});

test("definitely unsent operations can release the guard", () => {
    const coordinator = setup();
    coordinator.begin(request("unsent"), snapshot);
    coordinator.failBeforeSend("unsent", "backend-unavailable");
    assert.equal(coordinator.getState().inFlight, null);
    assert.equal(coordinator.getState().lastVrResult?.kind, "failure");
});

test("a snapshot whose keys were reordered by the Tauri emit round trip is the same snapshot", () => {
    // VR -> main の emit では、キーが辞書順 (最上位も内側も) に並び替わって届く
    const sorted = (value: unknown): unknown => value && typeof value === "object" && !Array.isArray(value)
        ? Object.fromEntries(Object.keys(value).sort().map(key => [key, sorted(Reflect.get(value, key))])) : value;
    const main = { tab: "1", your: { 1: { language: "Japanese", country: "Japan", enable: true } },
        target: { 1: { language: "English", country: "United States", enable: true } }, selectedEngines: { 1: "CTranslate2" } };
    const coordinator = setup();
    const write = { ...request("vr-order"), expectedSnapshot: sorted(main) };
    assert.notEqual(JSON.stringify(write.expectedSnapshot), JSON.stringify(main)); // 素の比較では食い違う
    assert.equal(coordinator.begin(write, main), true);
});
