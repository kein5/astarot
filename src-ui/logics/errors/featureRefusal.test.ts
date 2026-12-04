import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, unchecked } from "../test/hookHarness.ts";
import type { HookRuntime } from "../test/hookHarness.ts";
import { flush } from "../test/bridgeHarness.ts";
import { localeAt, readLocale } from "../test/locales.ts";
import { replyOf, voiceActionNotices } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import * as polledState from "../common/polledState.ts";
import * as routeState from "../voice/routeState.ts";
import * as pendingVoiceRequest from "../voice/pendingVoiceRequest.ts";
import * as realtimeCaptionState from "../transcription/realtimeCaptionState.ts";
import type { RealtimeAsrSettings } from "../transcription/useRealtimeASR.ts";
import { FEATURE_REPLY_WAIT_MS, QUIET_REFUSAL, SAYS_REFUSAL, refusalOf, wasSent } from "./featureRefusal.ts";

// #1328 (decided on 2026-12-01 in #1658): the features' requests say their own refusal. Each sends
// with requestCommand and errorPolicy "inline", reads the refusal from its answer, says it on its
// page, and reads again what the refusal may have changed; the receive routes say nothing of it
// (answerHandling.test.ts).

test("a refusal is read from the answer, with its code when it has one, and only a line that never went is not sent", () => {
    assert.deepEqual(SAYS_REFUSAL, { errorPolicy: "inline", timeoutMs: FEATURE_REPLY_WAIT_MS });
    assert.deepEqual(QUIET_REFUSAL, { errorPolicy: "silent", timeoutMs: FEATURE_REPLY_WAIT_MS });
    assert.ok(FEATURE_REPLY_WAIT_MS > 30000, "longer than a request that only waits for its lock");
    assert.deepEqual(refusalOf({ ok: false, reason: "refused", endpoint: "/run/x", status: 409, result: { error_code: "busy" } }),
        { endpoint: "/run/x", status: 409, code: "busy", result: { error_code: "busy" } });
    assert.equal(refusalOf({ ok: false, reason: "refused", endpoint: "/run/x", status: 500, result: "Internal error" })?.code, undefined);
    assert.equal(refusalOf({ ok: false, reason: "refused", endpoint: "/run/x", status: 400, result: { error_code: 7 } })?.code, undefined);
    assert.equal(refusalOf({ ok: true, endpoint: "/run/x", status: 200, result: null }), null);
    for (const reason of ["not_sent", "unconfirmed", "stopped", "relayed"] as const) assert.equal(refusalOf({ ok: false, reason }), null, reason);
    assert.deepEqual((["not_sent", "unconfirmed", "stopped", "relayed"] as const).map(reason => wasSent({ ok: false, reason })), [false, false, true, true]);
    assert.equal(wasSent({ ok: true, endpoint: "/run/x", status: 200, result: null }), true);
    assert.equal(wasSent({ ok: false, reason: "refused", endpoint: "/run/x", status: 409, result: null }), true);
});

