import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import * as settingsWindow from "./settingsWindow.ts";
import { isSettingsWindow, layoutSettled, noticesHere, placeOf } from "./settingsWindow.ts";
import { isNarrowWidth } from "./breakPoint.ts";
import { noticesQuiet, withNotices } from "./noticeScope.ts";
import { openSettingsView } from "./settingsView.ts";
import type { SidecarSessionStore } from "./sidecarSession.ts";
import { componentName, componentOf, find, findIn, hooks, loadModule, stubGlobals, unchecked, windowState } from "../test/hookHarness.ts";
import { deferred, flush } from "../test/bridgeHarness.ts";
import { loadRecordedRoutes } from "../test/routeRecorder.ts";
import { coreAnswerOf } from "../test/coreAnswers.ts";

// The settings window (#1236): the settings in a window of their own, beside the main window.

// This page as the settings window's: its location is settings.html.
const asSettingsWindow = (context: TestContext) => {
    Reflect.set(globalThis, "location", { pathname: "/settings.html" });
    context.onTestFinished(() => { Reflect.deleteProperty(globalThis, "location"); });
};

test("the settings window is the page settings.html, and a place is a page and a setting", () => {
    assert.equal(isSettingsWindow({ pathname: "/settings.html" }), true);
    assert.equal(isSettingsWindow({ pathname: "/index.html" }), false);
    assert.equal(isSettingsWindow({ pathname: "/settings.html.bak" }), false);
    // Outside a page (the tests, a worker): not the settings window.
    assert.equal(isSettingsWindow(undefined), false);
    // Outside the app the settings stay a page of the main window.
    assert.equal(settingsWindow.settingsHaveAWindow(), false);
    assert.deepEqual(placeOf({ page: "vr", target: "vr_overlay" }), { page: "vr", target: "vr_overlay" });
    assert.deepEqual(placeOf({ page: "", target: "  " }), {});
    for (const value of [null, undefined, "vr", 3, { page: 1, target: {} }]) assert.deepEqual(placeOf(value), {}, JSON.stringify(value));
});

test("each window shows the notices of the lines that answer it, and the main window those of the core's own", () => {
    // The main window: its own requests and the core's notices (no origin), not the settings window's.
    assert.equal(noticesHere(undefined, false), true);
    assert.equal(noticesHere("vr_panel", false), true);
    assert.equal(noticesHere("settings", false), false);
    // The settings window: only the answers to its own requests.
    assert.equal(noticesHere("settings", true), true);
    assert.equal(noticesHere(undefined, true), false);
    assert.equal(noticesHere("vr_panel", true), false);
    // A line left to the other window is quiet while it is read, and only then, even when it throws.
    assert.equal(noticesQuiet(), false);
    assert.equal(withNotices(false, () => noticesQuiet()), true);
    assert.equal(withNotices(true, () => withNotices(false, () => noticesQuiet())), true);
    assert.throws(() => withNotices(false, () => { throw new Error("read"); }), /read/);
    assert.equal(noticesQuiet(), false);
});

test("a notice asked for while a line of the other window's is read is not shown", async () => {
    const shown: unknown[] = [];
    const { useNotificationStatus } = await loadModule<typeof import("./useNotificationStatus.ts")>(new URL("./useNotificationStatus.ts", import.meta.url), hooks(), {
        "@store": { useStore_NotificationStatus: () => ({ updateNotificationStatus: (value: { message: unknown }) => shown.push(value.message) }) },
        "react-toastify": { toast: { dismiss() {} } },
    });
    const notices = useNotificationStatus();
    withNotices(false, () => notices.showNotification_Error("theirs"));
    withNotices(true, () => notices.showNotification_Warning("mine"));
    notices.showNotification_Success("outside a line");
    assert.deepEqual(shown, ["mine", "outside a line"]);
});

test("the settings window's commands name the shell's commands, with no page, no setting and the focus unless asked", async () => {
    const calls: [string, Record<string, unknown> | undefined][] = [];
    const opener = await loadModule<typeof import("./settingsWindow.ts")>(new URL("./settingsWindow.ts", import.meta.url), hooks(), {
        "@tauri-apps/api/core": { isTauri: () => true, invoke: async (command: string, args?: Record<string, unknown>) => {
            calls.push([command, args]);
            return command === "settings_window_is_open" ? true : null;
        } },
    });
    assert.equal(opener.settingsHaveAWindow(), true);
    await opener.openSettingsWindow();
    await opener.openSettingsWindow({ page: "vr", target: "vr_overlay" }, false);
    await opener.closeSettingsWindow();
    assert.equal(await opener.isSettingsWindowOpen(), true);
    await opener.takeSettingsNavigation();
    await opener.handOverQuickChat();
    await opener.showingHotkeysPage(true);
    await opener.showingHotkeysPage(false);
    assert.deepEqual(calls, [
        ["settings_window_open", { page: null, target: null, focus: true }],
        ["settings_window_open", { page: "vr", target: "vr_overlay", focus: false }],
        ["settings_window_close", undefined],
        ["settings_window_is_open", undefined],
        ["settings_window_take_navigation", undefined],
        ["settings_window_hand_over", { action: "open_quick_chat" }],
        ["settings_window_hand_over", { action: "pause_hotkeys" }],
        ["settings_window_hand_over", { action: "resume_hotkeys" }],
    ]);
});

class FakeChannel<T> {
    onmessage: (message: T) => void = () => {};
}

