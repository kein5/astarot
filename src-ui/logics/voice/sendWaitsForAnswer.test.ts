import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as polledState from "../common/polledState.ts";
import * as routeState from "./routeState.ts";
import * as pendingVoiceRequest from "./pendingVoiceRequest.ts";
import * as realtimeCaptionState from "../transcription/realtimeCaptionState.ts";

// #1327: a page that reads the answer to its request says so (AWAIT_ANSWER), and the hook that
// sends passes that on (ipcClient.sendOrRequest, #1326); a request that does not say so is only
// sent, as before.
for (const [file, hookName, endpoint] of [
    ["./useVoice.ts", "useVoice", "/set/data/voice_settings"],
    ["./useSpeechServers.ts", "useSpeechServers", "/set/data/speech_server_settings"],
    ["../transcription/useRealtimeASR.ts", "useRealtimeASR", "/set/data/realtime_asr_settings"],
] as const) {
    test(`${hookName}'s send passes on that its caller reads the answer`, async () => {
        const runtime = hooks(), sent: unknown[][] = [];
        const awaitAnswer = { awaited: true };
        const dependencies = {
            "../common/polledState.ts": polledState, "./routeState": routeState, "./pendingVoiceRequest.ts": pendingVoiceRequest,
            "./realtimeCaptionState": realtimeCaptionState,
            "@store": { Atom_MessageLogs: "logs" },
            "../common/ipcClient.ts": { sendOrRequest: async (...args: unknown[]) => { sent.push(args); return true; } },
        };
        const voice = await loadModule(new URL("./useVoice.ts", import.meta.url), runtime, dependencies);
        const module: Record<string, unknown> = file === "./useVoice.ts" ? voice
            : await loadModule(new URL(file, import.meta.url), runtime, { ...dependencies, "./useVoice.ts": voice });
        const useHook = module[hookName];
        assert.ok(typeof useHook === "function");
        const hook = runtime.render(() => Reflect.apply(useHook, undefined, []));
        const send = Reflect.get(hook, "send");
        assert.ok(typeof send === "function");
        await send(endpoint, { a: 1 }, awaitAnswer);
        await send(endpoint, { a: 2 });
        assert.deepEqual(sent, [[endpoint, { a: 1 }, awaitAnswer], [endpoint, { a: 2 }, undefined]]);
        runtime.unmount();
    });
}
