import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { loadBridgeStore } from "../test/bridgeHarness.ts";
import { loadModule } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import * as ioFlow from "../flow/ioFlow.ts";
import * as gpuMemory from "../flow/gpuMemory.ts";
import * as resourceUsage from "../resources/resourceUsage.ts";
import * as resourceForecast from "../resources/resourceForecast.ts";

// The hooks of the parts that take their answers on their own (#1326) still give the pages what
// they read and send, and the functions they give are the ones registered for the answers.
test("the LLM servers' hook asks for a check and waits for its answer", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useLLMConnection.ts")>(new URL("./useLLMConnection.ts", import.meta.url), runtime, {
        "@store": stores, "./ipcClient.ts": { sendCommand: (endpoint: string) => { sent.push(endpoint); } },
    });
    const hook = runtime.render(subject.useLLMConnection);
    hook.checkConnection_LMStudio();
    hook.checkConnection_Ollama();
    assert.deepEqual(sent, ["/run/lmstudio_connection", "/run/ollama_connection"]);
    assert.equal(runtime.store.get(stores.Atom_IsLMStudioConnected).state, "pending");
    assert.equal(runtime.store.get(stores.Atom_IsOllamaConnected).state, "pending");
    assert.equal(receiverOf(runtime.store, "/run/lmstudio_connection")?.handler, hook.setConnectionStatus_LMStudio);
    assert.equal(receiverOf(runtime.store, "/run/ollama_connection")?.handler, hook.setConnectionStatus_Ollama);
});

test("the flow panel's hooks give its state, open and close it, and give the registered functions", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const flow = await loadModule<typeof import("../flow/useIoFlow.ts")>(new URL("../flow/useIoFlow.ts", import.meta.url), runtime,
        { "@store": stores, "./ioFlow.ts": ioFlow });
    const memory = await loadModule<typeof import("../flow/useGpuMemory.ts")>(new URL("../flow/useGpuMemory.ts", import.meta.url), runtime,
        { "@store": stores, "./gpuMemory.ts": gpuMemory });
    const hook = runtime.render(flow.useIoFlow);
    assert.equal(hook.isPanelOpen, false);
    assert.equal(hook.currentIoFlow.data, null);
    assert.deepEqual(hook.currentIoTraces.data, []);
    hook.togglePanel();
    assert.equal(runtime.render(flow.useIoFlow).isPanelOpen, true);
    assert.equal(receiverOf(runtime.store, "/get/data/io_flow")?.handler, hook.updateIoFlow);
    assert.equal(receiverOf(runtime.store, "/run/io_trace")?.handler, hook.addIoTrace);
    const gpus = runtime.render(memory.useGpuMemory);
    assert.equal(gpus.currentGpuMemory.data, null);
    assert.equal(receiverOf(runtime.store, "/get/data/gpu_memory")?.handler, gpus.updateGpuMemory);
});

// #1924: what the app uses of the PC, polled every few seconds. A reading that differs only in its
// age, or an answer that is not one, leaves the atom as it is, so nothing draws again and the VR
// panel is not sent it.
test("the readout's hook takes what the app uses and sets it again only when a figure changes", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const subject = await loadModule<typeof import("../resources/useResourceUsage.ts")>(new URL("../resources/useResourceUsage.ts", import.meta.url), runtime,
        { "@store": stores, "./resourceUsage.ts": resourceUsage });
    const hook = runtime.render(subject.useResourceUsage);
    assert.equal(hook.currentResourceUsage.data, null);
    assert.equal(receiverOf(runtime.store, "/get/data/resource_usage")?.handler, hook.updateResourceUsage);
    const memory = { app: { speech: 0, conversion: 0, other: 1024 }, size: 4096, used: 2048, line: 3072 };
    const answer = { state: "ready", age_ms: 100, ram: memory, vram: null, cpu: { speech: 0, conversion: 0, other: 1.5 }, level: "within" };
    hook.updateResourceUsage(answer);
    const kept = runtime.store.get(stores.Atom_ResourceUsage);
    assert.deepEqual(kept, { state: "ok", data: answer });
    for (const same of [{ ...answer, age_ms: 2100 }, { ...answer, state: "later" }, null, "ready"]) hook.updateResourceUsage(same);
    assert.equal(runtime.store.get(stores.Atom_ResourceUsage), kept);
    hook.updateResourceUsage({ ...answer, level: "over_line" });
    assert.equal(runtime.store.get(stores.Atom_ResourceUsage).data?.level, "over_line");
});

