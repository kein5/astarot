import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { deferred, flush } from "../test/bridgeHarness.ts";

const load = async (context: TestContext) => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const module = await loadModule<typeof import("./useLatestAsync.ts")>(new URL("./useLatestAsync.ts", import.meta.url), runtime);
    return { runtime, ...module };
};

test("an older answer that comes last is dropped: the newest read's answer stays", async context => {
    const { latestAsync } = await load(context);
    const reads = latestAsync(), older = deferred<string>(), newer = deferred<string>(), applied: string[] = [];
    const first = reads.run(() => older.promise, value => applied.push(value));
    const second = reads.run(() => newer.promise, value => applied.push(value));
    newer.resolve("new");
    await second;
    older.resolve("old");
    await first;
    assert.deepEqual(applied, ["new"]);
});

test("a failure goes to fail only for the newest read, and an apply that fails goes there too", async context => {
    const { latestAsync } = await load(context);
    const reads = latestAsync(), older = deferred<string>(), failed: string[] = [];
    const first = reads.run(() => older.promise, () => {}, error => failed.push(`older ${String(error)}`));
    await reads.run(async () => "answer", () => { throw new Error("cannot apply"); }, error => failed.push(String(error)));
    older.reject(new Error("refused"));
    await first;
    assert.deepEqual(failed, ["Error: cannot apply"]);
});

test("a read is no longer current once a newer one starts while it applies", async context => {
    const { latestAsync } = await load(context);
    const reads = latestAsync(), language = deferred(), seen: boolean[] = [];
    const first = reads.run(async () => "ja", async (_value, current) => {
        seen.push(current());
        await language.promise;
        seen.push(current());
    });
    await flush();
    const newer = reads.next();
    language.resolve(undefined);
    await first;
    assert.deepEqual(seen, [true, false]);
    assert.equal(newer(), true);
});

test("a component's reads end with it: what comes after is dropped, and it is no longer live", async context => {
    const { runtime, useLatestAsync } = await load(context);
    const answer = deferred<string>(), applied: string[] = [];
    const Window = () => useLatestAsync();
    const owned = runtime.render(Window);
    const pending = owned.run(() => answer.promise, value => applied.push(value));
    // Drawn again: the same reads.
    assert.equal(runtime.render(Window), owned);
    assert.equal(owned.live(), true);
    runtime.unmount();
    answer.resolve("late");
    await pending;
    assert.deepEqual(applied, []);
    assert.equal(owned.live(), false);
    assert.equal(owned.next()(), false);
});

test("set up again after its end, as React's StrictMode does, the component's reads are live again", async context => {
    const { latestAsync } = await load(context);
    const reads = latestAsync();
    const before = reads.next();
    reads.end();
    reads.resume();
    assert.equal(before(), false, "a read from before the end stays dropped");
    assert.equal(reads.live(), true);
    const applied: string[] = [];
    await reads.run(async () => "again", value => applied.push(value));
    assert.deepEqual(applied, ["again"]);
});
