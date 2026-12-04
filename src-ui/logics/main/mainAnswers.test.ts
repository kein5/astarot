import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { loadBridgeStore, flush } from "../test/bridgeHarness.ts";
import { loadModule, unchecked } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import * as utils from "../utils.ts";

// The main page's parts take their own answers (#1326): the receivers their modules register,
// called as the receive routes call them, with the value and the endpoint.
test("the translators that can be used are marked so, in the order the list has", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const translators = [{ id: "CTranslate2", label: "local", is_available: false }, { id: "DeepL_API", label: "DeepL API", is_available: true }];
    const subject = await loadModule<typeof import("./useLanguageSettings.ts")>(new URL("./useLanguageSettings.ts", import.meta.url), runtime, {
        "@store": stores, "@ui_configs": { translator_status: translators },
        "./languageMutations": { canChangeLanguageSettings: () => true, createLanguageRequestId: () => "test" },
    });
    receiverOf(runtime.store, "/run/translation_engines")?.receive(["CTranslate2"], "/run/translation_engines");
    assert.deepEqual(runtime.store.get(stores.Atom_TranslationEngines), { state: "ok", data: [
        { id: "CTranslate2", label: "local", is_available: true }, { id: "DeepL_API", label: "DeepL API", is_available: false }] });
    const targets = { 1: { 1: { language: "English", country: "US", enable: true } } };
    receiverOf(runtime.store, "/run/selected_target_languages")?.receive(targets, "/run/selected_target_languages");
    assert.deepEqual(runtime.store.get(stores.Atom_SelectedTargetLanguages), { state: "ok", data: targets });
    assert.equal(receiverOf(runtime.store, "/get/data/selectable_translation_engines")?.handler, runtime.render(subject.useLanguageSettings).updateTranslatorAvailability);
});

test("the window is not put back on top without its handle, and the switch puts it on top and saves it", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useMainFunction.ts")>(new URL("./useMainFunction.ts", import.meta.url), runtime, {
        "@store": stores, "../common/ipcClient.ts": { sendCommand: (endpoint: string) => { sent.push(endpoint); } },
    });
    stores.windowContext.appWindow = undefined;
    receiverOf(runtime.store, "/get/data/foreground")?.receive(true, "/get/data/foreground");
    await flush();
    assert.deepEqual(runtime.store.get(stores.Atom_ForegroundStatus), { state: "ok", data: false });
    assert.equal(String(errors.mock.calls[0]?.[0]), "TypeError: This window's handle is not set");
    const onTop: boolean[] = [];
    stores.windowContext.appWindow = unchecked({ setAlwaysOnTop: async (on: boolean) => { onTop.push(on); } });
    await runtime.render(subject.useMainFunction).toggleForeground();
    assert.deepEqual([onTop, sent, runtime.store.get(stores.Atom_ForegroundStatus)], [[true], ["/set/enable/foreground"], { state: "ok", data: true }]);
});

