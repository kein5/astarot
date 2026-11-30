import assert from "node:assert/strict";
import { test } from "vitest";
import { actionFor, companionReport, edgeAction, FEATURES, NO_TALK_AI, NO_VOICE, onCount, panelState, runAction, SWITCH_IDS, TALK_AI_ACTIONS, TURN_ACTIONS, turnAction, VOICE_ACTIONS, WHEEL_HINT_SEEN } from "./status.ts";
import { unchecked } from "../test/hookHarness.ts";

const t = (key: string) => `t:${key}`;
const off = { on: false, pending: false, blocked: false };

// #1352: the main window reports only what it works out itself; the shell adds the settings the
// panel and the hexagram show, and whether the core is ready, from the core.
test("the report holds only the six switches, the tray's words, Talk AI's flags and the stop and mute", () => {
    const report = companionReport({ mic: { state: "ok", data: true },
        translation: { state: "pending", data: false }, listening: { state: "ok", data: true },
        ocr: { state: "ok", data: false }, tts: { on: true, pending: false }, rvc: { on: false, pending: true }, t });
    assert.deepEqual(report, {
        mic: { on: true, pending: false, blocked: false, muted: false },
        translation: { on: false, pending: true, blocked: false },
        listening: { on: true, pending: false, blocked: false },
        ocr: off,
        tts: { on: true, pending: false, blocked: false },
        rvc: { on: false, pending: true, blocked: false },
        menu: { start: "t:companion.menu_start", stop: "t:companion.menu_stop", panel: "t:companion.menu_panel",
            main: "t:companion.menu_main", settings: "t:companion.menu_settings", quit: "t:companion.menu_quit", monitor: "t:companion.menu_monitor",
            primary: "t:companion.menu_monitor_primary", display: "t:companion.menu_monitor_display",
            missing: "t:companion.menu_monitor_missing", talk_ai_stop: "t:companion.menu_talk_ai_stop",
            // The top bar's own names (#1521).
            stop_speech: "t:voice_ui.topbar_stop", mute: "t:voice_ui.mute_row" },
        // No conversation: Talk AI says nothing is sent (#1501).
        talk_ai: NO_TALK_AI,
        // Not given: nothing to stop, and the mute not known (#1521).
        voice: NO_VOICE,
    });
    const voiced = companionReport({ mic: undefined, translation: undefined, stop: { offered: true, phase: "stopped" },
        mute: { known: true, muted: true, resumeBlocked: false }, t });
    assert.deepEqual(voiced.voice, { stop_offered: true, stop_phase: "stopped", mute_known: true, muted: true, resume_blocked: false });
});

test("a missing switch reads as off", () => {
    const report = companionReport({ mic: undefined, translation: { data: "yes" }, t });
    for (const feature of FEATURES) assert.deepEqual(report[feature], feature === "mic" ? { ...off, muted: false } : off, feature);
});

// #1529: only the microphone's switch says that it still recognizes while Mute is on.
test("Mic input is reported as muted when the main window says so, and no other switch is", () => {
    const report = companionReport({ mic: { state: "ok", data: true }, translation: { state: "ok", data: true }, micMuted: true, t });
    assert.deepEqual(report.mic, { on: true, pending: false, blocked: false, muted: true });
    assert.deepEqual(FEATURES.filter(feature => report[feature].muted === true), ["mic"]);
});

test("a switch whose main switch is greyed out is reported as such, the others as not (#562)", () => {
    const report = companionReport({ mic: { state: "ok", data: false }, translation: { state: "ok", data: false },
        tts: { on: false, pending: false }, blocked: { mic: true, tts: true }, t });
    assert.deepEqual(FEATURES.filter(feature => report[feature].blocked), ["mic", "tts"]);
});

