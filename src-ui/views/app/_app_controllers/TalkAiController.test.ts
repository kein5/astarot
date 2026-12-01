import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../logics/talk_ai/talkAi.ts";
import * as talkAiActions from "../../../logics/talk_ai/talkAiActions.ts";
import * as talkView from "../../../logics/talk_ai/talkView.ts";
import { replyOf } from "../../../logics/test/featureAnswers.ts";

// The Talk AI controllers of the two windows (#1498): the main window keeps the status current, and
// a conversation that ended by a failure is said once, in the settings window while it is open and
// in the main window otherwise.

interface LoadOptions {
    settingsWindow?: boolean;
    settingsOpen?: boolean;
    // The settings window cannot be asked whether it is open.
    askFails?: boolean;
    // Words that show the keys and the values they were given, instead of the keys alone.
    wordy?: boolean;
}

// What i18next does with a list of keys: the first it has; here, the list and the values as they came.
const wordyT = (key: string | string[], options?: object) => JSON.stringify(options ? [key, options] : key);

async function load(context: TestContext, { settingsWindow = true, settingsOpen = false, askFails = false, wordy = false }: LoadOptions = {}) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const sent: string[] = [];
    const notices: string[] = [];
    const session = await loadModule<typeof import("../../../logics/talk_ai/useTalkAiSession.ts")>(
        new URL("../../../logics/talk_ai/useTalkAiSession.ts", import.meta.url), runtime, {
            // The session's requests wait for their answer (#1328): each one the core took.
            "../common/ipcClient.ts": { requestCommand: async (endpoint: string) => { sent.push(endpoint); return replyOf(endpoint, true); } },
            "./talkAi.ts": talkAi, "./talkView.ts": talkView, "./talkAiActions.ts": talkAiActions,
        });
    const open = { value: settingsOpen };
    // The core's readiness and whether it stopped, which the test changes.
    const core = { ready: true, registry: { backend_stopped: false } };
    const module = await loadModule<typeof import("./TalkAiController.tsx")>(new URL("./TalkAiController.tsx", import.meta.url), runtime, {
        ...(wordy ? { "@useI18n": { useI18n: () => ({ t: wordyT }) } } : {}),
        "@logics_common": {
            useIsBackendReady: () => ({ currentIsBackendReady: { data: core.ready } }),
            useNotificationStatus: () => ({ showNotification_Error: (words: string) => { notices.push(words); } }),
        },
        "@store": { sessionRegistry: core.registry },
        "../../../logics/talk_ai/useTalkAiSession.ts": session,
        "../../../logics/talk_ai/talkAi.ts": talkAi,
        "../../../logics/talk_ai/talkView.ts": talkView,
        "../../../logics/common/settingsWindow.ts": {
            settingsHaveAWindow: () => settingsWindow,
            isSettingsWindowOpen: async () => {
                if (askFails) throw new Error("no shell");
                return open.value;
            },
        },
    });
    const api = () => runtime.render(session.useTalkAiSession);
    const settle = () => new Promise(resolve => setTimeout(resolve, 0));
    return { runtime, module, api, sent, notices, open, core, settle };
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

// The core may end a conversation by a failure without saying which: the general words say it.
test("a failure that names no reason is said with the general reason", async context => {
    const s = await load(context, { settingsOpen: false, wordy: true });
    s.api().updateStatus({ session_id: 6, provider_name: "OpenAI Realtime", phase: "connecting" });
    s.runtime.render(s.module.TalkAiController);
    s.api().updateStatus({ session_id: 6, phase: "failed" });
    s.runtime.render(s.module.TalkAiController);
    await s.settle();
    const reason = wordyT(["talk_ai.errors.other", "talk_ai.errors.other"], { code: "-" });
    assert.deepEqual(s.notices, [wordyT("talk_ai.ended_with_error", { reason })]);
});

// Only the settings window's own answer keeps the main window quiet: no answer, and it says it.
test("the main window says a failure when it cannot ask whether the settings window is open", async context => {
    const s = await load(context, { settingsOpen: true, askFails: true });
    const failed = fail(s);
    s.runtime.render(s.module.TalkAiController);
    failed();
    s.runtime.render(s.module.TalkAiController);
    await s.settle();
    assert.deepEqual(s.notices, ["talk_ai.ended_with_error"]);
});

test("while a conversation is open the main window asks for its status each second, unless the core stopped", async context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const s = await load(context);
    s.runtime.render(s.module.TalkAiController);
    vi.advanceTimersByTime(s.module.TALK_AI_POLL_MS);
    assert.deepEqual(s.sent, [], "no conversation, no question");
    s.api().updateStatus({ session_id: 6, provider_name: "OpenAI Realtime", phase: "ready" });
    s.runtime.render(s.module.TalkAiController);
    vi.advanceTimersByTime(s.module.TALK_AI_POLL_MS - 1);
    assert.deepEqual(s.sent, []);
    vi.advanceTimersByTime(1);
    vi.advanceTimersByTime(s.module.TALK_AI_POLL_MS);
    assert.deepEqual(s.sent, [talkView.STATUS, talkView.STATUS]);
    // A core that stopped is not asked; the conversation is still open as far as the window knows.
    s.core.registry.backend_stopped = true;
    vi.advanceTimersByTime(s.module.TALK_AI_POLL_MS * 3);
    assert.equal(s.sent.length, 2);
    s.core.registry.backend_stopped = false;
    vi.advanceTimersByTime(s.module.TALK_AI_POLL_MS);
    assert.equal(s.sent.length, 3);
    // The conversation ended: the questions stop.
    s.api().updateStatus({ session_id: null, phase: "idle" });
    s.runtime.render(s.module.TalkAiController);
    vi.advanceTimersByTime(s.module.TALK_AI_POLL_MS * 3);
    assert.equal(s.sent.length, 3);
});

test("the settings window reads the status only once the core is ready", async context => {
    const s = await load(context);
    s.core.ready = false;
    s.runtime.render(s.module.TalkAiViewController);
    assert.deepEqual(s.sent, []);
    s.core.ready = true;
    s.runtime.render(s.module.TalkAiViewController);
    s.runtime.render(s.module.TalkAiViewController);
    assert.deepEqual(s.sent, [talkView.STATUS]);
});
