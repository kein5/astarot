import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { hooks, loadModule, unchecked, windowState } from "../test/hookHarness.ts";
import * as recovery from "./pendingRequestRecovery.ts";
import * as exitExpectation from "./sidecarExitExpectation.ts";
import type { ExitExpectingSession } from "./sidecarExitExpectation.ts";
import * as inFlight from "./inFlightRequests.ts";
import type { LanguageMutationRequest } from "../main/languageMutationCoordinator.ts";

// The client and the adapter run with the real recovery, exit expectation and in-flight modules:
// the ones this file imports, so the test and the client share their state.
const { pendingRequestRecovery } = recovery;
const { rejectExpectedExit } = exitExpectation;

// The store's fields the client reads, as the tests set them. rejectLanguage is the stand-in
// language owner's: it refuses the language writes while true.
interface StandInStore {
    backend_subprocess: { write: (line: string) => unknown } | null;
    backend_session: ExitExpectingSession;
    backend_stopped?: boolean;
    is_vr_panel?: boolean;
    rejectLanguage?: boolean;
    // The line being read answers the other window's request, whose notices that window shows.
    quiet?: boolean;
}

// A notice the client raised, as it puts it in the notification atom.
interface Notice {
    status: string;
    message: string;
    category_id: string | null;
    options: unknown;
}

async function setup() {
    // Exercise the actual transport; only Tauri, the notification atom and the language owner are stubs.
    const store: StandInStore = { backend_subprocess: null, backend_session: { expectedExits: new Map() } };
    const events: unknown[][] = [], notices: Notice[] = [], languageRequests: LanguageMutationRequest[] = [];
    const client = await loadModule<typeof import("./ipcClient.ts")>(new URL("./ipcClient.ts", import.meta.url), hooks(), {
        "@store": { ...windowState(store), Atom_NotificationStatus: "notification" },
        jotai: { getDefaultStore: () => ({ set: (_atom: unknown, value: { data: Notice }) => notices.push(value.data) }) },
        i18next: { t: (key: string) => key },
        "./noticeScope.ts": { noticesQuiet: () => store.quiet === true },
        "js-base64": { encode: (value: string) => Buffer.from(value).toString("base64") },
        "./pendingRequestRecovery.ts": recovery,
        "./sidecarExitExpectation.ts": exitExpectation,
        "./inFlightRequests.ts": inFlight,
        "./vrPanelSend.ts": { sendToMain: async (...args: unknown[]) => events.push(["relay", ...args]) },
        "../main/languageMutations": {
            isLanguageMutation: (path: string) => path === "/set/data/selected_target_languages",
            beginLanguageMutation: (request: LanguageMutationRequest) => {
                events.push(["begin", request.requestId]);
                languageRequests.push(request);
                return !store.rejectLanguage;
            },
            createLanguageRequestId: () => "language-request",
            getLanguageSnapshot: () => ({ current: true }),
            failLanguageMutationBeforeSend: (id: string) => events.push(["before-send", id]),
            languageMutationWriteUnconfirmed: (id: string) => events.push(["unconfirmed", id]),
            failLanguageRead: (endpoint: string) => events.push(["read-failed", endpoint]),
        },
    });
    const { asyncStdoutToPython, useStdoutToPython } = await loadModule<typeof import("./useStdoutToPython.ts")>(new URL("./useStdoutToPython.ts", import.meta.url), hooks(), {
        "@store": windowState(store),
        "./ipcClient.ts": client,
    });
    let value = { state: "pending", data: 9000 };
    pendingRequestRecovery.register({ endpoints: ["/set/data/osc_port", "/get/data/osc_port"], read: "/get/data/osc_port",
        restore: () => { const changed = value.state === "pending"; value = { ...value, state: "ok" }; return changed; } });
    // The line the core would answer a written request with: its endpoint and request_id.
    const answer = (line: string, status: number, result: unknown) => {
        const { endpoint, request_id } = JSON.parse(line) as { endpoint: string; request_id?: string };
        return { endpoint, status, result, request_id };
    };
    return { store, events, notices, languageRequests, client, answer, send: asyncStdoutToPython, useStdoutToPython, get value() { return value; } };
}

