import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { createStore } from "jotai/vanilla";
import type { Atom, PrimitiveAtom } from "jotai/vanilla";
import { hooks, loadModule, loaded, unchecked } from "../test/hookHarness.ts";
import type { HookRuntime } from "../test/hookHarness.ts";
import * as polledState from "../common/polledState.ts";
import * as routeState from "./routeState.ts";
import * as pendingVoiceRequest from "./pendingVoiceRequest.ts";
import type { ModelDownloadState } from "./useModelDownloads.ts";
import { replyOf, voiceActionNotices } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";

type VoiceModule = typeof import("./useVoice.ts");
type DownloadsModule = typeof import("./useModelDownloads.ts");
type ServersModule = typeof import("./useSpeechServers.ts");

// Loads a hook's module with the polled state it shares, and draws the hook that name picks.
// sent: how the core answers each request (test/featureAnswers.ts). It takes every one unless a
// test says that one could not be sent or that the core refused it (errors/featureRefusal.ts).
async function setup<M, R>(file: string, name: (module: M) => () => R, sent: (endpoint: string) => Promise<FeatureAnswer> = async () => true) {
    const runtime = hooks();
    const dependencies = { "../common/polledState.ts": polledState, "./routeState": routeState, "./pendingVoiceRequest.ts": pendingVoiceRequest,
        "./voiceActionNotice.ts": voiceActionNotices(),
        "../common/ipcClient.ts": { sendCommand: async (endpoint: string) => await sent(endpoint) !== false,
            requestCommand: async (endpoint: string) => replyOf(endpoint, await sent(endpoint)) } };
    // The speech servers read the voice's status: one voice domain on the test's store.
    const voice = await loadModule(new URL("./useVoice.ts", import.meta.url), runtime, dependencies);
    const module = file === "./useVoice.ts" ? loaded<M>(voice)
        : await loadModule<M>(new URL(file, import.meta.url), runtime, { ...dependencies, "./useVoice.ts": voice });
    const useHook = name(module);
    const render = () => runtime.render(useHook);
    return { runtime, render, useHook, module };
}
const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value));
// The harness makes every atom with atom(initial), so each can be set as well as read.
const writable = (target: Atom<unknown>): target is PrimitiveAtom<unknown> => "write" in target;
const observe = (runtime: HookRuntime, value: unknown) => {
    const target = runtime.targets.find(target => runtime.store.get(target) === value);
    assert.ok(target && writable(target));
    let changes = 0;
    const unsubscribe = runtime.store.sub(target, () => changes++);
    return { target, get changes() { return changes; }, unsubscribe };
};
// The loops below name the field they read and the update they call.
const read = (value: unknown, name: string): unknown => {
    assert.ok(value && typeof value === "object");
    return Reflect.get(value, name);
};
const call = (hook: object, name: string, ...args: unknown[]): unknown => {
    const method = Reflect.get(hook, name);
    assert.ok(typeof method === "function");
    return Reflect.apply(method, hook, args);
};

for (const [field, update, first, change] of [
    ["status", "updateStatus", { tts_generation: 2, tts_enabled: true, engines: ["one"] }, { tts_enabled: false }],
    ["route", "updateRoute", { generation: 2, requested_muted: false, observed_muted: false }, { requested_muted: true }],
    ["directState", "updateDirectState", { generation: 2, requested: true, mode: "converted", settings: { engine: "rvc" } }, { requested: false }],
] satisfies [string, string, object, object][]) test(`${field}: equal polls do not notify; an overtaken response cannot roll back state`, async () => {
    const { runtime, render } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice);
    call(render(), update, { ...first, observation_id: "100" });
    const before = read(render(), field), subscription = observe(runtime, before);
    // The cursor advances even though the rendered state keeps its old ID.
    call(render(), update, { ...clone(first), observation_id: "103" });
    call(render(), update, { ...clone(first), ...change, observation_id: "102" });
    assert.equal(read(render(), field), before);
    assert.equal(subscription.changes, 0);
    call(render(), update, { ...clone(first), ...change, observation_id: "104" });
    assert.notEqual(read(render(), field), before);
    assert.equal(subscription.changes, 1);
    const changed = read(render(), field);
    call(render(), update, { ...clone(first), observation_id: "104" });
    for (const observation_id of [undefined, "bad", "-1"]) call(render(), update, { ...first, observation_id });
    assert.equal(read(render(), field), changed);
    render().backendStopped();
    const stopped = read(render(), field);
    call(render(), update, { ...first, observation_id: "103" });
    assert.equal(read(render(), field), stopped);
    render().reset();
    call(render(), update, { ...first, observation_id: "1" });
    assert.equal(read(read(render(), field), "observation_id"), "1");
    subscription.unsubscribe();
});