// The settings window's view of the core (#1325, #1352): the snapshot when it opens, then the
// lines the shell sends it, numbered.
const viewOf = async (opened: unknown) => {
    const calls: [string, Record<string, unknown> | undefined][] = [], taken: unknown[] = [];
    let channel: FakeChannel<unknown> | null = null;
    // The lines the shell sends while the snapshot is being read come before the answer.
    const early: unknown[] = [];
    const invoke = async <T,>(command: string, args?: Record<string, unknown>): Promise<T> => {
        calls.push([command, args]);
        if (command !== "settings_view_open") return unchecked<T>(null);
        channel = unchecked<FakeChannel<unknown>>(args?.updates);
        for (const message of early) channel.onmessage(message);
        return unchecked<T>(opened);
    };
    const store = unchecked<SidecarSessionStore>({ backend_session: null, backend_subprocess: null });
    const handlers = {
        applyStart: (settings: unknown) => taken.push(["start", settings]),
        receive: (line: unknown) => taken.push(["line", line]),
        stopped: () => taken.push("stopped"),
    };
    const open = () => openSettingsView({ invoke, Channel: FakeChannel, store, handlers: () => handlers });
    const send = (message: unknown) => { assert.ok(channel); channel.onmessage(message); };
    return { calls, taken, store, early, open, send };
};
const line = (generation: number, value: Record<string, unknown>) => ({ kind: "line", generation, line: JSON.stringify(value) });

test("the settings window takes the core's snapshot as the start-up, then only the changes after it", async () => {
    const view = await viewOf({ session: "session-1", snapshot: { generation: 7, status: { ready: true }, settings: { "/get/data/ui_language": "ja" } } });
    // Sent while the snapshot was being read: one in it already, one after it.
    view.early.push(line(6, { endpoint: "/get/data/ui_language", status: 200, result: "en" }), line(8, { endpoint: "/get/data/ui_language", status: 200, result: "ko" }));
    const close = await view.open();
    assert.deepEqual(view.taken, [["start", { "/get/data/ui_language": "ja" }], ["line", { endpoint: "/get/data/ui_language", status: 200, result: "ko" }]]);
    assert.equal(view.store.backend_stopped, false);
    // An old one is passed over, a newer one taken.
    view.send(line(8, { endpoint: "/x", status: 200 }));
    view.send(line(9, { endpoint: "/y", status: 200 }));
    assert.deepEqual(view.taken.at(-1), ["line", { endpoint: "/y", status: 200 }]);
    assert.equal(view.taken.length, 3);
    // Its requests go to the run it was told of, with no newline; it starts and stops nothing.
    assert.ok(view.store.backend_subprocess);
    await view.store.backend_subprocess.write('{"endpoint":"/get/data/ui_language"}\n');
    await view.store.backend_subprocess.kill();
    assert.deepEqual(view.calls.slice(1), [["backend_write", { session: "session-1", line: '{"endpoint":"/get/data/ui_language"}' }]]);
    // Closed, it takes nothing more.
    close();
    view.send(line(10, { endpoint: "/z", status: 200 }));
    assert.equal(view.taken.length, 3);
});

test("the settings window says the run ended, and takes the next run's start-up as it comes", async () => {
    const view = await viewOf({ session: "a", snapshot: { generation: 3, status: { ready: true }, settings: {} } });
    await view.open();
    view.taken.length = 0;
    view.send({ kind: "ready", generation: 4, ready: false });
    assert.deepEqual(view.taken, ["stopped"]);
    assert.equal(view.store.backend_stopped, true);
    assert.equal(view.store.backend_subprocess, null);
    // Ended once: a second end says nothing more.
    view.send({ kind: "ready", generation: 5, ready: false });
    assert.deepEqual(view.taken, ["stopped"]);
    // The main window starts the next run: its requests name it, and its start-up makes the page ready.
    view.send({ kind: "run", session: "b" });
    view.send(line(6, { endpoint: "/run/initialization_complete", status: 200, result: {} }));
    assert.equal(view.store.backend_stopped, false);
    assert.deepEqual(view.taken.at(-1), ["line", { endpoint: "/run/initialization_complete", status: 200, result: {} }]);
    // Read again: the run's child is a new one.
    const child = (store: SidecarSessionStore) => store.backend_subprocess;
    await child(view.store)?.write("{}");
    assert.deepEqual(view.calls.at(-1), ["backend_write", { session: "b", line: "{}" }]);
    // The core's ready, just after its start-up line, adds nothing.
    view.send({ kind: "ready", generation: 7, ready: true });
    assert.equal(view.taken.length, 2);
});

test("a settings window opened before the core is ready waits for the start-up's line", async () => {
    const view = await viewOf({ session: "a", snapshot: { generation: 2, status: { ready: false } } });
    await view.open();
    assert.deepEqual(view.taken, []);
    assert.equal(view.store.backend_stopped, true);
    view.send(line(3, { endpoint: "/run/initialization_complete", status: 200, result: { "/get/data/ui_language": "en" } }));
    assert.equal(view.store.backend_stopped, false);
    assert.equal(view.taken.length, 1);
    // Before the main window has started any run: no session, no snapshot; the run's start comes later.
    const early = await viewOf({ session: null, snapshot: null });
    await early.open();
    assert.equal(early.store.backend_subprocess, null);
    early.send({ kind: "run", session: "c" });
    early.send(line(1, { endpoint: "/run/initialization_complete", status: 200, result: {} }));
    assert.equal(early.taken.length, 1);
    // A line that is not JSON is passed over.
    vi.spyOn(console, "error").mockImplementation(() => {});
    early.send({ kind: "line", generation: 2, line: "not json" });
    assert.equal(early.taken.length, 1);
});

// The shell takes a run's changes from backend_start's begin_run and names the run after the core
// has started (announce_run, src-tauri/src/backend_host.rs), so its start-up can come first.
test("a run that ends before the window was told of it is said to have stopped, with no run to write to", async () => {
    const view = await viewOf({ session: null, snapshot: null });
    await view.open();
    view.send(line(1, { endpoint: "/run/initialization_complete", status: 200, result: {} }));
    assert.equal(view.store.backend_stopped, false);
    view.send({ kind: "ready", generation: 2, ready: false });
    assert.deepEqual(view.taken.at(-1), "stopped");
    assert.deepEqual([view.store.backend_stopped, view.store.backend_session, view.store.backend_subprocess], [true, null, null]);
});