// The voice, the speech servers, realtime recognition, the downloads and the runtime setups on one
// store: what they ask (with what each request said of itself, or "send" for one only sent), the
// refused stops and mutes they say where the user is, and the core's answers as `answer` gives them.
const domain = async (answer: (endpoint: string) => FeatureAnswer) => {
    const runtime: HookRuntime = hooks(), asked: [string, unknown][] = [], said: [string, string][] = [];
    const ipc = { "../common/ipcClient.ts": {
        sendCommand: async (endpoint: string) => { asked.push([endpoint, "send"]); return answer(endpoint) !== false; },
        requestCommand: async (endpoint: string, _data: unknown, options: unknown) => { asked.push([endpoint, options]); return replyOf(endpoint, answer(endpoint)); },
        AWAIT_ANSWER: {},
    } };
    const voiceModule = await loadModule<typeof import("../voice/useVoice.ts")>(new URL("../voice/useVoice.ts", import.meta.url), runtime, {
        "./routeState": routeState, "./pendingVoiceRequest.ts": pendingVoiceRequest, "./voiceActionNotice.ts": voiceActionNotices(said), ...ipc,
    });
    const speechModule = await loadModule<typeof import("../voice/useSpeechServers.ts")>(new URL("../voice/useSpeechServers.ts", import.meta.url), runtime, {
        "../common/polledState.ts": polledState, "./useVoice.ts": voiceModule, ...ipc,
    });
    const realtimeModule = await loadModule<typeof import("../transcription/useRealtimeASR.ts")>(new URL("../transcription/useRealtimeASR.ts", import.meta.url), runtime, {
        "@store": { Atom_MessageLogs: runtime.jotai.atom({ state: "ok", data: [] }), Atom_SwitchStates: runtime.jotai.atom({}) },
        "./realtimeCaptionState": realtimeCaptionState, ...ipc,
    });
    const downloadsModule = await loadModule<typeof import("../voice/useModelDownloads.ts")>(new URL("../voice/useModelDownloads.ts", import.meta.url), runtime, {
        "../common/polledState.ts": polledState, ...ipc,
    });
    const runtimesModule = await loadModule<typeof import("../voice/useVcRuntimes.ts")>(new URL("../voice/useVcRuntimes.ts", import.meta.url), runtime, {
        "../common/polledState.ts": polledState, ...ipc,
    });
    return {
        voice: () => runtime.render(voiceModule.useVoice), speech: () => runtime.render(speechModule.useSpeechServers),
        realtime: () => runtime.render(realtimeModule.useRealtimeASR), downloads: () => runtime.render(downloadsModule.useModelDownloads),
        runtimes: () => runtime.render(runtimesModule.useVcRuntimes),
        // What was asked after the request the test sent, in order, without its own options.
        after: (endpoint: string) => asked.slice(asked.findIndex(([sent]) => sent === endpoint) + 1).map(([sent]) => sent),
        asked, said,
    };
};

// A request the core refused without a code of its own gets one the UI makes, which the page shows
// from the sections it looks in (src-ui/logics/voice/uiErrorCodes.test.ts lists them).
const LOCALES = ["en", "ja"].map(language => ({ language, locale: readLocale(language) }));
type Domain = Awaited<ReturnType<typeof domain>>;
const FALLBACKS: { endpoint: string; data?: Record<string, unknown>; error: (s: Domain) => unknown; sections: string[] }[] = [
    { endpoint: "/run/start_vc_runtime_setup", error: s => s.runtimes().error, sections: ["vc_runtime.errors"] },
    { endpoint: "/get/data/vc_runtime_state", error: s => s.runtimes().error, sections: ["vc_runtime.errors"] },
    { endpoint: "/run/start_model_download", data: { id: "model" }, error: s => s.downloads().error, sections: ["model_downloads.errors"] },
    { endpoint: "/run/register_user_model", data: { id: "user:1" }, error: s => s.downloads().error, sections: ["model_downloads.errors"] },
    { endpoint: "/run/enable_tts", error: s => s.voice().ttsError, sections: ["voice_ui.errors", "voice.input_errors"] },
    { endpoint: "/run/disable_tts", error: s => s.voice().ttsError, sections: ["voice_ui.errors", "voice.input_errors"] },
    { endpoint: "/run/start_speech_server", data: { profile: "asr" }, error: s => s.speech().error, sections: ["speech_servers.errors", "voice_ui.errors"] },
    { endpoint: "/run/start_realtime_asr", data: { source: "mic" }, error: s => s.realtime().error, sections: ["realtime_toggle", "voice_ui.errors"] },
    { endpoint: "/run/start_direct_voice", data: { mode: "passthrough" }, error: s => s.voice().directError, sections: ["voice_setup_errors", "voice_ui.errors"] },
    { endpoint: "/get/data/voice_status", error: s => s.voice().error, sections: ["voice_ui.errors", "voice.input_errors"] },
];
for (const { endpoint, data, error, sections } of FALLBACKS) {
    test(`a refused ${endpoint} gives its page the code, or one the page has a text for`, async () => {
        const coded = await domain(sent => sent === endpoint ? { status: 409, result: { error_code: "feature_code" } } : true);
        const send = (s: Domain) => endpoint.includes("vc_runtime") ? s.runtimes().send(endpoint, data)
            : endpoint.includes("model_download") || endpoint.includes("user_model") ? s.downloads().send(endpoint, data)
            : endpoint.includes("speech_server") ? s.speech().send(endpoint, data)
            : endpoint.includes("realtime_asr") ? s.realtime().send(endpoint, data) : s.voice().send(endpoint, data);
        await send(coded);
        assert.equal(error(coded), "feature_code");
        const made = await domain(sent => sent === endpoint ? { status: 500, result: "Internal error" } : true);
        await send(made);
        const code = String(error(made));
        assert.notEqual(code, "null");
        for (const { language, locale } of LOCALES) {
            assert.ok(sections.some(section => typeof localeAt(locale, `${section}.${code}`) === "string"), `${language}: ${code}`);
        }
        assert.ok(coded.asked.filter(([sent]) => sent === endpoint).every(([, options]) =>
            typeof options === "object" && options !== null && Reflect.get(options, "errorPolicy") === "inline"), "it says its own refusal");
    });
}

