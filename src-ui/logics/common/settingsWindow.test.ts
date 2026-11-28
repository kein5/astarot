import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import * as settingsWindow from "./settingsWindow.ts";
import { isSettingsWindow, layoutSettled, noticesHere, placeOf } from "./settingsWindow.ts";
import { isNarrowWidth } from "./breakPoint.ts";
import { noticesQuiet, withNotices } from "./noticeScope.ts";
import { createAttachedBackendCommand } from "./backendCommand.ts";
import { componentName, componentOf, find, findIn, hooks, loadModule, unchecked } from "../test/hookHarness.ts";
import { flush } from "../test/bridgeHarness.ts";
import { loadRecordedRoutes } from "../test/routeRecorder.ts";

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

class FakeChannel<T> {
    onmessage: (message: T) => void = () => {};
}

test("the settings window joins the main window's run, asking again while it is not there yet", async () => {
    const calls: [string, Record<string, unknown> | undefined][] = [], sleeps: number[] = [];
    let answers: unknown[] = ["backend_not_running", "backend_not_running", "session-1"];
    const invoke = async <T,>(command: string, args?: Record<string, unknown>): Promise<T> => {
        calls.push([command, args]);
        if (command !== "backend_attach") return unchecked<T>(null);
        const answer = answers.shift();
        if (answer !== "session-1") throw answer;
        return unchecked<T>(answer);
    };
    const command = createAttachedBackendCommand({ invoke, Channel: FakeChannel, sleep: async ms => { sleeps.push(ms); } });
    const lines: string[] = [], closes: unknown[] = [];
    command.stdout.on("data", line => lines.push(line));
    command.on("close", exit => closes.push(exit));
    const child = await command.spawn();
    assert.deepEqual(calls.map(([name]) => name), ["backend_attach", "backend_attach", "backend_attach"]);
    assert.deepEqual(sleeps, [250, 250]);
    // It reads every line of the run, and hears its end.
    const { lines: channel, exit } = unchecked<{ lines: FakeChannel<string>; exit: FakeChannel<number | null> }>(calls[2][1]);
    channel.onmessage('{"status":200}');
    exit.onmessage(0);
    assert.deepEqual(lines, ['{"status":200}']);
    assert.deepEqual(closes, [{ code: 0, signal: null }]);
    // It writes to the run it joined, and stopping it leaves the run to the main window.
    await child.write('{"endpoint":"/run/settings_snapshot"}\n');
    await child.kill();
    assert.deepEqual(calls.slice(3), [["backend_write", { session: "session-1", line: '{"endpoint":"/run/settings_snapshot"}' }]]);

    // A run that does not come gives up at last; any other refusal at once.
    answers = Array(3).fill("backend_not_running");
    await assert.rejects(createAttachedBackendCommand({ invoke, Channel: FakeChannel, sleep: async () => {}, attempts: 3 }).spawn(),
        error => error === "backend_not_running");
    answers = ["backend_forbidden"];
    calls.length = 0;
    await assert.rejects(createAttachedBackendCommand({ invoke, Channel: FakeChannel, sleep: async () => {} }).spawn(),
        error => error === "backend_forbidden");
    assert.equal(calls.length, 1);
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
    // The settings window's snapshot is its own: the main window passes over it.
    const before = r.calls.length;
    r.receive("/run/settings_snapshot", 200, { "/get/data/ui_language": "ja" });
    assert.equal(r.calls.length, before);
});

