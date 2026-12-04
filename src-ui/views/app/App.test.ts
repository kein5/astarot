import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, find, componentName, draw } from "../../logics/test/hookHarness.ts";
import * as startupPhase from "../../logics/common/startupPhase.ts";

const named = (name: string) => Object.defineProperty(() => null, "name", { value: name });
const parts = Object.fromEntries(["ConfigPage", "MainPage", "ModalController", "TranscriptionConsentController", "RecognitionFixController",
    "TranslationSetupController", "OcrSetupController", "TelemetryNoticeController", "FirstRunSetupController", "VirtualMicGuideController", "WindowGeometryController", "WindowTitleBar",
    "UpdatingComponent", "StartupFailedDialog", "StartupAnnouncer", "WindowShell", "MainRuntimeControllers", "TalkAiIndicator"].map(name => [name, named(name)]));

const load = async (phase: string, windowed = false, updating = false) => {
    const runtime = hooks();
    const { App } = await loadModule<typeof import("./App.tsx")>(new URL("./App.tsx", import.meta.url), runtime, {
        "./_app_controllers/TranscriptionConsentController": { TranscriptionConsentController: parts.TranscriptionConsentController },
        "./_app_controllers/RecognitionFixController": { RecognitionFixController: parts.RecognitionFixController },
        "./_app_controllers/TranslationSetupController": { TranslationSetupController: parts.TranslationSetupController },
        "./_app_controllers/TelemetryNoticeController": { TelemetryNoticeController: parts.TelemetryNoticeController },
        "./_app_controllers/OcrSetupController": { OcrSetupController: parts.OcrSetupController },
        "./_app_controllers/VirtualMicGuideController": { VirtualMicGuideController: parts.VirtualMicGuideController },
        "./_app_controllers/FirstRunSetupController": { FirstRunSetupController: parts.FirstRunSetupController },
        "./_app_controllers/MainRuntimeControllers": { MainRuntimeControllers: parts.MainRuntimeControllers },
        "../../logics/common/settingsWindow.ts": { settingsHaveAWindow: () => windowed },
        "./others/talk_ai_indicator/TalkAiIndicator": { TalkAiIndicator: parts.TalkAiIndicator },
        "./window_shell/WindowShell": { WindowShell: parts.WindowShell },
        "./main_page/MainPage": { MainPage: parts.MainPage }, "./config_page/ConfigPage": { ConfigPage: parts.ConfigPage },
        "./others": { WindowTitleBar: parts.WindowTitleBar, UpdatingComponent: parts.UpdatingComponent, ModalController: parts.ModalController },
        "@logics_common": { WindowGeometryController: parts.WindowGeometryController,
            useIsSoftwareUpdating: () => ({ currentIsSoftwareUpdating: { data: updating } }) },
        "@useI18n": { useI18n: () => ({ i18n: { language: "en" } }) },
        "../../logics/common/useBackendStartup": { useBackendStartup: () => ({ phase }) },
        "../../logics/common/startupPhase": startupPhase,
        "./others/startup/StartupFailedDialog": { StartupFailedDialog: parts.StartupFailedDialog },
        "./others/startup/StartupAnnouncer": { StartupAnnouncer: parts.StartupAnnouncer },
    });
    const tree = runtime.render(App);
    const contents = find(tree, node => componentName(node) === "Contents");
    assert.ok(contents);
    // Contents is a function component of App's own, drawn here as a function.
    const inner = draw(contents);
    const has = (node: unknown, part: unknown) => !!find(node, child => child.type === part);
    return { tree, contents, inner, has };
};

test("from the first frame the main page and title bar are drawn, locked until the engine is ready", async () => {
    for (const [phase, locked, announcer, dialog] of [
        ["starting", true, true, false], ["failed", true, false, true], ["ready", false, false, false], ["stopped", false, false, false],
    ] as const) {
        const { tree, contents, inner, has } = await load(phase);
        assert.equal(contents.props.locked, locked, phase);
        assert.equal(has(tree, parts.StartupAnnouncer), announcer, phase);
        assert.equal(has(tree, parts.StartupFailedDialog), dialog, phase);
        assert.ok(has(inner, parts.WindowTitleBar), "the title bar keeps closing and moving the window");
        const page = find(inner, node => node.type === parts.MainPage);
        assert.ok(page);
        assert.equal(page.props.locked, locked);
        // The settings page and the dialogs that act on the engine's settings wait for them.
        for (const part of [parts.ConfigPage, parts.ModalController, parts.TranscriptionConsentController, parts.RecognitionFixController,
            parts.TranslationSetupController, parts.OcrSetupController, parts.TelemetryNoticeController,
            parts.FirstRunSetupController, parts.VirtualMicGuideController,
            // Talk AI's band over both pages (#388).
            parts.TalkAiIndicator]) assert.equal(has(inner, part), !locked, `${phase}: ${part.name}`);
        // What runs the app is apart from what the window shows, and knows whether it is locked (#1335).
        const runtime = find(tree, node => node.type === parts.MainRuntimeControllers);
        assert.ok(runtime);
        assert.equal(runtime.props.locked, locked);
        const geometry = find(inner, node => node.type === parts.WindowGeometryController);
        assert.ok(geometry);
        assert.equal(geometry.props.saveGeometry, !locked);
        // The shell every window shares, whose error screen ends the app (#1335).
        assert.equal(tree.type, parts.WindowShell);
        assert.equal(tree.props.closes, "app");
    }
});

// In the app the settings have a window of their own (#1236): the main window draws no settings
// page, and the rest of what it draws is the same.
test("in the app the main window draws no settings page", async () => {
    const { inner, has } = await load("ready", true);
    assert.equal(has(inner, parts.ConfigPage), false);
    for (const part of [parts.MainPage, parts.ModalController, parts.FirstRunSetupController]) assert.ok(has(inner, part), part.name);
});

// While the app updates itself, the window shows only the update's screen under the title bar: no
// page, dialog or notice, and no band of Talk AI, can act on the app while it is replaced.
test("while the app updates, only the update screen is drawn under the title bar", async () => {
    for (const phase of ["ready", "starting"]) {
        const { inner, has } = await load(phase, false, true);
        assert.ok(has(inner, parts.UpdatingComponent), phase);
        assert.ok(has(inner, parts.WindowTitleBar), `${phase}: the title bar keeps closing and moving the window`);
        for (const part of [parts.MainPage, parts.ConfigPage, parts.ModalController, parts.FirstRunSetupController, parts.TalkAiIndicator]) {
            assert.equal(has(inner, part), false, `${phase}: ${part.name}`);
        }
    }
    // Not updating: no update screen.
    const { inner, has } = await load("ready");
    assert.equal(has(inner, parts.UpdatingComponent), false);
    assert.ok(has(inner, parts.MainPage));
});