test("a refused speech server request reads the servers' state again, unless it was that read; a failed save, the settings", async () => {
    const s = await domain(endpoint => endpoint.startsWith("/get/") && endpoint !== "/get/data/speech_server_state" ? true
        : { status: endpoint === "/set/data/speech_server_settings" ? 500 : 409, result: { error_code: "speech_server_busy" } });
    await s.speech().send("/run/start_speech_server", { profile: "asr" });
    assert.deepEqual([s.speech().error, s.after("/run/start_speech_server")], ["speech_server_busy", ["/get/data/speech_server_state"]]);
    s.asked.length = 0;
    await s.speech().send("/get/data/speech_server_state");
    assert.deepEqual(s.after("/get/data/speech_server_state"), []);
    s.asked.length = 0;
    await s.speech().send("/set/data/speech_server_settings", {});
    assert.deepEqual(s.after("/set/data/speech_server_settings").sort(), ["/get/data/speech_server_settings", "/get/data/speech_server_state"]);
});

// The read after a save the core failed (500) is not the user's request: the save's refusal stays on
// the page while the read's answer shows the settings (the routes give it to updateSettings). A
// request of the user's, such as the read when the page opens, clears it.
test("a save the core failed keeps its refusal while the settings are read again", async () => {
    const s = await domain(endpoint => endpoint.startsWith("/get/") ? true : { status: 500, result: { error_code: "settings_save_failed" } });
    await s.speech().send("/set/data/speech_server_settings", {});
    await flush();
    s.speech().updateSettings(null);
    assert.deepEqual([s.speech().error, s.after("/set/data/speech_server_settings").sort()],
        ["settings_save_failed", ["/get/data/speech_server_settings", "/get/data/speech_server_state"]]);
    await s.speech().send("/get/data/speech_server_settings");
    assert.equal(s.speech().error, null);

    await s.realtime().send("/set/data/realtime_asr_settings", {});
    await flush();
    // Test data: settings with only what the hook compares.
    s.realtime().updateSettings(unchecked<RealtimeAsrSettings>({ server: "bundled", model: "first", mic: {}, speaker: {} }));
    assert.deepEqual([s.realtime().error, s.after("/set/data/realtime_asr_settings")], ["settings_save_failed", ["/get/data/realtime_asr_settings"]]);
    await s.realtime().send("/get/data/realtime_asr_settings");
    assert.equal(s.realtime().error, null);
});

test("a refused TTS switch reads the voice status again, and a cancelled ON is not reported", async () => {
    const s = await domain(endpoint => endpoint === "/run/enable_tts" ? { status: 409, result: { error_code: "tts_engine_missing" } }
        : endpoint === "/run/disable_tts" ? { status: 409, result: { error_code: "tts_enable_cancelled" } } : true);
    s.voice().updateStatus({ observation_id: "1", tts_generation: 2, tts_enabled: false });
    await s.voice().send("/run/enable_tts", { generation: 2 });
    assert.deepEqual([s.voice().ttsError, s.voice().ttsPending, s.after("/run/enable_tts")], ["tts_engine_missing", null, ["/get/data/voice_status"]]);
    await s.voice().send("/run/disable_tts");
    assert.equal(s.voice().ttsError, null, "the OFF was sent: the error was cleared, and its cancel says nothing");
});

