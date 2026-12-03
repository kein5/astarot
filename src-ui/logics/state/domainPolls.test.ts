import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { domainPollNames, registerDomainPoll, startDomainPolls } from "./domainPolls.ts";

// A domain's poll on a store of one value that says whether it is busy.
const busyPoll = (store: object, name: string, every: number) => {
    let busy = false, changed = () => {}, subscribed = 0;
    const asked: number[] = [];
    registerDomainPoll(store, name, { every, busy: () => busy, ask: () => asked.push(Date.now()),
        subscribe: listener => { changed = listener; subscribed++; return () => { changed = () => {}; subscribed--; }; } });
    return { asked, get subscribed() { return subscribed; }, set: (value: boolean) => { busy = value; changed(); } };
};

test("a poll asks every so often while its domain is busy, and not once it is idle again", context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const store = {}, audition = busyPoll(store, "voiceAudition.0", 300);
    const stop = startDomainPolls(store, () => false);
    vi.advanceTimersByTime(3000);
    assert.equal(audition.asked.length, 0);
    audition.set(true);
    vi.advanceTimersByTime(299);
    assert.equal(audition.asked.length, 0);
    vi.advanceTimersByTime(1);
    assert.equal(audition.asked.length, 1);
    // A change that keeps it busy does not start the wait again.
    vi.advanceTimersByTime(200);
    audition.set(true);
    vi.advanceTimersByTime(100);
    assert.equal(audition.asked.length, 2);
    audition.set(false);
    vi.advanceTimersByTime(3000);
    assert.equal(audition.asked.length, 2);
    audition.set(true);
    vi.advanceTimersByTime(300);
    assert.equal(audition.asked.length, 3);
    stop();
});

test("a domain busy when the polls start is asked from then on", context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const store = {}, check = busyPoll(store, "gpuCheck.0", 1000);
    check.set(true);
    const stop = startDomainPolls(store, () => false);
    vi.advanceTimersByTime(1000);
    assert.equal(check.asked.length, 1);
    stop();
});

test("no poll asks while the core is stopped, and none once the polls are stopped", context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const store = {}, first = busyPoll(store, "voiceAudition.0", 300), second = busyPoll(store, "gpuCheck.0", 1000);
    let stopped = false;
    const stop = startDomainPolls(store, () => stopped);
    assert.equal(first.subscribed, 1);
    first.set(true);
    second.set(true);
    stopped = true;
    vi.advanceTimersByTime(3000);
    assert.deepEqual([first.asked.length, second.asked.length], [0, 0]);
    stopped = false;
    vi.advanceTimersByTime(1000);
    assert.equal(first.asked.length > 0 && second.asked.length > 0, true);
    const asked = [first.asked.length, second.asked.length];
    stop();
    assert.equal(first.subscribed, 0);
    assert.equal(second.subscribed, 0);
    vi.advanceTimersByTime(10000);
    assert.deepEqual([first.asked.length, second.asked.length], asked);
    // Changes after the stop start nothing.
    first.set(false);
    first.set(true);
    vi.advanceTimersByTime(10000);
    assert.equal(first.asked.length, asked[0]);
});

test("a domain made again keeps one poll under its name, and stores keep their own", () => {
    const store = {}, other = {};
    busyPoll(store, "voiceAudition.0", 300);
    busyPoll(store, "gpuCheck.0", 1000);
    busyPoll(store, "voiceAudition.0", 300);
    assert.deepEqual(domainPollNames(store), ["voiceAudition.0", "gpuCheck.0"]);
    assert.deepEqual(domainPollNames(other), []);
    startDomainPolls(other, () => false)();
});

// The voice status: asked at once when the voice settings come, then every second.
test("a poll asked at once asks when its domain becomes busy, then every so often, and not while the core is stopped", context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const store = {}, asked: string[] = [];
    let busy = false, changed = () => {}, stopped = false;
    registerDomainPoll(store, "voice.0", { every: 1000, now: true, busy: () => busy, ask: () => asked.push("status"),
        subscribe: listener => { changed = listener; return () => { changed = () => {}; }; } });
    const stop = startDomainPolls(store, () => stopped);
    assert.deepEqual(asked, []);
    busy = true;
    changed();
    assert.deepEqual(asked, ["status"]);
    // Still busy: not asked again at once.
    changed();
    vi.advanceTimersByTime(999);
    assert.deepEqual(asked, ["status"]);
    vi.advanceTimersByTime(1);
    assert.deepEqual(asked, ["status", "status"]);
    busy = false;
    changed();
    stopped = true;
    busy = true;
    changed();
    vi.advanceTimersByTime(3000);
    assert.deepEqual(asked, ["status", "status"]);
    stop();
});
