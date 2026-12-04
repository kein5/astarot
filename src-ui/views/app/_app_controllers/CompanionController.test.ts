import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, stubGlobals, windowState } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import * as status from "../../../logics/companion/status.ts";
import * as switchBlocks from "../../../logics/main/switchBlocks.ts";
import { savedPhraseActions } from "../../../logics/savedPhrases/savedPhrases.ts";
import type { CompanionReport } from "../../../logics/companion/status.ts";
import * as talkAi from "../../../logics/talk_ai/talkAi.ts";
import { mainSwitchesStandIn } from "../../../logics/test/mainSwitches.ts";
import { FEATURE_SWITCHES } from "../../../logics/catalog/index.ts";

// Each main switch's tray companion name (the catalog's companion), as the presses are noted.
const COMPANION_OF: Readonly<Record<string, string>> = Object.fromEntries(FEATURE_SWITCHES.map(feature => [feature.id, feature.companion]));

// What the controller hands the native commands it calls.
interface InvokeArgs {
    enabled?: boolean;
    report?: CompanionReport;
}
// The switches, requests and settings the controller reads, and what it saved.
interface State {
    on: boolean;
    ready: boolean;
    mic: { state: string; data: boolean };
    request: { endpoint: string; mode: string } | null;
    setup: { resume: boolean; weightType: string | null } | null;
    blocks: Record<string, { reason: string; action: string }>;
    notice: { status: string; is_open: boolean } | null;
    startup: string;
    queue: string[];
    quits: number;
    edgeSaved: unknown[];
    monitorSaved: unknown[];
    hintedSaved: unknown[];
    rotationSaved: unknown[];
    tray: boolean;
    // What the core last said of Talk AI (#1501), and what the tray and the panel asked of it.
    talk: unknown;
    talkAsked: string[];
    // The text to speech and voice changer switches as the logic works them out (useVoiceControls.ts),
    // and the top bar's stop and mute (#1521), whose mute Mic input's switch also tells (#1529).
    voice: Record<"tts" | "rvc", { on: boolean; pending: boolean; known: boolean; serverStage: string | null }>
        & { stop?: { offered: boolean; phase: string }; mute: { known: boolean; muted: boolean; resumeBlocked: boolean } };
}

interface CompanionSetup {
    on?: boolean;
    // A command that fails: the error it throws, or null.
    fail?: (command: string) => unknown;
    // Tauri refuses every listener.
    listenFails?: boolean;
    // The main window's document, for a run in the app; none outside it.
    document?: unknown;
}

