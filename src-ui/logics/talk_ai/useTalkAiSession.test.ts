import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { flush } from "../test/bridgeHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import * as talkAi from "./talkAi.ts";
import * as talkView from "./talkView.ts";
import { AUDIO, GEMINI_KEY, KEY, SCREEN, SCREEN_STOP, START, STOP } from "./talkView.ts";
import type { TalkAiActions } from "./talkAiActions.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { SAYS_REFUSAL } from "../errors/featureRefusal.ts";

// #1501: what the hotkeys, the tray menu, the control panel and the sending pill may do to an open
// Talk AI conversation, through the handlers the session puts in talkAiActions when it loads.
async function setup() {
    const runtime = hooks(), sent: [string, unknown][] = [];
    const actions: TalkAiActions = { stop: null, interrupt: null, endTurn: null, stopAnswer: null, resume: null };
    const { useTalkAiSession } = await loadModule<typeof import("./useTalkAiSession.ts")>(new URL("./useTalkAiSession.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, data?: unknown) => { sent.push([endpoint, data]); return replyOf(endpoint, true); } },
        "./talkAi.ts": talkAi, "./talkView.ts": talkView, "./talkAiActions.ts": { talkAiActions: actions },
    });
    // The conversation's status as the core sends it.
    const status = (value: object) => receiverOf(runtime.store, "/run/talk_ai_status")?.receive(value, "/run/talk_ai_status");
    // Each handler as a hotkey calls it: the session put it there when it loaded.
    const press = (name: keyof TalkAiActions) => {
        const action = actions[name];
        assert.ok(action, name);
        action();
    };
    return { session: () => runtime.render(useTalkAiSession), sent, status, press };
}

test("with no open conversation, the hotkeys and the tray ask nothing", async () => {
    const s = await setup();
    for (const name of ["stop", "interrupt", "endTurn"] as const) s.press(name);
    // A conversation that ended is not open either.
    s.status({ session_id: 7, phase: "failed", error: "talk_unreachable", manual_turns: true });
    for (const name of ["stop", "interrupt", "endTurn"] as const) s.press(name);
    assert.deepEqual(s.sent, []);
});

test("an open conversation is ended once, and its answer is stopped while it is ready", async () => {
    const s = await setup();
    s.status({ session_id: 7, phase: "connecting" });
    // Still connecting: there is no answer to stop yet.
    s.press("interrupt");
    assert.deepEqual(s.sent, []);
    s.status({ session_id: 7, phase: "ready" });
    s.press("interrupt");
    assert.deepEqual(s.sent, [["/set/data/talk_ai_interrupt", { session_id: 7 }]]);
    s.press("stop");
    assert.deepEqual(s.sent.at(-1), [talkView.STOP, undefined]);
    assert.equal(s.session().view.pending, "stop");
    // Ending one already ending asks nothing.
    s.press("stop");
    assert.equal(s.sent.length, 2);
});

test("the user's turn is ended only on a server that waits for it", async () => {
    const s = await setup();
    s.status({ session_id: 7, phase: "ready", manual_turns: false });
    s.press("endTurn");
    assert.deepEqual(s.sent, [], "the service ends the turn itself");
    s.status({ session_id: 7, phase: "ready", manual_turns: true });
    s.press("endTurn");
    assert.deepEqual(s.sent, [["/set/data/talk_ai_end_turn", { session_id: 7 }]]);
});

// Talk AI's session (#388) as the settings page and the indicator drive it: what each request
// sends, what waits for its answer, and what a request sends nothing for.
const OPENAI = talkAi.readCatalog([{ id: "openai", name: "OpenAI Realtime", vision: true, cloud: true, destination: "wss://api.openai.com/v1/realtime" }])[0];
const READY = { session_id: 5, provider_name: "OpenAI Realtime", phase: "ready" };

