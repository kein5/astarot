import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { drawWith, find, hooks, kitStandIns, loadModule, nodesIn } from "../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../../logics/talk_ai/talkAi.ts";
import * as talkAiActions from "../../../../logics/talk_ai/talkAiActions.ts";
import * as talkView from "../../../../logics/talk_ai/talkView.ts";
import { replyOf } from "../../../../logics/test/featureAnswers.ts";
import * as talkAiProxy from "../../../../logics/talk_ai/talkAiProxy.ts";

// The band that says Talk AI is sending (ADR-018, 2.4), with the real session hook: the voice and
// the screen are asked for only from its effects, which run after it is drawn (indicator_visible).

const OPENAI = talkAi.readCatalog([{ id: "openai", name: "OpenAI Realtime", vision: true, cloud: true, destination: "wss://api.openai.com/v1/realtime" }])[0];

async function load(context: TestContext) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const sent: [string, unknown][] = [];
    // Each request the core took (#1328: the session's requests wait for their answer).
    const send = async (endpoint: string, data?: unknown) => { sent.push([endpoint, data]); return replyOf(endpoint, true); };
    // Whether the band is drawn in the settings window, and where the main window's button opened the settings.
    const settingsWindow = { value: false };
    const opened: unknown[] = [];
    const session = await loadModule<typeof import("../../../../logics/talk_ai/useTalkAiSession.ts")>(
        new URL("../../../../logics/talk_ai/useTalkAiSession.ts", import.meta.url), runtime, {
            "../common/ipcClient.ts": { requestCommand: send },
            "./talkAi.ts": talkAi, "./talkView.ts": talkView, "./talkAiActions.ts": talkAiActions,
        });
    const mark = await loadModule(new URL("../../../companion_panel/ProxyStateMark.tsx", import.meta.url), runtime, {});
    const module = await loadModule<typeof import("./TalkAiIndicator.tsx")>(new URL("./TalkAiIndicator.tsx", import.meta.url), runtime, {
        "../../../../logics/talk_ai/useTalkAiSession.ts": session, "../../../../logics/talk_ai/talkAi.ts": talkAi,
        "../../../../logics/talk_ai/talkView.ts": talkView,
        // The proxy conversation's band (#1565): its requests are recorded as sent.
        "../../../../logics/talk_ai/useTalkAiProxy.ts": { useTalkAiProxy: () => ({
            stopAnswer: async () => send("/set/data/talk_ai_proxy_stop_answer"), resume: async () => send("/set/data/talk_ai_proxy_resume") }) },
        "../../../../logics/talk_ai/talkAiProxy.ts": talkAiProxy,
        "../../../companion_panel/ProxyStateMark.tsx": mark,
        "../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => settingsWindow.value },
        "../../../../logics/common/useOpenSettings.ts": { useOpenSettings: () => (place: unknown) => { opened.push(place); } },
    });
    // The hook's own functions, read as the page reads them (the band calls the hook first, so
    // both use the same hook slots).
    const api = () => runtime.render(session.useTalkAiSession);
    const draw = (): TreeNode | null => runtime.render(module.TalkAiIndicator);
    const asked = (endpoint: string) => sent.filter(([name]) => name === endpoint);
    return { api, draw, sent, asked, settingsWindow, opened, runtime };
}

const words = (tree: TreeNode | null) => JSON.stringify(tree?.props.children ?? null);

test("the voice is asked for only once the band says it is sent", async context => {
    const s = await load(context);
    assert.equal(s.draw(), null, "no band without a conversation");
    await s.api().start(OPENAI, { device: null, share: false });
    assert.deepEqual(s.asked(talkView.START), [[talkView.START, talkAi.startRequest(OPENAI)]]);
    // Waiting for the answer and while connecting, the band is there and nothing more is asked.
    assert.equal(s.draw()?.props["data-talk-ai-indicator"], "connecting");
    s.api().answer({ session_id: 5, phase: "connecting" });
    assert.equal(s.draw()?.props["data-talk-ai-indicator"], "connecting");
    assert.deepEqual(s.asked(talkView.AUDIO), []);
    // Ready: nothing is asked by the status alone. Drawing the band that says the voice is sent asks for it.
    s.api().updateStatus({ session_id: 5, phase: "ready" });
    assert.deepEqual(s.asked(talkView.AUDIO), []);
    const band = s.draw();
    assert.equal(band?.props["data-talk-ai-indicator"], "sending");
    assert.match(words(band), /talk_ai\.indicator\.voice/);
    assert.deepEqual(s.asked(talkView.AUDIO), [[talkView.AUDIO, { session_id: 5, indicator_visible: true, output: null }]]);
    // Once only.
    s.draw();
    assert.equal(s.asked(talkView.AUDIO).length, 1);
});

