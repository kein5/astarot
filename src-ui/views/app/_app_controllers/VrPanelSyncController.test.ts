import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { createStore } from "jotai";
import * as translationCatalog from "../../../logics/translation/translationCatalogState.ts";
import type { TranslationCatalog } from "../../../logics/translation/translationCatalog.ts";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import * as wire from "../../../logics/common/vrPanelWire.ts";
import * as windowFailures from "../../../logics/common/windowFailures.ts";
import { isLanguageMutation } from "../../../logics/main/languageMutationCoordinator.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import { mainSwitchesStandIn } from "../../../logics/test/mainSwitches.ts";

interface SyncSetup {
    registry?: Record<string, unknown>;
    values?: Record<string, unknown>;
    settings?: unknown[];
    openFailure?: unknown;
    // What closing the panel's window throws.
    closeFailure?: unknown;
    // Which requests change the languages (the real list, or none).
    languageMutation?: (path: string) => boolean;
    catalogStore?: ReturnType<typeof createStore>;
    // The app's main window, where the settings have a window of their own (#1236).
    windowed?: boolean;
}
type Listener = (event?: unknown) => void;
interface InvokeArgs {
    open?: boolean;
    payload?: Record<string, unknown>;
}
type MainFunctionsMemory = { translation?: boolean; transcription_send?: boolean; transcription_receive?: boolean };