test("a line that is JSON but not an object is passed over, and the next line is taken", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const view = await viewOf({ session: "a", snapshot: { generation: 1, status: { ready: true }, settings: {} } });
    await view.open();
    view.taken.length = 0;
    view.send({ kind: "line", generation: 2, line: "null" });
    view.send({ kind: "line", generation: 3, line: "42" });
    view.send(line(4, { endpoint: "/get/data/ui_language", status: 200, result: "ja" }));
    assert.deepEqual(view.taken, [["line", { endpoint: "/get/data/ui_language", status: 200, result: "ja" }]]);
    assert.equal(errors.mock.calls.length, 0, "it is read, so no error is logged");
});

// useOpenSettings with the window's helpers given: the app's main window (window), the settings
// window itself (settings) or a page in a browser (page).
const loadOpener = async (where: "window" | "settings" | "page") => {
    const calls: unknown[][] = [];
    // Run once, as a component would on its render: the hook's name is not used for the call.
    const { useOpenSettings: opener } = await loadModule<typeof import("./useOpenSettings.ts")>(new URL("./useOpenSettings.ts", import.meta.url), hooks(), {
        "./settingsWindow.ts": { ...settingsWindow,
            settingsHaveAWindow: () => where !== "page",
            isSettingsWindow: () => where === "settings",
            openSettingsWindow: async (place: unknown, focus: unknown) => { calls.push(["window", place, focus]); },
        },
        "./useIsOpenedConfigPage": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage: (open: unknown) => calls.push(["page", open]) }) },
        "@store": { useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (tab: unknown) => calls.push(["tab", tab]) }) },
        "./showSetting.ts": { showSetting: (target: unknown) => calls.push(["show", target]) },
    });
    return { open: opener(), calls };
};

test("from the main window of the app the settings open in their window, at the page and setting asked for", async () => {
    const app = await loadOpener("window");
    app.open({ page: "transcription", target: "speechcpp_section" });
    app.open();
    app.open({ page: "vr" }, { focus: false });
    await flush();
    assert.deepEqual(app.calls, [
        ["window", { page: "transcription", target: "speechcpp_section" }, true],
        ["window", {}, true],
        // The VR panel's settings leave the focus in VR.
        ["window", { page: "vr" }, false],
    ]);
    // In the settings window, and in a page in a browser, they open in-page as before.
    for (const where of ["settings", "page"] as const) {
        const page = await loadOpener(where);
        page.open({ page: "transcription", target: "speechcpp_section" });
        page.open();
        assert.deepEqual(page.calls, [["tab", "transcription"], ["page", true], ["show", "speechcpp_section"], ["page", true]], where);
    }
});

test("an opening the shell refuses is logged, and nothing else happens", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const calls: unknown[] = [];
    const { useOpenSettings } = await loadModule<typeof import("./useOpenSettings.ts")>(new URL("./useOpenSettings.ts", import.meta.url), hooks(), {
        "./settingsWindow.ts": { ...settingsWindow, settingsHaveAWindow: () => true, isSettingsWindow: () => false,
            openSettingsWindow: async () => { throw "settings_window_invalid"; } },
        "./useIsOpenedConfigPage": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage: (open: unknown) => calls.push(open) }) },
        "@store": { useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (tab: unknown) => calls.push(tab) }) },
    });
    useOpenSettings()({ page: "Bad Page" });
    await flush();
    assert.deepEqual(calls, []);
    assert.deepEqual(errors.mock.calls, [["The settings window could not open", "settings_window_invalid"]]);
});

// Nothing pauses while the settings window is open (decided on 2026-11-26): the main window only
// notes that it is open, for the VR panel's settings, and pauses the hotkeys while it shows the
// Hotkeys page. What the settings started ends with them: the volume checks, the shared window.
// CT-13 (docs/spec/contracts.md): the main window pauses the hotkeys while the settings window
// shows a page that records keys, and only then.
test("the main window follows the settings window without pausing, and opens Quick Chat it hands over", async context => {
    const listeners = new Map<string, (event: { payload: unknown }) => void>(), stopped: string[] = [], calls: unknown[] = [];
    let open = true;
    const controller = (runtime: ReturnType<typeof hooks>, record: unknown[], listen: (name: string, callback: (event: { payload: unknown }) => void) => Promise<() => void>) =>
        loadModule<typeof import("../../views/app/_app_controllers/SettingsWindowController.tsx")>(
            new URL("../../views/app/_app_controllers/SettingsWindowController.tsx", import.meta.url), runtime, {
                "@tauri-apps/api/event": { listen },
                "../../../logics/common/settingsWindow.ts": { ...settingsWindow, settingsHaveAWindow: () => true, isSettingsWindowOpen: async () => open },
                "@store": {
                    useStore_IsOpenedSettingsWindow: () => ({ updateIsOpenedSettingsWindow: (value: unknown) => record.push(["window", value]) }),
                    useStore_IsHotkeysPageOpen: () => ({ updateIsHotkeysPageOpen: (value: unknown) => record.push(["hotkeys page", value]) }),
                },
                "@logics_common": { useVolume: () => ({
                    currentMicThresholdCheckStatus: { data: true }, volumeCheckStop_Mic: () => record.push("stop mic check"),
                    currentSpeakerThresholdCheckStatus: { data: false }, volumeCheckStop_Speaker: () => record.push("stop speaker check"),
                }) },
                "@logics_configs": {
                    useHotkeys: () => ({ openQuickChat: async () => { record.push("quick_chat"); } }),
                    useOcrSharedWindow: () => ({ refresh: async () => { record.push("refresh"); } }),
                },
            });
    const runtime = hooks();
    const { SettingsWindowController } = await controller(runtime, calls, async (name, callback) => {
        listeners.set(name, callback);
        return () => stopped.push(name);
    });
    runtime.render(SettingsWindowController);
    await flush();
    // A main window loaded again while the settings window is open knows it at once.
    assert.deepEqual(calls, [["window", true]]);
    const changed = listeners.get(settingsWindow.SETTINGS_WINDOW_CHANGED), handed = listeners.get(settingsWindow.SETTINGS_HAND_OVER);
    assert.ok(changed && handed);
    calls.length = 0;
    // The Hotkeys page is shown, then the settings window closes: the hotkeys resume, the volume
    // check it started stops, and the shared window is read again.
    handed({ payload: "pause_hotkeys" });
    changed({ payload: false });
    changed({ payload: true });
    handed({ payload: "pause_hotkeys" });
    handed({ payload: "resume_hotkeys" });
    // The Hotkeys page's button: Quick Chat opens, and the settings window stays; nothing else is taken.
    handed({ payload: "open_quick_chat" });
    handed({ payload: "quit" });
    await flush();
    assert.deepEqual(calls, [["hotkeys page", true], ["window", false], ["hotkeys page", false], "stop mic check", "refresh",
        ["window", true], ["hotkeys page", true], ["hotkeys page", false], "quick_chat"]);
    runtime.unmount();
    assert.deepEqual(stopped.sort(), [settingsWindow.SETTINGS_HAND_OVER, settingsWindow.SETTINGS_WINDOW_CHANGED]);
    // The controller never marks the settings page open: the main window's features do not pause.
    const { readFileSync } = await import("node:fs");
    const source = readFileSync(new URL("../../views/app/_app_controllers/SettingsWindowController.tsx", import.meta.url), "utf8");
    assert.doesNotMatch(source, /IsOpenedConfigPage/);

    // A main window that starts with the settings closed changes nothing.
    open = false;
    // A new list: the checks above narrowed the type of the first.
    const later: unknown[] = [];
    const again = hooks();
    const reloaded = await controller(again, later, async () => () => {});
    again.render(reloaded.SettingsWindowController);
    await flush();
    assert.deepEqual(later, []);
    context.onTestFinished(() => again.unmount());
});

