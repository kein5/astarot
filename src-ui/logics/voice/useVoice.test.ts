import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { deferred } from "../test/bridgeHarness.ts";
import * as routeState from "./routeState.ts";
import * as pendingVoiceRequest from "./pendingVoiceRequest.ts";
import { replyOf, voiceActionNotices } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";

// The voice's requests as the settings pages and the switches send them: the checks that wait for
// the answer to their own request, the switches whose answer is confirmed within 5 seconds, and a
// request that could not be sent.

// sent: whether the request went out (false: it could not be sent), at once or later, or how the
// core answered one that waits for its answer (errors/featureRefusal.ts).
// "unconfirmed": a request that waits for its answer, whose wait ran out without one.
type Sent = FeatureAnswer | "unconfirmed";
async function load(context: TestContext, sent: (endpoint: string) => Sent | Promise<Sent> = () => true) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const requests: [string, unknown][] = [], said: [string, string][] = [];
    const voice = await loadModule<typeof import("./useVoice.ts")>(new URL("./useVoice.ts", import.meta.url), runtime, {
        "./routeState": routeState, "./pendingVoiceRequest.ts": pendingVoiceRequest, "./voiceActionNotice.ts": voiceActionNotices(said),
        "../common/ipcClient.ts": {
            sendCommand: async (endpoint: string, data?: unknown) => { requests.push([endpoint, data]); return await sent(endpoint) !== false; },
            requestCommand: async (endpoint: string, data?: unknown) => {
                requests.push([endpoint, data]);
                const answer = await sent(endpoint);
                return answer === "unconfirmed" ? { ok: false, reason: "unconfirmed" } : replyOf(endpoint, answer);
            },
            AWAIT_ANSWER: {},
        },
    });
    const render = () => runtime.render(voice.useVoice);
    return { render, requests, said };
}

test("a model's options are taken from the answer to the newest request of its role", async context => {
    const s = await load(context);
    await s.render().send("/get/data/tts_model_options", { role: "japanese" });
    const first = s.render().modelOptions.japanese?.request_id ?? "";
    assert.match(first, /^ui-\d+-\d+$/);
    assert.deepEqual(s.render().modelOptions.japanese, { request_id: first, options: null }, "waiting for its answer");
    await s.render().send("/get/data/tts_model_options", { role: "japanese" });
    await s.render().send("/get/data/tts_model_options", { role: "multilingual" });
    const second = s.render().modelOptions.japanese?.request_id ?? "", other = s.render().modelOptions.multilingual?.request_id ?? "";
    assert.notEqual(second, first);
    assert.deepEqual(s.requests, [["/get/data/tts_model_options", { role: "japanese", request_id: first }],
        ["/get/data/tts_model_options", { role: "japanese", request_id: second }], ["/get/data/tts_model_options", { role: "multilingual", request_id: other }]]);
    // The older request's answer is not taken: it may be for a server or a URL changed since.
    s.render().updateModelOptions({ role: "japanese", request_id: first, server: "bundled", options: { model: "older" } });
    assert.equal(s.render().modelOptions.japanese?.options, null);
    const answer = { role: "japanese", request_id: second, server: "bundled", options: { model: "irodori", instructions: false } };
    s.render().updateModelOptions(answer);
    const multilingual = { role: "multilingual", request_id: other, server: "external", options: { model: "qwen3", instructions: true } };
    s.render().updateModelOptions(multilingual);
    assert.deepEqual(s.render().modelOptions, { japanese: answer, multilingual });
});

test("an engine's voices are taken from the answer to the newest check, and the catalog's checks are kept apart", async context => {
    const s = await load(context);
    await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" });
    const edited = s.render().engineVoices?.request_id ?? "";
    assert.match(edited, /^ui-\d+-\d+$/);
    assert.deepEqual(s.render().engineVoices, { request_id: edited, engine: "voicevox", pending: true, voices: [] });
    // The model catalog checks the saved engine: only the three fields the core takes are sent.
    await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021", catalog: true });
    const check = s.render().engineChecks.voicevox?.request_id ?? "";
    assert.match(check, /^catalog-\d+-\d+$/);
    assert.deepEqual(s.requests, [["/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021", request_id: edited }],
        ["/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021", request_id: check }]]);
    assert.deepEqual(s.render().engineChecks, { voicevox: { request_id: check, pending: true } });
    // The catalog's answer is its own: the check being edited still waits.
    s.render().updateEngineVoices({ request_id: check, engine: "voicevox", connected: true, version: "0.22.0", voices: [], error_code: null });
    assert.deepEqual(s.render().engineChecks, { voicevox: { request_id: check, pending: false, connected: true, version: "0.22.0", error_code: null } });
    assert.equal(s.render().engineVoices?.pending, true);
    const voices = { request_id: edited, engine: "voicevox", connected: true, version: "0.22.0", voices: [{ id: "3", speaker: "Zundamon", style: "Normal" }], error_code: null };
    s.render().updateEngineVoices(voices);
    assert.deepEqual(s.render().engineVoices, voices);
    // An older check's answer changes neither.
    await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021", catalog: true });
    const newer = s.render().engineChecks.voicevox;
    s.render().updateEngineVoices({ request_id: check, engine: "voicevox", connected: false, version: null, voices: [], error_code: "tts_engine_not_ready" });
    s.render().updateEngineVoices({ ...voices, request_id: "ui-1-0", voices: [] });
    assert.deepEqual([s.render().engineChecks.voicevox, s.render().engineVoices], [newer, voices]);
    // A failed check says so, without a version.
    s.render().updateEngineVoices({ request_id: newer?.request_id, engine: "voicevox", connected: false, version: null, voices: [], error_code: "tts_engine_not_ready" });
    assert.deepEqual(s.render().engineChecks.voicevox, { request_id: newer?.request_id, pending: false, connected: false, version: null, error_code: "tts_engine_not_ready" });
});

