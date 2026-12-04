import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { flush } from "../test/bridgeHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import * as shapes from "./transcriptionCatalog.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";

// #414: the speech recognition APIs the user added, as the core sends them, and the one change at a
// time the page's buttons make.
async function setup() {
    const runtime = hooks(), sent: [string, unknown][] = [];
    // How the core answers each request, which waits for it (errors/featureRefusal.ts).
    let answer: FeatureAnswer = true;
    const { useTranscriptionCatalog } = await loadModule<typeof import("./useTranscriptionCatalog.ts")>(new URL("./useTranscriptionCatalog.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, data?: unknown) => { sent.push([endpoint, data]); return replyOf(endpoint, answer); } },
        "./transcriptionCatalog.ts": shapes,
    });
    // An answer as the receive routes hand it over.
    const receive = (endpoint: string, value: unknown) => receiverOf(runtime.store, endpoint)?.receive(value, endpoint);
    return { catalog: () => runtime.render(useTranscriptionCatalog), sent, receive, answer: (value: FeatureAnswer) => { answer = value; } };
}

const ENTRY = { id: "user:1", origin: "user", name: "Home", protocol: "openai_compatible", url: "http://192.168.1.5:8000/v1", model: "whisper" };

test("the entries are kept as the core sends them; another shape leaves them as they were", async () => {
    const s = await setup();
    assert.equal(s.catalog().catalog, null, "unknown until the first answer");
    const catalog = { api: [ENTRY], protocols: ["openai_compatible"] };
    s.receive("/get/data/transcription_catalog", catalog);
    assert.deepEqual(s.catalog().catalog, catalog);
    for (const odd of [{ api: "none", protocols: [] }, { protocols: [] }, null]) {
        s.receive("/get/data/transcription_catalog", odd);
        assert.deepEqual(s.catalog().catalog, catalog, JSON.stringify(odd));
    }
});

test("one change at a time: a second press waits for the answer, which brings the entries and what the core warns of", async () => {
    const s = await setup();
    await s.catalog().send("/run/register_transcription_catalog_entry", { name: "Home" });
    assert.deepEqual(s.catalog().pending, { endpoint: "/run/register_transcription_catalog_entry", id: null });
    await s.catalog().send("/run/remove_transcription_catalog_entry", { id: "user:1" });
    assert.deepEqual(s.sent, [["/run/register_transcription_catalog_entry", { name: "Home" }]], "the second press is not sent");
    // Added, but the server does not list the model: the entry is kept, and the page says so.
    s.receive("/run/register_transcription_catalog_entry", { api: [ENTRY], protocols: [], warning: "transcription_catalog_model_not_listed" });
    assert.deepEqual([s.catalog().pending, s.catalog().error, s.catalog().catalog?.api], [null, "transcription_catalog_model_not_listed", [ENTRY]]);
    await s.catalog().send("/run/use_transcription_catalog_entry", { id: "user:1" });
    assert.deepEqual([s.catalog().pending, s.catalog().error], [{ endpoint: "/run/use_transcription_catalog_entry", id: "user:1" }, null]);
    s.receive("/run/use_transcription_catalog_entry", { api: [{ ...ENTRY, in_use: true }], protocols: [] });
    assert.deepEqual([s.catalog().pending, s.catalog().error, s.catalog().catalog?.api[0]?.in_use], [null, null, true]);
});

// #1328: the page reads a refusal from the change's own answer. A change the core failed (500) may
// have been made in part: the entries are read again.
test("a refusal from the core says why; a change it failed reads the entries again", async () => {
    const s = await setup();
    s.answer({ status: 400, result: { error_code: "transcription_catalog_url_invalid" } });
    await s.catalog().send("/run/register_transcription_catalog_entry", { name: "Home" });
    assert.deepEqual([s.catalog().pending, s.catalog().error, s.sent.length], [null, "transcription_catalog_url_invalid", 1]);
    s.answer({ status: 500, result: "Internal error" });
    await s.catalog().send("/run/use_transcription_catalog_entry", { id: "user:1" });
    assert.deepEqual(s.sent.map(([endpoint]) => endpoint).slice(1),
        ["/run/use_transcription_catalog_entry", "/get/data/transcription_catalog"]);
    assert.equal(s.catalog().error, "transcription_catalog_failed");
});

// A reading the core refuses, such as the one after a change it failed (500), says why, and a newer
// change that waits for its answer waits on: one change at a time.
test("a refused reading says why and leaves a newer change waiting for its own answer", async context => {
    const runtime = hooks(), waiting = new Map<string, ((answer: FeatureAnswer) => void)[]>();
    const { useTranscriptionCatalog } = await loadModule<typeof import("./useTranscriptionCatalog.ts")>(new URL("./useTranscriptionCatalog.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: (endpoint: string) => new Promise(resolve => {
            waiting.set(endpoint, [...waiting.get(endpoint) ?? [], answer => { resolve(replyOf(endpoint, answer)); }]);
        }) },
        "./transcriptionCatalog.ts": shapes,
    });
    context.onTestFinished(() => runtime.unmount());
    const use = () => runtime.render(useTranscriptionCatalog);
    // The core's answer to the oldest request of the endpoint still waiting.
    const answer = (endpoint: string, given: FeatureAnswer) => waiting.get(endpoint)?.shift()?.(given);
    const failed = use().send("/run/use_transcription_catalog_entry", { id: "user:1" });
    answer("/run/use_transcription_catalog_entry", { status: 500, result: "Internal error" });
    await failed;
    const registering = use().send("/run/register_transcription_catalog_entry", { name: "Home" });
    const pending = { endpoint: "/run/register_transcription_catalog_entry", id: null };
    answer("/get/data/transcription_catalog", { status: 423, result: { error_code: "transcription_catalog_busy" } });
    await flush();
    assert.deepEqual([use().pending, use().error], [pending, "transcription_catalog_busy"]);
    answer("/run/register_transcription_catalog_entry", { status: 400, result: { error_code: "transcription_catalog_url_invalid" } });
    await registering;
    assert.deepEqual([use().pending, use().error], [null, "transcription_catalog_url_invalid"], "its own answer ends it");
});

test("a refused or unsent change says why, and the buttons work again", async () => {
    const s = await setup();
    for (const [code, error] of [["transcription_catalog_url_invalid", "transcription_catalog_url_invalid"], ["", "transcription_catalog_failed"],
        [null, "transcription_catalog_failed"]] as const) {
        await s.catalog().send("/run/register_transcription_catalog_entry", { name: "Home" });
        s.catalog().fail(code);
        assert.deepEqual([s.catalog().pending, s.catalog().error], [null, error], String(code));
    }
    s.answer(false);
    await s.catalog().send("/run/remove_transcription_catalog_entry", { id: "user:1" });
    assert.deepEqual([s.catalog().pending, s.catalog().error], [null, "backend_unavailable"]);
    // A read that cannot be sent says the same; it waits for no answer.
    s.catalog().fail("transcription_catalog_failed");
    await s.catalog().send("/get/data/transcription_catalog");
    assert.deepEqual([s.catalog().pending, s.catalog().error], [null, "backend_unavailable"]);
});
