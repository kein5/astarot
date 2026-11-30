import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import * as sharedWindow from "../../../logics/configs/ocrSharedWindow.ts";

const flush = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };

interface SharedWindowState {
    supported: boolean;
    active: boolean;
    busy: boolean;
    error: null;
    restoring?: boolean;
}
type EventHandler = (event: unknown) => void;
// The app around the controller, as the test changes it.
interface App {
    chatReading: { data: boolean; state: string };
    shared: SharedWindowState;
    calls: string[];
    notices: unknown[][];
    listeners: [string, EventHandler][];
    unlistened: number;
}

// The controller with the app around it replaced: chat reading's switch, the shared-window state,
// the Tauri event and the notifications.
const mount = async (context: TestContext, { listenFails = false }: { listenFails?: boolean } = {}) => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const app: App = { chatReading: { data: false, state: "ok" }, shared: { supported: true, active: false, busy: false, error: null },
        calls: [], notices: [], listeners: [], unlistened: 0 };
    const { OcrSharedWindowController } = await loadModule<typeof import("./OcrSharedWindowController.tsx")>(new URL("./OcrSharedWindowController.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/event": { listen: async (event: string, handler: EventHandler) => {
            if (listenFails) throw new Error("not inside the app");
            app.listeners.push([event, handler]);
            return () => { app.unlistened++; };
        } },
        "@logics_common": { useNotificationStatus: () => ({
            showNotification_Warning: (message: string, options: unknown) => app.notices.push(["warning", message, options]),
            showNotification_Error: (message: string, options: unknown) => app.notices.push(["error", message, options]),
        }) },
        "@logics_main": { useMainFunction: () => ({ currentOcrCaptureStatus: app.chatReading,
            pendingOcrCaptureStatus: () => { app.calls.push("pending"); app.chatReading = { ...app.chatReading, state: "pending" }; } }) },
        "@logics_configs": { useOcrSharedWindow: () => ({
            currentOcrSharedWindow: { data: app.shared },
            refresh: () => app.calls.push("refresh"),
            stop: () => { app.calls.push("stop"); app.shared = { ...app.shared, active: false }; },
            ended: () => { app.calls.push("ended"); app.shared = { ...app.shared, active: false }; },
        }) },
        "../../../logics/configs/ocrSharedWindow": sharedWindow,
    });
    const render = () => runtime.render(OcrSharedWindowController);
    render();
    await flush();
    return { app, render, runtime };
};

test("mounting asks what is shared and never starts sharing", async context => {
    const { app } = await mount(context);
    assert.deepEqual(app.calls, ["refresh"]);
    assert.deepEqual(app.listeners.map(([event]) => event), ["screencast-ended"]);
});

test("turning chat reading off ends the sharing", async context => {
    const { app, render } = await mount(context);
    app.shared = { ...app.shared, active: true };
    app.chatReading = { data: true, state: "ok" };
    render();
    assert.deepEqual(app.calls, ["refresh"]);
    // Waiting for the backend's answer is not "off" yet.
    app.chatReading = { data: true, state: "pending" };
    render();
    assert.deepEqual(app.calls, ["refresh"]);
    app.chatReading = { data: false, state: "ok" };
    render();
    assert.deepEqual(app.calls, ["refresh", "stop"]);
    // Off stays off: nothing is stopped twice.
    render();
    assert.deepEqual(app.calls, ["refresh", "stop"]);
});

test("a chat reading start that fails leaves the shared window alone", async context => {
    const { app, render } = await mount(context);
    app.shared = { ...app.shared, active: true };
    app.chatReading = { data: false, state: "pending" };
    render();
    app.chatReading = { data: false, state: "ok" };
    render();
    assert.deepEqual(app.calls, ["refresh"]);
});

test("turning chat reading off with nothing shared stops nothing", async context => {
    const { app, render } = await mount(context);
    app.chatReading = { data: true, state: "ok" };
    render();
    app.chatReading = { data: false, state: "ok" };
    render();
    assert.deepEqual(app.calls, ["refresh"]);
});

test("the user is told when the desktop or the window ends the sharing", async context => {
    const { app } = await mount(context);
    const [, handler] = app.listeners[0];
    handler({ payload: { reason: "ended" } });
    assert.deepEqual(app.calls, ["refresh", "ended"]);
    assert.deepEqual(app.notices, [["warning", "config_page.ocr.shared_window.notice_ended", { category_id: "ocr_shared_window" }]]);
    handler({ payload: { reason: "failed" } });
    assert.deepEqual(app.notices[1], ["error", "config_page.ocr.shared_window.notice_failed", { category_id: "ocr_shared_window" }]);
});

// Only an object that says the sharing ended is the quiet ending; any other payload reads as a failure.
test("an end without a reason the app knows is said as a failure, and still ends the sharing", async context => {
    const { app } = await mount(context);
    const [, handler] = app.listeners[0];
    for (const payload of ["ended", null, {}]) handler({ payload });
    assert.deepEqual(app.calls, ["refresh", "ended", "ended", "ended"]);
    assert.deepEqual(app.notices, Array.from({ length: 3 },
        () => ["error", "config_page.ocr.shared_window.notice_failed", { category_id: "ocr_shared_window" }]));
});

test("the listener goes away with the controller, and a browser preview without Tauri is fine", async context => {
    const { app, runtime } = await mount(context);
    runtime.unmount();
    assert.equal(app.unlistened, 1);
    const preview = await mount(context, { listenFails: true });
    assert.deepEqual(preview.app.calls, ["refresh"]);
});

test("the switch waits while the remembered window is shared again, and only then", async context => {
    const { app, render } = await mount(context);
    // Chat reading was turned on, the start failed, and the remembered window is being shared again.
    app.shared = { ...app.shared, busy: true, restoring: true };
    app.chatReading = { data: false, state: "ok" };
    render();
    assert.deepEqual(app.calls, ["refresh", "pending"]);
    // The backend's answer to the failed start arrives and says "off" once more.
    app.chatReading = { data: false, state: "ok" };
    render();
    render();
    assert.deepEqual(app.calls, ["refresh", "pending"]);
    // Shared: the second start is sent by the error handler; nothing more is held here.
    app.shared = { ...app.shared, busy: false, restoring: false, active: true };
    app.chatReading = { data: false, state: "pending" };
    render();
    app.chatReading = { data: true, state: "ok" };
    render();
    assert.deepEqual(app.calls, ["refresh", "pending"]);
});

test("sharing from the button never puts the switch into waiting", async context => {
    const { app, render } = await mount(context);
    app.shared = { ...app.shared, busy: true };
    render();
    app.shared = { ...app.shared, busy: false, active: true };
    render();
    assert.deepEqual(app.calls, ["refresh"]);
});
