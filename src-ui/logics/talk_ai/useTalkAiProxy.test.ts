import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { flush } from "../test/bridgeHarness.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { SAYS_REFUSAL } from "../errors/featureRefusal.ts";
import * as talkAi from "./talkAi.ts";
import * as talkView from "./talkView.ts";
import * as talkAiProxyShapes from "./talkAiProxy.ts";
import type { TalkAiActions } from "./talkAiActions.ts";

// #1328, as Talk AI's (useTalkAiSession.test.ts): the proxy conversation's requests and reads say
// their own refusal in its section; the receive routes say nothing of them (answerHandling.test.ts).

const READINESS = "/get/data/talk_ai_proxy_readiness";
const TRANSCRIPT = "/get/data/talk_ai_proxy_transcript";
const START = "/set/enable/talk_ai_proxy";
const STOP = "/set/disable/talk_ai_proxy";
const RESUME = "/set/data/talk_ai_proxy_resume";
const CLEAR = "/set/data/talk_ai_proxy_clear_transcript";

const READY = talkAiProxyShapes.readReadiness({ backend: "openai", provider_name: "OpenAI", destination: "https://api.openai.com/v1", cloud: true,
    missing: [], notice_acknowledged: true });

// answer: how the core answers a request: taken, not sent (false) or refused (errors/featureRefusal.ts).
async function load(context: TestContext, answer: (endpoint: string) => FeatureAnswer = () => true) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const requests: [string, unknown][] = [], options: unknown[] = [];
    const ipc = { requestCommand: async (endpoint: string, data?: unknown, given?: unknown) => {
        requests.push([endpoint, data]);
        options.push(given);
        return replyOf(endpoint, answer(endpoint));
    } };
    const actions: TalkAiActions = { stop: null, interrupt: null, endTurn: null, stopAnswer: null, resume: null };
    const session = await loadModule<typeof import("./useTalkAiSession.ts")>(new URL("./useTalkAiSession.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./talkAi.ts": talkAi, "./talkView.ts": talkView, "./talkAiActions.ts": { talkAiActions: actions },
    });
    const proxy = await loadModule<typeof import("./useTalkAiProxy.ts")>(new URL("./useTalkAiProxy.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./useTalkAiSession.ts": session, "./talkView.ts": talkView, "./talkAiProxy.ts": talkAiProxyShapes,
        "./talkAiActions.ts": { talkAiActions: actions },
    });
    const api = () => runtime.render(proxy.useTalkAiProxy);
    const talk = () => runtime.render(session.useTalkAiSession);
    const asked = () => requests.splice(0).map(([endpoint]) => endpoint);
    return { api, talk, asked, options, actions };
}

test("a refused press or read is said in the proxy's section, and each says its own refusal", async context => {
    assert.ok(READY);
    const s = await load(context, endpoint => endpoint === START ? { status: 409, result: { error_code: "talk_already_running" } }
        : endpoint === READINESS ? { status: 500, result: "Internal error" } : true);
    assert.equal(await s.api().start(READY), true, "it was sent");
    assert.deepEqual([s.api().view.error, s.api().view.pending], [{ code: "talk_already_running", endpoint: START }, null]);
    // A read the core refused without a code of its own gets Talk AI's.
    s.api().refresh();
    await flush();
    assert.deepEqual(s.api().view.error, { code: "talk_request_failed", endpoint: READINESS });
    assert.deepEqual(s.asked(), [START, READINESS, TRANSCRIPT]);
    assert.ok(s.options.length > 0 && s.options.every(given => given === SAYS_REFUSAL), "each waits for its answer and says its refusal");
});

test("a press that could not be sent is said; a read that could not be sent says nothing", async context => {
    const s = await load(context, () => false);
    s.api().refresh();
    await flush();
    assert.equal(s.api().view.error, null);
    assert.equal(await s.api().stop(), false);
    assert.deepEqual([s.api().view.error, s.api().view.pending], [{ code: "backend_unavailable", endpoint: STOP }, null]);
});

// CT-16 (docs/spec/contracts.md): what the hotkeys, the tray menu and the control panel call never
// starts a conversation. Without an open one they ask for nothing; with one open they act on it
// and never ask for a start.
test("the Talk AI actions the hotkeys call never start a conversation", async context => {
    const s = await load(context);
    s.talk();
    s.api();
    await flush();
    s.asked();
    assert.deepEqual(Object.keys(s.actions).sort(), ["endTurn", "interrupt", "resume", "stop", "stopAnswer"]);
    assert.ok(Object.values(s.actions).every(action => typeof action === "function"), "the session and the proxy set every action");
    // Each press calls the actions as they are set at that moment.
    const press = async () => {
        for (const action of Object.values(s.actions)) action?.();
        await flush();
        return s.asked();
    };
    assert.deepEqual(await press(), [], "an action asked for something without an open conversation");
    s.talk().updateStatus({ session_id: 4, phase: "ready", mode: "proxy", proxy_state: "yielded", manual_turns: true });
    const asked = await press();
    assert.ok(asked.includes(RESUME), `the open session takes the actions: ${asked.join(", ")}`);
    assert.deepEqual(asked.filter(endpoint => endpoint.startsWith("/set/enable/")), [], "an action asked for a start");
});

test("an open session's resume, from the page or a hotkey, says its refusal in the section", async context => {
    const s = await load(context, endpoint => endpoint === RESUME ? { status: 409, result: { error_code: "talk_not_active" } } : true);
    // Without an open proxy session, nothing is asked.
    assert.equal(await s.api().resume(), false);
    assert.deepEqual(s.asked(), []);
    s.talk().updateStatus({ session_id: 4, phase: "ready", mode: "proxy", proxy_state: "yielded" });
    assert.equal(await s.api().resume(), true);
    assert.deepEqual(s.api().view.error, { code: "talk_not_active", endpoint: RESUME });
    s.api().fail("talk_request_failed", START);
    s.actions.resume?.();
    await flush();
    assert.deepEqual(s.asked(), [RESUME, RESUME]);
    assert.deepEqual(s.api().view.error, { code: "talk_not_active", endpoint: RESUME });
});

test("a start's answer and a clear read again what the section shows, through the proxy", async context => {
    const s = await load(context, endpoint => endpoint === CLEAR ? { status: 409, result: { error_code: "talk_not_active" } } : true);
    s.api().answerSession({ session_id: 4, phase: "connecting", mode: "proxy" });
    await flush();
    assert.deepEqual(s.asked(), [READINESS]);
    // A refused clear is said, and the transcript it may have changed is read again.
    assert.equal(await s.api().clearTranscript(), true);
    await flush();
    assert.deepEqual(s.asked(), [CLEAR, TRANSCRIPT]);
    assert.deepEqual([s.api().view.error, s.api().view.pending], [{ code: "talk_not_active", endpoint: CLEAR }, null]);
    assert.ok(s.options.every(given => given === SAYS_REFUSAL));
});
