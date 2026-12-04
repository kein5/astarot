import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { deferred, flush } from "../test/bridgeHarness.ts";

type Handler = (...args: unknown[]) => unknown;

// A Tauri of the test: each listen is recorded with its handler, and answers when the test says.
const tauri = () => {
    const listened: { name: string; handler: Handler; answer: ReturnType<typeof deferred<() => void>> }[] = [], ended: string[] = [];
    const listen = (name: string, handler: Handler) => {
        const answer = deferred<() => void>();
        listened.push({ name, handler, answer });
        return answer.promise;
    };
    // Answers every subscription not answered yet, each with an end that records its name.
    const answerAll = () => { for (const entry of listened) entry.answer.resolve(() => { ended.push(entry.name); }); };
    return { listen, listened, ended, answerAll };
};

const load = async (context: TestContext, listen: (name: string, handler: Handler) => Promise<() => void> = async () => () => {}) => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const module = await loadModule<typeof import("./useTauriListener.ts")>(new URL("./useTauriListener.ts", import.meta.url), runtime, {
        "@tauri-apps/api/event": { listen },
    });
    return { runtime, ...module };
};

test("an event's listener runs the latest render's handler, and its answer goes back to the caller", async context => {
    const app = tauri();
    const { runtime, useTauriListener } = await load(context, app.listen);
    const heard: unknown[] = [];
    let word = "first";
    const Window = () => useTauriListener<string>("settings-navigate", event => { heard.push([word, event.payload]); return word; });
    runtime.render(Window);
    assert.deepEqual(app.listened.map(entry => entry.name), ["settings-navigate"]);
    app.answerAll();
    await flush();
    word = "second";
    runtime.render(Window);
    assert.equal(app.listened[0].handler({ payload: "about" }), "second");
    assert.deepEqual(heard, [["second", "about"]]);
    // Drawn again with the same name: the listener stays as it is.
    assert.equal(app.listened.length, 1);
    assert.deepEqual(app.ended, []);
});

test("a listener answered after its window went ends at once, and its handler never runs", async context => {
    const app = tauri();
    const { runtime, useTauriListener } = await load(context, app.listen);
    const heard: unknown[] = [];
    runtime.render(() => useTauriListener("companion-changed", event => heard.push(event)));
    runtime.unmount();
    // The handler is called by an event that was on its way when the window went.
    app.listened[0].handler("late");
    app.answerAll();
    await flush();
    assert.deepEqual(app.ended, ["companion-changed"]);
    assert.deepEqual(heard, []);
});

test("a window that goes after its listener is in place ends it, and events after that run nothing", async context => {
    const app = tauri();
    const { runtime, useTauriListener } = await load(context, app.listen);
    const heard: unknown[] = [];
    runtime.render(() => useTauriListener("vr-panel-ready", event => heard.push(event)));
    app.answerAll();
    await flush();
    app.listened[0].handler("before");
    runtime.unmount();
    assert.deepEqual(app.ended, ["vr-panel-ready"]);
    app.listened[0].handler("after");
    assert.deepEqual(heard, ["before"]);
});

test("several listeners say they are ready once, when the last of them is in place", async context => {
    const app = tauri();
    const { runtime, useTauriListeners, on } = await load(context, app.listen);
    const said: string[] = [];
    runtime.render(() => useTauriListeners([on("quick-chat-opened", () => {}), on("quick-chat-context-changed", () => {})],
        { onReady: () => said.push("ready") }));
    app.listened[1].answer.resolve(() => {});
    await flush();
    assert.deepEqual(said, [], "one of the two is not in place yet");
    app.listened[0].answer.resolve(() => {});
    await flush();
    assert.deepEqual(said, ["ready"]);
});

test("a subscription to a bridge or a window takes its handler, and is set up again only when it changes", async context => {
    const { runtime, useTauriListener } = await load(context);
    const calls: string[] = [];
    const subscription = (name: string) => async (handler: (value: number) => unknown) => {
        calls.push(`listen ${name}`);
        handler(1);
        return () => { calls.push(`end ${name}`); };
    };
    const first = subscription("first"), second = subscription("second");
    let source = first;
    const heard: number[] = [];
    const Window = () => useTauriListener(source, value => heard.push(value));
    runtime.render(Window);
    await flush();
    runtime.render(Window);
    source = second;
    runtime.render(Window);
    await flush();
    assert.deepEqual(calls, ["listen first", "end first", "listen second"]);
    assert.deepEqual(heard, [1, 1]);
});

test("between a new render and the end of the old listener, the old source's events run nothing", async context => {
    const { runtime, useTauriListeners, on } = await load(context);
    const handlers: ((value: string) => unknown)[] = [];
    const subscription = async (handler: (value: string) => unknown) => { handlers.push(handler); return () => {}; };
    const other = async () => () => {};
    const heard: string[] = [];
    let source: typeof subscription = subscription;
    // Only the layout effects run, as before the browser runs the passive ones of the new render.
    const Window = () => useTauriListeners([on(source, value => heard.push(value))]);
    runtime.render(Window);
    await flush();
    source = other;
    const { api } = runtime;
    const passive = api.useEffect;
    api.useEffect = () => {};
    runtime.render(Window);
    api.useEffect = passive;
    handlers[0]("old");
    assert.deepEqual(heard, []);
});