// #1924: a reading the core stops answering after turns to measuring once it is 12 s old, as an
// answer that old would; each answer, the same reading or not, puts that off.
test("the readout's reading turns to measuring once no answer has come for as long as it may be shown", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
        const { runtime, stores } = await loadBridgeStore();
        const subject = await loadModule<typeof import("../resources/useResourceUsage.ts")>(new URL("../resources/useResourceUsage.ts", import.meta.url), runtime,
            { "@store": stores, "./resourceUsage.ts": resourceUsage });
        const hook = runtime.render(subject.useResourceUsage);
        const memory = { app: { speech: 0, conversion: 0, other: 1024 }, size: 4096, used: 2048, line: 3072 };
        const answer = { state: "ready", age_ms: 2000, ram: memory, vram: null, cpu: null, level: "within" };
        hook.updateResourceUsage(answer);
        vi.advanceTimersByTime(9000);
        // The same reading again, 1 s old: shown 11 s more.
        hook.updateResourceUsage({ ...answer, age_ms: 1000 });
        vi.advanceTimersByTime(10_900);
        assert.equal(runtime.store.get(stores.Atom_ResourceUsage).data?.state, "ready");
        vi.advanceTimersByTime(100);
        assert.deepEqual(runtime.store.get(stores.Atom_ResourceUsage).data,
            { state: "measuring", age_ms: null, ram: null, vram: null, cpu: null, level: null });
        // A reading that is not ready waits for no time.
        hook.updateResourceUsage({ ...answer, state: "failed", ram: null, level: null });
        assert.equal(vi.getTimerCount(), 0);
    } finally {
        vi.useRealTimers();
    }
});

// #1925: what turning each switch on would add, polled while the main window is in sight. The same
// answer again, or one that is not one, leaves the atom as it is, so the switches are not drawn again.
test("the forecast's hook takes what each switch would add and sets it again only when it changes", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const subject = await loadModule<typeof import("../resources/useResourceForecast.ts")>(new URL("../resources/useResourceForecast.ts", import.meta.url), runtime,
        { "@store": stores, "./resourceForecast.ts": resourceForecast });
    const hook = runtime.render(subject.useResourceForecast);
    assert.equal(hook.currentResourceForecast.data, null);
    assert.equal(receiverOf(runtime.store, "/get/data/resource_forecast")?.handler, hook.updateResourceForecast);
    const feature = { on: false, adds: { vram: 0, ram: 1024 }, measured: true, cpu: "light", with_chat_reading: false };
    const features = { translation: feature, transcription_send: feature, transcription_receive: feature, ocr: feature, tts: feature, rvc: feature };
    const answer = { state: "ready", vram: null, ram: { size: 4096, line: 2048 }, in_use: { vram: 0, ram: 512, measured: true }, features };
    hook.updateResourceForecast(answer);
    const kept = runtime.store.get(stores.Atom_ResourceForecast);
    assert.deepEqual(kept, { state: "ok", data: answer });
    for (const same of [{ ...answer }, { ...answer, state: "later" }, { ...answer, features: { ...features, rvc: undefined } }, null]) hook.updateResourceForecast(same);
    assert.equal(runtime.store.get(stores.Atom_ResourceForecast), kept);
    hook.updateResourceForecast({ ...answer, features: { ...features, ocr: { ...feature, on: true } } });
    assert.equal(runtime.store.get(stores.Atom_ResourceForecast).data?.features?.ocr.on, true);
});

test("a trace is kept in the flow panel's list, and an answer that is not one leaves the list as it is", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const flow = await loadModule<typeof import("../flow/useIoFlow.ts")>(new URL("../flow/useIoFlow.ts", import.meta.url), runtime,
        { "@store": stores, "./ioFlow.ts": ioFlow });
    const hook = runtime.render(flow.useIoFlow);
    hook.addIoTrace({ id: "t1", input: "chat", stages: { translate: 80 }, outputs: { chatbox: { state: "sent", at_ms: 120 } } });
    const kept = runtime.store.get(stores.Atom_IoTraces).data;
    assert.deepEqual(kept.map(trace => trace.id), ["t1"]);
    // No id, no trace: the list is the same one, so nothing that reads it is drawn again.
    for (const answer of [{ input: "chat", stages: {}, outputs: {} }, null, undefined]) hook.addIoTrace(answer);
    assert.equal(runtime.store.get(stores.Atom_IoTraces).data, kept);
});

