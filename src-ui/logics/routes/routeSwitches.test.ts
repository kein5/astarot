import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import {
    DEFAULT_CORE_ROUTES, INITIAL_VR_ROUTES, OUTPUT_VOLUMES, ROUTES, outputVolumeOf, ROUTE_IDS, ROUTE_PRESETS, ROUTE_PRESET_IDS, UNAVAILABLE_ROUTES,
    actionChanges, parseVrRouteAction, presetChanges, routeChanges, routeStates, stopAllChanges, vrRoutesOf,
} from "./routeSwitches.ts";
import type { InputSwitchId, RouteSources } from "./routeSwitches.ts";
import { USAGE_PRESET_IDS } from "../configs/usagePresets.ts";

const off = { on: false, pending: false }, on = { on: true, pending: false };
// Everything off, the core's route switches as they start, and the voice not speaking.
const sources = (over: Partial<RouteSources> = {}, switches: Partial<Record<InputSwitchId, { on: boolean; pending: boolean }>> = {}): RouteSources => ({
    translation: false,
    switches: { transcription_send: off, transcription_receive: off, ocr: off, tts: off, rvc: off, ...switches },
    sendToVrc: true, smallLog: false, largeLog: false,
    voice: { mode: "off", mic_mode: "off", conversion: "off", direct_policy: "suppress" },
    routes: DEFAULT_CORE_ROUTES, blocks: {}, volumes: { tts: 100, rvc: 100 },
    ...over,
});

// The nine routes of Issue #1077, in its order: five the user sends, four the user receives.
test("the routes are those of Issue #1077, in its order", () => {
    assert.deepEqual(ROUTE_IDS, ["voice_rvc", "voice_chatbox", "voice_tts", "chat_tts", "chat_chatbox",
        "others_voice_caption", "others_voice_tts", "others_chat_caption", "others_chat_tts"]);
    assert.deepEqual(ROUTES.map(route => route.side), ["send", "send", "send", "send", "send", "receive", "receive", "receive", "receive"]);
    // The shell takes the same routes and presets (src-tauri/src/vr_panel_state.rs).
    const shell = readFileSync(new URL("../../../src-tauri/src/vr_panel_state.rs", import.meta.url), "utf8");
    for (const id of [...ROUTE_IDS, ...ROUTE_PRESET_IDS]) assert.match(shell, new RegExp(`"${id}"`), id);
    // The presets are usage presets (#554), by their ids.
    assert.ok(ROUTE_PRESET_IDS.every(id => USAGE_PRESET_IDS.includes(id)));
});

// Each route is on only while its input and its output are, and takes the translation only while
// translation is on and the route's own switch says so.
test("a route is on while its input and its output are, and translates as its own switch says", () => {
    const states = routeStates(sources());
    // Typed chat to the chatbox has no input to turn on: it is on while sending to VRChat is.
    assert.deepEqual(ROUTE_IDS.filter(id => states[id].on), ["chat_chatbox"]);
    assert.ok(UNAVAILABLE_ROUTES.every(id => states[id].block === "unavailable"));

    const running = routeStates(sources({ translation: true, smallLog: true, largeLog: true,
        voice: { mode: "translated", mic_mode: "original", conversion: "on", direct_policy: "suppress" } },
    { transcription_send: on, transcription_receive: on, ocr: on, tts: on, rvc: on }));
    for (const id of ["voice_rvc", "voice_chatbox", "voice_tts", "chat_tts", "chat_chatbox", "others_voice_caption", "others_chat_caption"] as const) {
        assert.ok(running[id].on, id);
    }
    // The voice changer's translation needs the voice read aloud translated: here it is read as said.
    assert.deepEqual(["voice_rvc", "voice_chatbox", "voice_tts", "chat_tts"].map(id => running[id as "voice_rvc"].translate), [false, true, false, true]);
    const throughRvc = sources({ translation: true, voice: { mic_mode: "translated", conversion: "on" } }, { transcription_send: on, tts: on, rvc: on });
    assert.ok(routeStates(throughRvc).voice_rvc.translate);
    assert.ok(!routeStates({ ...throughRvc, switches: { ...throughRvc.switches, tts: off } }).voice_rvc.translate, "no speech, no translated voice");
    assert.ok(!running.others_voice_tts.on && !running.others_chat_tts.on, "the others are not read aloud");

    // The chatbox and the subtitles follow the core's switches.
    const gated = routeStates(sources({ translation: true, largeLog: true,
        routes: { ...DEFAULT_CORE_ROUTES, mic_chatbox: { on: false, translate: true }, ocr_caption: { on: true, translate: false } } },
    { transcription_send: on, ocr: on }));
    assert.ok(!gated.voice_chatbox.on);
    assert.deepEqual([gated.others_chat_caption.on, gated.others_chat_caption.translate], [true, false]);
    // Without translation, no route translates.
    assert.ok(!routeStates(sources({}, { transcription_send: on })).voice_chatbox.translate);
    // Sending to VRChat off turns both chatbox routes off.
    assert.ok(!routeStates(sources({ sendToVrc: false }, { transcription_send: on })).voice_chatbox.on);
    // A route whose input is off and cannot be turned on says why.
    assert.equal(routeStates(sources({ blocks: { transcription_send: "asr_models" } })).voice_chatbox.block, "asr_models");
    // A route whose input is changing says so.
    assert.ok(routeStates(sources({}, { transcription_send: { on: false, pending: true } })).voice_tts.pending);
});