test("a refused direct voice request reads its state again when the core may have changed it", async () => {
    for (const status of [404, 423, 500]) {
        const s = await domain(endpoint => endpoint === "/get/data/direct_voice_sources" ? true : { status, result: { error_code: "source_missing" } });
        await s.voice().send("/run/start_direct_voice", { mode: "passthrough" });
        assert.deepEqual([s.voice().directError, s.voice().directPending, s.after("/run/start_direct_voice")],
            ["source_missing", null, ["/get/data/direct_voice_state"]], String(status));
        s.asked.length = 0;
        await s.voice().send("/get/data/direct_voice_state");
        assert.deepEqual(s.after("/get/data/direct_voice_state"), [], `${status}: not that read again`);
    }
    const s = await domain(() => ({ status: 409, result: { error_code: "source_missing" } }));
    await s.voice().send("/run/stop_direct_voice");
    assert.deepEqual([s.voice().directError, s.after("/run/stop_direct_voice")], ["source_missing", []]);
});

test("a refused voice settings save stays on the voice page, and one the core failed reads the settings again", async () => {
    const s = await domain(endpoint => endpoint === "/get/data/voice_settings" ? true
        : { status: endpoint === "/set/data/voice_settings" ? 400 : 500, result: { error_code: "VOICE_SETTINGS_INVALID" } });
    await s.voice().send("/set/data/voice_settings", { mode: "original" });
    assert.deepEqual([s.voice().error, s.after("/set/data/voice_settings"), s.said], ["VOICE_SETTINGS_INVALID", [], []]);
    const failed = await domain(endpoint => endpoint === "/get/data/voice_settings" ? true : { status: 500, result: "Internal error" });
    await failed.voice().send("/set/data/voice_settings", { mode: "original" });
    assert.deepEqual([failed.voice().error, failed.after("/set/data/voice_settings")], ["voice_request_failed", ["/get/data/voice_settings"]]);
});

test("a refused mute or resume is said where the user is as well; a model's options are not the voice's to say", async () => {
    const s = await domain(() => ({ status: 409, result: { error_code: "voice_route_closed" } }));
    await s.voice().send("/run/mute_voice");
    await s.voice().send("/run/resume_voice");
    assert.deepEqual([s.voice().error, s.said], ["voice_route_closed", [["/run/mute_voice", "voice_route_closed"], ["/run/resume_voice", "voice_route_closed"]]]);
    // A model's options, an engine's voices and the rename notice leave their refusal to the notice,
    // as before. An engine's check waits for its answer, with the notice's policy, to end itself on a
    // refusal (#1334); the others are only sent.
    const other = await domain(() => true);
    for (const [endpoint, how] of [["/get/data/tts_model_options", "send"], ["/get/data/tts_engine_voices", {}],
        ["/set/disable/managed_route_rename_notice", "send"]] as const) {
        await other.voice().send(endpoint, { role: "japanese", engine: "voicevox" });
        assert.deepEqual(other.asked.filter(([sent]) => sent === endpoint).map(([, asked]) => asked), [how], endpoint);
    }
});

// The term dictionary's requests go through realtime recognition's send, but are not its own: the
// button says what came of them.
test("realtime recognition says the refusals of its own requests only", async () => {
    const s = await domain(() => ({ status: 400, result: { error_code: "realtime_vocabulary_invalid" } }));
    const answer = await s.realtime().send("/run/export_vocabulary", {}, { errorPolicy: "inline" });
    assert.deepEqual([s.realtime().error, typeof answer === "object" && answer !== null ? answer.status : answer], [null, 400]);
    assert.deepEqual(s.asked, [["/run/export_vocabulary", { errorPolicy: "inline" }]]);
    await s.realtime().send("/run/start_realtime_asr", { source: "mic" });
    assert.equal(s.realtime().error, "realtime_vocabulary_invalid");
    await flush();
});
