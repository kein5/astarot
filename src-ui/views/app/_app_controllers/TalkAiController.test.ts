import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../logics/talk_ai/talkAi.ts";
import * as talkAiActions from "../../../logics/talk_ai/talkAiActions.ts";
import * as talkView from "../../../logics/talk_ai/talkView.ts";

// The Talk AI controllers of the two windows (#1498): the main window keeps the status current, and
// a conversation that ended by a failure is said once, in the settings window while it is open and
// in the main window otherwise.

async function load(context: TestContext, { settingsWindow = true, settingsOpen = false } = {}) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const sent: string[] = [];
    const notices: string[] = [];
    const session = await loadModule<typeof import("../../../logics/talk_ai/useTalkAiSession.ts")>(
        new URL("../../../logics/talk_ai/useTalkAiSession.ts", import.meta.url), runtime, {
            "../common/ipcClient.ts": { sendCommand: async (endpoint: string) => { sent.push(endpoint); return true; } },
            "./talkAi.ts": talkAi, "./talkView.ts": talkView, "./talkAiActions.ts": talkAiActions,
        });
    const open = { value: settingsOpen };
    const module = await loadModule<typeof import("./TalkAiController.tsx")>(new URL("./TalkAiController.tsx", import.meta.url), runtime, {
        "@logics_common": {
            useIsBackendReady: () => ({ currentIsBackendReady: { data: true } }),
            useNotificationStatus: () => ({ showNotification_Error: (words: string) => { notices.push(words); } }),
        },
        "@store": { sessionRegistry: { backend_stopped: false } },
        "../../../logics/talk_ai/useTalkAiSession.ts": session,
        "../../../logics/talk_ai/talkAi.ts": talkAi,
        "../../../logics/talk_ai/talkView.ts": talkView,
        "../../../logics/common/settingsWindow.ts": {
            settingsHaveAWindow: () => settingsWindow,
            isSettingsWindowOpen: async () => open.value,
        },
    });
    const api = () => runtime.render(session.useTalkAiSession);
    const settle = () => new Promise(resolve => setTimeout(resolve, 0));
    return { runtime, module, api, sent, notices, open, settle };
}

const fail = (s: Awaited<ReturnType<typeof load>>) => {
    s.api().updateStatus({ session_id: 6, provider_name: "OpenAI Realtime", phase: "ready" });
    return () => s.api().updateStatus({ session_id: 6, phase: "failed", error: "talk_unreachable" });
};

test("the main window does not say a failure while the settings window is open", async context => {
    const s = await load(context, { settingsOpen: true });
    const failed = fail(s);
    s.runtime.render(s.module.TalkAiController);
    failed();
    s.runtime.render(s.module.TalkAiController);
    await s.settle();
    assert.deepEqual(s.notices, []);
});

test("the main window says a failure when the settings window is closed, or the settings have no window", async context => {
    for (const options of [{ settingsOpen: false }, { settingsWindow: false, settingsOpen: true }]) {
        const s = await load(context, options);
        const failed = fail(s);
        s.runtime.render(s.module.TalkAiController);
        failed();
        s.runtime.render(s.module.TalkAiController);
        await s.settle();
        assert.deepEqual(s.notices, ["talk_ai.ended_with_error"], JSON.stringify(options));
    }
});

test("the settings window says a failure, reads the status when it connects, and does not poll", async context => {
    const s = await load(context);
    const failed = fail(s);
    s.runtime.render(s.module.TalkAiViewController);
    assert.deepEqual(s.sent, [talkView.STATUS], "one read when it is connected");
    failed();
    s.runtime.render(s.module.TalkAiViewController);
    await s.settle();
    assert.deepEqual(s.notices, ["talk_ai.ended_with_error"]);
    // A status that was not open before says nothing.
    s.api().updateStatus({ session_id: 7, phase: "failed", error: "talk_unreachable" });
    s.runtime.render(s.module.TalkAiViewController);
    await s.settle();
    assert.equal(s.notices.length, 1);
    assert.deepEqual(s.sent, [talkView.STATUS]);
});
