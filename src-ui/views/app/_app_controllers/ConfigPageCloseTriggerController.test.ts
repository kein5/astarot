import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { mainSwitchesStandIn } from "../../../logics/test/mainSwitches.ts";

// The switches the settings pause, and the volume checks the settings page runs.
interface State {
    open: boolean;
    translation: boolean;
    send: boolean;
    receive: boolean;
    micCheck: boolean;
    speakerCheck: boolean;
}

// The main switches' presses by the names the checks below use (setTranslation, pendingTranslationStatus…).
const NAMES: Readonly<Record<string, string>> = { translation: "Translation", transcription_send: "TranscriptionSend", transcription_receive: "TranscriptionReceive" };

async function setup(initial: State) {
    const runtime = hooks(), state = { ...initial }, calls: unknown[][] = [];
    let memory: unknown = {};
    const { ConfigPageCloseTriggerController } = await loadModule<typeof import("./ConfigPageCloseTriggerController.tsx")>(new URL("./ConfigPageCloseTriggerController.tsx", import.meta.url), runtime, {
        "@store": { useStore_MainFunctionsStateMemory: () => ({
            currentMainFunctionsStateMemory: { data: memory },
            updateMainFunctionsStateMemory: (value: unknown) => { memory = value; },
        }) },
        // The main switches by the catalog's id (#1580).
        "@logics_main": { useMainFunction: () => ({ switches: mainSwitchesStandIn({
            translation: { state: "ok", data: state.translation },
            transcription_send: { state: "ok", data: state.send },
            transcription_receive: { state: "ok", data: state.receive },
        }, (id, press, ...args) => {
            // A switch that says no reason is given none (undefined); the checks leave it out.
            while (args.length > 0 && args.at(-1) === undefined) args.pop();
            if (press === "set") calls.push([`set${NAMES[id]}`, ...args]);
            if (press === "pending") calls.push([`pending${NAMES[id]}Status`]);
        }) }) },
        "@logics_common": {
            useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: state.open } }),
            useVolume: () => ({
                currentMicThresholdCheckStatus: { data: state.micCheck },
                currentSpeakerThresholdCheckStatus: { data: state.speakerCheck },
                volumeCheckStop_Mic: () => calls.push(["volumeCheckStop_Mic"]),
                volumeCheckStop_Speaker: () => calls.push(["volumeCheckStop_Speaker"]),
            }),
        },
    });
    const render = () => runtime.render(ConfigPageCloseTriggerController);
    render();
    return { state, calls, render, memory: () => memory };
}

// The settings pause only what was on, remember it, and resume only that when they close.
test("the settings pause only the switches that are on, and resume only those", async () => {
    const s = await setup({ open: true, translation: true, send: false, receive: true, micCheck: false, speakerCheck: false });
    assert.deepEqual(s.memory(), { translation: true, transcription_send: false, transcription_receive: true });
    assert.deepEqual(s.calls, [
        ["setTranslation", false],
        ["setTranscriptionReceive", false, { reason: "settings_pause" }],
    ]);
    s.calls.length = 0;
    s.state.open = false;
    s.state.translation = false; s.state.receive = false;
    s.render();
    assert.deepEqual(s.calls, [
        ["pendingTranslationStatus"],
        ["pendingTranscriptionReceiveStatus"],
        ["setTranslation", true],
        ["setTranscriptionReceive", true, { reason: "settings_resume" }],
    ]);
});

// The volume checks run on the settings page only: leaving it stops the ones still running.
test("closing the settings stops the volume checks still running, and only those", async () => {
    const s = await setup({ open: true, translation: false, send: false, receive: false, micCheck: true, speakerCheck: true });
    assert.deepEqual(s.calls, []);
    s.state.open = false;
    s.render();
    assert.deepEqual(s.calls, [["volumeCheckStop_Mic"], ["volumeCheckStop_Speaker"]]);
    s.calls.length = 0;
    s.state.open = true;
    s.render();
    s.state.open = false;
    s.state.micCheck = false; s.state.speakerCheck = false;
    s.render();
    assert.deepEqual(s.calls, [], "no check runs, and nothing was on to resume");
});