async function setup(context: TestContext, { registry = {}, values = {}, settings = [], openFailure = null, closeFailure = null,
    languageMutation = () => false, catalogStore = createStore(), windowed = false }: SyncSetup = {}) {
    const runtime = hooks(), lifecycle = hooks(), listeners = new Map<string, Listener>();
    // delivered: whether a panel received the state pushed; sent: what relaying a request answers.
    const state = { enabled: true, configOpen: false, settingsWindowOpen: false, mic: true, delivered: true, sent: true as unknown, updating: false };
    // Who listens to each of the test's atoms, named by their value's key.
    const subscribers = new Map<string, Set<() => void>>();
    const actions: unknown[][] = [], requests: unknown[][] = [], windows: unknown[] = [], pushes: [string, InvokeArgs][] = [],
        emitted: unknown[][] = [], notices: unknown[][] = [], settingsWindow: unknown[][] = [], voice: unknown[] = [], routes: unknown[][] = [];
    let memory: MainFunctionsMemory = { translation: false, transcription_send: false, transcription_receive: false };
    const common = {
        useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: state.configOpen },
            setIsOpenedConfigPage: (value: boolean) => { state.configOpen = value; } }),
        useNotificationStatus: () => ({ showNotification_Error: (message: string, options: unknown) => notices.push([message, options]) }),
        useVolume: () => ({ currentMicThresholdCheckStatus: { data: false }, currentSpeakerThresholdCheckStatus: { data: false } }),
        useIsSoftwareUpdating: () => ({ currentIsSoftwareUpdating: { data: state.updating } }),
    };
    const { VrPanelSyncController } = await loadModule<typeof import("./VrPanelSyncController.tsx")>(new URL("./VrPanelSyncController.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async (name: string, args: InvokeArgs) => {
            if (name === "set_vr_panel_window") {
                windows.push(args.open);
                if (args.open && openFailure) throw openFailure;
                if (!args.open && closeFailure) throw closeFailure;
                return true;
            }
            pushes.push([name, args]);
            return state.delivered;
        } },
        "@tauri-apps/api/event": { emit: async (...args: unknown[]) => emitted.push(args), listen: (name: string, handler: Listener) => {
            listeners.set(name, handler);
            return Promise.resolve(() => { if (listeners.get(name) === handler) listeners.delete(name); });
        } },
        jotai: { getDefaultStore: () => ({
            get: (atom: string | typeof translationCatalog.vrCustomTranslationModelNamesAtom) =>
                typeof atom === "string" ? values[atom] : catalogStore.get(atom),
            sub: (atom: string | typeof translationCatalog.vrCustomTranslationModelNamesAtom, listener: () => void) => {
                if (typeof atom !== "string") return catalogStore.sub(atom, listener);
                if (!subscribers.has(atom)) subscribers.set(atom, new Set());
                subscribers.get(atom)?.add(listener);
                return () => { subscribers.get(atom)?.delete(listener); };
            },
        }) },
        "@store": { dynamicStoreAtoms: registry,
            useStore_IsOpenedSettingsWindow: () => ({ currentIsOpenedSettingsWindow: { data: state.settingsWindowOpen } }) },
        "../../../logics/translation/translationCatalogState.ts": translationCatalog,
        "../../../logics/configs/config_page_setter/ui_config_setter": { SETTINGS_ARRAY: settings },
        "@logics_common": common,
        "@logics_configs": { useVr: () => ({ currentIsEnabledOverlayVrPanel: { data: state.enabled } }) },
        "../../../logics/common/ipcClient.ts": { sendCommand: async (...args: unknown[]) => {
            requests.push(args);
            return state.sent;
        } },
        "../../../logics/common/vrPanelWire": wire,
        "../../../logics/common/windowFailures.ts": windowFailures,
        "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "../../../logics/main/languageMutations": { isLanguageMutation: languageMutation, rejectLanguageMutation: () => {} },
        "../../../logics/voice/useVoiceControls.ts": { runVrVoiceAction: (action: unknown) => { voice.push(action); return true; } },
        // The route window's presses (#1077): noted with whether the settings paused them; one the
        // stand-in refuses is one of another shape.
        "../../../logics/routes/useRouteControls.ts": { runVrRouteAction: (action: unknown, paused: boolean) => {
            routes.push([action, paused]);
            return action !== "refused" && (!paused || (typeof action === "object" && action !== null && "stop_all" in action));
        } },
        ...(windowed ? {
            "../../../logics/common/useOpenSettings.ts": { useOpenSettings: () => (place: unknown, options: unknown) => settingsWindow.push(["open", place, options]) },
            "../../../logics/common/settingsWindow.ts": { settingsHaveAWindow: () => true,
                closeSettingsWindow: async () => { settingsWindow.push(["close"]); } },
        } : {}),
    });
    const { ConfigPageCloseTriggerController } = await loadModule<typeof import("./ConfigPageCloseTriggerController.tsx")>(new URL("./ConfigPageCloseTriggerController.tsx", import.meta.url), lifecycle, {
        "@logics_common": common,
        "@store": { useStore_MainFunctionsStateMemory: () => ({ currentMainFunctionsStateMemory: { data: memory },
            updateMainFunctionsStateMemory: (value: MainFunctionsMemory) => { memory = value; } }) },
        // The main switches by the catalog's id (#1580): Mic input's press is the one noted.
        "@logics_main": { useMainFunction: () => ({ switches: mainSwitchesStandIn({ transcription_send: { data: state.mic, state: "ok" } },
            (id, press, ...args) => {
                if (id !== "transcription_send" || press !== "set") return;
                const [value, options] = args;
                actions.push([value, options]);
                state.mic = value === true;
            }) }) },
    });
    context.onTestFinished(() => { runtime.unmount(); lifecycle.unmount(); });
    const render = () => { runtime.render(VrPanelSyncController); lifecycle.render(ConfigPageCloseTriggerController); };
    // The handler the controller listens with for an event, which the test needs to be there.
    const listener = (name: string) => {
        const handler = listeners.get(name);
        assert.ok(handler, name);
        return handler;
    };
    const config = (value: boolean) => { listener("vr-panel-config-page")({ payload: value }); render(); };
    // An atom of the test's that takes a new value, as the store tells its subscribers.
    const change = (atom: string, value: unknown) => {
        values[atom] = value;
        for (const notify of subscribers.get(atom) ?? []) notify();
    };
    render();
    return { state, actions, requests, windows, pushes, emitted, notices, settingsWindow, voice, routes, listeners, listener, runtime, render, config,
        change };
}