async function setup(context: TestContext, { on = false, fail = () => null, listenFails = false, document }: CompanionSetup = {}) {
    const runtime = hooks(), calls: [string, InvokeArgs | undefined][] = [], listeners = new Map<string, () => unknown>(),
        toggles: string[] = [], notices: [string, unknown][] = [];
    const state: State = { on, ready: false, mic: { state: "ok", data: false }, request: null, setup: null, blocks: {}, notice: null,
        startup: "running", queue: [], quits: 0, edgeSaved: [], monitorSaved: [], hintedSaved: [], rotationSaved: [],
        // Whether the app has a tray icon to put the main window away in.
        tray: true, talk: null, talkAsked: [],
        voice: { tts: { on: false, pending: false, known: true, serverStage: null }, rvc: { on: false, pending: false, known: true, serverStage: null },
            // Not known yet, as at the start.
            mute: { known: false, muted: false, resumeBlocked: false } } };
    const store: { companion_hide?: () => Promise<void> } = {};
    const invoke = async (command: string, args?: InvokeArgs) => {
        calls.push([command, args]);
        const failure = fail(command);
        if (failure) throw failure;
        if (command === "companion_take") return state.queue.splice(0);
        if (command === "companion_hide_main") return state.tray;
        return undefined;
    };
    const listen = async (name: string, callback: () => unknown) => {
        if (listenFails) throw new Error("listen refused");
        listeners.set(name, callback);
        return () => listeners.delete(name);
    };
    // The dialogs watched in the main window's document, and whether each watch has ended.
    const watches: { root: unknown; onOpen: () => void; ended: boolean }[] = [];
    if (document !== undefined) stubGlobals(context, { document });
    const { CompanionController } = await loadModule<typeof import("./CompanionController.tsx")>(new URL("./CompanionController.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke },
        "@tauri-apps/api/event": { listen },
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "ja" } }) },
        "@store": { ...windowState(store), useStore_SwitchBlocks: () => ({ currentSwitchBlocks: { data: state.blocks } }),
            useStore_NotificationStatus: () => ({ currentNotificationStatus: { data: state.notice } }) },
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready } }),
            useWindow: () => ({ asyncQuitApp: () => { state.quits++; } }),
            useNotificationStatus: () => ({ showNotification_Error: (message: string, options: unknown) => notices.push([message, options]) }) },
        // The hexagram's settings the tray, the panel and the hexagram save (#355); the shell reads them
        // and the hexagram's switch from the core (#1352).
        "@logics_configs": {
            useTrayCompanion: () => ({ setTrayCompanionEdge: (value: unknown) => { state.edgeSaved.push(value); },
                setTrayCompanionMonitor: (value: unknown) => { state.monitorSaved.push(value); },
                setTrayCompanionWheelHintShown: (value: unknown) => { state.hintedSaved.push(value); },
                setTrayCompanionRotation: (value: unknown) => { state.rotationSaved.push(value); } }) },
        // The main switches by the catalog's id (#1580); a press notes the tray companion's name.
        "@logics_main": { useMainFunction: () => ({ switches: mainSwitchesStandIn({ transcription_send: state.mic, ocr: { state: "ok", data: true } },
            (id, press) => { if (press === "toggle") toggles.push(COMPANION_OF[id]); }) }) },
        "../../../logics/voice/useVoiceControls.ts": { useVoiceControls: () => state.voice,
            voiceControls: { toggleTts: () => toggles.push("tts"), toggleRvc: () => toggles.push("rvc"),
                pressStop: () => toggles.push("stop"), pressMute: () => toggles.push("mute"), pressUnmute: () => toggles.push("unmute") } },
        "../../../logics/common/useBackendStartup": { useBackendStartup: () => ({ startupState: state.startup }) },
        "../../../logics/transcription/useTranscriptionConsent": { useTranscriptionConsent: () => ({ request: state.request }) },
        "../../../logics/translation/useTranslationSetup": { useTranslationSetup: () => ({ request: state.setup }) },
        "../../../logics/companion/status.ts": status,
        "../../../logics/companion/dialogs.ts": { watchOpenDialogs: (root: unknown, onOpen: () => void) => {
            const watch = { root, onOpen, ended: false };
            watches.push(watch);
            return () => { watch.ended = true; };
        } },
        "../../../logics/main/switchBlocks.ts": switchBlocks,
        "../../../logics/talk_ai/useTalkAiSession.ts": { useTalkAiSession: () => ({ view: { status: talkAi.readStatus(state.talk) } }) },
        "../../../logics/talk_ai/talkAi.ts": talkAi,
        "../../../logics/talk_ai/talkAiActions.ts": { talkAiActions: Object.fromEntries(["stop", "interrupt", "endTurn"]
            .map(name => [name, () => { state.talkAsked.push(name); }])) },
    });
    const render = async () => { runtime.render(CompanionController); await flush(); };
    await render(); await render();
    context.onTestFinished(() => runtime.unmount());
    const of = (name: string) => calls.filter(([command]) => command === name).map(([, args]) => args);
    // The report the tray was given last, which the test needs to be there.
    const published = () => {
        const args = of("companion_publish").at(-1);
        assert.ok(args?.report);
        return args.report;
    };
    // The handler the controller listens with for an event, which the test needs to be there.
    const listener = (name: string) => {
        const handler = listeners.get(name);
        assert.ok(handler, name);
        return handler;
    };
    // Closing the main window, as its close button does through the store.
    const hide = () => {
        assert.ok(store.companion_hide);
        return store.companion_hide();
    };
    return { state, store, calls, listeners, listener, toggles, notices, render, of, published, hide, watches, runtime };
}