// #1077: the VR panel's "stop all" turns off a switch whose start is not answered yet. The core may
// give that off up (423) while a slow start goes on, so a start that answers "on" is turned off then.
test("an off while a start waits is sent at once, and again when the start answers on", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useMainFunction.ts")>(new URL("./useMainFunction.ts", import.meta.url), runtime, {
        "@store": stores, "../common/ipcClient.ts": { sendCommand: (endpoint: string) => { sent.push(endpoint); },
            requestCommand: (endpoint: string) => { sent.push(endpoint); return new Promise(() => {}); } },
    });
    stores.sessionRegistry.backend_subprocess = unchecked({});
    const mic = stores.SWITCH_STATES.transcription_send;
    runtime.store.set(mic.atomInstance, { state: "pending", data: false });
    subject.setMainSwitch("transcription_send", false);
    assert.deepEqual(sent, ["/set/disable/transcription_send"]);
    // The core gave that off up (423): an error, which never reaches the switch's receiver, so no
    // "off" answers it. The start then answers "on".
    receiverOf(runtime.store, "/set/enable/transcription_send")?.receive(true, "/set/enable/transcription_send");
    assert.deepEqual(sent, ["/set/disable/transcription_send", "/set/disable/transcription_send"], "the start that answered on is turned off");
    receiverOf(runtime.store, "/set/disable/transcription_send")?.receive(false, "/set/disable/transcription_send");
    receiverOf(runtime.store, "/set/enable/transcription_send")?.receive(true, "/set/enable/transcription_send");
    assert.equal(sent.length, 2, "a later on of the user's own stays on");
    // A switch already off, or on, is not pressed; a start that fails needs nothing more.
    subject.setMainSwitch("transcription_send", true);
    assert.equal(sent.length, 2);
    runtime.store.set(mic.atomInstance, { state: "pending", data: false });
    subject.setMainSwitch("transcription_send", false);
    receiverOf(runtime.store, "/set/enable/transcription_send")?.receive(false, "/set/enable/transcription_send");
    receiverOf(runtime.store, "/set/enable/transcription_send")?.receive(true, "/set/enable/transcription_send");
    assert.equal(sent.length, 3);
    // On while it stops (a preset after "stop all"): nothing is sent until the stop answers off.
    runtime.store.set(mic.atomInstance, { state: "pending", data: true });
    subject.setMainSwitch("transcription_send", true);
    assert.equal(sent.length, 3);
    receiverOf(runtime.store, "/set/disable/transcription_send")?.receive(false, "/set/disable/transcription_send");
    assert.deepEqual(sent.slice(3), ["/set/enable/transcription_send"]);
    // An off asked after it wins.
    runtime.store.set(mic.atomInstance, { state: "pending", data: true });
    subject.setMainSwitch("transcription_send", true);
    subject.setMainSwitch("transcription_send", false);
    receiverOf(runtime.store, "/set/disable/transcription_send")?.receive(false, "/set/disable/transcription_send");
    assert.equal(sent.length, 4);
    // The settings opened meanwhile pause the main features: the on waits for them, which bring
    // back what they paused when they close.
    runtime.store.set(mic.atomInstance, { state: "pending", data: true });
    subject.setMainSwitch("transcription_send", true);
    runtime.store.set(stores.Atom_IsOpenedConfigPage, { state: "ok", data: true });
    receiverOf(runtime.store, "/set/disable/transcription_send")?.receive(false, "/set/disable/transcription_send");
    assert.equal(sent.length, 4, "not turned on while the settings are open");
    // Nor while what asked is paused by then (the VR routes, while the app updates itself).
    runtime.store.set(stores.Atom_IsOpenedConfigPage, { state: "ok", data: false });
    let updating = false;
    runtime.store.set(mic.atomInstance, { state: "pending", data: true });
    subject.setMainSwitch("transcription_send", true, () => updating);
    updating = true;
    receiverOf(runtime.store, "/set/disable/transcription_send")?.receive(false, "/set/disable/transcription_send");
    assert.equal(sent.length, 4, "not turned on while the app updates itself");
});

