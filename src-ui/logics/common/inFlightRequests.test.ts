import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { createInFlightRequests, REQUEST_REPLY_WAIT_MS } from "./inFlightRequests.ts";

// Timers the test runs by hand: each one is kept with its wait until the test lets it go off.
const manualTimers = () => {
    const pending = new Map<number, { run: () => void; ms: number }>();
    let next = 0;
    return {
        timers: {
            setTimeout: (run: () => void, ms: number) => { pending.set(++next, { run, ms }); return next; },
            clearTimeout: (handle: unknown) => { pending.delete(handle as number); },
        },
        waits: () => [...pending.values()].map(({ ms }) => ms),
        fire: () => { for (const [handle, { run }] of [...pending]) { pending.delete(handle); run(); } },
    };
};

test("an answer settles the request that names it, once, and only for its endpoint", async () => {
    const { timers, waits } = manualTimers(), requests = createInFlightRequests(timers);
    const first = requests.begin("a", "/set/data/osc_port"), second = requests.begin("b", "/set/data/osc_port");
    assert.deepEqual(waits(), [REQUEST_REPLY_WAIT_MS, REQUEST_REPLY_WAIT_MS]);
    assert.equal(requests.receive({ endpoint: "/get/data/osc_port", status: 200, result: 1, request_id: "a" }), null);
    assert.equal(requests.receive({ endpoint: "/set/data/osc_port", status: 348, request_id: "a" }), null, "a log answers nothing");
    for (const status of [399, 600, 700]) assert.equal(requests.receive({ endpoint: "/set/data/osc_port", status, request_id: "a" }), null, String(status));
    assert.equal(requests.receive({ endpoint: "/set/data/osc_port", status: 200, result: 1 }), null);
    assert.equal(requests.receive({ endpoint: "/set/data/osc_port", status: 400, result: { error_code: "X" }, request_id: "b" }), "notify");
    assert.equal(requests.receive({ endpoint: "/set/data/osc_port", status: 200, result: 2, request_id: "a" }), "notify");
    assert.equal(requests.receive({ endpoint: "/set/data/osc_port", status: 200, result: 3, request_id: "a" }), null);
    assert.deepEqual(await first.reply, { ok: true, endpoint: "/set/data/osc_port", status: 200, result: 2 });
    assert.deepEqual(await second.reply, { ok: false, reason: "refused", endpoint: "/set/data/osc_port", status: 400, result: { error_code: "X" } });
    assert.deepEqual(waits(), [], "an answered request leaves no timer");
    assert.equal(requests.waiting(), 0);
});

test("a request ends without an answer when its wait runs out, when it is ended, or when the session stops", async () => {
    const { timers, fire } = manualTimers(), requests = createInFlightRequests(timers);
    const late = requests.begin("late", "/x", 10);
    fire();
    assert.deepEqual(await late.reply, { ok: false, reason: "unconfirmed" });
    assert.equal(requests.receive({ endpoint: "/x", status: 200, request_id: "late" }), null, "a late answer settles nothing");
    const unsent = requests.begin("unsent", "/x");
    unsent.end("not_sent");
    unsent.end("unconfirmed");
    assert.deepEqual(await unsent.reply, { ok: false, reason: "not_sent" });
    const stopped = requests.begin("stopped", "/x"), also = requests.begin("also", "/y");
    requests.stop();
    assert.deepEqual(await Promise.all([stopped.reply, also.reply]), [{ ok: false, reason: "stopped" }, { ok: false, reason: "stopped" }]);
    assert.equal(requests.waiting(), 0);
});

test("a request begun again under a request_id still waiting is the one its answer settles", async () => {
    const { timers } = manualTimers(), requests = createInFlightRequests(timers);
    const first = requests.begin("same", "/x"), second = requests.begin("same", "/x");
    first.end("not_sent");
    assert.equal(requests.receive({ endpoint: "/x", status: 200, result: "two", request_id: "same" }), "notify");
    assert.deepEqual(await second.reply, { ok: true, endpoint: "/x", status: 200, result: "two" });
    assert.deepEqual(await first.reply, { ok: false, reason: "not_sent" });
});

test("without timers of its own, a request waits on the page's timers, and an answer leaves none behind", async () => {
    vi.useFakeTimers();
    try {
        const requests = createInFlightRequests();
        const answered = requests.begin("answered", "/x"), late = requests.begin("late", "/x");
        assert.equal(vi.getTimerCount(), 2);
        requests.receive({ endpoint: "/x", status: 200, request_id: "answered" });
        assert.equal(vi.getTimerCount(), 1);
        vi.advanceTimersByTime(REQUEST_REPLY_WAIT_MS - 1);
        assert.equal(requests.waiting(), 1);
        vi.advanceTimersByTime(1);
        assert.deepEqual(await late.reply, { ok: false, reason: "unconfirmed" });
        assert.deepEqual((await answered.reply).ok, true);
        assert.equal(requests.waiting(), 0);
    } finally {
        vi.useRealTimers();
    }
});