test("while the overlay feature is off it only serves the app's tray icon", async context => {
    const s = await setup(context);
    s.state.ready = true; s.state.mic = { state: "ok", data: true };
    await s.render();
    // The tray menu's words and the microphone's state, for the tray icon every run has.
    const reported = s.published();
    assert.deepEqual(reported.mic, { on: true, pending: false, blocked: false, muted: false });
    assert.equal(reported.menu.quit, "companion.menu_quit");
    // Only the switches and the words: the shell reads the settings from the core (#1352).
    assert.deepEqual(Object.keys(reported).sort(), ["listening", "menu", "mic", "ocr", "rvc", "talk_ai", "translation", "tts", "voice"]);
    assert.deepEqual(reported.talk_ai, status.NO_TALK_AI, "no conversation");
    // The tray's "start or stop recognition" and "quit" work.
    s.state.queue.push("toggle_mic");
    await s.listener("companion-requested")();
    assert.deepEqual(s.toggles, ["mic"]);
    s.listener("companion-quit")();
    assert.equal(s.state.quits, 1);
    // The main window does not switch the hexagram: the shell follows its setting (#1352).
    assert.deepEqual(s.of("companion_set"), []);
    assert.deepEqual(s.of("companion_show_main"), []);
});

test("closing the main window puts it away in the tray in every run, and quits only without a tray", async context => {
    const s = await setup(context);
    await s.hide();
    assert.equal(s.of("companion_hide_main").length, 1);
    assert.equal(s.state.quits, 0, "put away in the tray, not quit");
    s.state.tray = false;
    await s.hide();
    assert.equal(s.state.quits, 1, "no tray icon to come back from: it quits as before");
    // The tray menu's Quit is how the app ends.
    s.listener("companion-quit")();
    assert.equal(s.state.quits, 2);
});

test("a dialog or a consent brings the main window forward from the tray, even with the overlay off", async context => {
    const s = await setup(context);
    s.state.request = { endpoint: "/set/enable/transcription_send", mode: "choose" };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 1);
});

test("turned on, it reports the switches and runs what the tray and the panel ask", async context => {
    const s = await setup(context, { on: true });
    // The shell turns the hexagram on from its setting (#1352).
    assert.deepEqual(s.of("companion_set"), []);
    await s.hide();
    assert.equal(s.of("companion_hide_main").length, 1);
    s.state.ready = true; s.state.mic = { state: "ok", data: true };
    await s.render();
    const reported = s.published();
    assert.deepEqual(reported.mic, { on: true, pending: false, blocked: false, muted: false });
    assert.deepEqual(reported.ocr, { on: true, pending: false, blocked: false });
    // The logic works out the TTS switch for the main page; the tray and the handle get the same (#1329).
    s.state.voice = { ...s.state.voice, tts: { ...s.state.voice.tts, on: true } };
    await s.render();
    assert.deepEqual(s.published().tts, { on: true, pending: false, blocked: false });
    // Mute is on: Mic input, which is on, is reported so, and says that it still recognizes (#1529).
    s.state.voice = { ...s.state.voice, mute: { known: true, muted: true, resumeBlocked: false } };
    await s.render();
    assert.deepEqual(s.published().mic, { on: true, pending: false, blocked: false, muted: true });
    assert.equal(s.published().tts.muted, undefined, "only the microphone's switch");
    s.state.queue.push("toggle_mic", "toggle_translation", "toggle_listening", "toggle_ocr", "toggle_tts", "toggle_rvc", "unknown");
    await s.listener("companion-requested")();
    assert.deepEqual(s.toggles, ["mic", "translation", "listening", "ocr", "tts", "rvc"]);
    s.state.queue.push("edge_left");
    await s.listener("companion-requested")();
    assert.deepEqual(s.state.edgeSaved, ["left"], "the common settings save the edge as the settings page does");
    s.state.queue.push("monitor:\\\\.\\DISPLAY2");
    await s.listener("companion-requested")();
    assert.deepEqual(s.state.monitorSaved, ["\\\\.\\DISPLAY2"], "the tray's monitor menu saves the monitor");

    // #536: the hexagram told of the wheel; the main window keeps it.
    s.state.queue.push("wheel_hint_seen");
    await s.listener("companion-requested")();
    assert.deepEqual(s.state.hintedSaved, [true]);

    s.listener("companion-quit")();
    assert.equal(s.state.quits, 1);
});

