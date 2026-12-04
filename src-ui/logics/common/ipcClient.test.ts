import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { hooks, loadModule, unchecked, windowState } from "../test/hookHarness.ts";
import * as recovery from "./pendingRequestRecovery.ts";
import * as exitExpectation from "./sidecarExitExpectation.ts";
import type { ExitExpectingSession } from "./sidecarExitExpectation.ts";
import * as inFlight from "./inFlightRequests.ts";
import type { LanguageMutationRequest } from "../main/languageMutationCoordinator.ts";

// The client runs with the real recovery, exit expectation and in-flight modules: the ones this
// file imports, so the test and the client share their state.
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
            languageMutationUnanswered: (id: string) => events.push(["unanswered", id]),
            failLanguageRead: (endpoint: string) => events.push(["read-failed", endpoint]),
        },
    });
    // A request whose caller reads the core's line, as the forms and fields send it.
    const ask = async (endpoint: string, payload?: unknown, options?: Parameters<typeof client.requestCommand>[2]) =>
        client.lineOf(await client.requestCommand(endpoint, payload, options));
    let value = { state: "pending", data: 9000 };
    pendingRequestRecovery.register({ endpoints: ["/set/data/osc_port", "/get/data/osc_port"], read: "/get/data/osc_port",
        restore: () => { const changed = value.state === "pending"; value = { ...value, state: "ok" }; return changed; } });
    // The line the core would answer a written request with: its endpoint and request_id.
    const answer = (line: string, status: number, result: unknown) => {
        const { endpoint, request_id } = JSON.parse(line) as { endpoint: string; request_id?: string };
        return { endpoint, status, result, request_id };
    };
    // The control waits again, as after a newer press.
    const pend = () => { value = { ...value, state: "pending" }; };
    return { store, events, notices, languageRequests, client, answer, send: client.sendCommand, ask, pend, get value() { return value; } };
}

test("a settings write gives its own answer, never a matching read or another write's", async () => {
    const subject = await setup(), endpoint = "/set/data/realtime_asr_settings", writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); } };
    let completed = false;
    const saving = subject.ask(endpoint, { vocabulary: { terms: ["a = b"] } }).then((response: unknown) => { completed = true; return response; });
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
    // Named under this window's mark: its answer is known as this window's (pendingRequestRecovery.ts).
    assert.ok(typeof request_id === "string" && inFlight.isThisWindowsRequest(request_id));
});

// SEC-02: a request relayed for the VR panel carries its origin, which the backend checks.
test("a relayed request is marked for the backend, and the main window's own requests are not", async () => {
    const subject = await setup(), writes: object[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(JSON.parse(line)); } };
    await subject.send("/set/enable/translation", undefined, { origin: "vr_panel" });
    await subject.send("/set/enable/translation");
    assert.deepEqual(writes, [{ endpoint: "/set/enable/translation", origin: "vr_panel" }, { endpoint: "/set/enable/translation" }]);
});

// A refused relay restores the value the main window showed as pending.
test("a refused relayed write restores its pending value", async () => {
    const subject = await setup();
    const writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    // A settings write waits for its own response; the refusal is that response.
    const saving = subject.ask("/set/data/osc_port", 9001, { origin: "vr_panel" });
    await new Promise(resolve => setTimeout(resolve, 0));
    const refusal = subject.answer(writes[0], 403, { error_code: "vr_panel_request_refused" });
    pendingRequestRecovery.receive(refusal, () => null);
    subject.client.receiveReply(refusal);
    assert.deepEqual(await saving, { endpoint: "/set/data/osc_port", status: 403, result: refusal.result });
    assert.equal(subject.value.state, "ok");
});