test("separate voice hook instances share ordering before another render", async () => {
    const { runtime, useHook } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice);
    const render = () => runtime.render(() => [useHook(), useHook()] as const);
    const [first, second] = render();
    first.updateRoute({ observation_id: "100", observed_muted: false });
    const before = render()[0].route;
    second.updateRoute({ observation_id: "103", observed_muted: false });
    first.updateRoute({ observation_id: "102", observed_muted: true });
    assert.equal(render()[0].route, before);
    assert.equal(render()[1].route, before);
});

test("observation cursors are isolated by store and atom", async () => {
    const { runtime, render } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice);
    const firstStore = runtime.store;
    const first = { observation_id: "100", tts_generation: 1, tts_enabled: true };
    render().updateStatus(first);
    render().updateStatus({ ...first, observation_id: "200" });
    render().updateRoute({ observation_id: "2", ready: true });
    assert.equal(render().route.ready, true);
    runtime.store = createStore();
    render().updateStatus({ ...first, observation_id: "1", tts_enabled: false });
    assert.equal(render().status.tts_enabled, false);
    runtime.store = firstStore;
    render().updateStatus({ ...first, observation_id: "150", tts_enabled: false });
    assert.equal(render().status, first);
});

for (const [field, update, pending, error, command, first, acknowledged] of [
    ["status", "updateStatus", "ttsPending", "ttsError", "/run/enable_tts",
        { tts_generation: 3, tts_enabled: false }, { tts_generation: 4, tts_enabled: true }],
    ["directState", "updateDirectState", "directPending", "directError", "/run/start_direct_voice",
        { generation: 3, requested: false, mode: "off" }, { generation: 4, requested: true, mode: "converted", settings: { engine: "rvc" } }],
] satisfies [string, string, string, string, string, object, object][]) test(`${pending}: acknowledgement runs even when the accepted snapshot keeps its reference`, async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { runtime, render } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice);
    call(render(), update, { ...first, observation_id: "100" });
    await render().send(command, { mode: "converted", options: { engine: "rvc" } });
    const request = read(render(), pending), pendingTarget = observe(runtime, request).target;
    vi.advanceTimersByTime(5000);
    assert.equal(read(render(), error), "voice_request_unconfirmed");
    call(render(), update, { ...acknowledged, observation_id: "102" });
    assert.equal(read(render(), pending), null);
    assert.equal(read(render(), error), null);
    const before = read(render(), field), subscription = observe(runtime, before);
    // Recreate an outstanding acknowledgement independently of rendered state.
    runtime.store.set(pendingTarget, request);
    call(render(), update, { ...clone(acknowledged), observation_id: "104" });
    assert.equal(read(render(), pending), null);
    assert.equal(read(render(), field), before);
    assert.equal(subscription.changes, 0);
    runtime.store.set(pendingTarget, request);
    call(render(), update, { ...acknowledged, observation_id: "103" });
    assert.equal(read(render(), pending), request);
    subscription.unsubscribe();
});

test("TTS generation guard and direct stop/error acknowledgement conditions remain intact", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { render } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice);
    render().updateStatus({ observation_id: "1", tts_generation: 5, tts_enabled: true });
    const status = render().status;
    render().updateStatus({ observation_id: "2", tts_generation: 4, tts_enabled: false });
    assert.equal(render().status, status);
    render().updateDirectState({ observation_id: "1", generation: 5, requested: true });
    await render().send("/run/stop_direct_voice");
    render().updateDirectState({ observation_id: "2", generation: 6, requested: false, stopping: true });
    assert.ok(render().directPending);
    render().updateDirectState({ observation_id: "3", generation: 6, requested: false, stopping: false });
    assert.equal(render().directPending, null);
    await render().send("/run/start_direct_voice", { mode: "converted" });
    render().updateDirectState({ observation_id: "4", generation: 7, requested: false, error: "failed" });
    assert.equal(render().directPending, null);
});

// A refusal of a switch (#1326), whatever its status, ends the wait of the request it answers: a
// refused ON ends the ON's wait and a refused OFF the OFF's, never a newer one the other way. A
// status outside 404, 423 and 500 counts too, such as a relayed request refused with 403. The
// statuses, each with a code the core gives with it.
const REFUSED = [[404, "tts_output_missing"], [423, "tts_engine_not_ready"], [500, "tts_state_changed"],
    [400, "tts_source_not_selected"], [403, "vr_panel_request_refused"], [409, "tts_state_changed"]] as const;