test("turned off again, the window still goes to the tray when closed, and the shell turns the hexagram off", async context => {
    const s = await setup(context, { on: true });
    s.state.on = false;
    await s.render();
    await s.render();
    assert.deepEqual(s.of("companion_set"), []);
    assert.equal(typeof s.store.companion_hide, "function");
    // The tray icon stays, and still asks for its own actions.
    assert.ok(s.listeners.has("companion-requested") && s.listeners.has("companion-quit"));
});

test("the recognition consent and the translation model's review bring the hidden main window forward", async context => {
    const s = await setup(context, { on: true });
    assert.deepEqual(s.of("companion_show_main"), []);
    s.state.request = { endpoint: "/set/enable/transcription_send", mode: "choose" };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 1);
    s.state.request = null;
    await s.render();
    s.state.setup = { resume: true, weightType: null };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 2);
});

test("a switch the main window greys out is not pressed from the tray; the main window comes forward and says why", async context => {
    const s = await setup(context);
    s.state.ready = true;
    s.state.blocks = { ocr: { reason: "ocr_language", action: "ocr" }, transcription_send: { reason: "asr_models", action: "transcription" } };
    await s.render();
    // OCR is on, so it can still be turned off; the microphone is off and blocked.
    s.state.queue.push("toggle_ocr", "toggle_mic", "toggle_translation");
    await s.listener("companion-requested")();
    assert.deepEqual(s.toggles, ["ocr", "translation"]);
    assert.deepEqual(s.notices, [["main_page.transcription_send: main_page.switch_blocked.asr_models", { category_id: "companion_blocked_mic" }]]);
    assert.equal(s.of("companion_show_main").length, 1);
    // The panel and the hexagram draw the microphone as greyed out; OCR, on, can still be turned off (#562).
    const reported = s.published();
    assert.deepEqual([reported.mic.blocked, reported.ocr.blocked, reported.translation.blocked], [true, false, false]);
});

test("an error notice that answers a switch pressed from the tray brings the main window forward", async context => {
    const s = await setup(context);
    s.state.ready = true;
    await s.render();
    // An error with no press from the tray before it stays in the main window.
    s.state.notice = { status: "error", is_open: true };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 0);
    s.state.queue.push("toggle_mic");
    await s.listener("companion-requested")();
    s.state.notice = { status: "success", is_open: true };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 0, "only an error is a refusal");
    s.state.notice = { status: "error", is_open: true };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 1);
    // Once answered, a later error does not bring it forward again.
    s.state.notice = { status: "error", is_open: true };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 1);
    // Nor does an error long after the press.
    const now = Date.now;
    context.onTestFinished(() => { Date.now = now; });
    s.state.queue.push("toggle_mic");
    await s.listener("companion-requested")();
    Date.now = () => now() + 31000;
    s.state.notice = { status: "error", is_open: true };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 1);
});

// #463: a press the switch carried out has been answered; an unrelated error after it (a failed
// translation, say) leaves the main window in the tray.
test("an error after the switch from the tray has changed does not bring the main window forward", async context => {
    const s = await setup(context);
    s.state.ready = true;
    await s.render();
    s.state.queue.push("toggle_mic");
    await s.listener("companion-requested")();
    s.state.mic = { state: "pending", data: false };
    await s.render();
    s.state.mic = { state: "ok", data: true };
    await s.render();
    s.state.notice = { status: "error", is_open: true };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 0);
    // A press that is still waiting is answered by the error.
    s.state.notice = null;
    s.state.queue.push("toggle_mic");
    await s.listener("companion-requested")();
    s.state.mic = { state: "pending", data: true };
    await s.render();
    s.state.notice = { status: "error", is_open: true };
    await s.render();
    assert.equal(s.of("companion_show_main").length, 1);
});

test("a failed start asks for the main window even before the settings arrive", async context => {
    const s = await setup(context);
    s.state.startup = "failed";
    await s.render();
    assert.equal(s.of("companion_show_main").length, 1);
    assert.deepEqual(s.of("companion_set"), []);
});

