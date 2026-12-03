import assert from "node:assert/strict";
import { test } from "vitest";
import { flush, loadBridgeRoutes } from "./test/bridgeHarness.ts";
import { IDLE_AUDITION } from "./voice/voiceAudition.ts";
import { IDLE_GPU_CHECK } from "./support/gpuCheck.ts";
import { INITIAL_VIEW } from "./talk_ai/talkView.ts";
import { IDLE_STATUS } from "./talk_ai/talkAi.ts";
import { requests } from "./test/ipcReference.ts";
import type { TalkProvider } from "./talk_ai/talkAi.ts";

// The domains that say themselves what they do when the core stops and when it has started
// (state/domainLifecycle.ts, #1326), through the real routes: the core's run ends, then it starts
// again. Before, the routes called each hook's backendStopped and reset by name.

const provider: TalkProvider = { id: "local", name: "Local", vision: false, cloud: false, destination: "http://127.0.0.1:1234",
    recommended_model: null, minimum_gpu_memory_gib: null, recommended_gpu_memory_gib: null, model: null, direct_client: false };

test("a stopped core ends what each domain had under way, and a started one starts each afresh", async () => {
    const s = await loadBridgeRoutes();
    // Under way: a virtual microphone check, an audition, a stop, a GPU check and a conversation,
    // each waiting for its answer (#1328); the guide and the first-run setup opened by hand, with
    // what the core said of them.
    s.virtualMic().openGuide();
    s.receiveRoutes({ endpoint: "/get/data/virtual_mic_notice", status: 200, result: true });
    void s.virtualMic().startCheck("CABLE Input");
    void s.voiceAudition().start("japanese");
    void s.stopVoice().press();
    void s.gpuCheck().start();
    void s.talkAi().start(provider, { device: null, share: false });
    s.firstRunSetup().openSetup();
    s.receiveRoutes({ endpoint: "/get/data/first_run_setup", status: 200, result: true });
    await flush();
    assert.equal(s.virtualMic().check.phase, "running");
    assert.equal(s.voiceAudition().audition.phase, "pending");
    assert.deepEqual(s.stopVoice().stop, { phase: "stopping", press: 1 });
    assert.equal(s.gpuCheck().check.phase, "pending");
    assert.equal(s.talkAi().view.pending, "start");

    s.backendStopped();
    assert.deepEqual({ ...s.virtualMic().check }, { phase: "failed", playback: "CABLE Input", level: 0, result: null, error: "backend_unavailable" });
    assert.equal(s.virtualMic().opened, true);
    assert.equal(s.virtualMic().notice, true);
    assert.equal(s.voiceAudition().audition.phase, "idle");
    assert.equal(s.voiceAudition().audition.error, "backend_unavailable");
    // The stop is idle again, its count of presses kept.
    assert.deepEqual(s.stopVoice().stop, { phase: "idle", press: 1 });
    assert.deepEqual(s.gpuCheck().check, { ...IDLE_GPU_CHECK, error: "backend_unavailable" });
    const stoppedTalk = s.talkAi().view;
    assert.equal(stoppedTalk.status, IDLE_STATUS);
    assert.deepEqual([stoppedTalk.pending, stoppedTalk.partner, stoppedTalk.audio, stoppedTalk.screen], [null, null, null, null]);
    // The first-run setup has nothing under way: it stays as it was.
    assert.deepEqual([s.firstRunSetup().notice, s.firstRunSetup().opened], [true, true]);

    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {} });
    // The guide stays open if the user opened it; what the core said of it is asked again.
    assert.deepEqual([s.virtualMic().notice, s.virtualMic().status, s.virtualMic().check.phase, s.virtualMic().opened], [null, null, "idle", true]);
    assert.equal(s.voiceAudition().audition, IDLE_AUDITION);
    assert.deepEqual(s.stopVoice().stop, { phase: "idle", press: 1 });
    assert.equal(s.gpuCheck().check, IDLE_GPU_CHECK);
    assert.equal(s.talkAi().view, INITIAL_VIEW);
    assert.deepEqual([s.firstRunSetup().notice, s.firstRunSetup().opened, s.firstRunSetup().settled], [null, false, false]);
});