// What the settings started ends with them: the check that runs, and only that one.
test("closing the settings window stops the volume check it started, and only that one", async context => {
    const runtime = hooks(), calls: unknown[] = [], listeners = new Map<string, (event: { payload: unknown }) => void>();
    context.onTestFinished(() => runtime.unmount());
    const { SettingsWindowController } = await loadModule<typeof import("../../views/app/_app_controllers/SettingsWindowController.tsx")>(
        new URL("../../views/app/_app_controllers/SettingsWindowController.tsx", import.meta.url), runtime, {
            "@tauri-apps/api/event": { listen: async (name: string, callback: (event: { payload: unknown }) => void) => {
                listeners.set(name, callback);
                return () => {};
            } },
            "../../../logics/common/settingsWindow.ts": { ...settingsWindow, settingsHaveAWindow: () => true, isSettingsWindowOpen: async () => true },
            "@store": {
                useStore_IsOpenedSettingsWindow: () => ({ updateIsOpenedSettingsWindow: () => {} }),
                useStore_IsHotkeysPageOpen: () => ({ updateIsHotkeysPageOpen: () => {} }),
            },
            "@logics_common": { useVolume: () => ({
                currentMicThresholdCheckStatus: { data: false }, volumeCheckStop_Mic: () => calls.push("stop mic check"),
                currentSpeakerThresholdCheckStatus: { data: true }, volumeCheckStop_Speaker: () => calls.push("stop speaker check"),
            }) },
            "@logics_configs": { useHotkeys: () => ({ openQuickChat: async () => {} }), useOcrSharedWindow: () => ({ refresh: async () => {} }) },
        });
    runtime.render(SettingsWindowController);
    await flush();
    listeners.get(settingsWindow.SETTINGS_WINDOW_CHANGED)?.({ payload: false });
    assert.deepEqual(calls, ["stop speaker check"]);
});

// The settings window's controller with no volume check running, listening with the listen given.
const quietSettingsController = (runtime: ReturnType<typeof hooks>, calls: unknown[], { windowed, listen, isOpen }: {
    windowed: boolean; listen: (name: string) => Promise<() => void>; isOpen: () => Promise<boolean> }) =>
    loadModule<typeof import("../../views/app/_app_controllers/SettingsWindowController.tsx")>(
        new URL("../../views/app/_app_controllers/SettingsWindowController.tsx", import.meta.url), runtime, {
            "@tauri-apps/api/event": { listen },
            "../../../logics/common/settingsWindow.ts": { ...settingsWindow, settingsHaveAWindow: () => windowed, isSettingsWindowOpen: isOpen },
            "@store": {
                useStore_IsOpenedSettingsWindow: () => ({ updateIsOpenedSettingsWindow: (value: unknown) => calls.push(["window", value]) }),
                useStore_IsHotkeysPageOpen: () => ({ updateIsHotkeysPageOpen: (value: unknown) => calls.push(["hotkeys page", value]) }),
            },
            "@logics_common": { useVolume: () => ({ currentMicThresholdCheckStatus: { data: false }, currentSpeakerThresholdCheckStatus: { data: false } }) },
            "@logics_configs": { useHotkeys: () => ({ openQuickChat: async () => {} }), useOcrSharedWindow: () => ({ refresh: async () => {} }) },
        });

// In a browser the settings are a page of the main window: there is no window to follow or ask about.
test("without a settings window the main window listens to nothing and asks nothing", async context => {
    const runtime = hooks(), calls: unknown[] = [], listened: string[] = [];
    context.onTestFinished(() => runtime.unmount());
    const { SettingsWindowController } = await quietSettingsController(runtime, calls, { windowed: false,
        listen: async name => { listened.push(name); return () => {}; },
        isOpen: async () => { calls.push("asked"); return true; } });
    runtime.render(SettingsWindowController);
    await flush();
    assert.deepEqual(listened, []);
    assert.deepEqual(calls, []);
});