// #445: the panel offers the saved phrases with words in them, and a phrase pressed there is sent by
// the main window's sender, as a hotkey's is. A phrase is not a switch: no answer is waited for.
// The buttons themselves the shell takes from the core (#1352).
test("a saved phrase pressed on the panel is sent as typed text", async context => {
    const s = await setup(context, { on: true });
    s.state.ready = true;
    await s.render();
    const sent: string[] = [];
    savedPhraseActions.send = id => { sent.push(id); return true; };
    context.onTestFinished(() => { savedPhraseActions.send = null; });
    s.state.queue.push("saved_phrase_4", "saved_phrase_9");
    await s.listener("companion-requested")();
    assert.deepEqual(sent, ["saved_phrase_4"], "only a slot the app knows is asked for");
    assert.deepEqual(s.toggles, []);
    assert.deepEqual(s.of("companion_show_main"), [], "the main window stays where it is");
});

// Talk AI (#1501): while a conversation is open the report says so with fixed flags and the
// service's name only, and the tray menu, the panel and the pill end it, stop its answer or end the
// user's turn through the session's own handlers.
test("an open Talk AI conversation reaches the tray, which can end it, stop the answer and end the turn", async context => {
    const s = await setup(context);
    s.state.talk = { session_id: 3, provider_id: "vllm_omni", provider_name: "vLLM-Omni", phase: "ready", sending_audio: true,
        sending_screen: false, share_output: true, manual_turns: true, error: null, screen_source: null, mode: "direct", proxy_state: null };
    await s.render();
    assert.deepEqual(s.published().talk_ai, { active: true, ready: true, sending_audio: true, sending_screen: false, share_output: true,
        manual_turns: true, provider_name: "vLLM-Omni", proxy: false, proxy_state: null });
    assert.equal(s.published().menu.talk_ai_stop, "companion.menu_talk_ai_stop");
    s.state.queue.push("talk_ai_interrupt", "talk_ai_end_turn", "talk_ai_stop");
    await s.listener("companion-requested")();
    assert.deepEqual(s.state.talkAsked, ["interrupt", "endTurn", "stop"]);
    // The conversation ended: the report goes back to none.
    s.state.talk = { session_id: null, phase: "idle" };
    await s.render();
    assert.deepEqual(s.published().talk_ai, status.NO_TALK_AI);
});

// #1502: the hexagram's turn, in points of 60°, is kept for the next run.
test("how far the hexagram was turned is saved", async context => {
    const s = await setup(context, { on: true });
    s.state.queue.push("turn_3");
    await s.listener("companion-requested")();
    assert.deepEqual(s.state.rotationSaved, [3]);
    assert.deepEqual(s.toggles, []);
});

// A voice switch whose change is still waiting is not greyed out on the main page, so the tray, the
// panel and the hexagram draw it as usable and can press it (switchBlocks.ts).
test("a voice switch whose change is still waiting is not greyed out, and can be pressed from the tray", async context => {
    const s = await setup(context);
    s.state.ready = true;
    s.state.blocks = { tts: { reason: "tts_models", action: "tts" } };
    await s.render();
    assert.equal(s.published().tts.blocked, true);
    s.state.voice = { ...s.state.voice, tts: { ...s.state.voice.tts, pending: true } };
    await s.render();
    assert.deepEqual(s.published().tts, { on: false, pending: true, blocked: false });
    s.state.queue.push("toggle_tts");
    await s.listener("companion-requested")();
    assert.deepEqual(s.toggles, ["tts"]);
    assert.deepEqual(s.notices, []);
});

test("a main window that cannot be put away in the tray quits instead", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const failure = new Error("no window");
    const s = await setup(context, { fail: command => command === "companion_hide_main" ? failure : null });
    await s.hide();
    assert.equal(s.state.quits, 1);
    assert.deepEqual(logged.mock.calls, [["Main window could not be hidden", failure]]);
});