// An idle domain has nothing to end: the stop leaves it as it was.
test("a stopped core leaves idle domains as they were", async () => {
    const s = await loadBridgeRoutes();
    const before = [s.voiceAudition().audition, s.gpuCheck().check, s.virtualMic().check];
    s.backendStopped();
    assert.deepEqual([s.voiceAudition().audition, s.gpuCheck().check, s.virtualMic().check], before);
    assert.equal(s.voiceAudition().audition, before[0]);
    assert.equal(s.gpuCheck().check, before[1]);
    assert.equal(s.virtualMic().check, before[2]);
});

// A download or a setup as the core reports it (logics/ipc/codecs): its phase and its bytes.
const download = (job_id: string, phase: string) => ({ job_id, phase, received_bytes: 0, total_bytes: 0 });

// The downloads, the two catalogs and the runtime setups (#1326): what a stopped core ends, and
// what a started one asks for first.
test("a stopped core fails the downloads and setups under way, and a started one asks for the downloads and catalogs first", async () => {
    const s = await loadBridgeRoutes();
    void s.modelDownloads().send("/run/start_model_download", { id: "model" });
    void s.modelDownloads().send("/run/refresh_model_download_hardware", {});
    s.receiveRoutes({ endpoint: "/get/data/model_download_state", status: 200,
        result: { observation_id: "5", jobs: { model: download("job", "downloading"), done: download("old", "ready") } } });
    void s.vcRuntimes().send("/run/start_vc_runtime_setup", { id: "rvc" });
    s.receiveRoutes({ endpoint: "/get/data/vc_runtime_state", status: 200,
        result: { observation_id: "3", jobs: { rvc: { ...download("setup", "packages"), step: 3, steps: 9 } }, installed: {} } });
    void s.translationCatalog().send("/run/register_translation_catalog_entry", { group: "api" });
    void s.transcriptionCatalog().send("/run/register_transcription_catalog_entry", { id: "asr" });
    assert.equal(s.modelDownloads().hardware.phase, "probing");

    s.backendStopped();
    const downloads = s.modelDownloads();
    assert.deepEqual([downloads.pending, downloads.error], [null, "backend_unavailable"]);
    assert.deepEqual(downloads.state.jobs.model, { ...download("job", "failed"), error_code: "backend_unavailable" });
    assert.deepEqual(downloads.state.jobs.done, download("old", "ready"));
    assert.deepEqual([downloads.hardware.phase, downloads.hardware.error_code], ["failed", "backend_unavailable"]);
    const runtimes = s.vcRuntimes();
    assert.deepEqual([runtimes.pending, runtimes.error], [false, "backend_unavailable"]);
    assert.deepEqual(runtimes.state.jobs.rvc, { ...download("setup", "failed"), step: 3, steps: 9, error_code: "backend_unavailable" });
    // The catalogs' changes will get no answer: their buttons work again, and each says why (#1326).
    assert.deepEqual([s.translationCatalog().pending, s.translationCatalog().error, s.translationCatalog().errorGroup],
        [null, "backend_unavailable", "api"]);
    assert.deepEqual([s.transcriptionCatalog().pending, s.transcriptionCatalog().error], [null, "backend_unavailable"]);

    s.reads.length = 0;
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {} });
    assert.deepEqual(s.reads.slice(0, 5), ["/get/data/model_download_catalog", "/get/data/model_download_state", "/get/data/user_models",
        "/get/data/translation_catalog", "/get/data/transcription_catalog"]);
    // Then the voice's, the speech servers' and realtime recognition's, as before; each a request the core answers.
    assert.deepEqual(s.reads.slice(5, 14), ["/get/data/voice_settings", "/get/data/direct_voice_sources",
        "/get/data/speech_server_settings", "/get/data/speech_server_state", "/get/data/realtime_asr_settings", "/get/data/realtime_asr_state",
        "/get/data/realtime_asr_models", "/get/data/realtime_asr_endpoints", "/get/data/realtime_asr_endpoints"]);
    assert.deepEqual(s.reads.filter(read => !requests.has(read)), []);
    assert.deepEqual([s.modelDownloads().pending, s.modelDownloads().error, s.modelDownloads().hardware.phase], [null, null, "unknown"]);
    assert.deepEqual(s.modelDownloads().state, { observation_id: "0", jobs: {} });
    assert.deepEqual([s.vcRuntimes().pending, s.vcRuntimes().error, s.vcRuntimes().state.jobs], [false, null, {}]);
    assert.deepEqual([s.translationCatalog().pending, s.translationCatalog().catalog], [null, null]);
    assert.deepEqual([s.transcriptionCatalog().pending, s.transcriptionCatalog().catalog], [null, null]);
    // A state the core sends after its start is taken, though its number is below the last run's.
    s.receiveRoutes({ endpoint: "/get/data/model_download_state", status: 200,
        result: { observation_id: "1", jobs: { model: download("next", "queued") } } });
    assert.deepEqual([s.modelDownloads().state.observation_id, s.modelDownloads().state.jobs.model?.job_id], ["1", "next"]);
});

