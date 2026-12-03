import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import * as talkAi from "../../../logics/talk_ai/talkAi.ts";
import * as avatarSettings from "../../../logics/avatarOverlay/avatarSettings.ts";
import * as windowFailures from "../../../logics/common/windowFailures.ts";
import { IDLE_CUE } from "../../../logics/avatarOverlay/cues.ts";
import type { AvatarCue } from "../../../logics/avatarOverlay/cues.ts";

type Listener = (event: { payload: unknown }) => void;
interface State {
    ready: boolean;
    enabled: boolean;
    model: string;
    corner: string;
    size: number;
    phase: string;
    mode: string;
    cue: AvatarCue;
    count: number;
}

async function setup(context: TestContext, { supported = true, fail = (_command: string, _args?: Record<string, unknown>): unknown => null } = {}) {
    const runtime = hooks(), calls: [string, Record<string, unknown> | undefined][] = [], notices: [string, unknown][] = [];
    const state: State = { ready: true, enabled: true, model: "C:\\Avatars\\Mio.vrm", corner: "bottom_right", size: 40,
        phase: "idle", mode: "direct", cue: IDLE_CUE, count: 0 };
    const invoke = async (command: string, args?: Record<string, unknown>) => {
        calls.push([command, args]);
        const failure = fail(command, args);
        if (failure) throw failure;
        return command === "caption_overlay_supported" ? supported : undefined;
    };
    const listeners = new Map<string, Listener>();
    const { AvatarOverlayController } = await loadModule<typeof import("./AvatarOverlayController.tsx")>(new URL("./AvatarOverlayController.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke },
        "@tauri-apps/api/event": { listen: async (name: string, callback: Listener) => { listeners.set(name, callback); return () => listeners.delete(name); } },
        "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready } }),
            useNotificationStatus: () => ({ showNotification_Error: (message: string, options: unknown) => notices.push([message, options]) }) },
        "@logics_configs": { useTalkAi: () => ({ currentTalkAiAvatarOverlay: { data: state.enabled }, currentTalkAiAvatarModel: { data: state.model },
            currentTalkAiAvatarCorner: { data: state.corner }, currentTalkAiAvatarSize: { data: state.size } }) },
        "../../../logics/talk_ai/useTalkAiSession.ts": { useTalkAiSession: () => ({ view: { status: {
            session_id: state.phase === "idle" ? null : 4, mode: state.mode, phase: state.phase } } }) },
        "../../../logics/talk_ai/talkAi.ts": talkAi,
        "../../../logics/avatarOverlay/useTalkAiAvatar.ts": { useTalkAiAvatar: () => ({ cue: state.cue, count: state.count }) },
        "../../../logics/avatarOverlay/avatarSettings.ts": avatarSettings,
        "../../../logics/common/windowFailures.ts": windowFailures,
    });
    const render = async () => {
        runtime.render(AvatarOverlayController); await flush();
        runtime.render(AvatarOverlayController); await flush();
    };
    await render();
    context.onTestFinished(() => runtime.unmount());
    const of = (name: string) => calls.filter(([command]) => command === name).map(([, args]) => args);
    return { state, calls, notices, render, listeners, of };
}

test("the avatar's window opens only while a conversation with the talk AI is open, with the file, corner and size", async context => {
    const s = await setup(context);
    assert.deepEqual(s.of("avatar_overlay_set"), [{ open: false, model: "C:\\Avatars\\Mio.vrm", corner: "bottom_right", size: 40 }]);
    s.state.phase = "connecting";
    await s.render();
    assert.deepEqual(s.of("avatar_overlay_set").at(-1), { open: true, model: "C:\\Avatars\\Mio.vrm", corner: "bottom_right", size: 40 });
    s.state.corner = "bottom_left"; s.state.size = 60;
    await s.render();
    assert.deepEqual(s.of("avatar_overlay_set").at(-1), { open: true, model: "C:\\Avatars\\Mio.vrm", corner: "bottom_left", size: 60 });
    // A proxy session answers in the user's voice: the AI's avatar does not show for it.
    s.state.mode = "proxy";
    await s.render();
    assert.equal(s.of("avatar_overlay_set").at(-1)?.open, false);
    s.state.mode = "direct"; s.state.enabled = false;
    await s.render();
    assert.equal(s.of("avatar_overlay_set").at(-1)?.open, false);
    s.state.enabled = true; s.state.model = "";
    await s.render();
    assert.equal(s.of("avatar_overlay_set").at(-1)?.open, false);
});

test("each cue reaches the open window, and none while it is closed", async context => {
    const s = await setup(context);
    s.state.cue = { state: "listening", emotion: null, emotion_weight: 0, tone: null }; s.state.count = 1;
    await s.render();
    assert.deepEqual(s.of("avatar_overlay_cue"), [], "closed");
    s.state.phase = "ready";
    await s.render();
    // Opening hands over the last cue, so the avatar starts from what it shows now.
    assert.deepEqual(s.of("avatar_overlay_cue"), [{ cue: s.state.cue }]);
    const speaking: AvatarCue = { state: "speaking", emotion: "happy", emotion_weight: 1, tone: { frame_ms: 40, level: [0.5], pitch: [0], brightness: [0.3] } };
    s.state.cue = speaking; s.state.count = 2;
    await s.render();
    // The same cue again is a new one.
    s.state.count = 3;
    await s.render();
    assert.deepEqual(s.of("avatar_overlay_cue").slice(1), [{ cue: speaking }, { cue: speaking }]);
});

test("a window that cannot open is said once, and a model the window cannot show is said in its own words", async context => {
    const s = await setup(context, { fail: command => command === "avatar_overlay_set" ? "avatar_overlay_no_monitor" : null });
    s.state.phase = "ready";
    await s.render();
    s.state.size = 60;
    await s.render();
    assert.deepEqual(s.notices, [["common_error.window.avatar_overlay_no_monitor", { category_id: "avatar_overlay_open_failed" }]]);
    s.listeners.get("avatar-overlay-problem")?.({ payload: "avatar_overlay_model_missing" });
    s.listeners.get("avatar-overlay-problem")?.({ payload: "<b>" });
    assert.deepEqual(s.notices.slice(1), [
        ["talk_ai.avatar.problem.avatar_overlay_model_missing", { category_id: "avatar_overlay_model_failed" }],
        ["talk_ai.avatar.problem.other", { category_id: "avatar_overlay_model_failed" }],
    ]);
});

test("a desktop that cannot keep a window above a game asks for no window", async context => {
    const s = await setup(context, { supported: false });
    s.state.phase = "ready";
    await s.render();
    assert.deepEqual(s.of("avatar_overlay_set"), []);
    assert.equal(s.listeners.has("avatar-overlay-problem"), false);
});

test("a close that fails is asked again a few times, then the user is told once", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const s = await setup(context, { fail: (command, args) => command === "avatar_overlay_set" && args?.open === false ? "gone wrong" : null });
    s.state.phase = "ready";
    await s.render();
    s.state.phase = "idle";
    await s.render();
    for (let i = 0; i < 5; i++) {
        vi.advanceTimersByTime(1000);
        await s.render();
    }
    const closes = s.of("avatar_overlay_set").filter(args => args?.open === false).length;
    // The first render's close, the close after the conversation, and three retries.
    assert.equal(closes, 5);
    assert.deepEqual(s.notices, [["common_error.window.avatar_overlay_close_failed", { category_id: "avatar_overlay_close_failed" }]]);
});