// #1503: in use while any of the six switches is on; it said idle while the microphone was off.
test("the panel says starting until the backend is ready, then whether any switch is on", () => {
    assert.equal(panelState(null), "starting");
    // Test data: a state with only what the panel reads.
    const state = (ready: boolean, on: Partial<Record<(typeof FEATURES)[number], boolean>>) =>
        unchecked<Parameters<typeof panelState>[0]>({ ready, ...Object.fromEntries(FEATURES.map(feature => [feature, { on: on[feature] === true }])) });
    assert.equal(panelState(state(false, { mic: true })), "starting");
    assert.equal(panelState(state(true, { mic: true })), "active");
    assert.equal(panelState(state(true, { listening: true })), "active", "listening with the microphone off");
    assert.equal(panelState(state(true, { rvc: true, ocr: true })), "active");
    assert.equal(panelState(state(true, {})), "idle");
    assert.equal(onCount(state(true, { tts: true, rvc: true, ocr: true })), 3);
    assert.equal(onCount(null), 0);
});

test("each of the six switches has its action, and only those run", () => {
    const calls: string[] = [];
    const toggles = {
        toggleTranscriptionSend: () => calls.push("mic"), toggleTranslation: () => calls.push("translation"),
        toggleTranscriptionReceive: () => calls.push("listening"), toggleOcrCapture: () => calls.push("ocr"),
        toggleTts: () => calls.push("tts"), toggleRvc: () => calls.push("rvc"),
    };
    for (const feature of FEATURES) assert.equal(runAction(actionFor(feature), toggles), true, feature);
    assert.deepEqual(calls, [...FEATURES]);
    for (const action of ["open_main", "send_message", "toString", "__proto__", 1, null]) {
        assert.equal(runAction(action, toggles), false, String(action));
    }
    // The main page has not rendered its voice switches yet: nothing runs.
    assert.equal(runAction("toggle_tts", { ...toggles, toggleTts: null }), false);
    assert.deepEqual(calls, [...FEATURES]);
    // A switch the main window holds off is refused before its toggle runs.
    const asked: string[] = [];
    assert.equal(runAction("toggle_ocr", { ...toggles, refuse: feature => { asked.push(feature); return true; } }), false);
    assert.equal(runAction("toggle_mic", { ...toggles, refuse: () => false }), true);
    assert.deepEqual(asked, ["ocr"]);
    assert.deepEqual(calls, [...FEATURES, "mic"]);
    assert.deepEqual(Object.keys(SWITCH_IDS).sort(), [...FEATURES].sort());
});

test("the hexagram's common settings may ask for one of the four edges, and nothing else", () => {
    const edges: string[] = [];
    const toggles = { toggleTranscriptionSend: () => {}, toggleTranslation: () => {}, setEdge: (edge: string) => edges.push(edge) };
    for (const edge of ["right", "left", "top", "bottom"] as const) assert.equal(runAction(edgeAction(edge), toggles), true, edge);
    assert.deepEqual(edges, ["right", "left", "top", "bottom"]);
    assert.equal(runAction("edge_middle", toggles), false);
    assert.equal(runAction("edge_right", { ...toggles, setEdge: undefined }), false);
    assert.deepEqual(edges, ["right", "left", "top", "bottom"]);
});

// #536: the first time the hexagram comes out it tells that the wheel turns it, and asks the main
// window to keep that it has.
test("the hexagram's wheel hint, once told, is kept", () => {
    let kept = 0;
    const toggles = { toggleTranscriptionSend: () => {}, toggleTranslation: () => {}, setHinted: () => { kept += 1; } };
    assert.equal(runAction(WHEEL_HINT_SEEN, toggles), true);
    assert.equal(kept, 1);
    assert.equal(runAction(WHEEL_HINT_SEEN, { ...toggles, setHinted: undefined }), false);
});

// #1502: the hexagram asks the main window to keep how far it was turned, as 0 to 5 points.
test("how far the hexagram was turned is kept as 0 to 5 points", () => {
    const kept: number[] = [];
    const toggles = { toggleTranscriptionSend: () => {}, toggleTranslation: () => {}, setTurns: (turns: number) => kept.push(turns) };
    assert.deepEqual([-1, 0, 4, 6, 13].map(turnAction), ["turn_5", "turn_0", "turn_4", "turn_0", "turn_1"]);
    for (const action of TURN_ACTIONS) assert.equal(runAction(action, toggles), true, action);
    assert.deepEqual(kept, [0, 1, 2, 3, 4, 5]);
    assert.equal(runAction("turn_6", toggles), false);
    assert.equal(runAction("turn_1", { ...toggles, setTurns: undefined }), false);
});

