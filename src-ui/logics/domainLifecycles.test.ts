import assert from "node:assert/strict";
import { test } from "vitest";
import { flush, loadBridgeRoutes } from "./test/bridgeHarness.ts";
import { IDLE_AUDITION } from "./voice/voiceAudition.ts";
import { IDLE_GPU_CHECK } from "./support/gpuCheck.ts";
import { INITIAL_VIEW } from "./talk_ai/talkView.ts";
import { IDLE_STATUS } from "./talk_ai/talkAi.ts";
import type { TalkProvider } from "./talk_ai/talkAi.ts";

// The domains that say themselves what they do when the core stops and when it has started
// (state/domainLifecycle.ts, #1326), through the real routes: the core's run ends, then it starts
// again. Before, the routes called each hook's backendStopped and reset by name.

const provider: TalkProvider = { id: "local", name: "Local", vision: false, cloud: false, destination: "http://127.0.0.1:1234",
    recommended_model: null, minimum_gpu_memory_gib: null, recommended_gpu_memory_gib: null };

test("a stopped core ends what each domain had under way, and a started one starts each afresh", async () => {
    const s = await loadBridgeRoutes();
    // Under way: a virtual microphone check, an audition, a stop, a GPU check and a conversation;
    // the guide and the first-run setup opened by hand, with what the core said of them.
    s.virtualMic().openGuide();
    s.receiveRoutes({ endpoint: "/get/data/virtual_mic_notice", status: 200, result: true });
    await s.virtualMic().startCheck("CABLE Input");
    await s.voiceAudition().start("japanese");
    await s.stopVoice().press();
    await s.gpuCheck().start();
    await s.talkAi().start(provider, { device: null, share: false });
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

// The downloads, the two catalogs and the runtime setups (#1326): what a stopped core ends, and
// what a started one asks for first.
test("a stopped core fails the downloads and setups under way, and a started one asks for the downloads and catalogs first", async () => {
    const s = await loadBridgeRoutes();
    await s.modelDownloads().send("/run/start_model_download", { id: "model" });
    await s.modelDownloads().send("/run/refresh_model_download_hardware", {});
    s.receiveRoutes({ endpoint: "/get/data/model_download_state", status: 200,
        result: { observation_id: "5", jobs: { model: { job_id: "job", phase: "downloading" }, done: { job_id: "old", phase: "ready" } } } });
    await s.vcRuntimes().send("/run/start_vc_runtime_setup", { id: "rvc" });
    s.receiveRoutes({ endpoint: "/get/data/vc_runtime_state", status: 200,
        result: { observation_id: "3", jobs: { rvc: { job_id: "setup", phase: "packages" } }, installed: {} } });
    await s.translationCatalog().send("/run/register_translation_catalog_entry", { group: "api" });
    await s.transcriptionCatalog().send("/run/register_transcription_catalog_entry", { id: "asr" });
    assert.equal(s.modelDownloads().hardware.phase, "probing");

    s.backendStopped();
    const downloads = s.modelDownloads();
    assert.deepEqual([downloads.pending, downloads.error], [null, "backend_unavailable"]);
    assert.deepEqual(downloads.state.jobs.model, { job_id: "job", phase: "failed", error_code: "backend_unavailable" });
    assert.deepEqual(downloads.state.jobs.done, { job_id: "old", phase: "ready" });
    assert.deepEqual([downloads.hardware.phase, downloads.hardware.error_code], ["failed", "backend_unavailable"]);
    const runtimes = s.vcRuntimes();
    assert.deepEqual([runtimes.pending, runtimes.error], [false, "backend_unavailable"]);
    assert.deepEqual(runtimes.state.jobs.rvc, { job_id: "setup", phase: "failed", error_code: "backend_unavailable" });
    // The catalogs' changes will get no answer: their buttons work again, and each says why (#1326).
    assert.deepEqual([s.translationCatalog().pending, s.translationCatalog().error, s.translationCatalog().errorGroup],
        [null, "backend_unavailable", "api"]);
    assert.deepEqual([s.transcriptionCatalog().pending, s.transcriptionCatalog().error], [null, "backend_unavailable"]);

    s.reads.length = 0;
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {} });
    assert.deepEqual(s.reads.slice(0, 5), ["/get/data/model_download_catalog", "/get/data/model_download_state", "/get/data/user_models",
        "/get/data/translation_catalog", "/get/data/transcription_catalog"]);
    assert.deepEqual([s.modelDownloads().pending, s.modelDownloads().error, s.modelDownloads().hardware.phase], [null, null, "unknown"]);
    assert.deepEqual(s.modelDownloads().state, { observation_id: "0", jobs: {} });
    assert.deepEqual([s.vcRuntimes().pending, s.vcRuntimes().error, s.vcRuntimes().state.jobs], [false, null, {}]);
    assert.deepEqual([s.translationCatalog().pending, s.translationCatalog().catalog], [null, null]);
    assert.deepEqual([s.transcriptionCatalog().pending, s.transcriptionCatalog().catalog], [null, null]);
    // A state the core sends after its start is taken, though its number is below the last run's.
    s.receiveRoutes({ endpoint: "/get/data/model_download_state", status: 200,
        result: { observation_id: "1", jobs: { model: { job_id: "next", phase: "queued" } } } });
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