// A catalog with no change under way says nothing when the core stops.
test("a stopped core leaves the catalogs as they were when no change waited", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/get/data/translation_catalog", status: 200, result: { engine: [], api: [] } });
    const before = s.translationCatalog().catalog;
    s.backendStopped();
    assert.deepEqual([s.translationCatalog().error, s.transcriptionCatalog().error], [null, null]);
    assert.equal(s.translationCatalog().catalog, before);
});

// The voice, the speech servers and realtime recognition (#1326).
test("a stopped core ends the voice's, the servers' and the captions' work, and a started one keeps only the voice's devices", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/get/data/voice_output_devices", status: 200, result: { devices: [{ id: "out", label: "Speakers" }], error: null } });
    s.receiveRoutes({ endpoint: "/get/data/voice_status", status: 200, result: { observation_id: "7", tts_generation: 2, tts_enabled: false } });
    void s.voice().send("/run/enable_tts");
    s.receiveRoutes({ endpoint: "/get/data/speech_server_state", status: 200,
        result: { asr: { generation: 3, state: "ready" }, japanese: { generation: 1, state: "preparing" } } });
    s.receiveRoutes({ endpoint: "/get/data/realtime_asr_state", status: 200,
        result: { mic: { generation: 1, requested: true, state: "ready", namespace: "session" } } });
    assert.ok(s.voice().ttsPending);
    assert.equal(s.speechServers().state.asr?.state, "ready");
    assert.equal(s.realtimeASR().state.mic?.state, "ready");

    s.backendStopped();
    assert.deepEqual([s.voice().ttsPending, s.voice().ttsError, s.voice().error, s.voice().directError],
        [null, "backend_unavailable", "backend_unavailable", "backend_unavailable"]);
    assert.deepEqual([s.speechServers().state.asr?.state, s.speechServers().state.asr?.error_code, s.speechServers().state.japanese?.state],
        ["failed", "backend_unavailable", "failed"]);
    assert.deepEqual([s.realtimeASR().state.mic?.state, s.realtimeASR().state.mic?.requested, s.realtimeASR().error],
        ["failed", false, "backend_unavailable"]);

    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {} });
    assert.deepEqual([s.voice().settings, s.voice().status, s.voice().error, s.voice().ttsError], [null, {}, null, null]);
    // The output devices stay: they were read once and are not asked for again at the start.
    assert.deepEqual(s.voice().devices.devices, [{ id: "out", label: "Speakers" }]);
    assert.deepEqual([s.speechServers().state, s.speechServers().error], [{}, null]);
    assert.deepEqual([s.realtimeASR().state, s.realtimeASR().error], [{}, null]);
    // A status the core sends after its start is taken, though its number is below the last run's.
    s.receiveRoutes({ endpoint: "/get/data/voice_status", status: 200, result: { observation_id: "1", tts_generation: 0, tts_enabled: true } });
    assert.equal(s.voice().status.tts_enabled, true);
});