// Turning a route on turns on its input and its output; off, only its output.
test("turning a route on turns its input on, and turning it off leaves the input", () => {
    // The route's own translation choice is kept: on and off write only its switch.
    // Sending to VRChat is shared: turned on for the voice, it does not start typed chat, which it
    // held off.
    assert.deepEqual(routeChanges(sources({ sendToVrc: false }), "voice_chatbox", "on", true), [
        { kind: "switch", id: "transcription_send", on: true },
        { kind: "route_switches", value: { mic_chatbox: { on: true }, chat_chatbox: { on: false } } },
        { kind: "toggle", endpoint: "send_message_to_vrc", on: true },
    ]);
    assert.deepEqual(routeChanges(sources({ sendToVrc: false }), "chat_chatbox", "on", true), [
        { kind: "route_switches", value: { chat_chatbox: { on: true }, mic_chatbox: { on: false } } },
        { kind: "toggle", endpoint: "send_message_to_vrc", on: true },
    ]);
    assert.deepEqual(routeChanges(sources({ translation: true }, { transcription_send: on }), "voice_chatbox", "on", false),
        [{ kind: "route_switches", value: { mic_chatbox: { on: false } } }]);
    // Text to speech of the voice: the mode, with the translation as translation is now.
    assert.deepEqual(routeChanges(sources({ translation: true }), "voice_tts", "on", true), [
        { kind: "switch", id: "transcription_send", on: true }, { kind: "switch", id: "tts", on: true },
        { kind: "voice_settings", value: { mic_mode: "translated" } },
    ]);
    assert.deepEqual(routeChanges(sources({ voice: { mode: "original" } }, { tts: on }), "chat_tts", "on", false),
        [{ kind: "voice_settings", value: { mode: "off" } }]);
    // The subtitles turn a log on only when none is.
    assert.deepEqual(routeChanges(sources(), "others_voice_caption", "on", true), [
        { kind: "switch", id: "transcription_receive", on: true },
        { kind: "route_switches", value: { speaker_caption: { on: true } } },
        { kind: "toggle", endpoint: "overlay_small_log", on: true },
    ]);
    assert.deepEqual(routeChanges(sources({ largeLog: true }), "others_chat_caption", "on", true), [
        { kind: "switch", id: "ocr", on: true }, { kind: "route_switches", value: { ocr_caption: { on: true } } },
    ]);
    // Text to speech of typed chat while translation is off reads the original.
    assert.deepEqual(routeChanges(sources(), "chat_tts", "on", true),
        [{ kind: "switch", id: "tts", on: true }, { kind: "voice_settings", value: { mode: "original" } }]);
    // The voice changer's route is its switch.
    assert.deepEqual(routeChanges(sources(), "voice_rvc", "on", true), [{ kind: "switch", id: "rvc", on: true }]);
    assert.deepEqual(routeChanges(sources({ voice: { conversion: "on" } }, { rvc: on }), "voice_rvc", "on", false),
        [{ kind: "switch", id: "rvc", on: false }, { kind: "voice_settings", value: { conversion: "off" } }]);
    // An input that is on but stopping ("stop all" just before) is asked on too: the main window
    // turns it on once the stop answers (setMainSwitch).
    const micChatboxOff = { ...DEFAULT_CORE_ROUTES, mic_chatbox: { on: false, translate: false } };
    assert.deepEqual(routeChanges(sources({ routes: micChatboxOff }, { transcription_send: { on: true, pending: true } }), "voice_chatbox", "on", true), [
        { kind: "switch", id: "transcription_send", on: true },
        { kind: "route_switches", value: { mic_chatbox: { on: true } } },
    ]);
    // A press that changes nothing, and a route that cannot be turned on, change nothing.
    assert.deepEqual(routeChanges(sources(), "voice_chatbox", "on", false), []);
    assert.deepEqual(routeChanges(sources(), "others_voice_tts", "on", true), []);
});