// The session's stop ends every request in flight, the caller's and the commands something waits
// on alike, and none of them is then said to have gone unanswered (#1327).
test("the session's stop ends every request in flight", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        const subject = await setup();
        subject.store.backend_subprocess = { write: async () => true };
        const saving = subject.ask("/set/data/voice_settings", {});
        await subject.send("/set/data/osc_port", 9001);
        await subject.send("/set/data/selected_target_languages", {});
        assert.equal(vi.getTimerCount(), 3);
        subject.client.stopRequests();
        assert.equal(await saving, false);
        assert.equal(vi.getTimerCount(), 0);
        assert.deepEqual(subject.events, [["begin", "language-request"]]);
    } finally { vi.useRealTimers(); }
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
    assert.equal(await subject.ask(endpoint, { toggle_translation: ["Ctrl", "T"] }), false);
    assert.equal(restores, 1);
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    const next = subject.ask(endpoint, { toggle_translation: ["Ctrl", "N"] });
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
    const saving = subject.ask("/set/data/osc_port", 9001).then((response: unknown) => { settled = true; return response; });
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
    await subject.send(endpoint, {}, { language: { requestId: "relayed", source: "vr", expectedSnapshot: { given: true } } });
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
    // Even a request whose caller reads its answer: the main window reads it, so it ends relayed.
    assert.deepEqual(await Promise.race([subject.client.requestCommand("/set/data/osc_port", 9001), waiting]), { ok: false, reason: "relayed" });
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

test("sendCommand says whether the line was sent, and names it only when something waits on it", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    assert.equal(await subject.client.sendCommand("/run/open_filepath_logs"), true);
    // The read of a control held pending (setup registers osc_port's): its answer releases the control.
    assert.equal(await subject.client.sendCommand("/get/data/osc_port", undefined, { origin: "vr_panel" }), true);
    const [command, read] = writes.map(line => JSON.parse(line) as Record<string, unknown>);
    assert.deepEqual(command, { endpoint: "/run/open_filepath_logs" });
    assert.equal(typeof read.request_id, "string");
    assert.deepEqual(read, { endpoint: "/get/data/osc_port", origin: "vr_panel", request_id: read.request_id });
    // No caller reads its answer: the receive routes handle it as one that answers no caller.
    assert.equal(subject.client.receiveReply({ endpoint: "/get/data/osc_port", status: 500, result: null, request_id: read.request_id }), null);
    subject.store.backend_subprocess = null;
    vi.spyOn(console, "error").mockImplementation(() => {});
    assert.equal(await subject.client.sendCommand("/run/open_filepath_logs"), false);
    // A line that holds no control puts nothing back, and says nothing: its caller says it.
    assert.deepEqual(subject.notices, []);
});

// #1327: the tracker of the requests in flight is the only clock of their waits. A write whose
// control has a read has the control read again when no answer came in time; nothing is put back
// on a guess, and nothing is resent.
test("a control's write that gets no answer in time has its control read again", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        const subject = await setup(), writes: string[] = [];
        subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
        assert.equal(await subject.send("/set/data/osc_port", 9001), true);
        vi.advanceTimersByTime(inFlight.REQUEST_REPLY_WAIT_MS - 1);
        assert.equal(writes.length, 1);
        vi.advanceTimersByTime(1);
        await vi.advanceTimersByTimeAsync(0);
        assert.deepEqual(writes.map(line => (JSON.parse(line) as { endpoint: string }).endpoint), ["/set/data/osc_port", "/get/data/osc_port"]);
        assert.equal(subject.value.state, "pending", "the read's answer releases the control, not the clock");
        // The read that got no answer is not read again.
        vi.advanceTimersByTime(inFlight.REQUEST_REPLY_WAIT_MS);
        await vi.advanceTimersByTimeAsync(0);
        assert.equal(writes.length, 2);
        assert.deepEqual(subject.notices, []);
        // Its late answer is still the read's: no write was sent after it, so it is the control's.
        assert.equal(pendingRequestRecovery.receive(subject.answer(writes[1], 200, 9001), () => null), true);
    } finally { vi.useRealTimers(); }
});

