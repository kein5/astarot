import assert from "node:assert/strict";
import { afterEach, beforeEach, test, vi } from "vitest";
import type { Atom } from "jotai";
import { hooks, unchecked } from "../test/hookHarness.ts";
import { loadVoiceControls } from "../test/voiceControlsHarness.ts";
import * as rvcStartOptions from "./rvcStartOptions.ts";

// #1329: the text to speech and voice changer switches, the stop and the mute are worked out and
// pressed in the logic, from the voice domains as the core reports them, for every view alike.
beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

// The engine's child process, only there: the presses check that one runs, nothing more.
const RUNNING = {};

async function setup(switchBlocks?: Record<string, { reason: string; action: string | null }>) {
    const runtime = hooks(), sent: [string, unknown][] = [], said: string[] = [];
    const session: { backend_subprocess: object | null; backend_stopped?: boolean } = { backend_subprocess: RUNNING };
    const loaded = await loadVoiceControls(runtime, { sessionRegistry: session,
        send: (endpoint, data) => { sent.push([endpoint, data]); }, notices: message => { said.push(message); },
        // Only one code has a sentence of its own here.
        exists: key => key === "voice_ui.errors.rvc_model_missing", switchBlocks });
    const read = <T>(target: Atom<T>): T => runtime.store.get(target);
    return { runtime, sent, said, session, read, ...loaded };
}
type Setup = Awaited<ReturnType<typeof setup>>;

// The direct voice state and settings with which RVC can start on the managed route.
const readyForRvc = (s: Setup) => {
    s.voice.set("settings", { routing: "managed" });
    s.voice.set("directState", { observation_id: "1", settings: { mode: "converted", engine: "rvc", rvc_runtime: "runtime", rvc_model: "model.onnx" } });
    s.voice.set("directSources", { sources: [{ id: { cookie: 1, serial: 2, name: "mic", media_class: "Audio/Source" }, label: "Mic" }], error: null });
    s.voice.set("selectedSource", JSON.stringify([1, 2, "mic", "Audio/Source"]));
};

test("the text to speech switch is on, waiting or unknown as the core reports it", async () => {
    const s = await setup();
    assert.deepEqual(s.read(s.controls.ttsSwitchAtom), { on: false, pending: false, known: false, serverStage: null });
    s.voice.set("status", { tts_generation: 3, tts_enabled: true });
    assert.deepEqual(s.read(s.controls.ttsSwitchAtom), { on: true, pending: false, known: true, serverStage: null });
    // Turning off: the core is stopping the speech.
    s.voice.set("status", { tts_generation: 3, tts_enabled: true, tts_stopping: true });
    assert.equal(s.read(s.controls.ttsSwitchAtom).pending, true);
    // Turning on: an ON waits, and its bundled server is starting, as far as the core says (#1393).
    s.voice.set("status", { tts_generation: 3, tts_server_starting: true, tts_server_stage: "loading" });
    s.voice.set("ttsPending", { intent: true, generation: 3 });
    assert.deepEqual(s.read(s.controls.ttsSwitchAtom), { on: false, pending: true, known: true, serverStage: "loading" });
    for (const stage of ["launching", "connecting"]) {
        s.voice.set("status", { tts_generation: 3, tts_server_starting: true, tts_server_stage: stage });
        assert.equal(s.read(s.controls.ttsSwitchAtom).serverStage, stage);
    }
    // A stage the core does not name, or none, is the first.
    for (const stage of [undefined, null, "warming"]) {
        s.voice.set("status", { tts_generation: 3, tts_server_starting: true, tts_server_stage: stage });
        assert.equal(s.read(s.controls.ttsSwitchAtom).serverStage, "launching", String(stage));
    }
    // An OFF on its way says nothing of a server starting, nor an ON whose server is not starting.
    s.voice.set("ttsPending", { intent: false, generation: 3 });
    assert.equal(s.read(s.controls.ttsSwitchAtom).serverStage, null);
    s.voice.set("ttsPending", { intent: true, generation: 3 });
    s.voice.set("status", { tts_generation: 3, tts_server_starting: false, tts_server_stage: "loading" });
    assert.equal(s.read(s.controls.ttsSwitchAtom).serverStage, null);
});