test("a settings write gives its own answer, never a matching read or another write's", async () => {
    const subject = await setup(), endpoint = "/set/data/realtime_asr_settings", writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); } };
    let completed = false;
    const saving = subject.send(endpoint, { vocabulary: { terms: ["a = b"] } }, undefined, undefined, {}).then((response: unknown) => { completed = true; return response; });
    await Promise.resolve();
    const { request_id } = subject.answer(writes[0], 200, {});
    assert.equal(subject.client.receiveReply({ endpoint: "/get/data/realtime_asr_settings", status: 200, result: {}, request_id: "elsewhere" }), null);
    assert.equal(subject.client.receiveReply({ endpoint, status: 200, result: {} }), null, "an answer without a request_id is not this write's");
    assert.equal(subject.client.receiveReply({ endpoint, status: 200, result: {}, request_id: "another-write" }), null);
    assert.equal(subject.client.receiveReply({ endpoint: "/get/data/realtime_asr_settings", status: 200, result: {}, request_id }), null,
        "the request_id with another endpoint answers something else");
    await Promise.resolve();
    assert.equal(completed, false);
    const reply = subject.answer(writes[0], 200, { vocabulary: { terms: ["a=b"] } });
    assert.equal(subject.client.receiveReply(reply), "notify");
    assert.deepEqual(await saving, { endpoint, status: 200, result: reply.result });
    assert.deepEqual(Object.keys(JSON.parse(writes[0])), ["endpoint", "data", "request_id"], "the line only adds its request_id");
    assert.equal(typeof request_id, "string");
});

// SEC-02: a request relayed for the VR panel carries its origin, which the backend checks.
test("a relayed request is marked for the backend, and the main window's own requests are not", async () => {
    const subject = await setup(), writes: object[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(JSON.parse(line)); } };
    await subject.send("/set/enable/translation", undefined, undefined, "vr_panel");
    await subject.send("/set/enable/translation");
    assert.deepEqual(writes, [{ endpoint: "/set/enable/translation", origin: "vr_panel" }, { endpoint: "/set/enable/translation" }]);
});

// A refused relay restores the value the main window showed as pending.
test("a refused relayed write restores its pending value", async () => {
    const subject = await setup();
    const writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    // A settings write waits for its own response; the refusal is that response.
    const saving = subject.send("/set/data/osc_port", 9001, undefined, "vr_panel", {});
    await new Promise(resolve => setTimeout(resolve, 0));
    const refusal = subject.answer(writes[0], 403, { error_code: "vr_panel_request_refused" });
    pendingRequestRecovery.receive(refusal, () => {});
    subject.client.receiveReply(refusal);
    assert.deepEqual(await saving, { endpoint: "/set/data/osc_port", status: 403, result: refusal.result });
    assert.equal(subject.value.state, "ok");
});

test("backend recovery releases pending settings response owners", async () => {
    const subject = await setup();
    subject.store.backend_subprocess = { write: async () => true };
    const saving = subject.send("/set/data/voice_settings", {}, undefined, undefined, {});
    pendingRequestRecovery.stop();
    assert.equal(await saving, false);
});

// Before #1327 an uncertain write blocked the next one, whose answer could not be told from its
// own. Each answer now names its request, so the next write goes, and the late answer of the
// uncertain one settles nothing.
test("an uncertain settings write restores its pending control and does not block the next one", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup(), endpoint = "/set/data/hotkeys", writes: string[] = [];
    let restores = 0;
    pendingRequestRecovery.register({ endpoints: [endpoint], restore: () => { restores++; return true; } });
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); throw Error("unknown delivery"); } };
    assert.equal(await subject.send(endpoint, { toggle_translation: ["Ctrl", "T"] }, undefined, undefined, {}), false);
    assert.equal(restores, 1);
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    const next = subject.send(endpoint, { toggle_translation: ["Ctrl", "N"] }, undefined, undefined, {});
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(writes.length, 2);
    assert.equal(subject.client.receiveReply(subject.answer(writes[0], 200, { late: true })), null);
    const reply = subject.answer(writes[1], 200, { toggle_translation: ["Ctrl", "N"] });
    assert.equal(subject.client.receiveReply(reply), "notify");
    assert.deepEqual(await next, { endpoint, status: 200, result: reply.result });
});

for (const mode of ["missing", "false", "throw", "reject"]) test(`actual transport restores on ${mode} without a success notification`, async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup();
    if (mode !== "missing") subject.store.backend_subprocess = { write: () => {
        if (mode === "throw") throw Error("synchronous");
        return mode === "reject" ? Promise.reject(Error("rejected")) : Promise.resolve(false);
    } };
    assert.equal(await subject.send("/set/data/osc_port", 9001), false);
    assert.deepEqual(subject.value, { state: "ok", data: 9000 });
    assert.deepEqual(subject.notices, [{ status: "error", is_open: true, category_id: "request_send_failed",
        message: "common_error.request_send_failed", options: { category_id: "request_send_failed" } }]);
});