// #1327: the read sent again goes under its own request_id, which the recovery knows before the
// write returns; only the answer that repeats it is the read's. An answer of another read of the
// setting does not take its place, so the read's own answer cannot release a write sent after it.
test("a control's read sent again is known by the request_id it carries on the wire", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        const subject = await setup(), writes: string[] = [];
        subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
        await subject.send("/set/data/osc_port", 9001);
        vi.advanceTimersByTime(inFlight.REQUEST_REPLY_WAIT_MS);
        await vi.advanceTimersByTimeAsync(0);
        const read = subject.answer(writes[1], 200, 9001);
        assert.equal(read.endpoint, "/get/data/osc_port");
        assert.equal(typeof read.request_id, "string");
        // Another read of the setting answers first: it is taken as any read's.
        assert.equal(pendingRequestRecovery.receive({ ...read, request_id: "another-read" }, () => null), true);
        await subject.send("/set/data/osc_port", 9002);
        assert.equal(pendingRequestRecovery.receive(read, () => null), false, "the newer write keeps its wait");
        assert.equal(subject.client.receiveReply(read), null, "no caller reads the read's answer");
    } finally { vi.useRealTimers(); }
});

// #1327: the read sent again is waited on like any request in flight. When its wait runs out, a
// newer write's failure that waits on it reads the setting at once.
test("a read sent again that gets no answer in time lets a newer write's control be read again", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        const subject = await setup(), writes: string[] = [];
        subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
        const endpoints = () => writes.map(line => (JSON.parse(line) as { endpoint: string }).endpoint);
        await subject.send("/set/data/osc_port", 9001);
        vi.advanceTimersByTime(inFlight.REQUEST_REPLY_WAIT_MS);
        await vi.advanceTimersByTimeAsync(0);
        await subject.send("/set/data/osc_port", 9002);
        assert.deepEqual(endpoints(), ["/set/data/osc_port", "/get/data/osc_port", "/set/data/osc_port"]);
        // The read and the newer write get no answer: the read's wait ends first, and then the
        // newer write's control is read again at once.
        vi.advanceTimersByTime(inFlight.REQUEST_REPLY_WAIT_MS);
        await vi.advanceTimersByTimeAsync(0);
        assert.deepEqual(endpoints(), ["/set/data/osc_port", "/get/data/osc_port", "/set/data/osc_port", "/get/data/osc_port"]);
        // The read's answer: the recovery waits on no read of the setting after this test.
        assert.equal(pendingRequestRecovery.receive(subject.answer(writes[3], 200, 9002), () => null), true);
    } finally { vi.useRealTimers(); }
});

// CodeRabbit on #1842: a write that failed after it started may still have reached the core. Its line
// stays known, so its late refusal does not release a write sent after it.
test("a refusal that comes for a write that failed after it started leaves a newer write waiting", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); throw Error("unknown delivery"); } };
    assert.equal(await subject.send("/set/data/osc_port", 9001), false);
    assert.equal(subject.value.state, "ok");
    subject.pend();
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    await subject.send("/set/data/osc_port", 9002);
    pendingRequestRecovery.receive(subject.answer(writes[0], 500, null), () => assert.fail("nothing is read again"));
    assert.equal(subject.value.state, "pending");
});

// #1327: a refusal of a write this window sent puts its control back only while the write is the
// control's newest; a write sent after it waits for its own answer.
test("a refused write puts its control back only while no newer write was sent", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    await subject.send("/set/data/osc_port", 9001);
    await subject.send("/set/data/osc_port", 9002);
    const [older, newer] = writes.map(line => subject.answer(line, 423, null));
    assert.notEqual(older.request_id, newer.request_id);
    pendingRequestRecovery.receive(older, () => assert.fail("a 423 reads nothing"));
    assert.equal(subject.value.state, "pending");
    pendingRequestRecovery.receive(newer, () => assert.fail("a 423 reads nothing"));
    assert.equal(subject.value.state, "ok");
});