// A core that refuses the request the test names, with a status and a code, and takes the others.
const refusingCore = () => {
    const refusal = { endpoint: "", status: 0, code: "" };
    const answer = async (endpoint: string): Promise<FeatureAnswer> =>
        endpoint === refusal.endpoint ? { status: refusal.status, result: { error_code: refusal.code } } : true;
    return { refusal, answer };
};

// An OFF while a bundled server was starting cancels that ON, which is not an error.
test("a refused TTS switch ends only its own request's wait, whatever its status, and a cancelled ON says nothing", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const core = refusingCore();
    const { render } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice, core.answer);
    render().updateStatus({ observation_id: "1", tts_generation: 1, tts_enabled: false });
    await render().send("/run/enable_tts");
    render().updateTtsError("tts_enable_cancelled", "/run/enable_tts");
    assert.deepEqual([render().ttsError, render().ttsPending?.intent], [null, true]);
    // The refusal of an OFF sent before does not end the ON's wait, nor does the notice that an
    // answer is late.
    render().updateTtsError("tts_state_changed", "/run/disable_tts");
    assert.deepEqual([render().ttsError, render().ttsPending?.intent], ["tts_state_changed", true]);
    render().updateTtsError("voice_request_unconfirmed");
    assert.equal(render().ttsPending?.intent, true);
    // A refused ON or OFF ends its own wait, and its reason stays: it does not turn into the notice
    // that the answer is late.
    for (const endpoint of ["/run/enable_tts", "/run/disable_tts"])
        for (const [status, code] of REFUSED) {
            Object.assign(core.refusal, { endpoint, status, code });
            await render().send(endpoint);
            assert.deepEqual([render().ttsError, render().ttsPending], [code, null], `${endpoint} ${status}`);
            vi.advanceTimersByTime(5000);
            assert.equal(render().ttsError, code, `${endpoint} ${status}`);
        }
});

test("a refused direct voice switch ends only its own request's wait, whatever its status", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const core = refusingCore();
    const { render } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice, core.answer);
    await render().send("/run/start_direct_voice", { mode: "converted" });
    render().updateDirectError("direct_voice_stop_required", "/run/stop_direct_voice");
    assert.deepEqual([render().directError, render().directPending?.intent], ["direct_voice_stop_required", true]);
    for (const [endpoint, data] of [["/run/start_direct_voice", { mode: "converted" }], ["/run/stop_direct_voice", undefined]] as const)
        for (const [status] of REFUSED) {
            Object.assign(core.refusal, { endpoint, status, code: "direct_voice_stop_required" });
            await render().send(endpoint, data);
            assert.deepEqual([render().directError, render().directPending], ["direct_voice_stop_required", null], `${endpoint} ${status}`);
            vi.advanceTimersByTime(5000);
            assert.equal(render().directError, "direct_voice_stop_required", `${endpoint} ${status}`);
        }
});

// The Device page's microphone is direct voice's default input: followed until another input is
// picked here, and never while an input runs (#1326).
test("direct voice follows the default input until another one is picked, and never retargets one that runs", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { render, module } = await setup("./useVoice.ts", (module: VoiceModule) => module.useVoice);
    const source = (name: string) => ({ cookie: 1, serial: name.length, name, media_class: "Audio/Source" });
    const sources = (preferred: ReturnType<typeof source> | null) => ({ sources: ["Mic A", "Mic B", "Mic C"].map(name => ({ id: source(name) })),
        error: null, preferred });
    render().updateDirectSources(sources(source("Mic A")));
    assert.equal(render().selectedSource, module.sourceKey(source("Mic A")));
    assert.equal(render().directSources.sources.length, 3);
    render().updateDirectSources(sources(source("Mic B")));
    assert.equal(render().selectedSource, module.sourceKey(source("Mic B")), "still the default: it follows");
    // No default said: the choice stays.
    render().updateDirectSources(sources(null));
    assert.equal(render().selectedSource, module.sourceKey(source("Mic B")));
    // Another input picked here: kept when the default changes.
    render().setSelectedSource(module.sourceKey(source("Mic A")));
    render().updateDirectSources(sources(source("Mic C")));
    assert.equal(render().selectedSource, module.sourceKey(source("Mic A")));
    // While an input runs or is asked to start, the default is not followed either.
    render().setSelectedSource(module.sourceKey(source("Mic C")));
    render().updateDirectState({ observation_id: "1", generation: 1, requested: true });
    render().updateDirectSources(sources(source("Mic B")));
    assert.equal(render().selectedSource, module.sourceKey(source("Mic C")));
    render().updateDirectState({ observation_id: "2", generation: 2, requested: false, pending: false, stopping: false });
    await render().send("/run/start_direct_voice", { mode: "passthrough" });
    render().updateDirectSources(sources(source("Mic B")));
    assert.equal(render().selectedSource, module.sourceKey(source("Mic C")));
});