test("a settings window that cannot be followed or asked about is logged, and nothing changes", async context => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const runtime = hooks(), calls: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    const refused = new Error("listen refused"), unanswered = new Error("no shell");
    const { SettingsWindowController } = await quietSettingsController(runtime, calls, { windowed: true,
        listen: async () => { throw refused; }, isOpen: async () => { throw unanswered; } });
    runtime.render(SettingsWindowController);
    await flush();
    assert.deepEqual(calls, []);
    assert.equal(errors.mock.calls.length, 3);
    assert.deepEqual(new Set(errors.mock.calls), new Set([
        ["The settings window cannot be followed", refused],
        ["The settings window cannot hand over", refused],
        ["Could not ask whether the settings window is open", unanswered],
    ]));
});

// The answers of the receive routes, as each window reads them (useReceiveRoutes.ts).
const noticeRecorder = () => {
    const shown: unknown[] = [];
    const notice = (key: unknown) => { if (!noticesQuiet()) shown.push(key); };
    return { shown, hooks: async () => ({ useNotificationStatus: () => ({
        showNotification_Error: notice, showNotification_Warning: notice, showNotification_Success: notice, dismissNotification() {},
    }) }) };
};

test("the main window says what its own requests and the core met, and leaves the settings window's to it", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const notices = noticeRecorder();
    const r = await loadRecordedRoutes({ hooks: notices.hooks });
    r.receiveRoutes({ endpoint: "/set/data/osc_ip_address", status: 404, result: null, origin: "settings" });
    r.receiveRoutes({ endpoint: "/set/data/osc_ip_address", status: 404, result: null });
    r.receiveRoutes({ endpoint: "/run/config_file_unreadable", status: 200, result: { backup: "config.json.bak" } });
    assert.deepEqual(notices.shown, ["common_error.request_404", 'common_warning.config_file_unreadable {"file":"config.json.bak"}']);
});

test("the settings window says what its own requests met, and takes its snapshot as the start-up", async context => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const started = await loadRecordedRoutes();
    started.receive("/run/initialization_complete", 200, {});
    asSettingsWindow(context);
    const notices = noticeRecorder();
    const r = await loadRecordedRoutes({ hooks: notices.hooks, view: true });
    r.receiveRoutes({ endpoint: "/set/data/osc_ip_address", status: 404, result: null });
    r.receiveRoutes({ endpoint: "/run/config_file_unreadable", status: 200, result: { backup: "config.json.bak" } });
    r.receiveRoutes({ endpoint: "/set/data/osc_ip_address", status: 404, result: null, origin: "settings" });
    assert.deepEqual(notices.shown, ["common_error.request_404"]);
    r.calls.length = 0;
    r.applyStart({});
    assert.deepEqual(r.calls, started.calls);
});

// #1325: what a line calls for the UI to ask again is the main window's alone, which hears the
// settings window's answers too; the settings window asks nothing again, and so nothing is asked
// twice while it is open.
test("the settings window asks nothing again that a line calls for; the main window does", async context => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const lines = [
        { endpoint: "/run/use_transcription_catalog_entry", status: 200, result: coreAnswerOf("/run/use_transcription_catalog_entry"), origin: "settings" },
        { endpoint: "/set/data/speech_server_settings", status: 500, result: null, origin: "settings" },
        { endpoint: "/set/enable/obs_browser_source", status: 200, result: true, origin: "settings" },
        // A control held pending reads its setting again after a 500 (pendingRequestRecovery.ts).
        { endpoint: "/set/data/osc_port", status: 500, result: null, origin: "settings" },
    ];
    const held = { endpoints: ["/get/data/osc_port", "/set/data/osc_port"], read: "/get/data/osc_port", restore: () => true };
    const main = await loadRecordedRoutes();
    main.recovery.register(held);
    for (const line of lines) main.receiveRoutes(line);
    const asked = main.argsOf("ipcClient.sendCommand").map(args => args[0]);
    assert.ok(asked.includes("/get/data/transcription_catalog") || asked.includes("/get/data/selectable_transcription_engines"), String(asked));
    assert.ok(asked.includes("/get/data/websocket_server"), String(asked));
    assert.deepEqual(main.argsOf("ipcClient.sendRead"), [["/get/data/osc_port"]]);
    asSettingsWindow(context);
    const view = await loadRecordedRoutes({ view: true });
    view.recovery.register(held);
    for (const line of lines) view.receiveRoutes(line);
    assert.deepEqual(view.argsOf("ipcClient.sendCommand"), []);
    assert.deepEqual(view.argsOf("ipcClient.sendRead"), []);
});

// The settings window draws its page once the narrow state is the one its width and UI size call
// for: at 150% an 870px window is narrow, and the page waits until the state says so. A press made
// on a page drawn wide and turned narrow a moment later opened nothing (the AppImage at 150%).
test("the settings window's page waits for the narrow layout its width and UI size call for", () => {
    // The limit grows with the UI size: 800px at 100%, 1200px at 150%.
    assert.equal(isNarrowWidth(870, 100), false);
    assert.equal(isNarrowWidth(800, 100), true);
    assert.equal(isNarrowWidth(870, 150), true);
    assert.equal(isNarrowWidth(1300, 150), false);
    // At 150% the UI size arrives with the settings while the state is still wide: not yet.
    assert.equal(layoutSettled(false, 150, 870), false);
    assert.equal(layoutSettled(true, 150, 870), true);
    // At 100% nothing changes: at once.
    assert.equal(layoutSettled(false, 100, 870), true);
});

