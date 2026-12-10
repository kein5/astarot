import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { test } from "vitest";
import { hooks, loadModule, stubGlobals } from "../test/hookHarness.ts";

// The Tauri commands and events that the windows beside the main one go through: the tray panel and
// the hexagram (companion/bridge.ts), Quick Chat (quickChat/bridge.ts), the caption overlay
// (captionOverlay/bridge.ts) and the VR panel (vrPanelSend.ts). Each bridge names a command or an
// event; these tests hold the names to the ones the shell registers (the invoke handler in
// src-tauri/src/lib.rs) and emits, so a name changed on one side fails here, not as a window that
// gets no answer.

const root = new URL("../../../", import.meta.url);
const rustFiles = (folder: URL, found: string[] = []) => {
    for (const name of readdirSync(folder)) {
        const path = new URL(name, folder);
        if (statSync(path).isDirectory()) rustFiles(new URL(`${name}/`, folder), found);
        else if (name.endsWith(".rs")) found.push(readFileSync(path, "utf8"));
    }
    return found;
};
const shell = rustFiles(new URL("src-tauri/src/", root)).join("\n");
const handler = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8").split("generate_handler![")[1].split("])")[0];
// The commands the windows may call: the last part of each path in the invoke handler.
const registered = new Set(handler.split(",").map(path => path.trim().split("::").pop()));
// The events the shell sends: the name in each emit("name", ...) and emit_to(target, "name", ...).
const emitted = new Set([...shell.matchAll(/\.emit(?:_to)?\((?:[^,()]+,\s*)?"([a-z][a-z-]*)"/g)].map(([, name]) => name));

// A stand-in for Tauri's invoke and listen that records what a bridge asks for. Like the shell, it
// refuses a command it does not register and an event it never emits. invoke answers with what the
// test queued for the command; listen keeps the handler, so the test can send the event.
const tauri = () => {
    const invoked: [string, unknown][] = [], listened: string[] = [], unlistened: string[] = [];
    const answers = new Map<string, unknown>(), handlers = new Map<string, (event: { payload: unknown }) => void>();
    const core = { invoke: async (command: string, args?: unknown) => {
        if (!registered.has(command)) throw new Error(`${command} is not in the invoke handler`);
        invoked.push(args === undefined ? [command, "no arguments"] : [command, args]);
        const answer = answers.get(command);
        if (answer instanceof Error) throw answer;
        return answer;
    } };
    const event = { listen: async (name: string, handle: (event: { payload: unknown }) => void) => {
        if (!emitted.has(name)) throw new Error(`the shell does not emit ${name}`);
        listened.push(name);
        handlers.set(name, handle);
        return () => { unlistened.push(name); };
    } };
    const send = (name: string, payload: unknown = null) => {
        const handle = handlers.get(name);
        assert.ok(handle, `nothing listens to ${name}`);
        handle({ payload });
    };
    return { invoked, listened, unlistened, answers, send, core, event };
};

test("the tray panel and the hexagram call the companion commands and listen to its four events", async () => {
    const fake = tauri();
    const { companionBridge } = await loadModule<typeof import("../companion/bridge.ts")>(new URL("../companion/bridge.ts", import.meta.url), hooks(), {
        "@tauri-apps/api/core": fake.core, "@tauri-apps/api/event": fake.event,
    });
    const status = { open: true };
    fake.answers.set("companion_status", status);
    assert.equal(await companionBridge.status(), status);
    await companionBridge.request("open_settings");
    await companionBridge.hide();
    await companionBridge.togglePanel();
    await companionBridge.layout();
    await companionBridge.retracted();
    await companionBridge.resources();
    assert.deepEqual(fake.invoked, [
        ["companion_status", "no arguments"],
        ["companion_request", { action: "open_settings" }],
        ["companion_panel_hide", "no arguments"],
        ["companion_panel_toggle", "no arguments"],
        ["companion_handle_layout", "no arguments"],
        ["companion_handle_retracted", "no arguments"],
        ["companion_resources", "no arguments"],
    ]);
    // The events carry no data: each callback is called with nothing, to read the state back.
    const calls: unknown[][] = [];
    const stops = [
        await companionBridge.onLayout((...args: unknown[]) => calls.push(["layout", ...args])),
        await companionBridge.onChanged((...args: unknown[]) => calls.push(["changed", ...args])),
        await companionBridge.onOpened((...args: unknown[]) => calls.push(["opened", ...args])),
        await companionBridge.onResources((...args: unknown[]) => calls.push(["resources", ...args])),
    ];
    assert.deepEqual(fake.listened, ["companion-handle-changed", "companion-changed", "companion-opened", "companion-resources-changed"]);
    for (const name of fake.listened) fake.send(name, { ignored: true });
    assert.deepEqual(calls, [["layout"], ["changed"], ["opened"], ["resources"]]);
    for (const stop of stops) stop();
    assert.deepEqual(fake.unlistened, fake.listened);
});

test("the caption overlay reads its captions by a command and listens to the change it is told of", async () => {
    const fake = tauri();
    const { captionOverlayBridge } = await loadModule<typeof import("../captionOverlay/bridge.ts")>(new URL("../captionOverlay/bridge.ts", import.meta.url), hooks(), {
        "@tauri-apps/api/core": fake.core, "@tauri-apps/api/event": fake.event,
    });
    const snapshot = { lines: [] };
    fake.answers.set("caption_overlay_snapshot", snapshot);
    assert.equal(await captionOverlayBridge.snapshot(), snapshot);
    const events: unknown[] = [];
    await captionOverlayBridge.onChanged(event => events.push(event.payload));
    fake.send("caption-overlay-changed", "changed");
    assert.deepEqual([fake.invoked, fake.listened, events], [[["caption_overlay_snapshot", "no arguments"]], ["caption-overlay-changed"], ["changed"]]);
});

test("the VR panel sends its events to the main window through vr_panel_send, with null for no payload", async () => {
    const fake = tauri();
    const { sendToMain } = await loadModule<typeof import("./vrPanelSend.ts")>(new URL("./vrPanelSend.ts", import.meta.url), hooks(), {
        "@tauri-apps/api/core": fake.core,
    });
    await sendToMain("vr-panel-ready");
    await sendToMain("vr-panel-stdout", { endpoint: "/set/enable/translation" });
    await sendToMain("vr-panel-voice", undefined);
    assert.deepEqual(fake.invoked, [
        ["vr_panel_send", { event: "vr-panel-ready", payload: null }],
        ["vr_panel_send", { event: "vr-panel-stdout", payload: { endpoint: "/set/enable/translation" } }],
        ["vr_panel_send", { event: "vr-panel-voice", payload: null }],
    ]);
});

const loadQuickChat = async (fake: ReturnType<typeof tauri>, window: object = {}) =>
    loadModule<typeof import("../quickChat/bridge.ts")>(new URL("../quickChat/bridge.ts", import.meta.url), hooks(), {
        "@tauri-apps/api/core": fake.core, "@tauri-apps/api/event": fake.event, "@tauri-apps/api/window": window,
    });

test("Quick Chat reads its settings, hides itself, listens to its opening and to changed settings, and grows by a height", async context => {
    const fake = tauri(), sizes: unknown[] = [];
    class LogicalSize {
        readonly width: number;
        readonly height: number;
        constructor(width: number, height: number) {
            this.width = width;
            this.height = height;
        }
    }
    stubGlobals(context, { window: { innerWidth: 420, innerHeight: 120 } });
    const { quickChatBridge } = await loadQuickChat(fake, { LogicalSize, getCurrentWindow: () => ({ setSize: async (size: unknown) => { sizes.push(size); } }) });
    const settings = { ready: true, language: "en" };
    fake.answers.set("quick_chat_context", settings);
    assert.equal(await quickChatBridge.context(), settings);
    await quickChatBridge.hide();
    const opened: unknown[] = [], changed: unknown[] = [];
    await quickChatBridge.onOpen(event => opened.push(event.payload));
    await quickChatBridge.onContextChanged(event => changed.push(event.payload));
    fake.send("quick-chat-opened", "opened");
    fake.send("quick-chat-context-changed", "changed");
    assert.deepEqual([opened, changed], [["opened"], ["changed"]]);
    // The width stays; only the height changes, by the delta in logical px.
    await quickChatBridge.growBy(24);
    await quickChatBridge.growBy(-24);
    assert.deepEqual(sizes, [new LogicalSize(420, 144), new LogicalSize(420, 96)]);
    assert.deepEqual(fake.invoked, [["quick_chat_context", "no arguments"], ["quick_chat_hide", "no arguments"]]);
    assert.deepEqual(fake.listened, ["quick-chat-opened", "quick-chat-context-changed"]);
});

test("a Quick Chat message takes the main window's reply, at once or by its result event, and stops listening either way", async () => {
    const fake = tauri();
    const { quickChatBridge } = await loadQuickChat(fake);
    // The main window had already answered: the reply comes back with the command.
    fake.answers.set("quick_chat_submit", { id: "a", accepted: false });
    assert.equal(await quickChatBridge.submit({ id: "a", message: "hello" }), false);
    assert.deepEqual(fake.invoked, [["quick_chat_submit", { request: { id: "a", message: "hello" } }]]);
    assert.deepEqual(fake.unlistened, ["quick-chat-result"]);

    // No reply yet: the result event for this message settles it; one for another message does not.
    fake.answers.set("quick_chat_submit", null);
    let settled: boolean | undefined;
    const waiting = quickChatBridge.submit({ id: "b", message: "again" }).then(accepted => { settled = accepted; });
    await new Promise(resolve => setImmediate(resolve));
    fake.send("quick-chat-result", { id: "other", accepted: false });
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(settled, undefined);
    fake.send("quick-chat-result", { id: "b", accepted: true });
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(settled, true);
    await waiting;
    assert.deepEqual(fake.unlistened, ["quick-chat-result", "quick-chat-result"]);

    // The command failed: the listener goes and the failure reaches the caller.
    fake.answers.set("quick_chat_submit", new Error("the main window is gone"));
    await assert.rejects(quickChatBridge.submit({ id: "c", message: "lost" }), /the main window is gone/);
    assert.equal(fake.unlistened.length, 3);
});

test("the stand-in refuses a command the shell does not register and an event it does not emit", async () => {
    const fake = tauri();
    await assert.rejects(fake.core.invoke("companion_missing"), /companion_missing is not in the invoke handler/);
    await assert.rejects(fake.event.listen("companion-missing", () => {}), /the shell does not emit companion-missing/);
    assert.deepEqual([fake.invoked, fake.listened], [[], []]);
});