test("a route's translation switch turns translation on when it is off, and only that route takes it", () => {
    const voice = sources({}, { transcription_send: on });
    assert.deepEqual(routeChanges(voice, "voice_chatbox", "translate", true), [
        { kind: "switch", id: "translation", on: true }, { kind: "route_switches", value: { mic_chatbox: { translate: true } } },
    ]);
    assert.deepEqual(routeChanges(sources({ translation: true }, { transcription_send: on }), "voice_chatbox", "translate", false),
        [{ kind: "route_switches", value: { mic_chatbox: { translate: false } } }]);
    // Text to speech: the mode of a route that is on; one that is off waits for its switch.
    assert.deepEqual(routeChanges(sources({ translation: true, voice: { mode: "original" } }, { tts: on }), "chat_tts", "translate", true),
        [{ kind: "voice_settings", value: { mode: "translated" } }]);
    assert.deepEqual(routeChanges(sources({ translation: true }), "chat_tts", "translate", true), []);
    // Translated speech through the conversion (ADR-007): the voice is recognized and read aloud
    // translated, so their switches go on too, and mixing gives way, as on the text to speech page.
    assert.deepEqual(routeChanges(sources({ translation: true, voice: { direct_policy: "mix" } }, { rvc: on }), "voice_rvc", "translate", true), [
        { kind: "switch", id: "transcription_send", on: true }, { kind: "switch", id: "tts", on: true },
        { kind: "voice_settings", value: { conversion: "on", mic_mode: "translated", direct_policy: "suppress" } },
    ]);
    assert.deepEqual(routeChanges(sources({ translation: true, voice: { conversion: "on", mic_mode: "translated" } },
        { rvc: on, transcription_send: on, tts: on }), "voice_rvc", "translate", false), [{ kind: "voice_settings", value: { conversion: "off" } }]);
});

// #1077: a preset turns the routes as its usage preset uses them, and every input to what they need.
test("a preset turns its routes on, the others off, and every input to what they need", () => {
    const running = sources({ translation: false, voice: { mode: "original", mic_mode: "original", conversion: "off" } },
        { transcription_send: on, tts: on, rvc: on });
    const changes = presetChanges(running, "translation");
    // A preset says each listed route's translation. A route the core keeps a switch of is written
    // though it shows as already so: a change of it may still be on its way.
    assert.deepEqual(changes, [
        { kind: "switch", id: "translation", on: true },
        { kind: "route_switches", value: { mic_chatbox: { on: true, translate: true } } },
        { kind: "voice_settings", value: { mic_mode: "off" } },
        { kind: "voice_settings", value: { mode: "off" } },
        { kind: "route_switches", value: { speaker_caption: { on: true, translate: true } } },
        { kind: "toggle", endpoint: "overlay_small_log", on: true },
        { kind: "route_switches", value: { ocr_caption: { on: true, translate: true } } },
        { kind: "toggle", endpoint: "overlay_large_log", on: true },
        { kind: "switch", id: "transcription_receive", on: true },
        { kind: "switch", id: "ocr", on: true },
        { kind: "switch", id: "tts", on: false },
        { kind: "switch", id: "rvc", on: false },
    ]);
    assert.deepEqual(presetChanges(sources(), "voice_changer"), [{ kind: "switch", id: "rvc", on: true }]);
    // An input the preset uses is asked on while "stop all" still stops it (on, and changing): the
    // main window turns it on once the stop answers (setMainSwitch, mainAnswers.test.ts).
    assert.deepEqual(presetChanges(sources({ largeLog: true }, { transcription_receive: { on: true, pending: true }, ocr: on }), "accessibility")
        .filter(change => change.kind === "switch"), [{ kind: "switch", id: "transcription_receive", on: true }]);
    // An input the preset does not use is turned off while it starts too.
    assert.deepEqual(presetChanges(sources({}, { rvc: on, transcription_send: { on: false, pending: true } }), "voice_changer"),
        [{ kind: "switch", id: "transcription_send", on: false }]);
    // A preset writes its routes' own translation choice even while translation is off as a whole:
    // a subtitle route saved as translated would otherwise translate once translation is on.
    const savedTranslated = sources({ largeLog: true }, { transcription_receive: on, ocr: on });
    assert.deepEqual(presetChanges(savedTranslated, "accessibility"), [
        { kind: "route_switches", value: { speaker_caption: { on: true, translate: false } } },
        { kind: "route_switches", value: { ocr_caption: { on: true, translate: false } } },
    ]);
    assert.deepEqual(presetChanges(sources(), "all"), [], "only the presets the panel offers");
    // The routes as a preset turns them mark that preset.
    const translated = sources({ translation: true, smallLog: true, largeLog: true }, { transcription_send: on, transcription_receive: on, ocr: on });
    assert.equal(vrRoutesOf(translated).preset, "translation");
    assert.equal(vrRoutesOf(sources({}, { rvc: on })).preset, "voice_changer");
    assert.equal(vrRoutesOf(sources()).preset, null);
    assert.ok(ROUTE_PRESETS.every(preset => Object.keys(preset.routes).every(id => !UNAVAILABLE_ROUTES.includes(id as "others_voice_tts"))));
});