test("the screen is asked for only after its consent, once the band shows it", async context => {
    const s = await load(context);
    await s.api().start(OPENAI, { device: talkAi.MANAGED_TTS, share: true });
    s.api().answer({ session_id: 9, phase: "ready" });
    s.draw();
    assert.deepEqual(s.asked(talkView.AUDIO), [[talkView.AUDIO, { session_id: 9, indicator_visible: true, output: talkAi.MANAGED_TTS, share_output: true }]]);
    s.api().answer({ session_id: 9, phase: "ready", sending_audio: true });
    // Ready and drawn, but without the screen's consent nothing of the screen is asked for.
    s.draw();
    assert.deepEqual(s.asked(talkView.SCREEN), []);
    s.api().share("vr", OPENAI.destination);
    assert.deepEqual(s.asked(talkView.SCREEN), []);
    const band = s.draw();
    assert.match(words(band), /talk_ai\.indicator\.screen/);
    assert.deepEqual(s.asked(talkView.SCREEN), [[talkView.SCREEN, talkAi.screenRequest(9, OPENAI.destination, "vr")]]);
    s.draw();
    assert.equal(s.asked(talkView.SCREEN).length, 1);
});

test("the band ends the conversation, and goes when the conversation ends", async context => {
    const s = await load(context);
    await s.api().start(OPENAI, { device: null, share: false });
    s.api().answer({ session_id: 2, phase: "ready" });
    const band = s.draw();
    const stop = find(band, node => node.props?.tone === "danger");
    assert.ok(stop);
    stop.props.onClick();
    assert.deepEqual(s.asked(talkView.STOP), [[talkView.STOP, undefined]]);
    s.api().answer({ session_id: null, phase: "idle" });
    assert.equal(s.draw(), null);
    // A failure ends it as well, and the voice that waited for it is not asked for.
    await s.api().start(OPENAI, { device: null, share: false });
    s.api().answer({ session_id: 3, phase: "connecting" });
    s.api().updateStatus({ session_id: 3, phase: "failed", error: "talk_unreachable" });
    assert.equal(s.draw(), null);
    assert.equal(s.asked(talkView.AUDIO).length, 1, "only the first conversation's voice");
});

// The settings window and the main window each draw the band (#1498). The window that did not start
// the conversation reads whom it is with from the core's status, and asks for neither the voice nor
// the screen: only the window that holds the user's consent does.
test("a window that did not start the conversation shows it from the status and asks for nothing", async context => {
    const s = await load(context);
    s.api().updateStatus({ session_id: 4, provider_id: "openai", provider_name: "OpenAI Realtime", phase: "connecting" });
    const connecting = s.draw();
    assert.equal(connecting?.props["data-talk-ai-indicator"], "connecting");
    s.api().updateStatus({ session_id: 4, provider_id: "openai", provider_name: "OpenAI Realtime", phase: "ready", sending_audio: true,
        screen_source: "monitor", sending_screen: true });
    const band = s.draw();
    assert.equal(band?.props["data-talk-ai-indicator"], "sending");
    assert.match(words(band), /talk_ai\.indicator\.screen/);
    s.draw();
    assert.deepEqual(s.asked(talkView.AUDIO), []);
    assert.deepEqual(s.asked(talkView.SCREEN), []);
    // The name is the status's, over the entry a start of this window named.
    assert.equal(talkView.partnerName({ status: talkAi.readStatus({ session_id: 4, provider_name: "OpenAI Realtime", phase: "ready" }), partner: null }),
        "OpenAI Realtime");
    assert.equal(talkView.partnerName({ status: talkAi.IDLE_STATUS, partner: { id: "vllm_omni", name: "vLLM-Omni" } }), "vLLM-Omni");
    assert.equal(talkView.partnerName({ status: talkAi.IDLE_STATUS, partner: null }), "");
});

