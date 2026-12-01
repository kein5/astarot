import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";

interface QuickChatSetup {
    // What sending the message does; it answers true when the message went out.
    send?: (message: string, id: string) => Promise<unknown>;
    // A command that fails: the error it throws, or null.
    fail?: (command: string) => unknown;
    // Tauri refuses the listener.
    listenFails?: boolean;
}

async function setup(context: TestContext, { send = async () => true, fail = () => null, listenFails = false }: QuickChatSetup = {}) {
    const runtime = hooks(), calls: [string, unknown][] = [], sent: [string, string][] = [];
    let request: unknown = null, receive: (() => Promise<unknown>) | null = null;
    const { QuickChatController } = await loadModule<typeof import("./QuickChatController.tsx")>(new URL("./QuickChatController.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async (command: string, args?: unknown) => {
            calls.push([command, args]);
            const failure = fail(command);
            if (failure) throw failure;
            if (command === "quick_chat_take") { const next = request; request = null; return next; }
            return undefined;
        } },
        "@tauri-apps/api/event": { listen: async (_: string, callback: () => Promise<unknown>) => {
            if (listenFails) throw new Error("listen refused");
            receive = callback;
            return () => {};
        } },
        "../../../logics/common/useMessage": { useMessage: () => ({ sendMessage: (message: string, id: string) => {
            sent.push([message, id]);
            return send(message, id);
        } }) },
        "@logics_common": {
            useIsBackendReady: () => ({ currentIsBackendReady: { data: true } }),
            useIsSoftwareUpdating: () => ({ currentIsSoftwareUpdating: { data: false } }),
            useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: false } }),
        },
    });
    context.onTestFinished(() => runtime.unmount());
    runtime.render(QuickChatController);
    await flush();
    // A request from the Quick Chat window, and the announcement the shell sends with it.
    const ask = (next: unknown) => {
        request = next;
        assert.ok(receive, "nothing listens for Quick Chat");
        return receive();
    };
    return { calls, sent, ask, finished: () => calls.filter(([command]) => command === "quick_chat_finish").map(([, args]) => args) };
}

// The Quick Chat window waits for its answer: a send that fails is still finished, as not accepted.
test("a send that fails is finished as not accepted, and the error goes no further", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const failure = new Error("send failed");
    const s = await setup(context, { send: async () => { throw failure; } });
    await s.ask({ id: "quick", message: "こんにちは" });
    assert.deepEqual(s.sent, [["こんにちは", "quick"]]);
    assert.deepEqual(s.finished(), [{ id: "quick", accepted: false }]);
    assert.deepEqual(logged.mock.calls, [["Quick chat handoff failed", failure]]);
});

test("a request that cannot be taken sends nothing and finishes nothing", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const failure = new Error("no request");
    const s = await setup(context, { fail: command => command === "quick_chat_take" ? failure : null });
    logged.mockClear();
    await s.ask({ id: "quick", message: "こんにちは" });
    assert.deepEqual(s.sent, []);
    assert.deepEqual(s.finished(), []);
    assert.deepEqual(logged.mock.calls, [["Quick chat handoff failed", failure]]);
});

test("a listener that cannot be set up is logged, and nothing is taken", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await setup(context, { listenFails: true });
    assert.deepEqual(s.calls, []);
    assert.equal(logged.mock.calls.length, 1);
    assert.equal(logged.mock.calls[0][0], "Quick chat requests cannot be heard");
    assert.equal(String(logged.mock.calls[0][1]), "Error: listen refused");
});