// #1077: "stop all" while a start waits, then a preset that turns the same input on. The core stamps
// a recognition's start as it arrives, and the off still waiting moves that stamp on, so the on is
// sent only once the off answers. An off the core gives up (423) is never answered: the on is let go
// then, and the start, which goes on, answers the switch.
test("an on after an off sent while a start waits is sent once the off answers", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const replies: Array<(reply: { ok: boolean }) => void> = [];
    const subject = await loadModule<typeof import("./useMainFunction.ts")>(new URL("./useMainFunction.ts", import.meta.url), runtime, {
        "@store": stores, "../common/ipcClient.ts": {
            sendCommand: (endpoint: string) => { sent.push(endpoint); },
            requestCommand: (endpoint: string) => { sent.push(endpoint); return new Promise(resolve => replies.push(resolve)); },
        },
    });
    stores.sessionRegistry.backend_subprocess = unchecked({});
    const mic = stores.SWITCH_STATES.transcription_send;
    const answer = (endpoint: string, enabled: boolean) => receiverOf(runtime.store, endpoint)?.receive(enabled, endpoint);
    runtime.store.set(mic.atomInstance, { state: "pending", data: false });
    subject.setMainSwitch("transcription_send", false);
    subject.setMainSwitch("transcription_send", true);
    assert.deepEqual(sent, ["/set/disable/transcription_send"], "the on waits for the off");
    // The start answers on first: the on still waits (it is not let go by the start's answer).
    answer("/set/enable/transcription_send", true);
    assert.equal(sent.length, 1, "the start that answered on is not turned off: the latest wish is on");
    answer("/set/disable/transcription_send", false);
    replies.shift()?.({ ok: true });
    await flush();
    assert.deepEqual(sent.slice(1), ["/set/enable/transcription_send"], "sent once the off answered");
    answer("/set/enable/transcription_send", true);
    assert.equal(sent.length, 2);

    // The off given up (423): the on is let go, and a later off of the user's own stays off.
    runtime.store.set(mic.atomInstance, { state: "pending", data: false });
    subject.setMainSwitch("transcription_send", false);
    subject.setMainSwitch("transcription_send", true);
    replies.shift()?.({ ok: false });
    await flush();
    answer("/set/enable/transcription_send", true);
    assert.deepEqual(runtime.store.get(mic.atomInstance), { state: "ok", data: true });
    answer("/set/disable/transcription_send", false);
    assert.equal(sent.length, 3, "the user's own off is not turned on again");
});

// The VR language window asks for the language settings again when it opens.
test("a refresh asks again for the five language settings and marks each one as waiting", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useLanguageSettings.ts")>(new URL("./useLanguageSettings.ts", import.meta.url), runtime, {
        "@store": stores, "@ui_configs": { translator_status: [] },
        "./languageMutations": { canChangeLanguageSettings: () => true, createLanguageRequestId: () => "test" },
        "../common/ipcClient.ts": { sendCommand: async (endpoint: string) => { sent.push(endpoint); return true; } },
    });
    // The state of each of the five settings, in the order they are asked for.
    const states = () => [runtime.store.get(stores.Atom_SelectedPresetTabNumber).state, runtime.store.get(stores.Atom_SelectedYourLanguages).state,
        runtime.store.get(stores.Atom_SelectedTargetLanguages).state, runtime.store.get(stores.Atom_SelectedTranslationEngines).state,
        runtime.store.get(stores.Atom_TranslationEngines).state];
    // Every setting answered, on the second preset tab.
    receiverOf(runtime.store, "/get/data/selected_tab_no")?.receive("2", "/get/data/selected_tab_no");
    for (const [endpoint, value] of [["/get/data/selected_your_languages", {}], ["/get/data/selected_target_languages", {}],
        ["/get/data/selected_translation_engines", {}], ["/get/data/selectable_translation_engines", []]] as const) {
        receiverOf(runtime.store, endpoint)?.receive(value, endpoint);
    }
    assert.deepEqual(states(), ["ok", "ok", "ok", "ok", "ok"]);
    assert.equal(runtime.render(subject.useLanguageSettings).isLanguageSettingsBusy, false);
    runtime.render(subject.useLanguageSettings).refreshLanguageSettings();
    assert.deepEqual(sent, ["/get/data/selected_tab_no", "/get/data/selected_your_languages", "/get/data/selected_target_languages",
        "/get/data/selected_translation_engines", "/get/data/selectable_translation_engines"]);
    assert.deepEqual(states(), ["pending", "pending", "pending", "pending", "pending"]);
    assert.equal(runtime.store.get(stores.Atom_SelectedPresetTabNumber).data, "2", "the value shown until the answer stays");
    assert.equal(runtime.render(subject.useLanguageSettings).isLanguageSettingsBusy, true);
});

