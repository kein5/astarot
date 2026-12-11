import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, nodesIn } from "../../../logics/test/hookHarness.ts";

const ALWAYS = ["StartPythonController", "WindowCloseController", "GlobalHotKeyController", "QuickChatController", "SavedPhrasesController", "AvatarParametersController", "CaptionOverlayController",
    "AvatarOverlayController", "CompanionController", "IoFlowController", "ResourceUsageController", "ConfigPageCloseTriggerController", "VrPanelSyncController", "OcrSharedWindowController",
    "SettingsWindowController", "AppUpdateController", "VoiceSwitchNoticesController"];
const SWITCHES = ["MicCaptureWaitController", "VrVoiceControlsController", "VrRoutesController"];

// #1335: what runs the app in the main window, apart from the shell and from what the window shows.
// From the first frame: the engine's process, the window's close, the hotkeys, the other windows, the
// notices of the voice switches a hotkey presses (#1329) and the rest. Once the engine has sent its settings: Talk AI's status. While the pages are shown (not
// while the app updates itself): what follows the main switches, as when it was drawn with them.
test("what runs the app starts from the first frame, and what acts on the settings waits for them", async () => {
    const state = { updating: false };
    const runtime = hooks();
    const own = (name: string) => [`./${name}`, { [name]: name }];
    const { MainRuntimeControllers } = await loadModule<typeof import("./MainRuntimeControllers.tsx")>(new URL("./MainRuntimeControllers.tsx", import.meta.url), runtime, {
        "@logics_common": { WindowCloseController: "WindowCloseController",
            useIsSoftwareUpdating: () => ({ currentIsSoftwareUpdating: { data: state.updating } }) },
        ...Object.fromEntries([...ALWAYS.filter(name => name !== "WindowCloseController"), "TalkAiController", ...SWITCHES].map(own)),
    });
    const drawn = (locked: boolean) => nodesIn(runtime.render(MainRuntimeControllers, { locked })).map(node => node.type).filter(type => typeof type === "string");
    assert.deepEqual(drawn(true), ALWAYS);
    assert.deepEqual(drawn(false), [...ALWAYS, "TalkAiController", ...SWITCHES]);
    state.updating = true;
    assert.deepEqual(drawn(false), [...ALWAYS, "TalkAiController"]);
});
