import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { eventTarget, find, hooks, loadModule, findIn, drawWith } from "../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../logics/test/hookHarness.ts";
import { mainSwitchesStandIn } from "../../logics/test/mainSwitches.ts";
import * as switchBlocks from "../../logics/main/switchBlocks.ts";

async function launcher(context: TestContext) {
    const runtime = hooks(), document = eventTarget(), window = eventTarget();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    // The globals the fakes stand in for, set and put back as the assignments and deletes did.
    const previousDocument: unknown = globalThis.document, previousWindow: unknown = globalThis.window;
    Reflect.set(globalThis, "document", document);
    Reflect.set(globalThis, "window", window);
    context.onTestFinished(() => {
        runtime.unmount();
        if (previousDocument === undefined) Reflect.deleteProperty(globalThis, "document");
        else Reflect.set(globalThis, "document", previousDocument);
        if (previousWindow === undefined) Reflect.deleteProperty(globalThis, "window");
        else Reflect.set(globalThis, "window", previousWindow);
    });
    const calls: string[] = [];
    const { VrLauncher } = await loadModule<typeof import("./VrLauncher.tsx")>(new URL("./VrLauncher.tsx", import.meta.url), runtime, {
        "@logics_common": {
            useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: false } }),
            useVrPanelLogOutOfView: () => ({ currentVrPanelLogOutOfView: { data: false } }),
            useVrPanelLauncherIntro: () => ({ currentVrPanelLauncherIntro: { data: "idle" } }),
        },
        "@logics_main": { useMainFunction: () => ({ switches: mainSwitchesStandIn() }) },
        "@store": { useStore_SwitchBlocks: () => ({ currentSwitchBlocks: { data: {} } }), useStore_MicCaptureWaiting: () => ({ currentMicCaptureWaiting: { data: false } }),
            useStore_VrVoiceControls: () => ({ currentVrVoiceControls: { data: { tts: { on: false, pending: false }, stop: { offered: false, phase: "idle" } } } }) },
        "../../logics/common/vrPanelSend": { sendToMain: async (channel: string, action: string) => { calls.push(`${channel}:${action}`); } },
        "./VrLauncherIcons": { StopSvg: "stop-svg", WindowsSvg: "windows-svg" },
        "../../logics/main/switchBlocks": switchBlocks,
        "../../logics/transcription/micCaptureWait": { micWaitSystem: () => "windows" },
        "../../logics/common/ipcClient.ts": { sendCommand: (path: string) => calls.push(path) },
        "@images/brand/icon-small.svg": "icon",
        "@images/brand/logo.svg": "logo",
        "./VrTooltip": { VrTooltipButton: "button" },
    });
    const tree = runtime.render(VrLauncher, { windows: { log: false, popup: null },
        toggleLog: () => calls.push("toggleLog"), openLog: () => calls.push("openLog"), togglePopup() {} });
    const logButton = find(tree, node => typeof node.props?.onLongPress === "function");
    assert.ok(logButton);
    const render = () => drawWith(runtime, logButton);
    render();
    return { runtime, document, window, calls, render, tree };
}

for (const signal of ["outside-release", "document-leave", "pointer-cancel", "window-blur", "button-leave", "button-blur", "unmount"]) {
    test(`launcher hold is cancelled by ${signal} before openLog/recall`, async context => {
        const view = await launcher(context);
        view.render().props.onMouseDown({ button: 0 });
        assert.match(view.render().props.className, /is_holding/);
        vi.advanceTimersByTime(599);
        if (signal === "outside-release") view.document.dispatch("mouseup", { button: 0, clientX: -1, clientY: -1 });
        if (signal === "document-leave") view.document.dispatch("mouseleave", {});
        if (signal === "pointer-cancel") view.document.dispatch("pointercancel", {});
        if (signal === "window-blur") view.window.dispatch("blur", {});
        if (signal === "button-leave") view.render().props.onMouseLeave();
        if (signal === "button-blur") view.render().props.onBlur();
        if (signal === "unmount") view.runtime.unmount();
        vi.advanceTimersByTime(1000);
        assert.deepEqual(view.calls, []);
        if (signal !== "unmount") assert.doesNotMatch(view.render().props.className, /is_holding/);
    });
}

test("launcher short click and intentional 600 ms hold retain their actions", async context => {
    const view = await launcher(context);
    view.render().props.onMouseDown({ button: 0 });
    vi.advanceTimersByTime(100);
    view.document.dispatch("mouseup", { button: 0 });
    view.render().props.onMouseUp();
    view.render().props.onClick();
    assert.deepEqual(view.calls, ["toggleLog"]);
    vi.advanceTimersByTime(1000);
    assert.deepEqual(view.calls, ["toggleLog"]);
    view.render().props.onMouseDown({ button: 0 });
    vi.advanceTimersByTime(599);
    assert.deepEqual(view.calls, ["toggleLog"]);
    vi.advanceTimersByTime(1);
    assert.deepEqual(view.calls, ["toggleLog", "openLog", "/run/vr_panel_recall_log"]);
    view.document.dispatch("mouseup", { button: 0 });
    view.render().props.onClick();
    vi.advanceTimersByTime(1000);
    assert.deepEqual(view.calls, ["toggleLog", "openLog", "/run/vr_panel_recall_log"]);
});