test("the settings window says what its own requests met, and takes its snapshot as the start-up", async context => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const started = await loadRecordedRoutes();
    started.receive("/run/initialization_complete", 200, {});
    asSettingsWindow(context);
    const notices = noticeRecorder();
    const r = await loadRecordedRoutes({ hooks: notices.hooks });
    r.receiveRoutes({ endpoint: "/set/data/osc_ip_address", status: 404, result: null });
    r.receiveRoutes({ endpoint: "/run/config_file_unreadable", status: 200, result: { backup: "config.json.bak" } });
    r.receiveRoutes({ endpoint: "/set/data/osc_ip_address", status: 404, result: null, origin: "settings" });
    assert.deepEqual(notices.shown, ["common_error.request_404"]);
    r.calls.length = 0;
    r.receiveRoutes({ endpoint: "/run/settings_snapshot", status: 200, result: {}, origin: "settings" });
    assert.deepEqual(r.calls, started.calls);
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

// When the run it read ends, the settings window stays (decided on 2026-11-26) and joins the next
// run the main window starts. A start heard while it is still joining, or still on the run the new
// one replaces, waits until that ends.
test("the settings window joins the next run once the one it read has ended", () => {
    const later: Array<() => void> = [];
    let retries = 0;
    const store: settingsWindow.RunJoinerStore = { backend_session: { phase: "running", retrying: false },
        backend_session_owner: { retry: async () => {
            retries++;
            store.backend_session = { phase: "starting", retrying: false };
            return true;
        } } };
    const runs = settingsWindow.createRunJoiner(store, task => { later.push(task); });
    const settle = () => { for (const task of later.splice(0)) task(); };
    // The run ends: there is nothing to join until the main window starts the next one.
    store.backend_session = { phase: "failed", retrying: false };
    runs.ended();
    settle();
    assert.equal(retries, 0);
    runs.runStarted();
    assert.equal(retries, 1);
    // Heard again while joining: the attempts find the run by themselves.
    runs.runStarted();
    assert.equal(retries, 1);
    runs.joined();
    // That run ends after it was ready ("stopped"): still nothing until the next start.
    store.backend_session = { phase: "stopped", retrying: false };
    runs.ended();
    settle();
    assert.equal(retries, 1);
    // A start heard while still on the run it replaces waits for that run's end.
    store.backend_session = { phase: "running", retrying: false };
    runs.runStarted();
    assert.equal(retries, 1);
    store.backend_session = { phase: "stopped", retrying: false };
    runs.ended();
    assert.equal(retries, 1, "after the end has been taken in");
    settle();
    assert.equal(retries, 2);
    // A retry under way is not doubled.
    store.backend_session = { phase: "failed", retrying: true };
    runs.runStarted();
    assert.equal(retries, 2);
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
            "@store": { store: {}, useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: true } }),
                useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: () => {} }) },
            "@useReceiveRoutes": { useReceiveRoutes: () => ({}) },
            "@useStdoutToPython": { useStdoutToPython: () => ({}) },
            "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
            "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready }, updateIsBackendReady: () => {} }),
                useIsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: () => {} }), WindowGeometryController: "geometry" },
            "@logics_configs": { useAppearance: () => ({ currentUiScaling: { data: 100 } }), useOcrSharedWindow: () => ({}) },
            "../../logics/common/sidecarSession.ts": {},
            "../../logics/common/backendCommand.ts": {},
            "../../logics/common/settingsWindow.ts": { ...settingsWindow, layoutSettled: () => true },
            "../../logics/common/showSetting.ts": { showSetting: () => {} },
            "../app/_app_controllers": { KeyEventController: "keys", UiLanguageController: "language", UiSizeController: "size",
                FontFamilyController: "font", ThemeController: "theme", TransparencyController: "transparency", CornerRadiusController: "corners" },
            "../app/_app_controllers/StartPythonController": { useAsyncFetchFonts: () => ({}) },
            "../app/_app_controllers/VirtualMicGuideController": { VirtualMicGuideController: "guide" },
            "../app/config_page/ConfigPage": { ConfigPage: "config-page" },
            "../app/others": { WindowTitleBar: "title-bar", SnackbarController: "snackbar", AppErrorBoundary: "boundary" },
            "../app/config_page/setting_section/setting_box/_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        });
    // The app draws no hook of its own: its contents are drawn on their own, with the module's hooks.
    const Contents = componentOf(findIn(app.render(SettingsWindowApp), node => componentName(node) === "Contents"));
    const draw = () => {
        const tree = app.render(Contents);
        const wrapper = findIn(tree, node => node.props?.className === "pages_wrapper");
        return { page: find(wrapper, node => node.type === "config-page"), inert: wrapper.props.inert,
            readout: find(tree, node => node.type === "readout"), saved: findIn(tree, node => node.type === "geometry").props.saveGeometry };
    };
    // Before the first snapshot: only the title bar.
    let drawn = draw();
    assert.deepEqual([drawn.page, drawn.readout, drawn.saved], [null, null, false]);
    state.ready = true;
    drawn = draw();
    assert.ok(drawn.page);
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

