import assert from "node:assert/strict";
import { test } from "vitest";
import { atom } from "jotai/vanilla";
import type { Atom } from "jotai/vanilla";
import { selectAtom } from "jotai/utils";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { DEFAULT_CORE_ROUTES } from "./routeSwitches.ts";
import type { CoreRouteSwitches } from "./routeSwitches.ts";

// #1077: what the route window's presses do in the main window. A voice switch's press has no
// direction, so an off presses one that is on or starting, never one that is stopping; "stop all"
// also keeps the settings page from bringing the inputs back.

type VoiceSwitch = { on: boolean; pending: boolean };
const ok = <T>(data: T) => ({ state: "ok", data });

async function setup({ tts = { on: false, pending: false }, rvc = { on: false, pending: false }, voiceState = {} as Record<string, unknown>,
    mic = { state: "ok", data: false }, sendToVrc = true, routeAnswer = { ok: true } as { ok: boolean } | Promise<{ ok: boolean }>, listening = false, routes = DEFAULT_CORE_ROUTES as CoreRouteSwitches } = {}) {
    const runtime = hooks(), calls: unknown[][] = [];
    const memory = atom(ok({ translation: true, transcription_send: true, transcription_receive: true }));
    const configOpen = atom(ok(false));
    const updating = atom(ok(false));
    const ttsAtom = atom<VoiceSwitch>(tts);
    const rvcAtom = atom<VoiceSwitch>(rvc);
    const states = atom({ translation: ok(false), transcription_send: mic, transcription_receive: ok(listening), ocr: ok(false) });
    const settings: Record<string, Atom<unknown>> = {
        RouteSwitches: atom(ok(routes)), EnableSendMessageToVrc: atom(ok(sendToVrc)),
        IsEnabledOverlaySmallLog: atom(ok(listening)), IsEnabledOverlayLargeLog: atom(ok(false)),
        TtsOutputVolume: atom(ok(100)), RvcOutputVolume: atom(ok(200)),
    };
    const { runVrRouteAction } = await loadModule<typeof import("./useRouteControls.ts")>(new URL("./useRouteControls.ts", import.meta.url), runtime, {
        "jotai/utils": { selectAtom },
        "@store": { Atom_MainFunctionsStateMemory: memory, Atom_SwitchBlocks: atom(ok({})), Atom_SwitchStates: states,
            Atom_IsOpenedConfigPage: configOpen, Atom_IsSoftwareUpdating: updating },
        "../common/ipcClient.ts": { sendCommand: (...args: unknown[]) => { calls.push(["send", ...args]); },
            requestCommand: async (...args: unknown[]) => { calls.push(["request", ...args]); return routeAnswer; } },
        "../configs/config_page_setter/ui_config_setter.ts": { settingAtomOf: (name: string) => settings[name] },
        "../main/useMainFunction.ts": { setMainSwitch: (id: string, on: boolean) => { calls.push(["switch", id, on]); } },
        "../voice/useVoice.ts": { send: (...args: unknown[]) => { calls.push(["voice", ...args]); },
            voice: { atoms: { settings: atom(null) }, get: (key: string) => voiceState[key] } },
        "../voice/useVoiceControls.ts": { ttsSwitchAtom: ttsAtom, rvcSwitchAtom: rvcAtom,
            voiceControls: { toggleTts: () => calls.push(["toggleTts"]), toggleRvc: () => calls.push(["toggleRvc"]), pressStop: () => calls.push(["stop"]) } },
    });
    // The presses run in order, each route switch after the core answered it.
    const settled = () => new Promise(resolve => setTimeout(resolve, 0));
    return { runVrRouteAction, calls, settled, memory: () => runtime.store.get(memory).data,
        openSettings: () => { runtime.store.set(configOpen, ok(true)); },
        startUpdate: () => { runtime.store.set(updating, ok(true)); },
        setTts: (value: VoiceSwitch) => { runtime.store.set(ttsAtom, value); },
        setRvc: (value: VoiceSwitch) => { runtime.store.set(rvcAtom, value); } };
}