test("successful transport preserves the wire format and stays pending until response", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); } };
    let settled = false;
    const saving = subject.send("/set/data/osc_port", 9001, undefined, undefined, {}).then((response: unknown) => { settled = true; return response; });
    await Promise.resolve();
    assert.equal(writes.length, 1);
    const { request_id } = subject.answer(writes[0], 200, 9001);
    assert.deepEqual(JSON.parse(writes[0]), { endpoint: "/set/data/osc_port", data: Buffer.from("9001").toString("base64"), request_id });
    assert.ok(writes[0].endsWith("\n"));
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.notices, []);
    assert.equal(settled, false);
    subject.client.receiveReply(subject.answer(writes[0], 200, 9001));
    assert.deepEqual(await saving, { endpoint: "/set/data/osc_port", status: 200, result: 9001 });
});

test("encoding throws also restore before any write", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup(), cyclic: { self?: unknown } = {};
    cyclic.self = cyclic;
    subject.store.backend_subprocess = { write: () => assert.fail("encoding should fail before write") };
    assert.equal(await subject.send("/set/data/osc_port", cyclic), false);
    assert.equal(subject.value.state, "ok");
});

test("a setting written before the core has started is not sent: its control comes back and the user is told", async () => {
    const subject = await setup();
    // Test data: no session yet, as the window's registry holds before the core starts (the stand-in type has none).
    subject.store.backend_session = unchecked<ExitExpectingSession>(null);
    assert.equal(await subject.send("/set/data/osc_port", 9001), false);
    assert.equal(subject.value.state, "ok");
    assert.deepEqual(subject.events, [["read-failed", "/set/data/osc_port"]]);
    assert.deepEqual(subject.notices.map(notice => notice.category_id), ["request_send_failed"]);
});

test("backend-stopped notice is not duplicated by subsequent failed sends", async () => {
    const subject = await setup();
    subject.store.backend_stopped = true;
    assert.equal(await subject.send("/set/data/osc_port", 9001), false);
    assert.equal(subject.value.state, "ok");
    assert.deepEqual(subject.notices, []);
});

test("rejected language admission does not fail or release the existing owner", async () => {
    const subject = await setup();
    subject.store.rejectLanguage = true;
    assert.equal(await subject.send("/set/data/selected_target_languages", {}), false);
    assert.deepEqual(subject.events.map(([type]: unknown[]) => type), ["begin"]);
});

test("language preserves uncertain-write versus before-send failure semantics", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    for (const childExists of [false, true]) {
        const subject = await setup();
        if (childExists) subject.store.backend_subprocess = { write: async () => { throw Error("unknown delivery"); } };
        assert.equal(await subject.send("/set/data/selected_target_languages", {}), false);
        assert.deepEqual(subject.events.map(([type]: unknown[]) => type), ["begin", childExists ? "unconfirmed" : "before-send"]);
    }
});

test("failed shutdown does not suppress a subsequent unexpected exit notice", async () => {
    const subject = await setup();
    subject.store.backend_subprocess = { write: async () => false };
    assert.equal(await subject.send("/run/shutdown"), false);
    assert.equal(subject.store.backend_session.expectedExits.size, 0);
});

for (const endpoint of ["/run/update_software", "/run/update_cuda_software"]) {
    test(`${endpoint} arms this session before writing and disarms on transport failure`, async () => {
        vi.spyOn(console, "error").mockImplementation(() => {});
        for (const outcome of [true, false, "throw"]) {
            const subject = await setup(), session = subject.store.backend_session;
            subject.store.backend_subprocess = { write: async () => {
                assert.equal(session.expectedExits.has(endpoint), true);
                if (outcome === "throw") throw Error("write failed");
                return outcome;
            } };
            assert.equal(await subject.send(endpoint), outcome === true);
            assert.equal(session.expectedExits.has(endpoint), outcome === true);
        }
    });

    test(`${endpoint} rejection before write completion cannot re-arm the exit latch`, async () => {
        const subject = await setup(), session = subject.store.backend_session;
        subject.store.backend_subprocess = { write: async () => {
            rejectExpectedExit(session, endpoint);
            return true;
        } };
        assert.equal(await subject.send(endpoint), true);
        assert.equal(session.expectedExits.size, 0);
    });
}