test("a listener that cannot be set up says so, by onError or else on the console, and the others still listen", async context => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const { runtime, useTauriListeners, on } = await load(context);
    const refused = async () => { throw new Error("not allowed"); };
    const broken = () => { throw new TypeError("no window"); };
    const ended: string[] = [], heard: string[] = [];
    let handler: (value: string) => unknown = () => {};
    const working = async (given: (value: string) => unknown) => { handler = given; return () => { ended.push("working"); }; };
    const told: unknown[] = [];
    runtime.render(() => useTauriListeners([on(refused, () => {}), on(working, value => heard.push(value))],
        { onError: error => told.push(String(error)), onReady: () => told.push("ready") }));
    await flush();
    assert.deepEqual(told, ["Error: not allowed"]);
    handler("still");
    assert.deepEqual(heard, ["still"]);
    runtime.unmount();
    assert.deepEqual(ended, ["working"]);

    const quiet = hooks();
    context.onTestFinished(() => quiet.unmount());
    const { useTauriListener } = await loadModule<typeof import("./useTauriListener.ts")>(new URL("./useTauriListener.ts", import.meta.url), quiet, {
        "@tauri-apps/api/event": { listen: async () => () => {} },
    });
    quiet.render(() => useTauriListener(broken, () => {}));
    await flush();
    assert.equal(errors.mock.calls.length, 1);
    assert.equal(String(errors.mock.calls[0][1]), "TypeError: no window");
});

test("a listener that is not enabled is not set up; enabled, it is; disabled again, it ends", async context => {
    const app = tauri();
    const { runtime, useTauriListener } = await load(context, app.listen);
    let enabled = false;
    const Window = () => useTauriListener("vr-panel-stdout", () => {}, { enabled });
    runtime.render(Window);
    assert.equal(app.listened.length, 0);
    enabled = true;
    runtime.render(Window);
    app.answerAll();
    await flush();
    enabled = false;
    runtime.render(Window);
    assert.deepEqual(app.ended, ["vr-panel-stdout"]);
    assert.equal(app.listened.length, 1);
});

test("an end that cannot reach the app leaves nothing behind", async context => {
    const unhandled: unknown[] = [];
    const record = (reason: unknown) => { unhandled.push(reason); };
    process.on("unhandledRejection", record);
    context.onTestFinished(() => { process.off("unhandledRejection", record); });
    const { listenTauri, on } = await load(context);
    // Tauri's end is asynchronous, and refused while the window closes.
    const closing = async () => async () => { throw new Error("the window is closing"); };
    const throwing = async () => () => { throw new Error("gone"); };
    const end = listenTauri([on(closing, () => {}), on(throwing, () => {})]);
    await flush();
    end();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(unhandled, []);
});

test("outside React, the end it answers ends every listener, also one answered later", async context => {
    const app = tauri();
    const { listenTauri, on } = await load(context, app.listen);
    const said: string[] = [];
    const end = listenTauri([on("close-requested", () => said.push("closing")), on("moved", () => {})], { onReady: () => said.push("ready") });
    app.listened[0].answer.resolve(() => { app.ended.push("close-requested"); });
    await flush();
    app.listened[0].handler();
    end();
    app.listened[1].answer.resolve(() => { app.ended.push("moved"); });
    await flush();
    app.listened[0].handler();
    assert.deepEqual(app.ended, ["close-requested", "moved"]);
    assert.deepEqual(said, ["closing"], "ended before every listener was in place: never ready");
});

test("a subscription refused after its window went says nothing", async context => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const { runtime, useTauriListener } = await load(context);
    const refusal = deferred<() => void>(), told: unknown[] = [];
    runtime.render(() => useTauriListener(() => refusal.promise, () => {}, { onError: error => told.push(error) }));
    runtime.unmount();
    refusal.reject(new Error("not allowed"));
    await flush();
    assert.deepEqual(told, []);
    assert.equal(errors.mock.calls.length, 0);
});

test("outside React, a listener that cannot be set up is logged when no one asked to be told", async context => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const { listenTauri, on } = await load(context);
    const heard: string[] = [];
    let handler: (value: string) => unknown = () => {};
    const end = listenTauri([on(async () => { throw new Error("not allowed"); }, () => {}),
        on(async (given: (value: string) => unknown) => { handler = given; return () => {}; }, value => heard.push(value))]);
    await flush();
    assert.deepEqual(errors.mock.calls.map(([what, error]) => [what, String(error)]),
        [["A listener to the app could not be set up", "Error: not allowed"]]);
    handler("still");
    assert.deepEqual(heard, ["still"]);
    end();
});