test("a check that could not be sent ends its wait with the engine unavailable", async context => {
    const s = await load(context, () => false);
    assert.equal(await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" }), false);
    await s.render().send("/get/data/tts_engine_voices", { engine: "aivisspeech", url: "http://127.0.0.1:10101", catalog: true });
    const { engineVoices, engineChecks, error } = s.render();
    assert.deepEqual(engineVoices && { ...engineVoices, request_id: "" }, { request_id: "", engine: "voicevox", pending: false, voices: [],
        connected: false, error_code: "backend_unavailable" });
    assert.deepEqual(engineChecks.aivisspeech && { ...engineChecks.aivisspeech, request_id: "" },
        { request_id: "", pending: false, connected: false, error_code: "backend_unavailable" });
    assert.equal(engineChecks.voicevox, undefined, "the check being edited is not the catalog's");
    assert.equal(error, "backend_unavailable");
});

// A check the core refused, or answered in another shape (taken as a failed answer, logics/ipc/codecs),
// never reaches updateEngineVoices: it ends as not connected, with the refusal's code, so that the
// catalog's card and the check's button do not wait for good (#1334).
test("a check refused, or answered in another shape, ends as not connected", async context => {
    for (const [answer, code] of [[{ status: 500, result: null }, "voice_request_failed"],
        [{ status: 400, result: { error_code: "tts_engine_request_invalid" } }, "tts_engine_request_invalid"]] as const) {
        const s = await load(context, () => answer);
        // A command without the answer says only that it was sent.
        assert.equal(await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" }), true);
        await s.render().send("/get/data/tts_engine_voices", { engine: "aivisspeech", url: "http://127.0.0.1:10101", catalog: true });
        const { engineVoices, engineChecks, error } = s.render();
        assert.deepEqual(engineVoices && { ...engineVoices, request_id: "" }, { request_id: "", engine: "voicevox", pending: false, voices: [],
            connected: false, error_code: code });
        assert.deepEqual(engineChecks.aivisspeech && { ...engineChecks.aivisspeech, request_id: "" },
            { request_id: "", pending: false, connected: false, error_code: code });
        // The refusal is the notice's to say, as before: the page's error stays as it was.
        assert.equal(error, null);
        // A caller that reads the answer gets it.
        assert.deepEqual(await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" }, {}),
            { endpoint: "/get/data/tts_engine_voices", ...answer });
    }
});

// A refused check ends only itself: the check being edited and the catalog's are kept apart.
test("a refused check ends only itself", async context => {
    const s = await load(context, endpoint => endpoint === "/get/data/tts_engine_voices" && refuseNext.value
        ? { status: 400, result: { error_code: "tts_engine_request_invalid" } } : true);
    const refuseNext = { value: false };
    await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" });
    const edited = s.render().engineVoices;
    refuseNext.value = true;
    await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021", catalog: true });
    assert.deepEqual(s.render().engineVoices, edited, "the check being edited still waits");
    assert.deepEqual(s.render().engineChecks.voicevox && { ...s.render().engineChecks.voicevox, request_id: "" },
        { request_id: "", pending: false, connected: false, error_code: "tts_engine_request_invalid" });
    // A refused edited check leaves a catalog check of the same engine as it was.
    const catalog = s.render().engineChecks.voicevox;
    await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" });
    assert.equal(s.render().engineVoices?.pending, false);
    assert.equal(s.render().engineChecks.voicevox, catalog);
});

// A check whose answer never came (its wait ran out) ends on its own, as not confirmed: the voice
// page's error, which the voice's other requests set, stays as it was.
test("a check whose answer never came ends as not confirmed, and leaves the page's error alone", async context => {
    const s = await load(context, () => "unconfirmed");
    s.render().updateError("voice_route_closed");
    assert.equal(await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" }), true);
    await s.render().send("/get/data/tts_engine_voices", { engine: "aivisspeech", url: "http://127.0.0.1:10101", catalog: true });
    const { engineVoices, engineChecks, error } = s.render();
    assert.deepEqual(engineVoices && { ...engineVoices, request_id: "" }, { request_id: "", engine: "voicevox", pending: false, voices: [],
        connected: false, error_code: "voice_request_unconfirmed" });
    assert.deepEqual(engineChecks.aivisspeech && { ...engineChecks.aivisspeech, request_id: "" },
        { request_id: "", pending: false, connected: false, error_code: "voice_request_unconfirmed" });
    assert.equal(error, "voice_route_closed");
    // A caller that reads the answer has none, and the page's error stays as it was for it too.
    assert.equal(await s.render().send("/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50021" }, {}), false);
    assert.deepEqual([s.render().engineVoices?.error_code, s.render().error], ["voice_request_unconfirmed", "voice_route_closed"]);
});

test("a switch that could not be sent waits for nothing, and a late failure leaves a newer switch waiting", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const refused = await load(context, () => false);
    await refused.render().send("/run/enable_tts");
    assert.deepEqual([refused.render().ttsPending, refused.render().ttsError], [null, "backend_unavailable"]);
    await refused.render().send("/run/start_direct_voice", { mode: "passthrough" });
    assert.deepEqual([refused.render().directPending, refused.render().directError], [null, "backend_unavailable"]);
    // The first ON fails only after an OFF was sent: the OFF still waits for its answer.
    const onSent = deferred<boolean>();
    const late = await load(context, endpoint => endpoint === "/run/enable_tts" ? onSent.promise : true);
    const on = late.render().send("/run/enable_tts");
    await late.render().send("/run/disable_tts");
    const waiting = late.render().ttsPending;
    assert.equal(waiting?.intent, false);
    onSent.resolve(false);
    await on;
    assert.equal(late.render().ttsPending, waiting);
});

test("a switch's answer is confirmed within 5 seconds, longer while a bundled server starts", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const s = await load(context);
    s.render().updateStatus({ observation_id: "1", tts_generation: 2, tts_enabled: false, tts_server_starting: true });
    await s.render().send("/run/enable_tts");
    assert.deepEqual(s.render().ttsPending, { intent: true, generation: 2 });
    vi.advanceTimersByTime(5000);
    vi.advanceTimersByTime(3000);
    assert.equal(s.render().ttsError, null, "the model is still loading");
    s.render().updateStatus({ observation_id: "2", tts_generation: 2, tts_enabled: false, tts_server_starting: false });
    vi.advanceTimersByTime(999);
    assert.equal(s.render().ttsError, null);
    vi.advanceTimersByTime(1);
    assert.equal(s.render().ttsError, "voice_request_unconfirmed");
    // An OFF is not waited for longer: the server starting is for an ON.
    s.render().updateStatus({ observation_id: "3", tts_generation: 3, tts_enabled: true, tts_server_starting: true });
    await s.render().send("/run/disable_tts");
    vi.advanceTimersByTime(5000);
    assert.equal(s.render().ttsError, "voice_request_unconfirmed");
});