test("an old rejected write cannot change a replacement session or replay the request", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup();
    // Called before the write has started, it stops with a TypeError, as calling undefined did.
    let reject: (reason: unknown) => void = () => { throw new TypeError("reject is not a function"); };
    subject.store.backend_subprocess = { write: () => new Promise((_, no) => { reject = no; }) };
    const send = subject.send("/run/update_software");
    const nextSession = { expectedExits: new Map() };
    subject.store.backend_session = nextSession;
    subject.store.backend_subprocess = { write: () => assert.fail("must never replay") };
    reject(Error("late failure"));
    assert.equal(await send, false);
    assert.equal(nextSession.expectedExits.size, 0);
    assert.deepEqual(subject.notices, []);
});

test("overlapping update writes that both fail leave no expected exit", async () => {
    const subject = await setup(), completions: ((value: unknown) => void)[] = [];
    subject.store.backend_subprocess = { write: () => new Promise(resolve => completions.push(resolve)) };
    const first = subject.send("/run/update_software"), second = subject.send("/run/update_software");
    completions[0](false);
    assert.equal(await first, false);
    assert.equal(subject.store.backend_session.expectedExits.has("/run/update_software"), true);
    completions[1](false);
    assert.equal(await second, false);
    assert.equal(subject.store.backend_session.expectedExits.size, 0);
});

test("a language write from the main window is its own, for the settings shown unless the request says otherwise", async () => {
    const subject = await setup(), endpoint = "/set/data/selected_target_languages";
    subject.store.backend_subprocess = { write: async () => true };
    await subject.send(endpoint, {});
    await subject.send(endpoint, {}, { requestId: "relayed", source: "vr", expectedSnapshot: { given: true } });
    assert.deepEqual(subject.languageRequests, [
        { endpoint, requestId: "language-request", source: "pc", expectedSnapshot: { current: true } },
        { endpoint, requestId: "relayed", source: "vr", expectedSnapshot: { given: true } },
    ]);
});

test("the VR panel hands its requests to the main window and does not wait for a settings response", async () => {
    const subject = await setup(), endpoint = "/set/data/selected_target_languages";
    subject.store.is_vr_panel = true;
    subject.store.backend_subprocess = { write: () => assert.fail("the VR panel never writes to the backend") };
    assert.equal(await subject.send(endpoint, { 1: "English" }), true);
    const waiting = new Promise(resolve => setTimeout(() => resolve("still waiting"), 50));
    // Even a write that says it waits for its answer: the main window reads it.
    assert.equal(await Promise.race([subject.send("/set/data/osc_port", 9001, undefined, undefined, {}), waiting]), true);
    assert.deepEqual(subject.events, [
        ["relay", "vr-panel-stdout", { path: endpoint, value: { 1: "English" }, languageRequest: { endpoint,
            requestId: "language-request", source: "vr", expectedSnapshot: { current: true } } }],
        ["relay", "vr-panel-stdout", { path: "/set/data/osc_port", value: 9001, languageRequest: undefined }],
    ]);
});

test("a failed send of any other request is a failed read, not a language write", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup();
    assert.equal(await subject.send("/set/data/osc_port", 9001), false);
    assert.deepEqual(subject.events, [["read-failed", "/set/data/osc_port"]]);
});

for (const replaced of ["session", "backend process"]) {
    test(`a write that finishes after the ${replaced} was replaced is not reported as sent`, async () => {
        const subject = await setup();
        subject.store.backend_subprocess = { write: async () => {
            if (replaced === "session") subject.store.backend_session = { expectedExits: new Map() };
            else subject.store.backend_subprocess = { write: () => assert.fail("must never replay") };
            return true;
        } };
        assert.equal(await subject.send("/set/enable/translation"), false);
    });

    test(`a write that fails after the ${replaced} was replaced leaves the new one's pending value alone`, async () => {
        vi.spyOn(console, "error").mockImplementation(() => {});
        const subject = await setup();
        subject.store.backend_subprocess = { write: async () => {
            if (replaced === "session") subject.store.backend_session = { expectedExits: new Map() };
            else subject.store.backend_subprocess = { write: () => assert.fail("must never replay") };
            return false;
        } };
        assert.equal(await subject.send("/set/data/osc_port", 9001), false);
        assert.equal(subject.value.state, "pending");
        assert.deepEqual(subject.notices, []);
        assert.deepEqual(subject.events, []);
    });
}