// SEC-03: only the listed state goes to the VR panel, through its channel.
test("the VR panel gets the listed state through invoke, and nothing else", async context => {
    const registry = {
        Atom_TranslationStatus: "translation", Atom_VrPanelLayout: "layout", Atom_WebsocketHost: "host",
        Atom_DeepLAuthKey: "key", Atom_Hotkeys: "hotkeys",
    };
    const values = { translation: { data: true }, layout: { data: {} }, host: { data: "192.168.1.5" },
        key: { data: "secret" }, hotkeys: { data: {} } };
    const settings = [{ Category: "Vr", Base_Name: "VrPanelLayout" }, { Category: "AdvancedSettings", Base_Name: "WebsocketHost" },
        { Category: "Translation", Base_Name: "DeepLAuthKey" }];
    const view = await setup(context, { registry, values, settings });
    assert.equal(view.pushes.length, 1);
    const [name, { payload }] = view.pushes[0];
    assert.equal(name, "vr_panel_state_push");
    assert.ok(payload);
    assert.deepEqual(Object.keys(payload).sort(), ["TranslationStatus", "VrPanelLayout"]);
    assert.deepEqual(view.emitted, []); // nothing goes out as an event any more
    view.listener("vr-panel-ready")();
    assert.equal(view.pushes.length, 2);
});

test("the VR channel gets only the local custom model names and tracks catalog changes", async context => {
    const catalogStore = createStore();
    const { catalogAtom } = translationCatalog;
    const entry = { id: "tr-1", weight: "user:tr-1", name: "My model", origin: "user", runtime: "onnx",
        available: true, in_use: true, folder: "/fixtures/model" } as const;
    const catalog: TranslationCatalog = {
        engine: [entry, { ...entry, origin: "builtin", weight: "builtin" }],
        api: [{ id: "api", name: "My API", origin: "user", url: "https://example.invalid/translate" }],
        runtimes: [],
        protocols: [],
    };
    const view = await setup(context, { registry: { Atom_VrCustomTranslationModelNames: "receiver" }, catalogStore });
    const assertNames = (index: number, expected: Record<string, string>) => {
        const [command, { payload }] = view.pushes[index];
        assert.equal(command, "vr_panel_state_push");
        assert.ok(payload);
        assert.deepEqual(Object.keys(payload), ["VrCustomTranslationModelNames"]);
        assert.deepEqual(wire.decodeOrdered(payload.VrCustomTranslationModelNames), { state: "ok", data: expected });
    };
    assertNames(0, {});
    catalogStore.set(catalogAtom, catalog);
    assertNames(1, { "user:tr-1": "My model" });
    view.listener("vr-panel-ready")();
    assertNames(2, { "user:tr-1": "My model" });
    catalogStore.set(catalogAtom, { ...catalog, engine: [{ ...entry, name: "Renamed" }] });
    assertNames(3, { "user:tr-1": "Renamed" });
    catalogStore.set(catalogAtom, { ...catalog, engine: [] });
    assertNames(4, {});
});

test("recreating the VR panel leaves settings open and microphone paused", async context => {
    const view = await setup(context);
    view.config(true);
    assert.equal(view.state.mic, false);
    view.state.enabled = false;
    view.render();
    await Promise.resolve();
    view.state.enabled = true;
    view.render();
    view.config(false); // The new panel starts with no popup.
    assert.equal(view.state.configOpen, true);
    assert.equal(view.state.mic, false);
    assert.deepEqual(view.actions, [[false, { reason: "settings_pause" }]]);
    assert.deepEqual(view.windows, [true, false, true]);
    view.listener("vr-panel-stdout")({ payload: { path: "/set/enable/transcription_send" } });
    assert.deepEqual(view.requests, []); // The old panel no longer owns the pause.
});