// #1077: "stop all" stops speech at once and turns every input off, translation and the routes' own
// switches staying as they are.
test("stop all stops speech and turns every input off", () => {
    const running = sources({ translation: true }, { transcription_send: on, transcription_receive: { on: false, pending: true }, tts: on, rvc: on });
    assert.deepEqual(stopAllChanges(running), [
        { kind: "stop_voice" },
        { kind: "switch", id: "transcription_send", on: false },
        { kind: "switch", id: "transcription_receive", on: false },
        { kind: "switch", id: "tts", on: false },
        { kind: "switch", id: "rvc", on: false },
    ]);
    assert.ok(vrRoutesOf(running).running);
    assert.deepEqual(stopAllChanges(sources()), [{ kind: "stop_voice" }]);
    assert.ok(!vrRoutesOf(sources()).running);
});

// The panel's presses, only in their shapes (the shell checks the same: vr_panel_state.rs).
test("only a route's press, a preset or stop all is taken from the panel", () => {
    assert.deepEqual(parseVrRouteAction({ route: "chat_tts", part: "translate", value: false }), { route: "chat_tts", part: "translate", value: false });
    assert.deepEqual(parseVrRouteAction({ preset: "nonverbal" }), { preset: "nonverbal" });
    assert.deepEqual(parseVrRouteAction({ stop_all: true }), { stop_all: true });
    for (const bad of [null, "stop_all", [], { stop_all: false }, { preset: "all" }, { route: "voice", part: "on", value: true },
        { route: "chat_tts", part: "on", value: 1 }, { route: "chat_tts", part: "on", value: true, extra: 1 }]) {
        assert.equal(parseVrRouteAction(bad), null, JSON.stringify(bad));
    }
    assert.deepEqual(actionChanges(sources(), { stop_all: true }), [{ kind: "stop_voice" }]);
});

// #1837: the output volumes the route window sets, small, medium and large, as the core takes them.
test("the route window offers the output volumes at the core's three steps, and shows the saved ones", () => {
    assert.deepEqual([...OUTPUT_VOLUMES], [50, 100, 200]);
    for (const value of [50, 100, 200]) assert.equal(outputVolumeOf(value), value);
    // A value not known yet, or off the steps, reads as 100, as the core loads it.
    for (const value of [undefined, null, 150, "200", 0]) assert.equal(outputVolumeOf(value), 100, String(value));
    assert.deepEqual(vrRoutesOf(sources({ volumes: { tts: 200, rvc: 50 } })).volumes, { tts: 200, rvc: 50 });
    assert.deepEqual(INITIAL_VR_ROUTES.volumes, { tts: 100, rvc: 100 });
    for (const volume of ["tts", "rvc"]) {
        for (const value of [50, 100, 200]) assert.deepEqual(parseVrRouteAction({ volume, value }), { volume, value });
    }
    for (const payload of [{ volume: "tts", value: 150 }, { volume: "tts", value: "100" }, { volume: "mic", value: 100 }, { volume: "tts" },
        { volume: "tts", value: 100, preset: "translation" }]) assert.equal(parseVrRouteAction(payload), null, JSON.stringify(payload));
    assert.deepEqual(actionChanges(sources(), { volume: "rvc", value: 200 }), [{ kind: "output_volume", id: "rvc", value: 200 }]);
});