// In the app the main window watches its own document for a dialog that opens while it may be
// away in the tray; outside the app (no document) nothing is watched.
test("a dialog that opens in the main window brings it forward from the tray", async context => {
    const outside = await setup(context);
    assert.deepEqual(outside.watches, []);
    const page = { body: {}, querySelector: () => null };
    const s = await setup(context, { document: page });
    assert.equal(s.watches.length, 1);
    const [watch] = s.watches;
    assert.equal(watch.root, page);
    assert.deepEqual(s.of("companion_show_main"), []);
    watch.onOpen();
    await flush();
    assert.equal(s.of("companion_show_main").length, 1);
    s.runtime.unmount();
    assert.equal(watch.ended, true, "the watch goes with the window");
});

// Nothing the controller asks of the shell may stop it: a failure is logged and the rest goes on.
test("requests, reports and calls for the main window that fail are logged and go no further", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const failing = new Set(["companion_publish", "companion_take", "companion_show_main"]);
    const errors = new Map([...failing].map(command => [command, new Error(command)]));
    const s = await setup(context, { fail: command => failing.has(command) ? errors.get(command) : null,
        document: { body: {}, querySelector: () => null } });
    // The report at each drawing, and the requests taken once the listener was in place.
    assert.deepEqual(new Set(logged.mock.calls.map(([message, error]) => `${message}: ${String(error)}`)), new Set([
        "Companion state could not be reported: Error: companion_publish", "Companion request could not be taken: Error: companion_take"]));
    failing.delete("companion_publish");
    logged.mockClear();
    await s.listener("companion-requested")();
    assert.deepEqual(logged.mock.calls, [["Companion request could not be taken", errors.get("companion_take")]]);
    // The tray's press of a greyed-out switch: the notice is said, the main window cannot come forward.
    failing.delete("companion_take");
    s.state.ready = true;
    s.state.blocks = { transcription_send: { reason: "asr_models", action: "transcription" } };
    await s.render();
    logged.mockClear();
    s.state.queue.push("toggle_mic");
    await s.listener("companion-requested")();
    await flush();
    assert.equal(s.notices.length, 1);
    assert.deepEqual(logged.mock.calls, [["Main window could not be shown", errors.get("companion_show_main")]]);
    // A consent that needs the user, and a dialog that opens.
    logged.mockClear();
    s.state.request = { endpoint: "/set/enable/transcription_send", mode: "choose" };
    await s.render();
    s.watches[0].onOpen();
    await flush();
    assert.deepEqual(logged.mock.calls.map(call => call[0]), ["Main window could not be shown", "Main window could not be shown"]);
    // A failed start asks for the main window and says nothing if it cannot come.
    logged.mockClear();
    s.state.startup = "failed";
    await s.render();
    assert.equal(s.of("companion_show_main").length, 4);
    assert.deepEqual(logged.mock.calls, []);
});

// Outside the app (browser preview) there are no tray events: the controller still reports, and
// the failed listeners are not an error to log.
test("listeners that cannot be set up say nothing, and take no requests", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await setup(context, { listenFails: true });
    assert.equal(s.listeners.size, 0);
    assert.deepEqual(s.of("companion_take"), [], "nothing was announced");
    assert.ok(s.published());
    assert.deepEqual(logged.mock.calls, []);
});

// #1521: the top bar's Stop speech and Mute reach the tray menu and the panel as the logic has them,
// under the top bar's names, and their presses there run the logic's own presses.
test("the top bar's stop and mute reach the tray, which presses them as the top bar does", async context => {
    const s = await setup(context);
    assert.deepEqual(s.published().voice, status.NO_VOICE, "nothing reported yet: nothing to stop, not muted");
    assert.deepEqual([s.published().menu.stop_speech, s.published().menu.mute], ["voice_ui.topbar_stop", "voice_ui.mute_row"]);
    s.state.voice = { ...s.state.voice, stop: { offered: true, phase: "stopping" }, mute: { known: true, muted: true, resumeBlocked: true } };
    await s.render();
    assert.deepEqual(s.published().voice, { stop_offered: true, stop_phase: "stopping", mute_known: true, muted: true, resume_blocked: true });
    s.state.queue.push("stop_speech", "unmute", "mute", "stop_voice");
    await s.listener("companion-requested")();
    assert.deepEqual(s.toggles, ["stop", "unmute", "mute"], "only the three presses the tray has");
    assert.deepEqual(s.of("companion_show_main"), [], "the main window stays where it is");
});