const loadForeground = async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useMainFunction.ts")>(new URL("./useMainFunction.ts", import.meta.url), runtime, {
        "@store": stores, "../common/ipcClient.ts": { sendCommand: async (endpoint: string) => { sent.push(endpoint); return true; } },
    });
    const onTop: boolean[] = [];
    const setWindow = (setAlwaysOnTop: (on: boolean) => Promise<void>) => {
        stores.windowContext.appWindow = unchecked({ setAlwaysOnTop: async (on: boolean) => { onTop.push(on); await setAlwaysOnTop(on); } });
    };
    setWindow(async () => {});
    const status = () => runtime.store.get(stores.Atom_ForegroundStatus);
    const setStatus = (value: { state: "ok" | "pending"; data: boolean }) => { runtime.store.set(stores.Atom_ForegroundStatus, value); };
    return { toggle: () => runtime.render(subject.useMainFunction).toggleForeground(), sent, onTop, setWindow, status, setStatus };
};

test("a press while the window is still being changed does nothing", async () => {
    const s = await loadForeground();
    s.setStatus({ state: "pending", data: true });
    await s.toggle();
    assert.deepEqual([s.onTop, s.sent, s.status()], [[], [], { state: "pending", data: true }]);
});

test("the switch takes the window off the top and saves it", async () => {
    const s = await loadForeground();
    s.setStatus({ state: "ok", data: true });
    await s.toggle();
    assert.deepEqual([s.onTop, s.sent, s.status()], [[false], ["/set/disable/foreground"], { state: "ok", data: false }]);
});

test("a window that refuses to change keeps the switch as it was, saves nothing and says why", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadForeground();
    const refusal = new Error("refused");
    s.setWindow(async () => { throw refusal; });
    s.setStatus({ state: "ok", data: false });
    await s.toggle();
    assert.deepEqual([s.onTop, s.sent, s.status()], [[true], [], { state: "ok", data: false }]);
    assert.deepEqual(errors.mock.calls, [[refusal]]);
});

test("the composer's share is saved rounded and within 1 to 99, but not without the window's handle or while it is minimized", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: [string, unknown][] = [];
    const subject = await loadModule<typeof import("./useMessageInputBoxRatio.ts")>(new URL("./useMessageInputBoxRatio.ts", import.meta.url), runtime, {
        "@store": stores, "@utils": utils,
        "../common/ipcClient.ts": { sendCommand: async (endpoint: string, value: unknown) => { sent.push([endpoint, value]); return true; } },
    });
    receiverOf(runtime.store, "/get/data/message_box_ratio")?.receive(40, "/get/data/message_box_ratio");
    assert.equal(runtime.render(subject.useMessageInputBoxRatio).currentMessageInputBoxRatio.data, 40);
    stores.windowContext.appWindow = undefined;
    await assert.rejects(runtime.render(subject.useMessageInputBoxRatio).asyncSetMessageInputBoxRatio(50),
        { name: "TypeError", message: "This window's handle is not set" });
    let minimized = true;
    stores.windowContext.appWindow = unchecked({ isMinimized: async () => minimized });
    await runtime.render(subject.useMessageInputBoxRatio).asyncSetMessageInputBoxRatio(50);
    assert.deepEqual(sent, [], "a minimized window's size says nothing about the composer");
    minimized = false;
    const save = runtime.render(subject.useMessageInputBoxRatio).asyncSetMessageInputBoxRatio;
    for (const ratio of [33.456, 0.2, 150]) await save(ratio);
    assert.deepEqual(sent, [["/set/data/message_box_ratio", 33.46], ["/set/data/message_box_ratio", 1], ["/set/data/message_box_ratio", 99]]);
    // A window that cannot say (it is closing) is logged and not saved; the drag's save does not reject.
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    stores.windowContext.appWindow = unchecked({ isMinimized: async () => { throw new Error("the window is closing"); } });
    await runtime.render(subject.useMessageInputBoxRatio).asyncSetMessageInputBoxRatio(50);
    assert.equal(sent.length, 3);
    assert.deepEqual(errors.mock.calls.map(([what, error]) => [what, String(error)]),
        [["Error getting whether the window is minimized:", "Error: the window is closing"]]);
});