// #1325: a read that a line asks again, and that does not go out while the core runs, leaves the
// window showing what may be old: the main window says the request was not sent, as ipcClient.ts
// does, and logs one that failed on the way. With the core stopped the stop says it.
test("a read a line asks again that does not go out says the request was not sent, unless the core stopped", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    let sends: () => Promise<unknown> = async () => false;
    const r = await loadRecordedRoutes({ values: { ipcClient: { sendCommand: () => sends() } } });
    const notices = () => r.argsOf("useNotificationStatus.showNotification_Error");
    const enabled = () => r.receive("/set/enable/obs_browser_source", 200, true);
    enabled();
    await flush();
    assert.deepEqual(notices(), [["common_error.request_send_failed", { category_id: "request_send_failed" }]]);
    // Sent: nothing is said.
    sends = async () => true;
    enabled();
    await flush();
    assert.equal(notices().length, 1);
    // Failed on the way: said, and logged with the read.
    sends = async () => { throw new Error("the channel is gone"); };
    enabled();
    await flush();
    assert.equal(notices().length, 2);
    assert.ok(error.mock.calls.some(call => call.includes("/get/data/websocket_server")), "the read is named in the log");
    // The core has stopped: the stop says it.
    r.store.backend_stopped = true;
    sends = async () => false;
    enabled();
    await flush();
    assert.equal(notices().length, 2);
});

// The settings window's contents through the end of a run (decided on 2026-11-26): the page drawn
// once stays, out of reach (inert), under a readout that says the engine is not connected, and the
// window's place is not saved while it is.
test("when the run ends the settings window keeps its page, out of reach, and says the engine is not connected", async context => {
    const state = { ready: false };
    const app = hooks();
    context.onTestFinished(() => app.unmount());
    const { SettingsWindowApp } = await loadModule<typeof import("../../views/settings_window/SettingsWindowApp.tsx")>(
        new URL("../../views/settings_window/SettingsWindowApp.tsx", import.meta.url), app, {
            "@tauri-apps/api/core": { invoke: async () => null, Channel: class {} },
            "@tauri-apps/api/event": { listen: async () => () => {} },
            "@store": { ...windowState({}), useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: true } }),
                useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: () => {} }) },
            "@useReceiveRoutes": { useLineHandling: () => ({}) },
            "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
            "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready }, updateIsBackendReady: () => {} }),
                useIsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: () => {} }), WindowGeometryController: "geometry" },
            "@logics_configs": { useAppearance: () => ({ currentUiScaling: { data: 100 } }), useOcrSharedWindow: () => ({}) },
            "../../logics/common/settingsView.ts": { openSettingsView: async () => () => {} },
            "../../logics/common/settingsWindow.ts": { ...settingsWindow, layoutSettled: () => true },
            "../../logics/common/showSetting.ts": { showSetting: () => {} },
            "../app/_app_controllers/StartPythonController": { useAsyncFetchFonts: () => ({ asyncFetchFonts: async () => {} }) },
            "../app/_app_controllers/VirtualMicGuideController": { VirtualMicGuideController: "guide" },
            "../app/_app_controllers/TalkAiController": { TalkAiViewController: "talk-ai-view" },
            "../app/others/talk_ai_indicator/TalkAiIndicator": { TalkAiIndicator: "talk-ai-band" },
            "../app/config_page/ConfigPage": { ConfigPage: "config-page" },
            "../app/others": { WindowTitleBar: "title-bar" },
            "../app/window_shell/WindowShell": { WindowShell: "shell" },
            "../app/config_page/setting_section/setting_box/_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        });
    // The app draws no hook of its own: its contents are drawn on their own, with the module's hooks.
    const window = app.render(SettingsWindowApp);
    // The shell every window shares; its error screen closes only this window, and the engine runs on (#1335).
    assert.deepEqual([window.type, window.props.closes], ["shell", "window"]);
    const Contents = componentOf(findIn(window, node => componentName(node) === "Contents"));
    const draw = () => {
        const tree = app.render(Contents);
        const wrapper = findIn(tree, node => node.props?.className === "pages_wrapper");
        return { page: find(wrapper, node => node.type === "config-page"), inert: wrapper.props.inert,
            readout: find(tree, node => node.type === "readout"), saved: findIn(tree, node => node.type === "geometry").props.saveGeometry };
    };
    // Before the first snapshot: only the title bar.
    let drawn = draw();
    assert.deepEqual([drawn.page, drawn.readout, drawn.saved], [null, null, false]);
    assert.equal(find(app.render(Contents), node => node.type === "talk-ai-band"), null);
    state.ready = true;
    drawn = draw();
    assert.ok(drawn.page);
    // Talk AI's band comes right under the title bar, as over the main window (#1498).
    const order = (app.render(Contents).props.children as unknown[]).flat().filter(Boolean).map(node => (node as { type: unknown }).type);
    assert.deepEqual(order.slice(1, 3), ["title-bar", "talk-ai-band"]);
    assert.deepEqual([drawn.inert, drawn.readout, drawn.saved], [false, null, true]);
    // The run ends.
    state.ready = false;
    drawn = draw();
    assert.ok(drawn.page, "the page stays");
    assert.equal(drawn.inert, true);
    assert.equal(drawn.saved, false);
    assert.ok(drawn.readout);
    assert.deepEqual([drawn.readout.props.tone, findIn(drawn.readout, node => node.type === "p").props.children], ["warning", "studio.settings_disconnected"]);
    // The next run is joined.
    state.ready = true;
    drawn = draw();
    assert.deepEqual([drawn.inert, drawn.readout, drawn.saved], [false, null, true]);
});