// sent: how the core answers a request: taken, not sent (false) or refused (errors/featureRefusal.ts).
async function load(context: TestContext, sent: (endpoint: string) => FeatureAnswer = () => true) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const requests: [string, unknown][] = [], options: unknown[] = [];
    const session = await loadModule<typeof import("./useTalkAiSession.ts")>(new URL("./useTalkAiSession.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, data?: unknown, given?: unknown) => {
            requests.push([endpoint, data]);
            options.push(given);
            return replyOf(endpoint, sent(endpoint));
        } },
        "./talkAi.ts": talkAi, "./talkView.ts": talkView, "./talkAiActions.ts": { talkAiActions: { stop: null, interrupt: null, endTurn: null, stopAnswer: null, resume: null } },
    });
    const api = () => runtime.render(session.useTalkAiSession);
    // An answer of the core, as the receive routes hand it on.
    const receive = (endpoint: string, value: unknown) => {
        const receiver = receiverOf(runtime.store, endpoint);
        assert.ok(receiver, endpoint);
        receiver.receive(value, endpoint);
    };
    const asked = () => requests.splice(0);
    return { api, receive, asked, options };
}

test("the keys say whether they are kept, and a value that says nothing keeps what was known", async context => {
    const s = await load(context);
    s.receive("/get/data/talk_ai_auth_key", { configured: true, stored: true });
    s.receive("/get/data/talk_ai_gemini_auth_key", { configured: true });
    assert.deepEqual([s.api().view.key, s.api().view.geminiKey], [{ configured: true, stored: true }, { configured: true, stored: false }]);
    s.receive("/get/data/talk_ai_auth_key", null);
    s.receive("/get/data/talk_ai_gemini_auth_key", { stored: true });
    assert.deepEqual([s.api().view.key, s.api().view.geminiKey], [{ configured: true, stored: true }, { configured: true, stored: false }]);
});

test("a key is sent to its service's slot and waits for its answer; another waits until then", async context => {
    const s = await load(context);
    s.api().clearError();
    void s.api().setKey("sk-test");
    assert.deepEqual([s.asked(), s.api().view.pending], [[[KEY, "sk-test"]], "key"]);
    assert.equal(await s.api().setKey(null, "gemini"), false, "one request at a time");
    assert.deepEqual(s.asked(), []);
    s.receive("/set/data/talk_ai_auth_key", { configured: true, stored: false });
    assert.deepEqual([s.api().view.pending, s.api().view.key], [null, { configured: true, stored: false }]);
    // Forgetting Gemini Live's key.
    void s.api().setKey(null, "gemini");
    assert.deepEqual(s.asked(), [[GEMINI_KEY, null]]);
    s.receive("/set/data/talk_ai_gemini_auth_key", { configured: false, stored: false });
    assert.deepEqual([s.api().view.pending, s.api().view.error, s.api().view.geminiKey], [null, null, { configured: false, stored: false }]);
    // An answer that says nothing of the key ends the wait and keeps what was known.
    void s.api().setKey("sk-other");
    s.receive("/set/data/talk_ai_auth_key", null);
    assert.deepEqual([s.api().view.pending, s.api().view.key], [null, { configured: true, stored: false }]);
    void s.api().setKey(null, "gemini");
    s.receive("/set/data/talk_ai_gemini_auth_key", null);
    assert.deepEqual([s.api().view.pending, s.api().view.geminiKey], [null, { configured: false, stored: false }]);
});

test("a request that could not be sent is said as the engine being unavailable, and waits for nothing", async context => {
    const s = await load(context, () => false);
    assert.equal(await s.api().setKey("sk-test"), false);
    assert.deepEqual([s.api().view.pending, s.api().view.error], [null, { code: "backend_unavailable", endpoint: KEY }]);
    s.api().clearError();
    assert.equal(s.api().view.error, null);
    // A start that could not be sent drops whom it was with and the voice to start.
    assert.equal(await s.api().start(OPENAI, { device: null, share: false }), false);
    const view = s.api().view;
    assert.deepEqual([view.pending, view.partner, view.audio, view.error], [null, null, null, { code: "backend_unavailable", endpoint: START }]);
});