// SEC-02 and SEC-07: only listed requests are relayed, and each is marked for the backend's own check.
test("the VR panel's requests are relayed marked as its own, and unlisted ones are dropped", async context => {
    const view = await setup(context);
    const relay = view.listener("vr-panel-stdout");
    relay({ payload: { path: "/set/enable/translation" } });
    relay({ payload: { path: "/set/data/overlay_vr_panel_opacity", value: 0.8 } });
    for (const path of ["/set/enable/telemetry", "/set/data/telemetry_notice", "/set/data/deepl_auth_key",
        "/run/shutdown", "/set/data/a_setting_added_later"]) relay({ payload: { path, value: { send: true } } });
    assert.deepEqual(view.requests, [
        ["/set/enable/translation", undefined, { origin: "vr_panel", language: undefined }],
        ["/set/data/overlay_vr_panel_opacity", 0.8, { origin: "vr_panel", language: undefined }],
    ]);
});

// #1334: the main window sends on only a request of its shape. A language write names the panel's
// own request, which the main window answers to the panel; one that names another window is not sent.
test("a request of another shape from the VR panel is not sent", async context => {
    const warnings = vi.spyOn(console, "warn").mockImplementation(() => {});
    const view = await setup(context);
    const relay = view.listener("vr-panel-stdout");
    const languageRequest = { requestId: "vr-1", source: "vr", endpoint: "/set/data/selected_tab_no", expectedSnapshot: {} };
    for (const payload of [null, "/set/enable/translation", { path: "/set/data/selected_tab_no", value: "2", languageRequest: "vr" },
        { path: "/set/data/selected_tab_no", value: "2", languageRequest: { ...languageRequest, source: "pc" } }]) relay({ payload });
    assert.deepEqual(view.requests, []);
    assert.equal(warnings.mock.calls.length, 4);
    assert.doesNotMatch(JSON.stringify(warnings.mock.calls), /"2"/);
    relay({ payload: { path: "/set/data/selected_tab_no", value: "2", languageRequest } });
    assert.deepEqual(view.requests, [["/set/data/selected_tab_no", "2", { origin: "vr_panel", language: languageRequest }]]);
});

for (const dispose of ["disable", "unmount"]) {
    test(`late callbacks after ${dispose} cannot reacquire settings ownership`, async context => {
        const view = await setup(context);
        view.config(true);
        const oldConfig = view.listener("vr-panel-config-page");
        const oldStdout = view.listener("vr-panel-stdout");
        if (dispose === "disable") {
            view.state.enabled = false;
            view.render();
        } else view.runtime.unmount();
        // Unlisten is asynchronous; callbacks may already be queued.
        oldConfig({ payload: false });
        view.state.configOpen = false;
        oldConfig({ payload: true });
        assert.equal(view.state.configOpen, false);
        oldStdout({ payload: { path: "/set/enable/transcription_send" } });
        assert.deepEqual(view.requests, []);
        assert.equal(view.state.mic, false);
    });
}

test("a live panel closes its own settings and restores the microphone", async context => {
    const view = await setup(context);
    view.config(true);
    view.config(false);
    assert.equal(view.state.configOpen, false);
    assert.equal(view.state.mic, true);
    assert.deepEqual(view.actions, [[false, { reason: "settings_pause" }], [true, { reason: "settings_resume" }]]);
});

test("a live panel cannot close settings first opened on the desktop", async context => {
    const view = await setup(context);
    view.state.configOpen = true;
    view.render();
    view.config(true);
    view.config(false);
    assert.equal(view.state.configOpen, true);
    assert.equal(view.state.mic, false);
});

// In the app the desktop's settings are a window (#1236): the VR panel's settings open it without
// taking the focus from VR, and close it again when they were what opened it.
test("in the app the VR panel's settings open the settings window, leaving the focus, and close only their own", async context => {
    const view = await setup(context, { windowed: true });
    view.config(true);
    view.config(false);
    assert.deepEqual(view.settingsWindow, [["open", {}, { focus: false }], ["close"]]);
    // The settings window the desktop opened stays when the VR panel's settings close.
    const desktop = await setup(context, { windowed: true });
    desktop.state.settingsWindowOpen = true;
    desktop.render();
    desktop.config(true);
    desktop.config(false);
    assert.deepEqual(desktop.settingsWindow, [["open", {}, { focus: false }]]);
});