test("downloads and hardware skip equal observations, reject overtaken responses and reset their cursors", async () => {
    const { runtime, render } = await setup("./useModelDownloads.ts", (module: DownloadsModule) => module.useModelDownloads);
    for (const [field, update, first, changed] of [
        ["state", "updateState", { jobs: { model: { phase: "downloading", bytes: 10 } } }, { jobs: { model: { phase: "downloading", bytes: 20 } } }],
        ["hardware", "updateHardware", { phase: "ready", devices: [{ name: "gpu", memory: 8 }] }, { phase: "failed", devices: [] }],
    ] satisfies [string, string, object, object][]) {
        call(render(), update, { ...first, observation_id: "100" });
        const before = read(render(), field), subscription = observe(runtime, before);
        call(render(), update, { ...clone(first), observation_id: "103" });
        call(render(), update, { ...changed, observation_id: "102" });
        assert.equal(read(render(), field), before);
        assert.equal(subscription.changes, 0);
        call(render(), update, { ...changed, observation_id: "104" });
        assert.notEqual(read(render(), field), before);
        render().reset();
        call(render(), update, { ...first, observation_id: "1" });
        assert.equal(read(read(render(), field), "observation_id"), "1");
        subscription.unsubscribe();
    }
    const snapshot = { observation_id: "5", jobs: {} };
    assert.equal(render().updateState(snapshot), true);
    const before = render().state;
    assert.equal(render().updateState({ ...snapshot, observation_id: "8" }), true);
    assert.equal(render().state, before);
    await render().send("/run/start_model_download", { id: "model" });
    assert.ok(render().pending);
    // Test data: a job with only its phase; the acknowledgement reads no more of it.
    render().acknowledge(unchecked<ModelDownloadState>({ observation_id: "7", jobs: { model: { phase: "queued" } } }), "/run/start_model_download");
    assert.equal(render().pending, null);
    assert.equal(render().state, before);
});

test("speech servers preserve rows and pending objects while retaining generation/phase guards", async () => {
    const { runtime, render } = await setup("./useSpeechServers.ts", (module: ServersModule) => module.useSpeechServers);
    const first = { japanese: { generation: 2, state: "ready", base_url: "local" }, asr: { generation: 1, state: "stopped" } };
    render().updateState(first);
    const state = render().state, pending = render().pending, subscription = observe(runtime, state);
    render().updateState(clone(first));
    assert.equal(render().state, state);
    assert.equal(render().pending, pending);
    assert.equal(subscription.changes, 0);
    render().updateState({ japanese: { ...first.japanese, base_url: "changed" } });
    assert.notEqual(render().state, state);
    assert.equal(render().state.asr, state.asr);
    await render().send("/run/stop_speech_server", { profile: "japanese" });
    const request = render().pending, target = observe(runtime, request).target;
    const stopped = { japanese: { generation: 3, state: "stopped", base_url: null } };
    render().updateState(stopped);
    assert.deepEqual(render().pending, {});
    const confirmed = render().state;
    runtime.store.set(target, request);
    render().updateState(clone(stopped));
    assert.deepEqual(render().pending, {});
    assert.equal(render().state, confirmed);
    render().updateState(first);
    assert.equal(render().state, confirmed);
    render().updateState({ japanese: { generation: 3, state: "ready" } });
    const ready = render().state;
    render().updateState({ japanese: { generation: 3, state: "preparing" } });
    assert.equal(render().state, ready);
    subscription.unsubscribe();
});

