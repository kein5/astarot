import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import * as talkAi from "./talkAi.ts";
import * as talkView from "./talkView.ts";
import type { TalkAiActions } from "./talkAiActions.ts";

// #1501: what the hotkeys, the tray menu, the control panel and the sending pill may do to an open
// Talk AI conversation, through the handlers the session puts in talkAiActions when it loads.
async function setup() {
    const runtime = hooks(), sent: [string, unknown][] = [];
    const actions: TalkAiActions = { stop: null, interrupt: null, endTurn: null };
    const { useTalkAiSession } = await loadModule<typeof import("./useTalkAiSession.ts")>(new URL("./useTalkAiSession.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { sendCommand: async (endpoint: string, data?: unknown) => { sent.push([endpoint, data]); return true; } },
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