test("a cancelled hold can start again on the next primary press", async context => {
    const view = await launcher(context);
    view.render().props.onMouseDown({ button: 0 });
    vi.advanceTimersByTime(300);
    view.document.dispatch("mouseup", { button: 0, clientX: -1, clientY: -1 });
    view.render().props.onMouseDown({ button: 2 });
    vi.advanceTimersByTime(1000);
    assert.deepEqual(view.calls, []);
    view.render().props.onMouseDown({ button: 0 });
    vi.advanceTimersByTime(600);
    assert.deepEqual(view.calls, ["openLog", "/run/vr_panel_recall_log"]);
});

test("launcher cancellation listeners stay stable across renders and clean up on unmount", async context => {
    const view = await launcher(context);
    for (let i = 0; i < 3; i++) view.render();
    assert.deepEqual(view.document.added.map(([type]) => type), ["mouseup", "mouseleave", "pointercancel"]);
    assert.deepEqual(view.window.added.map(([type]) => type), ["blur"]);
    view.runtime.unmount();
    assert.deepEqual(view.document.removed, view.document.added);
    assert.deepEqual(view.window.removed, view.window.added);
});

test("the log button's tooltip shows with the tooltips turned off: only it says the long press", async context => {
    const view = await launcher(context);
    const group = findIn(view.tree, node => node.props?.["aria-label"] === "vr_panel.tooltip.windows_group");
    const children: TreeNode[] = group.props.children;
    const buttons = children.map(node => { view.runtime.remount(); return drawWith(view.runtime, node); });
    // The log, and the button that lists the other windows (#1314).
    assert.deepEqual(buttons.map(button => [button.props.tipTitle, button.props.tipHelp, button.props.tipForce]), [
        ["vr_panel.window_log", "vr_panel.tooltip.log_open_help", true],
        ["vr_panel.window_more", "vr_panel.tooltip.open_view", false],
    ]);
});

// The function buttons, rendered with the given switch states, blocks and settings page state.
type Block = { reason: string; action: string };
type Status = { state: string; data: boolean };
async function functionButtons({ blocks = {}, statuses = {}, configOpen = false }:
    { blocks?: Record<string, Block>; statuses?: Record<string, Status>; configOpen?: boolean } = {}) {
    const runtime = hooks(), calls: string[] = [];
    const status = (name: string) => statuses[name] ?? { state: "ok", data: false };
    const { VrLauncher } = await loadModule<typeof import("./VrLauncher.tsx")>(new URL("./VrLauncher.tsx", import.meta.url), runtime, {
        "@logics_common": {
            useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: configOpen } }),
            useVrPanelLogOutOfView: () => ({ currentVrPanelLogOutOfView: { data: false } }),
            useVrPanelLauncherIntro: () => ({ currentVrPanelLauncherIntro: { data: "idle" } }),
        },
        "@logics_main": { useMainFunction: () => ({ switches: mainSwitchesStandIn(
            Object.fromEntries(["translation", "transcription_send", "transcription_receive", "ocr"].map(id => [id, status(id)])),
            (id, press) => { if (press === "toggle") calls.push(id); }) }) },
        "@store": { useStore_SwitchBlocks: () => ({ currentSwitchBlocks: { data: blocks } }), useStore_MicCaptureWaiting: () => ({ currentMicCaptureWaiting: { data: false } }),
            useStore_VrVoiceControls: () => ({ currentVrVoiceControls: { data: { tts: { on: false, pending: false }, stop: { offered: false, phase: "idle" } } } }) },
        "../../logics/common/vrPanelSend": { sendToMain: async (channel: string, action: string) => { calls.push(`${channel}:${action}`); } },
        "./VrLauncherIcons": { StopSvg: "stop-svg", WindowsSvg: "windows-svg" },
        "../../logics/main/switchBlocks": switchBlocks,
        "../../logics/transcription/micCaptureWait": { micWaitSystem: () => "windows" },
        "../../logics/common/ipcClient.ts": { sendCommand: (path: string) => calls.push(path) },
        "@images/brand/icon-small.svg": "icon",
        "@images/brand/logo.svg": "logo",
        "./VrTooltip": { VrTooltipButton: "button" },
    });
    const tree = runtime.render(VrLauncher, { windows: { log: false, popup: null }, toggleLog() {}, openLog() {}, togglePopup() {} });
    const group = findIn(tree, node => node.props?.["aria-label"] === "vr_panel.tooltip.functions_group");
    const buttons: TreeNode[] = group.props.children.map((node: TreeNode) => drawWith(runtime, node));
    return { buttons, calls };
}