test("stop all stops speech, turns the inputs off and keeps the settings page from bringing them back", async () => {
    const view = await setup({ tts: { on: true, pending: false }, mic: { state: "ok", data: true } });
    assert.equal(view.runVrRouteAction({ stop_all: true }), true);
    await view.settled();
    assert.deepEqual(view.calls, [["stop"], ["switch", "transcription_send", false], ["toggleTts"]]);
    assert.deepEqual(view.memory(), { translation: true, transcription_send: false, transcription_receive: false });
    // Paused by the settings page, only stop all is taken.
    assert.equal(view.runVrRouteAction({ route: "chat_tts", part: "on", value: true }, true), false);
    assert.equal(view.runVrRouteAction({ stop_all: true }, true), true);
});

test("an off presses a voice switch that is starting, and never one that is stopping", async () => {
    // Stopping: the press would start it again.
    const stopping = await setup({ tts: { on: false, pending: true }, voiceState: { ttsPending: null } });
    stopping.runVrRouteAction({ stop_all: true });
    await stopping.settled();
    assert.deepEqual(stopping.calls, [["stop"]]);
    // Starting: the press cancels the start.
    const starting = await setup({ tts: { on: false, pending: true }, voiceState: { ttsPending: { intent: true } } });
    starting.runVrRouteAction({ stop_all: true });
    await starting.settled();
    assert.deepEqual(starting.calls, [["stop"], ["toggleTts"]]);
    const rvc = await setup({ rvc: { on: false, pending: true }, voiceState: { directPending: { intent: true }, directState: {} } });
    rvc.runVrRouteAction({ stop_all: true });
    await rvc.settled();
    assert.deepEqual(rvc.calls, [["stop"], ["toggleRvc"]]);
    const rvcStopping = await setup({ rvc: { on: false, pending: true }, voiceState: { directPending: null, directState: { stopping: true } } });
    rvcStopping.runVrRouteAction({ stop_all: true });
    await rvcStopping.settled();
    assert.deepEqual(rvcStopping.calls, [["stop"]]);
});

test("a route's press goes through the main window's switches and the core's route switches", async () => {
    const view = await setup();
    assert.equal(view.runVrRouteAction({ route: "voice_chatbox", part: "on", value: true }), true);
    await view.settled();
    assert.deepEqual(view.calls, [["switch", "transcription_send", true], ["request", "/set/data/route_switches", { mic_chatbox: { on: true } }]]);
    assert.equal(view.runVrRouteAction({ route: "voice", part: "on", value: true }), false, "a press of another shape does nothing");
});