// Nothing pauses while the settings window is open (decided on 2026-11-26): the features keep
// running, and the VR panel's requests go through as on any other day.
test("while the settings window is open nothing pauses, and the VR panel's requests go through", async context => {
    const view = await setup(context, { windowed: true });
    view.config(true);
    view.state.settingsWindowOpen = true;
    view.render();
    view.listener("vr-panel-stdout")({ payload: { path: "/set/enable/translation" } });
    assert.deepEqual(view.requests, [["/set/enable/translation", undefined, { origin: "vr_panel", language: undefined }]]);
    assert.equal(view.state.configOpen, false);
    assert.equal(view.state.mic, true);
    assert.deepEqual(view.actions, []);
    // Closed on the desktop, the window ends the VR panel's part: VR opening its settings again
    // opens the window again, and their closing closes it.
    view.state.settingsWindowOpen = false;
    view.render();
    view.config(true);
    view.config(false);
    assert.deepEqual(view.settingsWindow, [["open", {}, { focus: false }], ["open", {}, { focus: false }], ["close"]]);
});

test("a VR panel window that cannot be opened is said once, and turning it off says nothing", async context => {
    const view = await setup(context, { openFailure: "vr_panel_surface_timeout" });
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(view.notices, [["common_error.window.vr_panel_open_failed", { category_id: "vr_panel_open_failed" }]]);
    view.state.enabled = false;
    view.render();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(view.notices.length, 1);
    const other = await setup(context, { openFailure: "Os { code: 1400 }" });
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(other.notices, [["common_error.window.vr_panel_open_failed", { category_id: "vr_panel_open_failed" }]]);
});

// #1314 (V-4): the launcher's text to speech switch and stop press the main window's own. Nothing goes
// to the backend from here. The switch waits while the settings page pauses the main features, as the
// launcher's other switches do; the stop always works.
test("the launcher's text to speech switch and stop press the main window's own, and the stop is never held", async context => {
    const view = await setup(context);
    view.listener("vr-panel-voice")({ payload: "toggle_tts" });
    view.listener("vr-panel-voice")({ payload: "stop" });
    assert.deepEqual(view.voice, ["toggle_tts", "stop"]);
    assert.deepEqual(view.requests, []);
    view.state.configOpen = true;
    view.render();
    view.listener("vr-panel-voice")({ payload: "toggle_tts" });
    view.listener("vr-panel-voice")({ payload: "stop" });
    assert.deepEqual(view.voice, ["toggle_tts", "stop", "stop"]);
    // Off, the panel's requests are not heard.
    view.state.enabled = false;
    view.render();
    await Promise.resolve();
    assert.equal(view.listeners.has("vr-panel-voice"), false);
});

// #1077: the route window's presses go to the main window's route controls, with whether the
// settings page pauses the main features. One they do not take sends the panel its state again, so
// that nothing stays drawn as pressed; nothing goes to the backend from here.
test("the route window's presses reach the route controls, paused while the settings page is open", async context => {
    const view = await setup(context);
    const press = { route: "voice_chatbox", part: "on", value: true };
    view.listener("vr-panel-route")({ payload: press });
    view.listener("vr-panel-route")({ payload: { stop_all: true } });
    assert.deepEqual(view.routes, [[press, false], [{ stop_all: true }, false]]);
    assert.deepEqual(view.requests, []);
    const pushed = view.pushes.length;
    view.state.configOpen = true;
    view.render();
    view.listener("vr-panel-route")({ payload: press });
    view.listener("vr-panel-route")({ payload: { stop_all: true } });
    assert.deepEqual(view.routes.slice(2), [[press, true], [{ stop_all: true }, true]]);
    assert.equal(view.pushes.length, pushed + 1, "the refused press sent the panel its state again");
    // While the app updates itself, the presses are paused the same way.
    view.state.configOpen = false;
    view.state.updating = true;
    view.render();
    view.listener("vr-panel-route")({ payload: press });
    assert.deepEqual(view.routes.at(-1), [press, true]);
    view.state.enabled = false;
    view.render();
    await Promise.resolve();
    assert.equal(view.listeners.has("vr-panel-route"), false);
});