test("a switch answered in time says nothing, and before any status its first answer counts", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const s = await load(context);
    // No status yet: the request waits from before the first generation.
    await s.render().send("/run/enable_tts");
    assert.deepEqual(s.render().ttsPending, { intent: true, generation: -1 });
    s.render().updateStatus({ observation_id: "1", tts_generation: 0, tts_enabled: true });
    assert.equal(s.render().ttsPending, null);
    vi.advanceTimersByTime(5000);
    assert.equal(s.render().ttsError, null);
    // Direct voice likewise, before any state of its own.
    await s.render().send("/run/start_direct_voice", { mode: "passthrough" });
    assert.deepEqual(s.render().directPending, { intent: true, generation: -1, owner: "passthrough" });
});

test("direct voice keeps which input produces the voice: the plain microphone, or the engine that converts it", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const s = await load(context);
    await s.render().send("/run/start_direct_voice", { mode: "passthrough" });
    assert.equal(s.render().directOwner, "passthrough");
    // A stop is for the input that was started.
    await s.render().send("/run/stop_direct_voice");
    assert.deepEqual([s.render().directPending?.owner, s.render().directOwner], ["passthrough", "passthrough"]);
    await s.render().send("/run/start_direct_voice", { mode: "converted", options: { engine: "seedvc" } });
    assert.equal(s.render().directOwner, "seedvc");
    // A conversion that names no engine is RVC's.
    await s.render().send("/run/start_direct_voice", { mode: "converted", options: {} });
    assert.equal(s.render().directOwner, "rvc");
});