// The settings window's own controllers (#1236, #1337, #1325): it opens its view of the core, goes
// where it was asked when made and each time it is asked again (once the settings have come), and
// keeps the window shared with chat reading up to date. It starts no run and hears no run's start:
// its view says that. Each listener and the view end with the window.
test("the settings window opens its view, goes where it is asked once ready, and follows the shared window", async () => {
    const listeners = new Map<string, (event: { payload: unknown }) => unknown>(), ended: string[] = [], calls: unknown[] = [];
    const state = { ready: false };
    const store: Record<string, unknown> = {};
    // Each part on a runtime of its own, as React keeps each component's hooks apart.
    const load = (runtime: ReturnType<typeof hooks>) => loadModule<typeof import("../../views/settings_window/SettingsWindowApp.tsx")>(
        new URL("../../views/settings_window/SettingsWindowApp.tsx", import.meta.url), runtime, {
            "@tauri-apps/api/core": { invoke: async () => null, Channel: class {} },
            "@tauri-apps/api/event": { listen: async (name: string, callback: (event: { payload: unknown }) => unknown) => {
                listeners.set(name, callback);
                return () => ended.push(name);
            } },
            "@store": { ...windowState(store), useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: true } }),
                useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (page: unknown) => calls.push(["page", page]) }) },
            "@useReceiveRoutes": { useLineHandling: () => ({}) },
            "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
            "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready }, updateIsBackendReady: () => {} }),
                useIsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: (open: unknown) => calls.push(["open", open]) }), WindowGeometryController: "geometry" },
            "@logics_configs": { useAppearance: () => ({ currentUiScaling: { data: 100 } }),
                useOcrSharedWindow: () => ({ refresh: async () => { calls.push("refresh"); }, ended: () => calls.push("ended") }) },
            "../../logics/common/settingsView.ts": { openSettingsView: async () => {
                calls.push("open view");
                return () => calls.push("close view");
            } },
            "../../logics/common/settingsWindow.ts": { ...settingsWindow, takeSettingsNavigation: async () => ({ page: "translation" }) },
            "../../logics/common/showSetting.ts": { showSetting: (target: unknown) => calls.push(["show", target]) },
            "../app/_app_controllers/StartPythonController": { useAsyncFetchFonts: () => ({ asyncFetchFonts: async () => {} }) },
            "../app/_app_controllers/VirtualMicGuideController": { VirtualMicGuideController: "guide" },
            "../app/_app_controllers/TalkAiController": { TalkAiViewController: "talk-ai-view" },
            "../app/others/talk_ai_indicator/TalkAiIndicator": { TalkAiIndicator: "talk-ai-band" },
            "../app/config_page/ConfigPage": { ConfigPage: "config-page" },
            "../app/others": { WindowTitleBar: "title-bar" },
            "../app/window_shell/WindowShell": { WindowShell: "shell" },
            "../app/config_page/setting_section/setting_box/_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        });
    const parts = await Promise.all(["SettingsViewController", "SettingsNavigationController", "SharedWindowFollower"].map(async name => {
        const runtime = hooks();
        const { SettingsWindowApp } = await load(runtime);
        return { runtime, component: componentOf(findIn(runtime.render(SettingsWindowApp), node => componentName(node) === name)) };
    }));
    const draw = () => { for (const { runtime, component } of parts) runtime.render(component); };
    draw();
    await flush();
    assert.deepEqual(calls, ["open view", ["open", true], "refresh"]);
    assert.deepEqual([...listeners.keys()].sort(), [settingsWindow.SETTINGS_NAVIGATE, "screencast-ended"].sort());
    calls.length = 0;
    // The place it was made for waits for the settings; asked again, it goes there too.
    state.ready = true;
    draw();
    assert.deepEqual(calls, [["page", "translation"]]);
    calls.length = 0;
    await listeners.get(settingsWindow.SETTINGS_NAVIGATE)?.({ payload: { page: "tts", target: "voice" } });
    draw();
    assert.deepEqual(calls, [["page", "tts"], ["show", "voice"]]);
    calls.length = 0;
    // The desktop ended the sharing: the chat reading page follows.
    listeners.get("screencast-ended")?.({ payload: null });
    await flush();
    assert.deepEqual(calls, ["ended"]);
    for (const { runtime } of parts) runtime.unmount();
    assert.deepEqual(ended.sort(), [settingsWindow.SETTINGS_NAVIGATE, "screencast-ended"].sort());
    assert.ok(calls.includes("close view"));
});