// The conversation log can be long: the panel gets it in full once, then only the rows that
// changed. A push no panel received breaks that chain, so the next one is in full again.
test("the conversation log goes in full, then as the rows that changed, and in full again after no panel took it", async context => {
    // A row the log keeps stays the same object; one that changes is made again (vrPanelWire.ts).
    const all = Array.from({ length: 4 }, (_, index) => ({ id: index + 1, category: "sent", status: "ok",
        messages: { original: { message: `row ${index + 1}` } } }));
    const rows = (count: number) => all.slice(0, count);
    const values: Record<string, unknown> = { log: { state: "ok", data: rows(1) } };
    const view = await setup(context, { registry: { Atom_MessageLogs: "log" }, values });
    const update = (index: number) => {
        const message = view.pushes[index]?.[1].payload?.MessageLogs;
        assert.ok(wire.isLogUpdate(message), `push ${index} carries the log`);
        return message;
    };
    // The part of an update the panel reads first: the update it builds on, and the rows it carries.
    const head = (index: number) => {
        const [payload] = Object.values(update(index));
        const carried = wire.decodeOrdered(payload.rows);
        assert.ok(Array.isArray(carried));
        return { base: payload.base, rows: carried.length };
    };
    assert.deepEqual(head(0), { base: null, rows: 1 });
    let received = wire.decodeLogUpdate(null, update(0));
    view.change("log", { state: "ok", data: rows(2) });
    assert.deepEqual(head(1), { base: 1, rows: 1 });
    received = wire.decodeLogUpdate(received, update(1));
    assert.deepEqual(received?.rows, rows(2), "the panel puts the log together");
    // No panel received this one.
    view.state.delivered = false;
    view.change("log", { state: "ok", data: rows(3) });
    assert.deepEqual(head(2), { base: 2, rows: 1 });
    await flush();
    view.state.delivered = true;
    view.change("log", { state: "ok", data: rows(4) });
    assert.deepEqual(head(3), { base: null, rows: 4 });
    // A panel that starts gets it in full too.
    view.listener("vr-panel-ready")();
    assert.deepEqual(head(4), { base: null, rows: 4 });
});

test("a VR panel window that cannot be closed is only logged", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const view = await setup(context, { closeFailure: "Os { code: 1400 }" });
    view.state.enabled = false;
    view.render();
    await flush();
    assert.deepEqual(view.windows, [true, false]);
    assert.deepEqual(view.notices, []);
    assert.deepEqual(logged.mock.calls, [["VR panel window could not be changed", "Os { code: 1400 }"]]);
});

// The panel shows a language it asked for as waiting; when the request could not go out, the state
// is sent again so the panel shows the languages as they are. Other requests that could not go out,
// and language changes that did, wait for the core's own answer.
test("a language change that could not be sent puts the panel's languages back", async context => {
    const view = await setup(context, { registry: { Atom_TranslationStatus: "translation" }, values: { translation: { data: true } },
        languageMutation: isLanguageMutation });
    const relay = view.listener("vr-panel-stdout");
    assert.equal(view.pushes.length, 1);
    view.state.sent = false;
    relay({ payload: { path: "/set/data/selected_your_languages", value: { 1: { primary: { language: "Japanese" } } } } });
    await flush();
    assert.equal(view.pushes.length, 2);
    relay({ payload: { path: "/set/enable/translation" } });
    await flush();
    view.state.sent = true;
    relay({ payload: { path: "/set/data/selected_tab_no", value: "2" } });
    await flush();
    assert.equal(view.pushes.length, 2);
    assert.equal(view.requests.length, 3);
});