test("a control's write answered in time, or followed by a newer write, is not read again", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        const subject = await setup(), writes: string[] = [];
        subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
        await subject.send("/set/data/osc_port", 9001);
        assert.equal(subject.client.receiveReply(subject.answer(writes[0], 200, 9001)), null);
        await subject.send("/set/data/osc_port", 9002);
        await subject.send("/set/data/osc_port", 9003);
        vi.advanceTimersByTime(inFlight.REQUEST_REPLY_WAIT_MS);
        await vi.advanceTimersByTimeAsync(0);
        // Only the newest write's control is read again, once.
        assert.deepEqual(writes.map(line => (JSON.parse(line) as { endpoint: string }).endpoint),
            ["/set/data/osc_port", "/set/data/osc_port", "/set/data/osc_port", "/get/data/osc_port"]);
        // The read's answer: the recovery waits on no read of the setting after this test.
        assert.equal(pendingRequestRecovery.receive(subject.answer(writes[3], 200, 9003), () => null), true);
    } finally { vi.useRealTimers(); }
});

test("a language write that gets no answer in time is said to be unconfirmed, once, and an answered one is not", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        const subject = await setup(), writes: string[] = [];
        subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
        await subject.send("/set/data/selected_target_languages", {}, { language: { requestId: "answered" } });
        await subject.send("/set/data/selected_target_languages", {});
        assert.equal(subject.client.receiveReply(subject.answer(writes[0], 200, {})), null);
        vi.advanceTimersByTime(inFlight.REQUEST_REPLY_WAIT_MS);
        assert.deepEqual(subject.events, [["begin", "answered"], ["begin", "language-request"], ["unanswered", "language-request"]]);
        assert.equal(writes.length, 2, "a language write is never resent");
    } finally { vi.useRealTimers(); }
});

test("a request whose send failed is not said to have gone unanswered", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        vi.spyOn(console, "error").mockImplementation(() => {});
        const subject = await setup(), writes: string[] = [];
        subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); throw Error("unknown delivery"); } };
        assert.equal(await subject.send("/set/data/selected_target_languages", {}), false);
        assert.equal(await subject.send("/set/data/osc_port", 9001), false);
        assert.equal(vi.getTimerCount(), 0);
        assert.deepEqual(subject.events, [["begin", "language-request"], ["unconfirmed", "language-request"], ["read-failed", "/set/data/osc_port"]]);
        assert.equal(writes.length, 2);
    } finally { vi.useRealTimers(); }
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
    subject.client.stopRequests();
    assert.deepEqual(await stopped, { ok: false, reason: "stopped" });
    subject.store.is_vr_panel = true;
    assert.deepEqual(await subject.client.requestCommand("/set/data/osc_port", 9001), { ok: false, reason: "relayed" });
});

// #1327: a page's shorter wait goes with its request, and the tracker's clock says when it ends: the
// page hears that the answer is late only while the request still waits for it.
test("a request's late notice is heard only while the request still waits", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.useFakeTimers();
    try {
        const subject = await setup(), writes: string[] = [], late: string[] = [];
        const options = (id: string) => ({ errorPolicy: "inline" as const, late: { afterMs: 5000, run: () => { late.push(id); } } });
        subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
        const waits = subject.client.requestCommand("/run/start_voice_audition", { kind: "tts" }, options("waits"));
        const answered = subject.client.requestCommand("/run/start_voice_audition", { kind: "rvc" }, options("answered"));
        await vi.advanceTimersByTimeAsync(0);
        subject.client.receiveReply(subject.answer(writes[1], 200, { state: "playing" }));
        subject.store.backend_subprocess = { write: async () => { throw Error("unknown delivery"); } };
        const failed = subject.client.requestCommand("/run/start_voice_audition", {}, options("failed"));
        subject.store.backend_subprocess = null;
        const unsent = subject.client.requestCommand("/run/start_voice_audition", {}, options("unsent"));
        subject.store.is_vr_panel = true;
        const relayed = subject.client.requestCommand("/run/start_voice_audition", {}, options("relayed"));
        assert.deepEqual((await Promise.all([answered, failed, unsent, relayed])).map(reply => reply.ok || reply.reason), [true, "unconfirmed", "not_sent", "relayed"]);
        await vi.advanceTimersByTimeAsync(4999);
        assert.deepEqual(late, []);
        await vi.advanceTimersByTimeAsync(1);
        assert.deepEqual(late, ["waits"]);
        subject.client.receiveReply(subject.answer(writes[0], 200, { state: "playing" }));
        assert.equal((await waits).ok, true, "the late request still takes its answer");
        assert.deepEqual(late, ["waits"]);
    } finally { vi.useRealTimers(); }
});