// The settings window's parts, each drawn on a runtime of its own, with the fakes a test gives
// in place of the defaults below.
type SettingsAppModule = typeof import("../../views/settings_window/SettingsWindowApp.tsx");
interface PartFakes {
    store?: Record<string, unknown>;
    ready?: () => boolean;
    listen?: (name: string, callback: (event: { payload: unknown }) => unknown) => Promise<() => void>;
    openSettingsView?: (options: { handlers: () => { stopped: () => void } }) => Promise<() => void>;
    takeSettingsNavigation?: () => Promise<unknown>;
    calls?: unknown[];
    t?: (key: string) => string;
}
async function settingsPart(context: TestContext, name: string, fakes: PartFakes = {}) {
    const calls = fakes.calls ?? [], runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    // What the font read is given to ask whether the window is still there.
    let here = (): boolean => { throw new TypeError("the fonts were not read"); };
    const { SettingsWindowApp } = await loadModule<SettingsAppModule>(new URL("../../views/settings_window/SettingsWindowApp.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async () => null, Channel: class {} },
        "@tauri-apps/api/event": { listen: fakes.listen ?? (async () => () => {}) },
        "@store": { ...windowState(fakes.store ?? {}), useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: true } }),
            useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (page: unknown) => calls.push(["page", page]) }) },
        "@useReceiveRoutes": { useLineHandling: () => ({ backendStopped: () => calls.push("lines stopped") }) },
        "@useI18n": { useI18n: () => ({ t: fakes.t ?? ((key: string) => key) }) },
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: fakes.ready?.() ?? false },
            updateIsBackendReady: (value: unknown) => calls.push(["ready", value]) }),
            useIsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: () => {} }), WindowGeometryController: "geometry" },
        "@logics_configs": { useAppearance: () => ({ currentUiScaling: { data: 100 } }),
            useOcrSharedWindow: () => ({ refresh: async () => {}, ended: () => {} }) },
        "../../logics/common/settingsView.ts": { openSettingsView: fakes.openSettingsView ?? (async () => () => {}) },
        "../../logics/common/settingsWindow.ts": { ...settingsWindow, takeSettingsNavigation: fakes.takeSettingsNavigation ?? (async () => null) },
        "../../logics/common/showSetting.ts": { showSetting: (target: unknown) => calls.push(["show", target]) },
        "../app/_app_controllers/StartPythonController": { useAsyncFetchFonts: () => ({ asyncFetchFonts: async (stillHere: () => boolean) => {
            here = stillHere;
            calls.push(["fonts", here()]);
        } }) },
        "../app/_app_controllers/VirtualMicGuideController": { VirtualMicGuideController: "guide" },
        "../app/_app_controllers/TalkAiController": { TalkAiViewController: "talk-ai-view" },
        "../app/others/talk_ai_indicator/TalkAiIndicator": { TalkAiIndicator: "talk-ai-band" },
        "../app/config_page/ConfigPage": { ConfigPage: "config-page" },
        "../app/others": { WindowTitleBar: "title-bar" },
        "../app/window_shell/WindowShell": { WindowShell: "shell" },
        "../app/config_page/setting_section/setting_box/_components/env_readout/EnvReadout": { EnvReadout: "readout" },
    });
    const part = componentOf(findIn(runtime.render(SettingsWindowApp), node => componentName(node) === name));
    runtime.remount();
    return { runtime, calls, draw: () => runtime.render(part), fontsWanted: () => here() };
}

test("when the run stops, the settings window's view says the engine is not ready and lets the line handling stop", async context => {
    let stopped = (): void => { throw new TypeError("the view has not opened"); };
    const part = await settingsPart(context, "SettingsViewController", {
        openSettingsView: async ({ handlers }) => { stopped = () => handlers().stopped(); return () => part.calls.push("close view"); } });
    part.draw();
    await flush();
    assert.deepEqual(part.calls, [["fonts", true]], "the fonts are read while the window is there");
    stopped();
    assert.deepEqual(part.calls.slice(1), [["ready", false], "lines stopped"]);
    part.runtime.unmount();
    assert.deepEqual(part.calls.slice(3), ["close view"]);
    assert.equal(part.fontsWanted(), false, "a font list that comes after the window went is dropped");
});

test("a view that opens after the window went is closed at once; one that cannot open is logged", async context => {
    const opened = deferred<() => void>(), calls: unknown[] = [];
    const late = await settingsPart(context, "SettingsViewController", { calls, openSettingsView: () => opened.promise });
    late.draw();
    late.runtime.unmount();
    opened.resolve(() => calls.push("close view"));
    await flush();
    assert.deepEqual(calls, [["fonts", true], "close view"]);
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const refused = new Error("the engine is gone");
    const failed = await settingsPart(context, "SettingsViewController", { openSettingsView: async () => { throw refused; } });
    failed.draw();
    await flush();
    assert.deepEqual(error.mock.calls, [["The settings window could not read the engine", refused]]);
});

test("the settings window goes nowhere when it was made for no place, and logs what it cannot learn", async context => {
    const nowhere = await settingsPart(context, "SettingsNavigationController", { ready: () => true });
    nowhere.draw();
    await flush();
    nowhere.draw();
    assert.deepEqual(nowhere.calls, []);
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const refused = new Error("the shell is gone");
    const failed = await settingsPart(context, "SettingsNavigationController", { ready: () => true,
        takeSettingsNavigation: async () => { throw refused; }, listen: async () => { throw refused; } });
    failed.draw();
    await flush();
    assert.deepEqual(error.mock.calls, [["The settings window could not read where to go", refused],
        ["The settings window cannot be sent to a page", refused]]);
    assert.deepEqual(failed.calls, []);
});

test("asked for a setting without its page, the settings window shows the setting where it is", async context => {
    const listeners = new Map<string, (event: { payload: unknown }) => unknown>();
    const part = await settingsPart(context, "SettingsNavigationController", { ready: () => true,
        listen: async (name, callback) => { listeners.set(name, callback); return () => {}; } });
    part.draw();
    await flush();
    listeners.get(settingsWindow.SETTINGS_NAVIGATE)?.({ payload: { target: "voice" } });
    part.draw();
    assert.deepEqual(part.calls, [["show", "voice"]]);
});

test("the shared window's end is not listened for outside the app, and nothing is said about it", async context => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const part = await settingsPart(context, "SharedWindowFollower", { listen: async () => { throw new Error("no Tauri in a browser"); } });
    part.draw();
    await flush();
    assert.deepEqual(error.mock.calls, []);
});

test("the settings window has its own title, in the UI language, in the page and on the window", async context => {
    const titles: unknown[] = [];
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the window is gone");
    const page = { title: "" };
    stubGlobals(context, { document: page });
    let language = "en";
    const part = await settingsPart(context, "SettingsWindowTitle", { t: key => `${language}:${key}`,
        store: { appWindow: { setTitle: async (title: string) => { titles.push(title); if (language === "ja") throw refused; } } } });
    part.draw();
    assert.deepEqual([page.title, titles], ["en:studio.settings_window_title", ["en:studio.settings_window_title"]]);
    part.draw();
    assert.equal(titles.length, 1, "set again only when the words change");
    // A title the window does not take is only warned about; the page has it all the same.
    language = "ja";
    part.draw();
    await flush();
    assert.deepEqual([page.title, titles.at(-1)], ["ja:studio.settings_window_title", "ja:studio.settings_window_title"]);
    assert.deepEqual(warn.mock.calls, [["The settings window's title could not be set", refused]]);
});