test("a start while another request waits, or while a conversation is open, sends nothing", async context => {
    const s = await load(context);
    void s.api().setKey("sk-test");
    s.asked();
    assert.equal(await s.api().start(OPENAI, { device: null, share: false }), false);
    s.receive("/set/data/talk_ai_auth_key", { configured: true, stored: true });
    s.api().updateStatus(READY);
    assert.equal(await s.api().start(OPENAI, { device: null, share: false }), false);
    assert.deepEqual(s.asked(), []);
});

test("the voice and the screen are asked for only from a ready session, once each", async context => {
    const s = await load(context);
    // No voice chosen, or no session ready: nothing.
    s.api().sendAudio();
    s.api().share("window", "wss://api.openai.com/v1/realtime");
    s.api().sendScreen();
    assert.deepEqual([s.asked(), s.api().view.screen], [[], null]);
    await s.api().start(OPENAI, { device: "Virtual Mic", share: true });
    s.asked();
    s.api().sendAudio();
    s.api().share("window", "wss://api.openai.com/v1/realtime");
    assert.deepEqual([s.asked(), s.api().view.screen], [[], null], "the start still waits for its answer");
    s.api().answer({ session_id: 5, phase: "connecting" });
    s.api().sendAudio();
    assert.deepEqual(s.asked(), [], "connecting: the voice waits");
    s.api().updateStatus(READY);
    s.api().sendAudio();
    s.api().sendAudio();
    assert.deepEqual(s.asked(), [[AUDIO, { session_id: 5, indicator_visible: true, output: "Virtual Mic", share_output: true }]]);
    // The screen waits for the voice's answer, and is asked for once.
    s.api().share("vr", "wss://api.openai.com/v1/realtime");
    assert.equal(s.api().view.screen, null, "not while the voice waits");
    s.api().answer({ ...READY, sending_audio: true });
    s.api().share("vr", "wss://api.openai.com/v1/realtime");
    s.api().sendScreen();
    s.api().sendScreen();
    assert.deepEqual(s.asked(), [[SCREEN, talkAi.screenRequest(5, "wss://api.openai.com/v1/realtime", "vr")]]);
    // A screen shared already is not shared again.
    s.api().answer({ ...READY, sending_audio: true, sending_screen: true, screen_source: "vr" });
    s.api().share("monitor", "wss://api.openai.com/v1/realtime");
    assert.equal(s.api().view.screen?.source, "vr");
});

test("stopping the screen ends the conversation, and asks nothing without one", async context => {
    const s = await load(context);
    assert.equal(await s.api().stopScreen(), false);
    assert.deepEqual(s.asked(), []);
    s.api().updateStatus({ ...READY, sending_screen: true, screen_source: "window" });
    await s.api().stopScreen();
    assert.deepEqual(s.asked(), [[SCREEN_STOP, { session_id: 5 }]]);
    const view = s.api().view;
    assert.deepEqual([view.pending, view.audio, view.screen], ["stop", null, null]);
});

test("an interrupt and the end of a turn go only to a ready session", async context => {
    const s = await load(context);
    assert.deepEqual([await s.api().interrupt(), await s.api().endTurn()], [false, false]);
    s.api().updateStatus({ ...READY, phase: "connecting" });
    assert.deepEqual([await s.api().interrupt(), await s.api().endTurn()], [false, false]);
    assert.deepEqual(s.asked(), []);
    s.api().updateStatus({ ...READY, manual_turns: true });
    await s.api().interrupt();
    await s.api().endTurn();
    assert.deepEqual(s.asked(), [["/set/data/talk_ai_interrupt", { session_id: 5 }], ["/set/data/talk_ai_end_turn", { session_id: 5 }]]);
});

