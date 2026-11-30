import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";

// The switches the settings pause, and the volume checks the settings page runs.
interface State {
    open: boolean;
    translation: boolean;
    send: boolean;
    receive: boolean;
    micCheck: boolean;
    speakerCheck: boolean;
}

async function setup(initial: State) {
    const runtime = hooks(), state = { ...initial }, calls: unknown[][] = [];
    let memory: unknown = {};
    const { ConfigPageCloseTriggerController } = await loadModule<typeof import("./ConfigPageCloseTriggerController.tsx")>(new URL("./ConfigPageCloseTriggerController.tsx", import.meta.url), runtime, {
        "@store": { useStore_MainFunctionsStateMemory: () => ({
            currentMainFunctionsStateMemory: { data: memory },
            updateMainFunctionsStateMemory: (value: unknown) => { memory = value; },
        }) },
        "@logics_main": { useMainFunction: () => ({
            currentTranslationStatus: { data: state.translation },
            currentTranscriptionSendStatus: { data: state.send },
            currentTranscriptionReceiveStatus: { data: state.receive },
            setTranslation: (...args: unknown[]) => calls.push(["setTranslation", ...args]),
            setTranscriptionSend: (...args: unknown[]) => calls.push(["setTranscriptionSend", ...args]),
            setTranscriptionReceive: (...args: unknown[]) => calls.push(["setTranscriptionReceive", ...args]),
            pendingTranslationStatus: () => calls.push(["pendingTranslationStatus"]),
            pendingTranscriptionSendStatus: () => calls.push(["pendingTranscriptionSendStatus"]),
            pendingTranscriptionReceiveStatus: () => calls.push(["pendingTranscriptionReceiveStatus"]),
        }) },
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