test("the voice changer switch is on only while direct voice converts with RVC", async () => {
    const s = await setup();
    s.voice.set("directState", { observation_id: "1", requested: true });
    // Another producer has the input (passthrough or another engine): not the voice changer's.
    s.voice.set("directOwner", "passthrough");
    assert.deepEqual(s.read(s.controls.rvcSwitchAtom), { on: false, pending: false, known: true, serverStage: null });
    s.voice.set("directOwner", "rvc");
    assert.deepEqual(s.read(s.controls.rvcSwitchAtom), { on: true, pending: false, known: true, serverStage: null });
    for (const waiting of [{ pending: true }, { stopping: true }]) {
        s.voice.set("directState", { observation_id: "1", ...waiting });
        assert.equal(s.read(s.controls.rvcSwitchAtom).pending, true, JSON.stringify(waiting));
    }
    s.voice.set("directState", { observation_id: "1" });
    s.voice.set("directPending", { intent: true, generation: 0 });
    assert.equal(s.read(s.controls.rvcSwitchAtom).pending, true);
    s.voice.set("directState", {});
    assert.equal(s.read(s.controls.rvcSwitchAtom).known, false);
});

test("a poll that changes nothing the switches show keeps the same state, so nothing is drawn or reported again", async () => {
    const s = await setup();
    s.voice.set("status", { tts_generation: 3, tts_enabled: true, queued: 0, observation_id: "1" });
    const tts = s.read(s.controls.ttsSwitchAtom), stop = s.read(s.controls.voiceStopAtom), vr = s.read(s.controls.vrVoiceControlsAtom);
    s.voice.set("status", { tts_generation: 3, tts_enabled: true, queued: 0, observation_id: "2" });
    assert.equal(s.read(s.controls.ttsSwitchAtom), tts);
    assert.equal(s.read(s.controls.voiceStopAtom), stop);
    assert.equal(s.read(s.controls.vrVoiceControlsAtom), vr);
    // The launcher shows no server starting: that change reaches the switch, not the launcher.
    s.voice.set("ttsPending", { intent: true, generation: 3 });
    const waiting = s.read(s.controls.vrVoiceControlsAtom);
    s.voice.set("status", { tts_generation: 3, tts_enabled: true, queued: 0, observation_id: "3", tts_server_starting: true });
    assert.equal(s.read(s.controls.ttsSwitchAtom).serverStage, "launching");
    assert.equal(s.read(s.controls.vrVoiceControlsAtom), waiting);
    s.voice.set("ttsPending", null);
    s.voice.set("status", { tts_generation: 4, tts_enabled: false, queued: 0, observation_id: "4" });
    assert.notEqual(s.read(s.controls.ttsSwitchAtom), tts);
    assert.deepEqual(s.read(s.controls.vrVoiceControlsAtom), { tts: { on: false, pending: false }, stop: { offered: false, phase: "idle" } });
});