// #1499: the band tells connecting, voice and voice with the screen apart by words and marks, says
// when the answer plays into the virtual microphone, and has the conversation's own controls; from
// the main window it opens the Talk AI page.
test("the band says what is sent without colour alone, and has the conversation's controls", async context => {
    const s = await load(context);
    const buttons = (band: TreeNode | null) => nodesIn(band).filter(node => node.type === kitStandIns.Button);
    const mark = (band: TreeNode | null) => find(band, node => node.props?.["data-state"] !== undefined)?.props["data-state"];
    s.api().updateStatus({ session_id: 8, provider_id: "vllm_omni", provider_name: "vLLM-Omni", phase: "connecting", manual_turns: true });
    let band = s.draw();
    assert.equal(mark(band), "connecting");
    assert.equal(band?.props["data-sending"], undefined);
    assert.deepEqual(buttons(band).map(node => node.props.children), ["talk_ai.stop", "talk_ai.indicator.settings"], "only ending while connecting");
    s.api().updateStatus({ session_id: 8, provider_id: "vllm_omni", provider_name: "vLLM-Omni", phase: "ready", manual_turns: true,
        sending_audio: true, share_output: true });
    band = s.draw();
    assert.equal(mark(band), "sending");
    assert.equal(band?.props["data-sending"], "voice");
    assert.ok(find(band, node => node.props?.["data-sent"] === "virtual_mic"), "the virtual microphone is said");
    assert.deepEqual(buttons(band).map(node => node.props.children),
        ["talk_ai.interrupt", "talk_ai.end_turn", "talk_ai.stop", "talk_ai.indicator.settings"]);
    for (const button of buttons(band)) button.props.onClick();
    assert.deepEqual(s.asked("/set/data/talk_ai_interrupt"), [["/set/data/talk_ai_interrupt", { session_id: 8 }]]);
    assert.deepEqual(s.asked("/set/data/talk_ai_end_turn"), [["/set/data/talk_ai_end_turn", { session_id: 8 }]]);
    assert.equal(s.asked(talkView.STOP).length, 1);
    assert.deepEqual(s.opened, [{ page: "talk_ai" }]);
    // The screen, and a service that ends turns itself: no "Done speaking".
    s.api().updateStatus({ session_id: 9, provider_id: "openai", provider_name: "OpenAI Realtime", phase: "ready", sending_audio: true,
        screen_source: "monitor", sending_screen: true });
    band = s.draw();
    assert.equal(band?.props["data-sending"], "voice_screen");
    assert.ok(find(band, node => node.props?.["data-sent"] === "screen"));
    assert.equal(find(band, node => node.props?.["data-sent"] === "virtual_mic"), null);
    assert.ok(!buttons(band).some(node => node.props.children === "talk_ai.end_turn"));
    // In the settings window the band does not offer to open the settings.
    s.settingsWindow.value = true;
    assert.ok(!buttons(s.draw()).some(node => node.props.children === "talk_ai.indicator.settings"));
});

// #1565: a proxy session's band says that the proxy answers into the virtual microphone and what it
// does now, by words and a mark of each state, with Stop the answer or Resume as its state allows.
test("a proxy session's band says what the proxy does, with its own controls", async context => {
    const s = await load(context);
    const buttons = (band: TreeNode | null) => nodesIn(band).filter(node => node.type === kitStandIns.Button);
    const proxy = (proxy_state: string) => s.api().updateStatus({ session_id: 12, mode: "proxy", provider_id: "local", provider_name: "Local server",
        phase: "ready", proxy_state, share_output: true });
    // The band of a proxy session is a part of its own, drawn as React would.
    const draw = () => {
        const part = s.draw();
        assert.ok(part && typeof part.type === "function", "the proxy's band");
        return drawWith(s.runtime, part);
    };
    proxy("answering");
    let band = draw();
    assert.equal(band?.props["data-talk-ai-indicator"], "proxy");
    assert.equal(band?.props["data-proxy-state"], "answering");
    // The state's own mark, beside its words.
    assert.ok(find(band, node => typeof node.type === "function" && node.props?.state === "answering"));
    assert.ok(find(band, node => node.props?.["data-sent"] === "virtual_mic"));
    assert.deepEqual(buttons(band).map(node => node.props.children),
        ["talk_ai.proxy.stop_answer", "talk_ai.proxy.stop", "talk_ai.indicator.settings"]);
    for (const button of buttons(band)) button.props.onClick();
    assert.equal(s.asked("/set/data/talk_ai_proxy_stop_answer").length, 1);
    assert.equal(s.asked(talkView.STOP).length, 1, "ending goes through the talk AI's end, which ends a proxy session too");
    proxy("yielded");
    band = draw();
    assert.deepEqual(buttons(band).map(node => node.props.children), ["talk_ai.proxy.resume", "talk_ai.proxy.stop", "talk_ai.indicator.settings"]);
    buttons(band)[0].props.onClick();
    assert.equal(s.asked("/set/data/talk_ai_proxy_resume").length, 1);
    // No voice or screen is sent by a proxy session: the conversation's requests never go.
    assert.deepEqual([s.asked(talkView.AUDIO), s.asked(talkView.SCREEN)], [[], []]);
});

// #1565: the hotkey and the tray's "Stop the answer" stop a proxy session's answer by its own
// request, never the conversation's.
test("Stop the answer from a hotkey or the tray goes to a proxy session's own request", async context => {
    const s = await load(context);
    const stopped: string[] = [];
    talkAiActions.talkAiActions.stopAnswer = () => { stopped.push("proxy"); };
    context.onTestFinished(() => { talkAiActions.talkAiActions.stopAnswer = null; });
    s.api().updateStatus({ session_id: 12, mode: "proxy", phase: "ready", proxy_state: "answering" });
    talkAiActions.talkAiActions.interrupt?.();
    assert.deepEqual(stopped, ["proxy"]);
    assert.deepEqual(s.asked("/set/data/talk_ai_interrupt"), []);
    s.api().updateStatus({ session_id: 13, mode: "direct", phase: "ready" });
    talkAiActions.talkAiActions.interrupt?.();
    assert.deepEqual(stopped, ["proxy"]);
    assert.equal(s.asked("/set/data/talk_ai_interrupt").length, 1);
});