test("a voice that could not start ends the conversation; another refusal only says so", async context => {
    const s = await load(context);
    s.api().updateStatus(READY);
    s.api().fail("talk_audio_worker", AUDIO);
    await flush();
    assert.deepEqual([s.asked(), s.api().view.error], [[[STOP, undefined]], { code: "talk_audio_worker", endpoint: AUDIO }]);
    s.api().fail("talk_screen_worker", SCREEN);
    await flush();
    assert.deepEqual([s.asked(), s.api().view.error], [[], { code: "talk_screen_worker", endpoint: SCREEN }]);
});

// The page reads the catalog, the keys, the screens and the status at once when it opens. A refused
// catalog is kept apart from the last refusal, so a refusal of another read after it does not hide
// why the partners are missing; the catalog's answer ends it.
test("a refused catalog stays said until the catalog is read, whatever is refused after it", async context => {
    const s = await load(context, endpoint => endpoint === "/get/data/talk_ai_catalog" ? { status: 500, result: null }
        : endpoint === "/get/data/talk_ai_status" ? { status: 423, result: { error_code: "talk_busy" } } : true);
    await s.api().read("/get/data/talk_ai_catalog");
    await s.api().read("/get/data/talk_ai_status");
    assert.deepEqual([s.api().view.catalogError, s.api().view.error], ["talk_request_failed", { code: "talk_busy", endpoint: "/get/data/talk_ai_status" }]);
    s.receive("/get/data/talk_ai_catalog", [{ id: "openai", name: "OpenAI Realtime", vision: true, cloud: true, destination: "wss://api.openai.com/v1/realtime" }]);
    assert.deepEqual([s.api().view.catalogError, s.api().view.catalog?.length], [null, 1]);
});

// #1328: the session's requests say their own refusal on the page, the reads as well; the routes say
// nothing of them. One that could not be sent is said only for a press.
test("a refused request or read is said on the page; a read that could not be sent says nothing", async context => {
    const refused = await load(context, endpoint => endpoint === START ? { status: 409, result: { error_code: "talk_not_ready" } }
        : endpoint === "/get/data/talk_ai_catalog" ? { status: 500, result: null } : true);
    assert.equal(await refused.api().start(OPENAI, { device: null, share: false }), true, "it was sent");
    assert.deepEqual(refused.api().view.error, { code: "talk_not_ready", endpoint: START });
    assert.equal(refused.api().view.pending, null);
    await refused.api().read("/get/data/talk_ai_catalog");
    assert.deepEqual(refused.api().view.error, { code: "talk_request_failed", endpoint: "/get/data/talk_ai_catalog" });
    assert.ok(refused.options.every(given => given === SAYS_REFUSAL), "each says its own refusal");
    const unsent = await load(context, () => false);
    assert.equal(await unsent.api().read("/get/data/talk_ai_status"), false);
    assert.equal(unsent.api().view.error, null);
    await unsent.api().poll();
    assert.equal(unsent.api().view.error, null);
    // A voice the core refused to start ends the conversation, and that stop says its own refusal too.
    const voice = await load(context, endpoint => endpoint === AUDIO ? { status: 409, result: { error_code: "talk_audio_worker" } }
        : endpoint === STOP ? { status: 409, result: { error_code: "talk_not_active" } } : true);
    await voice.api().start(OPENAI, { device: "Virtual Mic", share: true });
    voice.api().answer(READY);
    voice.api().sendAudio();
    await flush();
    assert.deepEqual(voice.asked().map(([endpoint]) => endpoint), [START, AUDIO, STOP]);
    assert.deepEqual(voice.api().view.error, { code: "talk_not_active", endpoint: STOP });
});

test("the page's choices for the next start are kept: the answer's output and the screen's source", async context => {
    const s = await load(context);
    assert.deepEqual([s.api().view.output, s.api().view.source], ["headphones", "window"]);
    s.api().setOutput("virtual_mic");
    s.api().setSource("monitor");
    assert.deepEqual([s.api().view.output, s.api().view.source], ["virtual_mic", "monitor"]);
    assert.deepEqual(s.asked(), [], "nothing is sent for them");
});