test("sendCommand says whether the line was sent and adds no request_id", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    assert.equal(await subject.client.sendCommand("/set/enable/translation"), true);
    assert.equal(await subject.client.sendCommand("/get/data/osc_port", undefined, { origin: "vr_panel" }), true);
    assert.deepEqual(writes.map(line => JSON.parse(line)), [
        { endpoint: "/set/enable/translation" }, { endpoint: "/get/data/osc_port", origin: "vr_panel" }]);
    subject.store.backend_subprocess = null;
    vi.spyOn(console, "error").mockImplementation(() => {});
    assert.equal(await subject.client.sendCommand("/set/enable/translation"), false);
});

test("requestCommand settles with the answer that repeats its request_id, whatever the endpoint's list", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    const asking = subject.client.requestCommand("/run/open_filepath_logs", { path: "x" });
    await new Promise(resolve => setTimeout(resolve, 0));
    const refusal = subject.answer(writes[0], 400, { error_code: "PATH_INVALID" });
    assert.equal(subject.client.receiveReply(refusal), "notify");
    assert.deepEqual(await asking, { ok: false, reason: "refused", endpoint: "/run/open_filepath_logs", status: 400, result: refusal.result });
    assert.equal(subject.client.receiveReply(refusal), null, "an answer settles its request once");
});

test("requestCommand says how a request that got no answer ended", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup();
    assert.deepEqual(await subject.client.requestCommand("/set/data/osc_port", 9001), { ok: false, reason: "not_sent" });
    subject.store.backend_subprocess = { write: async () => { throw Error("unknown delivery"); } };
    assert.deepEqual(await subject.client.requestCommand("/set/data/osc_port", 9001), { ok: false, reason: "unconfirmed" });
    subject.store.backend_subprocess = { write: async () => true };
    const stopped = subject.client.requestCommand("/set/data/osc_port", 9001);
    await new Promise(resolve => setTimeout(resolve, 0));
    pendingRequestRecovery.stop();
    assert.deepEqual(await stopped, { ok: false, reason: "stopped" });
    subject.store.is_vr_panel = true;
    assert.deepEqual(await subject.client.requestCommand("/set/data/osc_port", 9001), { ok: false, reason: "relayed" });
});

test("a language write names itself on the wire with its requestId", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    await subject.send("/set/data/selected_target_languages", {}, { requestId: "relayed", source: "vr" }, "vr_panel");
    await subject.send("/set/data/selected_target_languages", {});
    assert.deepEqual(writes.map(line => JSON.parse(line).request_id), ["relayed", "language-request"]);
    assert.equal(JSON.parse(writes[0]).origin, "vr_panel");
});

test("a request that could not be sent says so only where its notices are shown", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup();
    subject.store.quiet = true;
    assert.equal(await subject.client.sendCommand("/set/data/osc_port", 9001), false);
    assert.equal(subject.value.state, "ok");
    assert.deepEqual(subject.notices, []);
});

test("the hook gives the callers that have not moved the same adapter", async () => {
    const subject = await setup();
    assert.equal(subject.useStdoutToPython().asyncStdoutToPython, subject.send);
});

// #1328: a write that says who says its refusal waits for its answer, whatever the endpoint, and
// its answer gives that policy to the receive routes.
test("a write with an error policy waits for its answer, and its answer gives the policy", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    const saving = subject.send("/set/data/ui_language", "ja", undefined, undefined, { errorPolicy: "inline" });
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(typeof JSON.parse(writes[0]).request_id, "string", "not a write the adapter waits for by its list");
    const refusal = subject.answer(writes[0], 400, { error_code: "X" });
    assert.equal(subject.client.receiveReply(refusal), "inline");
    assert.deepEqual(await saving, { endpoint: "/set/data/ui_language", status: 400, result: { error_code: "X" } });
    const asked = subject.client.requestCommand("/run/x", undefined, { errorPolicy: "silent" });
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(subject.client.receiveReply(subject.answer(writes[1], 500, null)), "silent");
    assert.equal((await asked).ok, false);
});

// #1327: which writes wait for their answer is said where they are sent; there is no list of them.
test("a write that does not say it waits for its answer is only sent, whatever its endpoint", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    assert.equal(await subject.send("/set/data/voice_settings", { routing: "external" }), true);
    assert.equal(JSON.parse(writes[0]).request_id, undefined);
    const waiting = subject.send("/set/data/voice_settings", { routing: "external" }, undefined, undefined, {});
    await new Promise(resolve => setTimeout(resolve, 0));
    const reply = subject.answer(writes[1], 200, { routing: "external" });
    assert.equal(subject.client.receiveReply(reply), "notify");
    assert.deepEqual(await waiting, { endpoint: "/set/data/voice_settings", status: 200, result: { routing: "external" } });
});