// The other chatbox route is kept off before sending to VRChat is turned on, and only once the core
// took it: a refusal leaves sending to VRChat off.
test("sending to VRChat is turned on only after the other chatbox route was kept off", async () => {
    const view = await setup({ sendToVrc: false });
    view.runVrRouteAction({ route: "chat_chatbox", part: "on", value: true });
    await view.settled();
    assert.deepEqual(view.calls, [
        ["request", "/set/data/route_switches", { chat_chatbox: { on: true }, mic_chatbox: { on: false } }],
        ["request", "/set/enable/send_message_to_vrc"],
    ]);
    const refused = await setup({ sendToVrc: false, routeAnswer: { ok: false } });
    refused.runVrRouteAction({ route: "chat_chatbox", part: "on", value: true });
    await refused.settled();
    assert.deepEqual(refused.calls, [["request", "/set/data/route_switches", { chat_chatbox: { on: true }, mic_chatbox: { on: false } }]]);
});
// A press waits for the core's answer to its route switch before what follows it, and "stop all"
// pressed meanwhile ends it: what it would still have turned on stays off.
test("a press that waits for its route switch goes no further after stop all", async () => {
    let answer: (reply: { ok: boolean }) => void = () => {};
    const held = new Promise<{ ok: boolean }>(resolve => { answer = resolve; });
    const view = await setup({ sendToVrc: false, routeAnswer: held });
    view.runVrRouteAction({ preset: "translation" });
    await view.settled();
    const before = view.calls.length;
    assert.ok(view.calls.some(call => call[0] === "request"), "the route switch is asked for");
    assert.ok(!view.calls.some(call => call[1] === "/set/enable/send_message_to_vrc" || call[1] === "/set/enable/overlay_small_log"), "the rest waits for its answer");
    view.runVrRouteAction({ stop_all: true });
    await view.settled();
    assert.deepEqual(view.calls.slice(before), [["stop"]], "stop all goes at once");
    // A press after stop all goes at once, without waiting for the answer the ended press waits for.
    view.runVrRouteAction({ route: "chat_tts", part: "on", value: true });
    await view.settled();
    assert.deepEqual(view.calls.slice(before + 1), [["toggleTts"], ["voice", "/set/data/voice_settings", { mode: "original" }]]);
    answer({ ok: true });
    await view.settled();
    await view.settled();
    assert.equal(view.calls.length, before + 3, "nothing of the preset goes on after stop all");
});
// A preset after stop all writes its routes though they show as already so: a change of them that a
// press stop all ended may still be on its way, and the core keeps the one sent last.
test("a preset after stop all writes its routes, also those that show as already so", async () => {
    const held = new Promise<{ ok: boolean }>(() => {});
    // The others' voice shows on the subtitles; "voice changer" sends that route off and waits.
    // Its route is saved as the accessibility preset wants it: on, without the translation.
    const view = await setup({ routeAnswer: held, listening: true,
        routes: { ...DEFAULT_CORE_ROUTES, speaker_caption: { on: true, translate: false } } });
    view.runVrRouteAction({ preset: "voice_changer" });
    await view.settled();
    const before = view.calls.length;
    view.runVrRouteAction({ stop_all: true });
    view.runVrRouteAction({ preset: "accessibility" });
    await view.settled();
    const requests = view.calls.slice(before).filter(call => call[0] === "request").map(call => call[2]);
    assert.deepEqual(requests[0], { speaker_caption: { on: true, translate: false } }, "the route is written again, after the off still on its way");
});
// A press that waits for an answer while the settings page opens starts no input after it; what it
// turns off is still turned off. A refused route switch does the same to the rest of its press.
test("a waiting press starts nothing once the settings open, and a refused route switch keeps only the stops", async () => {
    let answer: (reply: { ok: boolean }) => void = () => {};
    const held = new Promise<{ ok: boolean }>(resolve => { answer = resolve; });
    const view = await setup({ routeAnswer: held, tts: { on: true, pending: false } });
    view.runVrRouteAction({ preset: "accessibility" });
    await view.settled();
    view.openSettings();
    answer({ ok: true });
    for (let i = 0; i < 4; i += 1) await view.settled();
    const switches = view.calls.filter(call => call[0] === "switch" || call[0] === "toggleTts");
    assert.deepEqual(switches, [["toggleTts"]], "text to speech is turned off; listening and chat reading are not started");

    const refused = await setup({ routeAnswer: { ok: false }, tts: { on: true, pending: false } });
    refused.runVrRouteAction({ preset: "accessibility" });
    for (let i = 0; i < 4; i += 1) await refused.settled();
    assert.deepEqual(refused.calls.filter(call => call[0] !== "request"), [["toggleTts"]], "only the stop goes after the refusal");
});
// Text to speech has no direction to its press: a preset that needs it while "stop all" stops it
// presses it once the stop is done, unless a stop all came meanwhile.
test("a preset that needs text to speech while it stops turns it on once it stopped", async () => {
    const view = await setup({ tts: { on: false, pending: true }, voiceState: { ttsPending: null } });
    view.runVrRouteAction({ preset: "nonverbal" });
    await view.settled();
    assert.ok(!view.calls.some(call => call[0] === "toggleTts"), "not pressed while it stops");
    view.setTts({ on: false, pending: false });
    assert.deepEqual(view.calls.filter(call => call[0] === "toggleTts"), [["toggleTts"]]);
    view.setTts({ on: true, pending: false });
    assert.equal(view.calls.filter(call => call[0] === "toggleTts").length, 1, "pressed once");

    const stopped = await setup({ tts: { on: false, pending: true }, voiceState: { ttsPending: null } });
    stopped.runVrRouteAction({ preset: "nonverbal" });
    await stopped.settled();
    stopped.runVrRouteAction({ stop_all: true });
    stopped.setTts({ on: false, pending: false });
    assert.ok(!stopped.calls.some(call => call[0] === "toggleTts"), "stop all let the wish go");

    // A switch whose stop is not answered yet still reads on: the same.
    const stillOn = await setup({ tts: { on: true, pending: true }, voiceState: { ttsPending: { intent: false } } });
    stillOn.runVrRouteAction({ preset: "nonverbal" });
    await stillOn.settled();
    assert.ok(!stillOn.calls.some(call => call[0] === "toggleTts"), "not pressed while it stops");
    stillOn.setTts({ on: false, pending: false });
    assert.deepEqual(stillOn.calls.filter(call => call[0] === "toggleTts"), [["toggleTts"]]);
    const rvcStillOn = await setup({ rvc: { on: true, pending: true }, voiceState: { directPending: { intent: false }, directState: { stopping: true } } });
    rvcStillOn.runVrRouteAction({ preset: "voice_changer" });
    await rvcStillOn.settled();
    assert.ok(!rvcStillOn.calls.some(call => call[0] === "toggleRvc"), "not pressed while it stops");
    rvcStillOn.setRvc({ on: false, pending: false });
    assert.deepEqual(rvcStillOn.calls.filter(call => call[0] === "toggleRvc"), [["toggleRvc"]]);
});
// The settings opened while text to speech or the voice changer still stopped: the preset's on is
// let go, as the settings pause the route presses.
test("a voice switch asked on while it stopped is not pressed once the settings opened", async () => {
    const tts = await setup({ tts: { on: false, pending: true }, voiceState: { ttsPending: null } });
    tts.runVrRouteAction({ preset: "nonverbal" });
    await tts.settled();
    tts.openSettings();
    tts.setTts({ on: false, pending: false });
    assert.ok(!tts.calls.some(call => call[0] === "toggleTts"));

    const rvc = await setup({ rvc: { on: false, pending: true }, voiceState: { directPending: null, directState: {} } });
    rvc.runVrRouteAction({ preset: "voice_changer" });
    await rvc.settled();
    assert.ok(!rvc.calls.some(call => call[0] === "toggleRvc"), "not pressed while it stops");
    rvc.openSettings();
    rvc.setRvc({ on: false, pending: false });
    assert.ok(!rvc.calls.some(call => call[0] === "toggleRvc"));
    // Without the settings, the voice changer is pressed once it stopped.
    const settled = await setup({ rvc: { on: false, pending: true }, voiceState: { directPending: null, directState: {} } });
    settled.runVrRouteAction({ preset: "voice_changer" });
    await settled.settled();
    settled.setRvc({ on: false, pending: false });
    assert.deepEqual(settled.calls.filter(call => call[0] === "toggleRvc"), [["toggleRvc"]]);
});
// The app began to update itself while text to speech or the voice changer still stopped: the
// preset's on is let go, as for the settings.
test("a voice switch asked on while it stopped is not pressed once the app began to update", async () => {
    const tts = await setup({ tts: { on: false, pending: true }, voiceState: { ttsPending: null } });
    tts.runVrRouteAction({ preset: "nonverbal" });
    await tts.settled();
    tts.startUpdate();
    tts.setTts({ on: false, pending: false });
    assert.ok(!tts.calls.some(call => call[0] === "toggleTts"));
    const rvc = await setup({ rvc: { on: false, pending: true }, voiceState: { directPending: null, directState: {} } });
    rvc.runVrRouteAction({ preset: "voice_changer" });
    await rvc.settled();
    rvc.startUpdate();
    rvc.setRvc({ on: false, pending: false });
    assert.ok(!rvc.calls.some(call => call[0] === "toggleRvc"));
});

// #1837 (decision 5 (a) of that PR): a volume of the route window is an event to the main window,
// which sends the setting as its own request, at once, also while the settings page pauses the
// routes. The panel reads the volumes from the routes the main window works out, which it does not
// while the app updates itself: a volume is not taken then.
test("a volume is sent as the main window's own request, also while the settings pause the routes, and not while the app updates", async () => {
    const view = await setup();
    assert.equal(view.runVrRouteAction({ volume: "tts", value: 200 }), true);
    assert.equal(view.runVrRouteAction({ volume: "rvc", value: 50 }, true), true, "paused by the settings page: still taken");
    view.startUpdate();
    assert.equal(view.runVrRouteAction({ volume: "rvc", value: 100 }), false, "while the app updates itself: not taken");
    await view.settled();
    assert.deepEqual(view.calls, [["request", "/set/data/tts_output_volume", 200], ["request", "/set/data/rvc_output_volume", 50]]);
    // Another step, or another output, is not taken.
    for (const payload of [{ volume: "tts", value: 150 }, { volume: "mic", value: 100 }, { volume: "tts", value: "100" }]) {
        assert.equal(view.runVrRouteAction(payload), false, JSON.stringify(payload));
    }
});
