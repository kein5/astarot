import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import type { ServerStage } from "./serverWait.ts";

// #1393: how long a switch has waited for its server, counted from the moment the window saw the wait
// begin, and drawn again only when its words change.

async function fixture(context: TestContext) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    const runtime = hooks();
    const hook = await loadModule<typeof import("./useServerWait.ts")>(new URL("./useServerWait.ts", import.meta.url), runtime, {});
    context.onTestFinished(() => { runtime.unmount(); vi.useRealTimers(); });
    return { phase: (stage: ServerStage | null) => runtime.render(hook.useServerWaitPhase, stage), unmount: runtime.unmount };
}

test("a wait starts at the usual time, names a first start's after 15 s and a long wait after 90 s", async context => {
    const s = await fixture(context);
    assert.equal(s.phase(null), null, "nothing waits");
    assert.equal(s.phase("launching"), "usual");
    vi.advanceTimersByTime(14_000);
    // Another stage of the same wait keeps its time.
    assert.equal(s.phase("loading"), "usual");
    vi.advanceTimersByTime(1_000);
    assert.equal(s.phase("loading"), "first");
    vi.advanceTimersByTime(74_999);
    assert.equal(s.phase("connecting"), "first");
    vi.advanceTimersByTime(1);
    assert.equal(s.phase("connecting"), "long");
    assert.equal(vi.getTimerCount(), 0, "nothing is left to wait for");
});

test("the window is told only when the words change, and a new wait starts over", async context => {
    const s = await fixture(context);
    s.phase("loading");
    // One timer for the next change, not one each second.
    assert.equal(vi.getTimerCount(), 1);
    vi.advanceTimersByTime(15_000);
    assert.equal(vi.getTimerCount(), 1, "the next change after it");
    assert.equal(s.phase(null), null);
    assert.equal(vi.getTimerCount(), 0, "the wait ended: its timer is gone");
    vi.advanceTimersByTime(100_000);
    s.phase(null);
    assert.equal(s.phase("launching"), "usual", "a new wait is counted from its own start");
    s.unmount();
    assert.equal(vi.getTimerCount(), 0, "drawn no more: no timer is left");
});