// #1396: Listening's own recognition server is a row of the state as the others are. The settings
// page shows it, a start or stop of it waits for its answer, and the backend's end fails it too.
test("speech servers keep Listening's own server, its requests and its end", async () => {
    const { render } = await setup("./useSpeechServers.ts", (module: ServersModule) => module.useSpeechServers);
    render().updateState({ asr: { generation: 1, state: "ready" }, asr_listening: { generation: 4, state: "stopped" } });
    assert.deepEqual(render().state.asr_listening, { generation: 4, state: "stopped" });
    await render().send("/run/start_speech_server", { profile: "asr_listening", generation: 4 });
    assert.deepEqual(render().pending, { asr_listening: { generation: 4 } }, "the request waits on the row's generation");
    render().updateState({ asr_listening: { generation: 5, state: "ready" } });
    assert.deepEqual([render().pending, render().state.asr_listening?.state], [{}, "ready"]);
    // An older run's answer does not overwrite the newer one.
    render().updateState({ asr_listening: { generation: 4, state: "stopped" } });
    assert.equal(render().state.asr_listening?.state, "ready");
    // A stop waits for its answer too; a read of the state does not.
    await render().send("/get/data/speech_server_state");
    assert.deepEqual(render().pending, {});
    await render().send("/run/stop_speech_server", { profile: "asr_listening" });
    assert.deepEqual(render().pending, { asr_listening: { generation: 5 } });
    render().backendStopped();
    assert.deepEqual([render().state.asr?.state, render().state.asr_listening?.state], ["failed", "failed"]);
});

test("a start before the state knows its server waits on no generation yet, and one answer can end two waits", async () => {
    const { render } = await setup("./useSpeechServers.ts", (module: ServersModule) => module.useSpeechServers);
    await render().send("/run/start_speech_server", { profile: "japanese" });
    await render().send("/run/start_speech_server", { profile: "asr" });
    assert.deepEqual(render().pending, { japanese: { generation: -1 }, asr: { generation: -1 } });
    render().updateState({ japanese: { generation: 0, state: "preparing" }, asr: { generation: 0, state: "preparing" } });
    assert.deepEqual(render().pending, {});
    assert.deepEqual([render().state.japanese?.state, render().state.asr?.state], ["preparing", "preparing"]);
});

test("the settings are kept as the core answers them; an error ends every wait, and neither its clearing nor the settings' answer does", async () => {
    const { render } = await setup("./useSpeechServers.ts", (module: ServersModule) => module.useSpeechServers);
    await render().send("/run/start_speech_server", { profile: "japanese" });
    render().updateError(null);
    assert.deepEqual([render().pending, render().error], [{ japanese: { generation: -1 } }, null]);
    render().updateError("speech_server_failed");
    assert.deepEqual([render().pending, render().error], [{}, "speech_server_failed"]);
    // Test data: settings with one profile's fields; the hook keeps the answer as it is.
    const settings = unchecked<NonNullable<ReturnType<typeof render>["settings"]>>({ profiles: { japanese: { model: "/m/irodori.gguf" } } });
    render().updateSettings(settings);
    // The answer leaves the error: the read after a save the core failed (500) keeps that save's
    // refusal on the page (#1328), and a request of the user's clears it when it is sent.
    assert.deepEqual([render().settings, render().error], [settings, "speech_server_failed"]);
});

test("a start that cannot be sent says the core is not there and waits for nothing", async () => {
    const { render } = await setup("./useSpeechServers.ts", (module: ServersModule) => module.useSpeechServers, async () => false);
    assert.equal(await render().send("/run/start_speech_server", { profile: "japanese" }), false);
    assert.deepEqual([render().pending, render().error], [{}, "backend_unavailable"]);
});

test("speech server devices keep what the CPU and GPU choices run on, and nothing unknown", async () => {
    const { render } = await setup("./useSpeechServers.ts", (module: ServersModule) => module.useSpeechServers);
    assert.deepEqual(render().builds, { cpu_build: null, gpu_build: null });
    // Linux: the CPU build of its own, and a Vulkan build that does not start on this PC.
    render().updateDevices({ devices: [], cpu_build: "separate", gpu_build: "unavailable" });
    assert.deepEqual(render().builds, { cpu_build: "separate", gpu_build: "unavailable" });
    // Windows: the CPU runs on the one Vulkan build.
    render().updateDevices({ devices: [{ name: "Vulkan0", kind: "gpu", label: "GPU" }], cpu_build: "shared", gpu_build: "ready" });
    assert.deepEqual(render().builds, { cpu_build: "shared", gpu_build: "ready" });
    assert.equal(render().devices.length, 1);
    // An answer without the fields (an older backend) or with unknown values shows nothing extra.
    render().updateDevices({ devices: [], cpu_build: "other", gpu_build: 3 });
    assert.deepEqual(render().builds, { cpu_build: null, gpu_build: null });
    render().updateDevices({ devices: [], cpu_build: "separate" });
    render().updateDevices(null);
    assert.deepEqual(render().builds, { cpu_build: "separate", gpu_build: null });
    render().reset();
    assert.deepEqual(render().builds, { cpu_build: null, gpu_build: null });
});