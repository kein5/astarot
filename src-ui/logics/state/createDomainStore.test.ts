import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { createStore } from "jotai/vanilla";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { domainNames, readyDomains, stopDomains } from "./domainLifecycle.ts";
import { receiverOf } from "./domainReceivers.ts";
import { domainPollNames, startDomainPolls } from "./domainPolls.ts";

type Factory = typeof import("./createDomainStore.ts");

// The factory on a test's store (hookHarness.ts): the window's store is the test's.
async function setup() {
    const runtime = hooks();
    const { createDomainStore } = await loadModule<Factory>(new URL("./createDomainStore.ts", import.meta.url), runtime);
    return { runtime, createDomainStore };
}

interface Snapshot {
    observation_id?: string | null;
    phase: string;
}

test("each field is an atom of its first value, read and written outside React", async () => {
    const { runtime, createDomainStore } = await setup();
    const domain = createDomainStore("example", { open: false, waiting: null as string[] | null, count: 0 });
    assert.equal(domain.name, "example");
    assert.deepEqual(Object.keys(domain.atoms), ["open", "waiting", "count"]);
    assert.equal(runtime.store.get(domain.atoms.open), false);
    assert.equal(domain.get("waiting"), null);
    domain.set("open", true);
    domain.set("waiting", ["model"]);
    assert.equal(runtime.store.get(domain.atoms.open), true);
    assert.deepEqual(domain.get("waiting"), ["model"]);
    // An updater gets the field's value now.
    domain.set("count", count => count + 2);
    domain.set("count", count => count * 10);
    assert.equal(domain.get("count"), 20);
    // A component reads the same value.
    assert.equal(runtime.render(() => domain.useValue("count")), 20);
    assert.deepEqual(runtime.render(() => domain.useValue("waiting")), ["model"]);
});

test("each field has one setter, the same function every time", async () => {
    const { createDomainStore } = await setup();
    const domain = createDomainStore("example", { open: false, count: 1 });
    assert.equal(domain.setters.open, domain.setters.open);
    assert.notEqual(domain.setters.open, domain.setters.count);
    domain.setters.open(true);
    domain.setters.count(count => count + 1);
    assert.equal(domain.get("open"), true);
    assert.equal(domain.get("count"), 2);
});

// A window's store is read at each call, so the domain writes where the window reads.
test("the domain reads and writes the store the window has now", async () => {
    const { runtime, createDomainStore } = await setup();
    const domain = createDomainStore("example", { count: 0 });
    domain.set("count", 1);
    const first = runtime.store;
    runtime.store = createStore();
    assert.equal(domain.get("count"), 0);
    domain.setters.count(5);
    assert.equal(runtime.store.get(domain.atoms.count), 5);
    assert.equal(first.get(domain.atoms.count), 1);
});

test("reset puts the fields given, or every field, back to their first values", async () => {
    const { createDomainStore } = await setup();
    const first = ["first"];
    const domain = createDomainStore("example", { open: false, count: 0, list: first });
    domain.set("open", true);
    domain.set("count", 3);
    domain.set("list", ["second"]);
    domain.reset(["count"]);
    assert.equal(domain.get("count"), 0);
    assert.equal(domain.get("open"), true);
    assert.deepEqual(domain.get("list"), ["second"]);
    domain.reset();
    assert.equal(domain.get("open"), false);
    assert.equal(domain.get("list"), first);
    domain.set("count", 4);
    domain.reset([]);
    assert.equal(domain.get("count"), 4);
});

test("an observed field takes a snapshot only when its observation_id is newer", async () => {
    const { createDomainStore } = await setup();
    const first: Snapshot = { observation_id: "0", phase: "idle" };
    const domain = createDomainStore("example", { state: first, other: first, count: 0 }, { observed: ["state"] });
    assert.equal(domain.accept("state", { observation_id: "5", phase: "running" }), true);
    assert.equal(domain.accept("state", { observation_id: "5", phase: "late" }), false);
    assert.equal(domain.accept("state", { observation_id: "4", phase: "older" }), false);
    for (const observation_id of [undefined, null, "", "bad", "-1", "1.5"]) {
        assert.equal(domain.accept("state", { observation_id, phase: "broken" }), false, String(observation_id));
    }
    assert.equal(domain.accept("state", null), false);
    assert.equal(domain.accept("state", { observation_id: "6", phase: "done" }), true);
    // The caller sets the field: accept only answers.
    assert.equal(domain.get("state"), first);
    // Resetting other fields keeps the last observation; resetting the field forgets it.
    domain.reset(["count", "other"]);
    assert.equal(domain.accept("state", { observation_id: "2", phase: "restarted" }), false);
    domain.reset(["state"]);
    assert.equal(domain.accept("state", { observation_id: "2", phase: "restarted" }), true);
    domain.reset();
    assert.equal(domain.accept("state", { observation_id: "1", phase: "again" }), true);
});