test("the folders' hook sends the buttons' requests and gives the registered notices", async () => {
    const { runtime } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useOpenFolder.ts")>(new URL("./useOpenFolder.ts", import.meta.url), runtime, {
        "./ipcClient.ts": { sendCommand: (endpoint: string) => { sent.push(endpoint); } },
        i18next: { t: (key: string) => key }, "./useNotificationStatus.ts": { notices: {} },
    });
    const hook = runtime.render(subject.useOpenFolder);
    hook.openFolder_MessageLogs();
    hook.openFolder_ConfigFile();
    assert.deepEqual(sent, ["/run/open_filepath_logs", "/run/open_filepath_config_file"]);
    assert.equal(receiverOf(runtime.store, "/run/open_filepath_logs")?.handler, hook.openedFolder_MessageLogs);
    assert.equal(receiverOf(runtime.store, "/run/open_filepath_config_file")?.handler, hook.openedFolder_ConfigFile);
    assert.equal(receiverOf(runtime.store, "/run/open_filepath_vocabulary_exports")?.handler, hook.openedFolder_VocabularyExports);
});

test("the version's hook asks for the version and waits for it, and gives the registered notice", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useSoftwareVersion.ts")>(new URL("./useSoftwareVersion.ts", import.meta.url), runtime, {
        "@store": stores, "./ipcClient.ts": { sendCommand: (endpoint: string) => { sent.push(endpoint); } },
    });
    const hook = runtime.render(subject.useSoftwareVersion);
    hook.getSoftwareVersion();
    assert.deepEqual(sent, ["/get/data/version"]);
    assert.equal(runtime.store.get(stores.Atom_SoftwareVersion).state, "pending");
    assert.equal(receiverOf(runtime.store, "/run/software_update_info")?.handler, hook.updateSoftwareVersionInfo);
});

test("the VR panel's pointer goes on to the VR window, and none is sent as null", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const emitted: [string, unknown][] = [];
    const subject = await loadModule<typeof import("./useVrPanelPointer.ts")>(new URL("./useVrPanelPointer.ts", import.meta.url), runtime, {
        "@store": stores, "@tauri-apps/api/event": { emit: (event: string, payload: unknown) => { emitted.push([event, payload]); } },
    });
    const { forwardVrPanelPointer } = runtime.render(subject.useVrPanelPointer);
    assert.equal(receiverOf(runtime.store, "/run/vr_panel_pointer")?.handler, forwardVrPanelPointer);
    forwardVrPanelPointer({ x: 0.25, y: 0.5 });
    forwardVrPanelPointer(undefined);
    assert.deepEqual(emitted, [["vr-panel-pointer", { x: 0.25, y: 0.5 }], ["vr-panel-pointer", null]]);
});

test("whether the VR log is out of view and where the launcher's intro is reach the VR window's hooks", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const subject = await loadModule<typeof import("./useVrPanelPointer.ts")>(new URL("./useVrPanelPointer.ts", import.meta.url), runtime, {
        "@store": stores, "@tauri-apps/api/event": { emit: () => {} },
    });
    const answer = (endpoint: string, value: unknown) => {
        const receiver = receiverOf(runtime.store, endpoint);
        assert.ok(receiver, endpoint);
        receiver.receive(value, endpoint);
    };
    answer("/run/vr_panel_log_out_of_view", true);
    answer("/run/vr_panel_launcher_intro", "playing");
    const log = runtime.render(subject.useVrPanelLogOutOfView), intro = runtime.render(subject.useVrPanelLauncherIntro);
    assert.equal(log.currentVrPanelLogOutOfView.data, true);
    assert.equal(intro.currentVrPanelLauncherIntro.data, "playing");
    // What they give to change it is the window's own state, which the VR window mirrors.
    log.updateVrPanelLogOutOfView(false);
    intro.updateVrPanelLauncherIntro("idle");
    assert.equal(runtime.store.get(stores.Atom_VrPanelLogOutOfView).data, false);
    assert.equal(runtime.render(subject.useVrPanelLauncherIntro).currentVrPanelLauncherIntro.data, "idle");
});