// The settings window's own controllers (#1236, #1337): it joins the main window's run and hears
// when the next run starts, goes where it was asked when made and each time it is asked again
// (once the settings have come), and keeps the window shared with chat reading up to date. Each
// listener ends with the window.
test("the settings window joins the run, goes where it is asked once ready, and follows the shared window", async () => {
    const listeners = new Map<string, (event: { payload: unknown }) => unknown>(), ended: string[] = [], calls: unknown[] = [];
    const state = { ready: false };
    const store: Record<string, unknown> = {
        backend_session: { phase: "stopped", retrying: false },
        backend_session_owner: { attach: () => { calls.push("attach"); return () => calls.push("detach"); }, retry: async () => { calls.push("retry"); } },
    };
    // Each part on a runtime of its own, as React keeps each component's hooks apart.
    const load = (runtime: ReturnType<typeof hooks>) => loadModule<typeof import("../../views/settings_window/SettingsWindowApp.tsx")>(
        new URL("../../views/settings_window/SettingsWindowApp.tsx", import.meta.url), runtime, {
            "@tauri-apps/api/core": { invoke: async () => null, Channel: class {} },
            "@tauri-apps/api/event": { listen: async (name: string, callback: (event: { payload: unknown }) => unknown) => {
                listeners.set(name, callback);
                return () => ended.push(name);
            } },
            "@store": { store, useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: true } }),
                useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (page: unknown) => calls.push(["page", page]) }) },
            "@useReceiveRoutes": { useReceiveRoutes: () => ({}) },
            "@useStdoutToPython": { useStdoutToPython: () => ({}) },
            "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
            "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready }, updateIsBackendReady: () => {} }),
                useIsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: (open: unknown) => calls.push(["open", open]) }), WindowGeometryController: "geometry" },
            "@logics_configs": { useAppearance: () => ({ currentUiScaling: { data: 100 } }),
                useOcrSharedWindow: () => ({ refresh: async () => { calls.push("refresh"); }, ended: () => calls.push("ended") }) },
            "../../logics/common/sidecarSession.ts": {},
            "../../logics/common/backendCommand.ts": {},
            "../../logics/common/settingsWindow.ts": { ...settingsWindow, takeSettingsNavigation: async () => ({ page: "translation" }) },
            "../../logics/common/showSetting.ts": { showSetting: (target: unknown) => calls.push(["show", target]) },
            "../app/_app_controllers": { KeyEventController: "keys", UiLanguageController: "language", UiSizeController: "size",
                FontFamilyController: "font", ThemeController: "theme", TransparencyController: "transparency", CornerRadiusController: "corners" },
            "../app/_app_controllers/StartPythonController": { useAsyncFetchFonts: () => ({}) },
            "../app/_app_controllers/VirtualMicGuideController": { VirtualMicGuideController: "guide" },
            "../app/config_page/ConfigPage": { ConfigPage: "config-page" },
            "../app/others": { WindowTitleBar: "title-bar", SnackbarController: "snackbar", AppErrorBoundary: "boundary" },
            "../app/config_page/setting_section/setting_box/_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        });
    const parts = await Promise.all(["SettingsBackendController", "SettingsNavigationController", "SharedWindowFollower"].map(async name => {
        const runtime = hooks();
        const { SettingsWindowApp } = await load(runtime);
        return { runtime, component: componentOf(findIn(runtime.render(SettingsWindowApp), node => componentName(node) === name)) };
    }));
    const draw = () => { for (const { runtime, component } of parts) runtime.render(component); };
    draw();
    await flush();
    assert.deepEqual(calls, ["attach", ["open", true], "refresh"]);
    assert.deepEqual([...listeners.keys()].sort(), [settingsWindow.SETTINGS_BACKEND_RUN, settingsWindow.SETTINGS_NAVIGATE, "screencast-ended"].sort());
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
    // The main window starts the next run while this one has ended: the window joins it.
    listeners.get(settingsWindow.SETTINGS_BACKEND_RUN)?.({ payload: null });
    listeners.get("screencast-ended")?.({ payload: null });
    await flush();
    assert.deepEqual(calls, ["retry", "ended"]);
    for (const { runtime } of parts) runtime.unmount();
    assert.deepEqual(ended.sort(), [settingsWindow.SETTINGS_BACKEND_RUN, settingsWindow.SETTINGS_NAVIGATE, "screencast-ended"].sort());
    assert.ok(calls.includes("detach"));
});