// The first value counts as the last observation until a snapshot is taken (polledState.ts).
test("an observed field starts from the observation_id of its first value", async () => {
    const { createDomainStore } = await setup();
    const domain = createDomainStore("example", { state: { observation_id: "10", phase: "idle" } }, { observed: ["state"] });
    assert.equal(domain.accept("state", { observation_id: "9", phase: "older" }), false);
    assert.equal(domain.accept("state", { observation_id: "11", phase: "newer" }), true);
});

test("a domain says what it does when the core stops and starts, on its window's store", async () => {
    const { runtime, createDomainStore } = await setup();
    const ran: string[] = [];
    const voice = createDomainStore("voice", { pending: true });
    voice.lifecycle({ backendStopped: () => { voice.set("pending", false); ran.push("voice stopped"); }, backendReady: () => ran.push("voice ready") });
    const catalog = createDomainStore("catalog", { catalog: null });
    catalog.lifecycle({ backendReady: () => ran.push("catalog ready") });
    assert.deepEqual(domainNames(runtime.store), ["voice", "catalog"]);
    stopDomains(runtime.store);
    readyDomains(runtime.store);
    assert.deepEqual(ran, ["voice stopped", "voice ready", "catalog ready"]);
    assert.equal(voice.get("pending"), false);
    // Another test's store has none of them.
    assert.deepEqual(domainNames(createStore()), []);
});

test("a domain's receivers are its own, on its window's store", async () => {
    const { runtime, createDomainStore } = await setup();
    const check = createDomainStore("gpuCheck", { phase: "idle" });
    const updateState = (value: { phase: string }) => check.set("phase", value.phase);
    check.receive({ "/get/data/gpu_check_state": updateState });
    const receiver = receiverOf(runtime.store, "/get/data/gpu_check_state");
    assert.equal(receiver?.owner, "gpuCheck");
    receiver?.receive({ phase: "running" }, "/get/data/gpu_check_state");
    assert.equal(check.get("phase"), "running");
    assert.equal(receiverOf(createStore(), "/get/data/gpu_check_state"), undefined);
});

test("a domain's polls ask while the fields they read say it is busy", async context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const { runtime, createDomainStore } = await setup();
    const asked: string[] = [];
    const audition = createDomainStore("voiceAudition", { phase: "idle", other: 0, stage: "none" });
    audition.poll({ every: 300, fields: ["phase"], busy: () => audition.get("phase") === "playing", ask: () => asked.push("state") });
    audition.poll({ every: 500, fields: ["stage"], busy: () => audition.get("stage") === "loading", ask: () => asked.push("stage") });
    assert.deepEqual(domainPollNames(runtime.store), ["voiceAudition.0", "voiceAudition.1"]);
    const stop = startDomainPolls(runtime.store, () => false);
    audition.set("phase", "playing");
    vi.advanceTimersByTime(300);
    assert.deepEqual(asked, ["state"]);
    // A field the poll does not read changes nothing.
    audition.set("other", 1);
    vi.advanceTimersByTime(300);
    assert.deepEqual(asked, ["state", "state"]);
    audition.set("stage", "loading");
    audition.set("phase", "ended");
    vi.advanceTimersByTime(500);
    assert.deepEqual(asked, ["state", "state", "stage"]);
    stop();
    vi.advanceTimersByTime(5000);
    assert.equal(asked.length, 3);
    // Stopped polls no longer follow the fields: a domain busy again asks nothing.
    audition.set("phase", "idle");
    audition.set("phase", "playing");
    vi.advanceTimersByTime(5000);
    assert.equal(asked.length, 3);
});

test("a domain's poll follows another domain's atoms it watches", async context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const { runtime, createDomainStore } = await setup();
    const asked: string[] = [];
    const voice = createDomainStore("voice", { starting: false });
    const speech = createDomainStore("speechServers", { active: false });
    speech.poll({ every: 500, fields: ["active"], watch: [voice.atoms.starting], ask: () => asked.push("state"),
        busy: () => speech.get("active") || voice.get("starting") });
    const stop = startDomainPolls(runtime.store, () => false);
    voice.set("starting", true);
    vi.advanceTimersByTime(500);
    assert.deepEqual(asked, ["state"]);
    voice.set("starting", false);
    vi.advanceTimersByTime(2000);
    assert.deepEqual(asked, ["state"]);
    stop();
});