test("a press of the text to speech switch reads the state of the moment, whoever presses it", async () => {
    const s = await setup();
    s.voice.set("status", { tts_generation: 4 });
    s.controls.voiceControls.toggleTts();
    assert.deepEqual(s.sent.at(-1), ["/run/enable_tts", { generation: 4 }]);
    // A second press before any answer cancels the ON on its way; no render comes between them.
    s.controls.voiceControls.toggleTts();
    assert.deepEqual(s.sent.at(-1), ["/run/disable_tts", undefined]);
    // An OFF on its way takes no other press.
    const before = s.sent.length;
    s.controls.voiceControls.toggleTts();
    assert.equal(s.sent.length, before);
    // The switch came on: the next press turns it off.
    s.voice.set("ttsPending", null);
    s.voice.set("status", { tts_generation: 5, tts_enabled: true });
    s.controls.voiceControls.toggleTts();
    assert.deepEqual(s.sent.at(-1), ["/run/disable_tts", undefined]);
    // Without a generation the state is unknown: the press says so and sends nothing.
    s.voice.set("ttsPending", null);
    s.voice.set("status", {});
    const sent = s.sent.length;
    s.controls.voiceControls.toggleTts();
    assert.equal(s.sent.length, sent);
    assert.equal(s.said.at(-1), 'voice_ui.state_unknown · voice_ui.check_settings:{"page":"main_page.tts"}');
});