test("a VR switch whose setup is missing is greyed out, says why, and does nothing when pressed", async () => {
    const block = { reason: "ocr_models", action: "ocr_models" };
    const view = await functionButtons({ blocks: { ocr: block } });
    const [translation, , , ocr] = view.buttons;
    assert.match(ocr.props.className, /is_disabled/);
    assert.match(ocr.props.className, /is_blocked/);
    assert.equal(ocr.props["aria-disabled"], true);
    assert.equal(ocr.props.tipState, "vr_panel.tooltip.state_off · vr_panel.switch_blocked.state");
    assert.equal(ocr.props.tipHelp, "vr_panel.switch_blocked.ocr_models");
    assert.equal(ocr.props.tipForce, true); // readable even with the tooltips turned off
    ocr.props.onClick();
    assert.deepEqual(view.calls, []);
    // The others are untouched.
    assert.doesNotMatch(translation.props.className, /is_disabled|is_blocked/);
    assert.equal(translation.props.tipForce, false);
    translation.props.onClick();
    assert.deepEqual(view.calls, ["translation"]);
});

// #1971: safe mode's hold says that memory may run short, not that a setup is missing.
test("a VR switch safe mode holds says so in its state and its help", async () => {
    const block = { reason: "resource_budget", action: "advanced_settings", budget: { resource: "vram", predicted_bytes: 2, limit_bytes: 1 } };
    const view = await functionButtons({ blocks: { tts: block } });
    const tts = view.buttons[4];
    assert.match(tts.props.className, /is_blocked/);
    assert.equal(tts.props.tipState, "vr_panel.tooltip.state_off · vr_panel.switch_blocked.state_budget");
    assert.equal(tts.props.tipHelp, "vr_panel.switch_blocked.resource_budget");
    assert.equal(tts.props.tipForce, true);
    tts.props.onClick();
    assert.deepEqual(view.calls, []);
    // Not held, the same button asks the main window to turn text to speech on.
    const free = await functionButtons();
    free.buttons[4].props.onClick();
    assert.deepEqual(free.calls, ["vr-panel-voice:toggle_tts"]);
});

test("the speech recognition block holds both the microphone and the listening buttons", async () => {
    const block = { reason: "asr_models", action: "transcription" };
    const view = await functionButtons({ blocks: { transcription_send: block, transcription_receive: block } });
    const [, send, receive] = view.buttons;
    for (const button of [send, receive]) {
        assert.equal(button.props.tipHelp, "vr_panel.switch_blocked.asr_models");
        button.props.onClick();
    }
    assert.deepEqual(view.calls, []);
});

test("a VR switch that is on, or on its way, stays usable when its setup goes missing", async () => {
    const block = { reason: "translation_model", action: "translation" };
    const on = await functionButtons({ blocks: { translation: block }, statuses: { translation: { state: "ok", data: true } } });
    assert.doesNotMatch(on.buttons[0].props.className, /is_blocked/);
    on.buttons[0].props.onClick();
    assert.deepEqual(on.calls, ["translation"]);
    const pending = await functionButtons({ blocks: { translation: block }, statuses: { translation: { state: "pending", data: false } } });
    assert.doesNotMatch(pending.buttons[0].props.className, /is_blocked/);
    assert.equal(pending.buttons[0].props.tipHelp, "vr_panel.tooltip.busy_help");
});

test("an open settings page explains the lock before a missing setup", async () => {
    const view = await functionButtons({ blocks: { ocr: { reason: "ocr_language", action: "ocr" } }, configOpen: true });
    const ocr = view.buttons[3];
    assert.equal(ocr.props.tipHelp, "vr_panel.locked_by_config_page");
    assert.equal(ocr.props.tipForce, false);
});

test("the VR panel has a text for every block its buttons can show", async () => {
    const { readFile } = await import("node:fs/promises");
    // The reasons the core gives the switches the launcher shows (native/core/src/controller/readiness.rs).
    const reasons = new Set(switchBlocks.SWITCH_BLOCK_REASONS.filter(reason => /^(translation|asr|ocr)_|^resource_budget$/.test(reason)));
    assert.equal(reasons.size, 7);
    for (const lang of ["en", "ja"]) {
        const text = await readFile(new URL(`../../../locales/${lang}.yml`, import.meta.url), "utf8");
        const section = text.slice(text.indexOf("\n    switch_blocked:", text.indexOf("\nvr_panel:")));
        for (const reason of ["state", "state_budget", ...reasons]) {
            assert.match(section, new RegExp(`\\n        ${reason}: "`), `${lang}: vr_panel.switch_blocked.${reason}`);
        }
    }
});