// An answer can come before the write that sent its line returns. It ends the request and its
// clock, so the caller has it at once rather than waiting for the write without a clock (#1327).
test("a request's answer reaches its caller before the write that sent it returns", async () => {
    const subject = await setup(), writes: string[] = [];
    let written: (done: boolean) => void = () => {};
    subject.store.backend_subprocess = { write: (line: string) => { writes.push(line); return new Promise<boolean>(done => { written = done; }); } };
    const asking = subject.client.requestCommand("/run/start_voice_audition", { kind: "tts" }, { late: { afterMs: 5000, run: () => assert.fail("the answer came") } });
    await new Promise(resolve => setTimeout(resolve, 0));
    subject.client.receiveReply(subject.answer(writes[0], 200, { state: "playing" }));
    const waiting = new Promise(resolve => setTimeout(() => resolve("still waiting"), 50));
    assert.deepEqual(await Promise.race([asking, waiting]), { ok: true, endpoint: "/run/start_voice_audition", status: 200, result: { state: "playing" } });
    written(true);
    // A write that fails before any answer still ends its request as it says.
    const failing = subject.client.requestCommand("/run/start_voice_audition", { kind: "rvc" });
    await new Promise(resolve => setTimeout(resolve, 0));
    written(false);
    assert.deepEqual(await failing, { ok: false, reason: "unconfirmed" });
});

test("a language write names itself on the wire with its requestId", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    await subject.send("/set/data/selected_target_languages", {}, { language: { requestId: "relayed", source: "vr" }, origin: "vr_panel" });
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

// #1328: a write that says who says its refusal waits for its answer, whatever the endpoint, and
// its answer gives that policy to the receive routes.
test("a write with an error policy waits for its answer, and its answer gives the policy", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    const saving = subject.ask("/set/data/ui_language", "ja", { errorPolicy: "inline" });
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(typeof JSON.parse(writes[0]).request_id, "string", "the request names itself");
    const refusal = subject.answer(writes[0], 400, { error_code: "X" });
    assert.equal(subject.client.receiveReply(refusal), "inline");
    assert.deepEqual(await saving, { endpoint: "/set/data/ui_language", status: 400, result: { error_code: "X" } });
    const asked = subject.client.requestCommand("/run/x", undefined, { errorPolicy: "silent" });
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(subject.client.receiveReply(subject.answer(writes[1], 500, null)), "silent");
    assert.equal((await asked).ok, false);
});

// #1327: which writes wait for their answer is said where they are sent (requestCommand); there is
// no list of them.
test("a settings write sent as a command is only sent, and as a request waits for its answer", async () => {
    const subject = await setup(), writes: string[] = [];
    subject.store.backend_subprocess = { write: async (line: string) => { writes.push(line); return true; } };
    assert.equal(await subject.send("/set/data/voice_settings", { routing: "external" }), true);
    assert.equal(JSON.parse(writes[0]).request_id, undefined);
    const waiting = subject.ask("/set/data/voice_settings", { routing: "external" });
    await new Promise(resolve => setTimeout(resolve, 0));
    const reply = subject.answer(writes[1], 200, { routing: "external" });
    assert.equal(subject.client.receiveReply(reply), "notify");
    assert.deepEqual(await waiting, { endpoint: "/set/data/voice_settings", status: 200, result: { routing: "external" } });
});