test("a monitor chosen in the tray menu is saved by name, and an empty name means the primary one", () => {
    const monitors: string[] = [];
    const toggles = { toggleTranscriptionSend: () => {}, toggleTranslation: () => {}, setMonitor: (name: string) => monitors.push(name) };
    assert.equal(runAction("monitor:\\\\.\\DISPLAY2", toggles), true);
    assert.equal(runAction("monitor:", toggles), true);
    assert.deepEqual(monitors, ["\\\\.\\DISPLAY2", ""]);
    assert.equal(runAction("monitor:x", { ...toggles, setMonitor: undefined }), false);
});

// #445: a saved phrase is sent by the main window's sender; a slot it does not know is not asked for.
test("a saved phrase's slot asks the sender, and says whether something went out", () => {
    const asked: string[] = [];
    const sendSavedPhrase = (id: string) => { asked.push(id); return id === "saved_phrase_1"; };
    assert.equal(runAction("saved_phrase_1", { toggleTranscriptionSend() {}, toggleTranslation() {}, sendSavedPhrase }), true);
    assert.equal(runAction("saved_phrase_2", { toggleTranscriptionSend() {}, toggleTranslation() {}, sendSavedPhrase }), false);
    assert.equal(runAction("saved_phrase_9", { toggleTranscriptionSend() {}, toggleTranslation() {}, sendSavedPhrase }), false);
    assert.equal(runAction("saved_phrase_1", { toggleTranscriptionSend() {}, toggleTranslation() {} }), false, "no sender yet");
    assert.deepEqual(asked, ["saved_phrase_1", "saved_phrase_2"]);
});

// Talk AI's actions (#1501): each runs the session's own handler, and none runs without one. None
// starts a conversation: there is no such action.
test("Talk AI's actions run the session's handlers, and only those", () => {
    const ran: string[] = [];
    const talkAi = { talk_ai_stop: () => ran.push("stop"), talk_ai_interrupt: () => ran.push("interrupt"), talk_ai_end_turn: () => ran.push("end") };
    const toggles = { toggleTranscriptionSend: () => ran.push("mic"), toggleTranslation: () => ran.push("translation"), talkAi };
    for (const action of TALK_AI_ACTIONS) assert.equal(runAction(action, toggles), true, action);
    assert.deepEqual(ran, ["stop", "interrupt", "end"]);
    assert.equal(runAction("talk_ai_stop", { toggleTranscriptionSend: () => {}, toggleTranslation: () => {} }), false, "no handler");
    assert.equal(runAction("talk_ai_start", toggles), false);
    assert.deepEqual(ran, ["stop", "interrupt", "end"]);
});

// #1521: the panel and the tray menu press the top bar's Stop speech, Mute and Unmute through the
// main window's own presses, and nothing runs without one.
test("the stop and mute actions run the main window's presses, and only those", () => {
    const ran: string[] = [];
    const voice = { stop_speech: () => ran.push("stop"), mute: () => ran.push("mute"), unmute: () => ran.push("unmute") };
    const toggles = { toggleTranscriptionSend: () => ran.push("mic"), toggleTranslation: () => ran.push("translation"), voice };
    for (const action of VOICE_ACTIONS) assert.equal(runAction(action, toggles), true, action);
    assert.deepEqual(ran, ["stop", "mute", "unmute"]);
    assert.equal(runAction("mute", { toggleTranscriptionSend: () => {}, toggleTranslation: () => {} }), false, "no handler");
    assert.equal(runAction("toggle_mute", toggles), false);
    assert.deepEqual(ran, ["stop", "mute", "unmute"]);
});