// #1328: the answer tells the receive routes who says a refusal of the request that asked.
test("an answer gives the error policy of the request it settled", () => {
    const { timers } = manualTimers(), requests = createInFlightRequests(timers);
    requests.begin("plain", "/x");
    requests.begin("field", "/x", undefined, "inline");
    requests.begin("quiet", "/x", undefined, "silent");
    assert.equal(requests.receive({ endpoint: "/x", status: 400, request_id: "field" }), "inline");
    assert.equal(requests.receive({ endpoint: "/x", status: 400, request_id: "quiet" }), "silent");
    assert.equal(requests.receive({ endpoint: "/x", status: 400, request_id: "plain" }), "notify");
    assert.equal(requests.receive({ endpoint: "/x", status: 400, request_id: "field" }), null, "once");
});

// #1327: the tracker is the only clock of a request's wait. What the UI holds for the request hears
// from it that the wait ran out, and only that: not an answer, a failed send or the session's stop.
test("only a wait that runs out says the request went unanswered", async () => {
    const { timers, fire } = manualTimers(), requests = createInFlightRequests(timers), unanswered: string[] = [];
    const heard = (id: string) => () => { unanswered.push(id); };
    requests.begin("answered", "/x", undefined, "notify", { unanswered: heard("answered") });
    requests.begin("unsent", "/x", undefined, "notify", { unanswered: heard("unsent") }).end("not_sent");
    requests.begin("stopped", "/x", undefined, "notify", { unanswered: heard("stopped") });
    requests.receive({ endpoint: "/x", status: 200, request_id: "answered" });
    requests.stop();
    const late = requests.begin("late", "/x", 10, "notify", { unanswered: heard("late") });
    fire();
    assert.deepEqual(await late.reply, { ok: false, reason: "unconfirmed" });
    assert.deepEqual(unanswered, ["late"]);
    assert.equal(requests.waiting(), 0, "the request is forgotten before its holder hears of it");
});

// A command that something waits on (a control held pending, a language write) is tracked with no
// caller: its answer settles it, and the receive routes handle the line as one no caller reads.
test("a request no caller reads is settled by its answer and gives no error policy", async () => {
    const { timers, waits } = manualTimers(), requests = createInFlightRequests(timers);
    const command = requests.begin("command", "/set/data/osc_port", undefined, null);
    assert.equal(requests.receive({ endpoint: "/set/data/osc_port", status: 400, result: { error_code: "X" }, request_id: "command" }), null);
    assert.deepEqual(await command.reply, { ok: false, reason: "refused", endpoint: "/set/data/osc_port", status: 400, result: { error_code: "X" } });
    assert.deepEqual(waits(), []);
    assert.equal(requests.waiting(), 0);
});

// #1327: a page's shorter wait is the request's own clock in the tracker. The page hears that the
// answer is late once that time has passed with the request still waiting, and the request goes on
// waiting for its answer; an answer, a failed send or the session's stop before then say nothing.
test("a page hears that the answer is late only while the request still waits", async () => {
    vi.useFakeTimers();
    try {
        const requests = createInFlightRequests(), late: string[] = [], unanswered: string[] = [];
        const notices = (id: string) => ({ late: { afterMs: 5000, run: () => { late.push(id); } }, unanswered: () => { unanswered.push(id); } });
        const waits = requests.begin("waits", "/run/start_voice_audition", 30000, "inline", notices("waits"));
        requests.begin("answered", "/x", 30000, "notify", notices("answered"));
        requests.begin("unsent", "/x", 30000, "notify", notices("unsent")).end("not_sent");
        requests.begin("failed", "/x", 30000, "notify", notices("failed")).end("unconfirmed");
        requests.receive({ endpoint: "/x", status: 200, request_id: "answered" });
        vi.advanceTimersByTime(4999);
        assert.deepEqual(late, []);
        vi.advanceTimersByTime(1);
        assert.deepEqual(late, ["waits"]);
        assert.equal(requests.waiting(), 1, "the late request still waits for its answer");
        assert.equal(requests.receive({ endpoint: "/run/start_voice_audition", status: 409, result: { error_code: "voice_audition_closed" }, request_id: "waits" }), "inline");
        assert.deepEqual(await waits.reply, { ok: false, reason: "refused", endpoint: "/run/start_voice_audition", status: 409, result: { error_code: "voice_audition_closed" } });
        requests.begin("stopped", "/x", 30000, "notify", notices("stopped"));
        requests.stop();
        vi.advanceTimersByTime(60000);
        assert.deepEqual([late, unanswered], [["waits"], []]);
        assert.equal(vi.getTimerCount(), 0, "an ended request leaves no clock");
    } finally {
        vi.useRealTimers();
    }
});

test("a late notice is heard once, before the wait runs out, and never when it is not shorter than the wait", async () => {
    vi.useFakeTimers();
    try {
        const requests = createInFlightRequests(), heard: string[] = [];
        const notices = (id: string, afterMs: number) => ({ late: { afterMs, run: () => { heard.push(`${id} late`); } },
            unanswered: () => { heard.push(`${id} unanswered`); } });
        const short = requests.begin("short", "/x", 10000, "notify", notices("short", 4000));
        requests.begin("same", "/x", 10000, "notify", notices("same", 10000));
        requests.begin("longer", "/x", 10000, "notify", notices("longer", 20000));
        vi.advanceTimersByTime(10000);
        assert.deepEqual(heard, ["short late", "short unanswered", "same unanswered", "longer unanswered"]);
        assert.deepEqual(await short.reply, { ok: false, reason: "unconfirmed" });
        assert.equal(vi.getTimerCount(), 0);
    } finally {
        vi.useRealTimers();
    }
});