test("the voice changer starts with the saved RVC settings only when its route, input and model are ready", async () => {
    const s = await setup();
    readyForRvc(s);
    s.controls.voiceControls.toggleRvc();
    assert.deepEqual(s.sent.at(-1), ["/run/start_direct_voice", { source: { cookie: 1, serial: 2, name: "mic", media_class: "Audio/Source" },
        mode: "converted", options: rvcStartOptions.rvcStartOptions({ rvc_runtime: "runtime", rvc_model: "model.onnx" }) }]);
    // Its start is on its way: a fresh press cancels it.
    s.controls.voiceControls.toggleRvc();
    assert.deepEqual(s.sent.at(-1), ["/run/stop_direct_voice", undefined]);
    // The voice changer had the input before and nothing runs now: a press starts it again.
    const after = await setup();
    readyForRvc(after);
    after.voice.set("directOwner", "rvc");
    after.controls.voiceControls.toggleRvc();
    assert.equal(after.sent.at(-1)?.[0], "/run/start_direct_voice");
    // On, or starting in the core: a press stops it.
    for (const running of [{ requested: true }, { pending: true }]) {
        const again = await setup();
        readyForRvc(again);
        again.voice.set("directOwner", "rvc");
        again.voice.set("directState", value => ({ ...value, ...running }));
        again.controls.voiceControls.toggleRvc();
        assert.deepEqual(again.sent, [["/run/stop_direct_voice", undefined]], JSON.stringify(running));
    }

    // Not ready: the press says what to set and sends nothing.
    const notReady: readonly (readonly [(t: Setup) => void, string])[] = [
        [t => t.voice.set("settings", { routing: "external" }), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directState", value => ({ ...value, output_route: "device" })), "voice_ui.rvc_not_ready_device"],
        [t => t.voice.set("directState", value => ({ ...value, observation_id: null })), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directSources", value => ({ ...value, error: "list_failed" })), "voice_ui.rvc_not_ready"],
        // The core's answers are not checked: a list without its inputs, a state without its settings.
        // Test data of the wrong shape on purpose: a list without its inputs.
        [t => t.voice.set("directSources", unchecked({ error: null })), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directState", value => ({ ...value, settings: null })), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("selectedSource", "elsewhere"), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directState", value => ({ ...value, settings: { mode: "converted", engine: "seedvc", rvc_runtime: "runtime", rvc_model: "m" } })), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directState", value => ({ ...value, settings: { mode: "passthrough", engine: "rvc", rvc_runtime: "runtime", rvc_model: "m" } })), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directState", value => ({ ...value, settings: { mode: "converted", engine: "rvc", rvc_model: "m" } })), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directState", value => ({ ...value, settings: { mode: "converted", engine: "rvc", rvc_runtime: "runtime" } })), "voice_ui.rvc_not_ready"],
        [t => t.voice.set("directDraftBlocked", true), "voice_ui.save_direct_first"],
    ];
    for (const [change, sentence] of notReady) {
        const again = await setup();
        readyForRvc(again);
        change(again);
        again.controls.voiceControls.toggleRvc();
        assert.deepEqual(again.sent, [], sentence);
        assert.deepEqual(again.said, [`${sentence} · voice_ui.check_settings:{"page":"main_page.rvc"}`]);
    }
});

test("the voice changer does not take an input busy with another start or stop", async () => {
    const s = await setup();
    readyForRvc(s);
    s.voice.set("directOwner", "passthrough");
    s.voice.set("directState", value => ({ ...value, requested: true }));
    s.controls.voiceControls.toggleRvc();
    assert.deepEqual(s.sent, []);
    assert.equal(s.said.at(-1), 'voice_ui.input_conflict · voice_ui.check_settings:{"page":"main_page.rvc"}');
    // Its own stop on its way takes no other press.
    s.voice.set("directOwner", "rvc");
    s.voice.set("directPending", { intent: false, generation: 0 });
    s.controls.voiceControls.toggleRvc();
    assert.deepEqual(s.sent, []);
});

test("no switch is pressed while the engine is not running", async () => {
    const s = await setup();
    s.voice.set("status", { tts_generation: 1 });
    readyForRvc(s);
    for (const session of [{ backend_subprocess: null }, { backend_subprocess: RUNNING, backend_stopped: true }]) {
        Object.assign(s.session, session);
        s.controls.voiceControls.toggleTts();
        s.controls.voiceControls.toggleRvc();
        assert.equal(s.controls.runVrVoiceAction("toggle_tts"), true);
    }
    assert.deepEqual(s.sent, []);
    assert.deepEqual(s.said, []);
});

test("the stop is offered while something it stops runs, and takes no press while one waits", async () => {
    const s = await setup();
    assert.deepEqual(s.read(s.controls.voiceStopAtom), { offered: false, phase: "idle" });
    s.controls.voiceControls.pressStop();
    assert.deepEqual(s.sent, [], "nothing to stop, nothing sent");
    for (const [running, undo] of [
        [() => s.voice.set("status", { active: true }), () => s.voice.set("status", {})],
        [() => s.voice.set("status", { queued: 2 }), () => s.voice.set("status", {})],
        [() => s.audition.set("audition", value => ({ ...value, phase: "playing" })), () => s.audition.reset()],
        [() => s.mic.set("check", value => ({ ...value, phase: "running" })), () => s.mic.reset(["check"])],
    ] as const) {
        running();
        assert.equal(s.read(s.controls.voiceStopAtom).offered, true);
        undo();
        assert.equal(s.read(s.controls.voiceStopAtom).offered, false);
    }
    s.voice.set("status", { active: true });
    s.controls.voiceControls.pressStop();
    assert.deepEqual(s.sent, [["/run/stop_voice", undefined]]);
    assert.deepEqual(s.read(s.controls.voiceStopAtom), { offered: true, phase: "stopping" });
    s.controls.voiceControls.pressStop();
    assert.equal(s.sent.length, 1, "a second press while the first waits sends nothing");
    // Answered: offered while it says "stopped", though nothing runs any more.
    s.voice.set("status", {});
    s.stop.set("stop", { phase: "stopped", press: 1 });
    assert.deepEqual(s.read(s.controls.voiceStopAtom), { offered: true, phase: "stopped" });
    assert.deepEqual(s.read(s.controls.vrVoiceControlsAtom).stop, { offered: true, phase: "stopped" });
    s.voice.set("status", { active: true });
    s.controls.voiceControls.pressStop();
    assert.equal(s.sent.length, 1, "no press while it says stopped");
});

test("mute toggles as the core reports it, and resume waits for the route to be ready", async () => {
    const s = await setup();
    // No reported state: a plain mute action.
    assert.deepEqual(s.read(s.controls.voiceMuteAtom), { known: false, muted: false, resumeBlocked: false });
    s.controls.voiceControls.toggleMute();
    assert.deepEqual(s.sent.at(-1), ["/run/mute_voice", undefined]);
    s.voice.set("route", { phase: "muted", requested_muted: true, ready: true, pending: false });
    assert.deepEqual(s.read(s.controls.voiceMuteAtom), { known: true, muted: true, resumeBlocked: false });
    s.controls.voiceControls.toggleMute();
    assert.deepEqual(s.sent.at(-1), ["/run/resume_voice", undefined]);
    for (const route of [{ phase: "unavailable", requested_muted: true, ready: false, pending: false }, { phase: "confirming", requested_muted: true, ready: true, pending: true }]) {
        s.voice.set("route", route);
        assert.equal(s.read(s.controls.voiceMuteAtom).resumeBlocked, true);
        const before = s.sent.length;
        s.controls.voiceControls.toggleMute();
        assert.equal(s.sent.length, before, JSON.stringify(route));
    }
    s.voice.set("route", { phase: "confirming", requested_muted: false, ready: false });
    s.controls.voiceControls.toggleMute();
    assert.deepEqual(s.sent.at(-1), ["/run/mute_voice", undefined], "muting never waits");
});

// #1521: the tray's Mute and Unmute each ask only for their own change: a menu or a panel drawn
// before the route changed does not undo it.
test("the tray's mute only mutes and its unmute only unmutes, as the core reports the route now", async () => {
    const s = await setup();
    s.controls.voiceControls.pressUnmute();
    assert.equal(s.sent.length, 0, "not muted: nothing to unmute");
    s.controls.voiceControls.pressMute();
    assert.deepEqual(s.sent.at(-1), ["/run/mute_voice", undefined], "no reported state: a plain mute");
    s.voice.set("route", { phase: "muted", requested_muted: true, ready: true, pending: false });
    s.controls.voiceControls.pressMute();
    assert.equal(s.sent.length, 1, "already muted: mute asks nothing");
    s.controls.voiceControls.pressUnmute();
    assert.deepEqual(s.sent.at(-1), ["/run/resume_voice", undefined]);
    s.voice.set("route", { phase: "unavailable", requested_muted: true, ready: false, pending: false });
    s.controls.voiceControls.pressUnmute();
    assert.equal(s.sent.length, 2, "unmuting waits for the route to be ready, as the button does");
    s.voice.set("route", { phase: "open", requested_muted: false, ready: true, pending: false });
    s.controls.voiceControls.pressMute();
    assert.deepEqual(s.sent.at(-1), ["/run/mute_voice", undefined]);
});

test("the VR panel's launcher presses the same switch and stop, and nothing else", async () => {
    const s = await setup();
    s.voice.set("status", { tts_generation: 2, active: true });
    assert.equal(s.controls.runVrVoiceAction("toggle_tts"), true);
    assert.deepEqual(s.sent.at(-1), ["/run/enable_tts", { generation: 2 }]);
    assert.equal(s.controls.runVrVoiceAction("stop"), true);
    assert.deepEqual(s.sent.at(-1), ["/run/stop_voice", undefined]);
    const before = s.sent.length;
    for (const other of ["toggle_rvc", "toggle_mute", "", null, { action: "stop" }]) assert.equal(s.controls.runVrVoiceAction(other), false);
    assert.equal(s.sent.length, before);
});

// #1971: the main window holds a start the VR panel asks for while safe mode holds text to speech,
// also before the panel shows it; a stop, or taking back a start on its way, still goes through.
test("a start of text to speech from the VR panel is held while safe mode holds it", async () => {
    const s = await setup({ tts: { reason: "resource_budget", action: "advanced_settings" } });
    s.voice.set("status", { tts_generation: 2, active: true });
    assert.equal(s.controls.runVrVoiceAction("toggle_tts"), true);
    assert.deepEqual(s.sent, []);
    assert.deepEqual(s.said, ["main_page.tts: main_page.switch_blocked.resource_budget"]);
    s.voice.set("status", { tts_generation: 2, tts_enabled: true, active: true });
    assert.equal(s.controls.runVrVoiceAction("toggle_tts"), true);
    assert.deepEqual(s.sent.at(-1), ["/run/disable_tts", undefined], "on: the press turns it off");
    // A start on its way is taken back by the press.
    const starting = await setup({ tts: { reason: "resource_budget", action: "advanced_settings" } });
    starting.voice.set("status", { tts_generation: 2, active: true });
    starting.voice.set("ttsPending", { intent: true, generation: 2 });
    starting.controls.runVrVoiceAction("toggle_tts");
    assert.deepEqual(starting.sent.at(-1), ["/run/disable_tts", undefined], "starting: the press takes it back");
    // Another reason is the core's to refuse: the press goes through.
    const other = await setup({ tts: { reason: "tts_model", action: "tts_models" } });
    other.voice.set("status", { tts_generation: 2, active: true });
    other.controls.runVrVoiceAction("toggle_tts");
    assert.deepEqual(other.sent.at(-1), ["/run/enable_tts", { generation: 2 }]);
});

test("a switch's refusal is said once when it comes, wherever the switch was pressed", async () => {
    const s = await setup();
    // An error from before the watch began is not said again.
    s.voice.set("ttsError", "tts_old");
    const stop = s.controls.watchVoiceSwitchErrors();
    assert.deepEqual(s.said, []);
    s.voice.set("ttsError", "tts_model_missing");
    s.voice.set("ttsError", "tts_model_missing");
    s.voice.set("directError", "rvc_model_invalid");
    assert.deepEqual(s.said, ['tts_model_missing · voice_ui.check_settings:{"page":"main_page.tts"}',
        'rvc_model_invalid · voice_ui.check_settings:{"page":"main_page.rvc"}']);
    // A known code is said in its own words.
    s.voice.set("directError", "rvc_model_missing");
    assert.equal(s.said.at(-1), "voice_ui.errors.rvc_model_missing");
    // Direct voice's own error counts while the voice changer has the input.
    s.voice.set("directState", { error: "worker_crashed" });
    assert.equal(s.said.length, 3);
    s.voice.set("directOwner", "rvc");
    assert.equal(s.said.at(-1), 'worker_crashed · voice_ui.check_settings:{"page":"main_page.rvc"}');
    // The engine is gone while it runs: said. After the engine stopped, its own notice says so.
    s.voice.set("ttsError", "backend_unavailable");
    assert.equal(s.said.at(-1), 'backend_unavailable · voice_ui.check_settings:{"page":"main_page.tts"}');
    s.voice.set("ttsError", null);
    s.session.backend_subprocess = null;
    s.voice.set("ttsError", "backend_unavailable");
    assert.equal(s.said.length, 5);
    // Another refusal is still said.
    s.voice.set("ttsError", "tts_model_missing");
    assert.equal(s.said.length, 6);
    stop();
    s.session.backend_subprocess = RUNNING;
    s.voice.set("ttsError", "tts_engine_failed");
    assert.equal(s.said.length, 6, "no longer watching");
});

test("the hook gives the views the same state and presses", async () => {
    const s = await setup();
    s.voice.set("status", { tts_generation: 1, tts_enabled: true });
    const drawn = s.runtime.render(s.controls.useVoiceControls);
    assert.equal(drawn.tts, s.read(s.controls.ttsSwitchAtom));
    assert.equal(drawn.rvc, s.read(s.controls.rvcSwitchAtom));
    assert.equal(drawn.stop, s.read(s.controls.voiceStopAtom));
    assert.equal(drawn.mute, s.read(s.controls.voiceMuteAtom));
    for (const name of ["toggleTts", "toggleRvc", "pressStop", "toggleMute", "pressMute", "pressUnmute"] as const) assert.equal(drawn[name], s.controls.voiceControls[name]);
    assert.ok(Object.isFrozen(s.controls.voiceControls), "nothing puts handlers in it");
});
