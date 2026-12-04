import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as firstRunSetup from "./firstRunSetup.ts";

// What the speech recognition needs, read from the saved settings: the engine, the realtime
// server and the speech server's paths. The first-run setup, the first screen and the recognition
// page read it.
interface Saved {
    ready: boolean;
    engine: { state: string; data?: string | null };
    realtime: object | null;
    speech: object | null;
}

async function recognition(saved: Saved) {
    const runtime = hooks();
    const { useRecognitionState } = await loadModule<typeof import("./useRecognitionState.ts")>(new URL("./useRecognitionState.ts", import.meta.url), runtime, {
        "@store": { useStore_IsBackendReady: () => ({ currentIsBackendReady: { data: saved.ready } }) },
        "@logics_configs": { useTranscription: () => ({ currentSelectedTranscriptionEngine: saved.engine }) },
        "../transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: saved.realtime }) },
        "../voice/useSpeechServers": { useSpeechServers: () => ({ settings: saved.speech }) },
        "./firstRunSetup.ts": firstRunSetup,
    });
    return runtime.render(useRecognitionState);
}

const PATHS = { model: "/models/asr.gguf", vad_model: "/models/vad.gguf" };
const local = { ready: true, engine: { state: "ok", data: "SpeechCpp" }, realtime: { server: "bundled" }, speech: { profiles: { asr: PATHS } } };

test("the bundled server with both models is ready, and the values it was read from come back", async () => {
    assert.deepEqual(await recognition(local), { state: "ready", engine: "SpeechCpp", server: "bundled", paths: PATHS });
    const empty = { model: "", vad_model: "" };
    assert.deepEqual(await recognition({ ...local, speech: { profiles: { asr: empty } } }),
        { state: "needs_setup", engine: "SpeechCpp", server: "bundled", paths: empty });
    assert.equal((await recognition({ ...local, realtime: { server: "external" } })).state, "own_server");
    assert.equal((await recognition({ ...local, engine: { state: "ok", data: "Deepgram" } })).state, "cloud");
});

test("nothing is known before the engine has sent its settings", async () => {
    // The core not ready yet: what the lists hold is only their default.
    assert.deepEqual(await recognition({ ...local, ready: false }), { state: "unknown", engine: "SpeechCpp", server: "bundled", paths: PATHS });
    // The engine's answer still pending: no engine, so nothing is shown as needing setup.
    assert.deepEqual(await recognition({ ...local, engine: { state: "pending", data: "SpeechCpp" } }),
        { state: "unknown", engine: undefined, server: "bundled", paths: PATHS });
    // The settings of the servers not come yet: no server and no paths.
    assert.deepEqual(await recognition({ ...local, realtime: null, speech: null }),
        { state: "unknown", engine: "SpeechCpp", server: undefined, paths: null });
    // A profile list without the recognition's.
    assert.deepEqual(await recognition({ ...local, speech: { profiles: {} } }), { state: "unknown", engine: "SpeechCpp", server: "bundled", paths: null });
});

test("an answer with no engine chosen yet asks for the setup", async () => {
    assert.deepEqual(await recognition({ ...local, engine: { state: "ok", data: null } }),
        { state: "needs_setup", engine: null, server: "bundled", paths: PATHS });
});
