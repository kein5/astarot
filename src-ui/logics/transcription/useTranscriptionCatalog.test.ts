import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import * as shapes from "./transcriptionCatalog.ts";

// #414: the speech recognition APIs the user added, as the core sends them, and the one change at a
// time the page's buttons make.
async function setup() {
    const runtime = hooks(), sent: [string, unknown][] = [];
    let answer: unknown = true;
    const { useTranscriptionCatalog } = await loadModule<typeof import("./useTranscriptionCatalog.ts")>(new URL("./useTranscriptionCatalog.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { sendCommand: async (endpoint: string, data?: unknown) => { sent.push([endpoint, data]); return answer; } },
        "./transcriptionCatalog.ts": shapes,
    });
    // An answer as the receive routes hand it over.
    const receive = (endpoint: string, value: unknown) => receiverOf(runtime.store, endpoint)?.receive(value, endpoint);
    return { catalog: () => runtime.render(useTranscriptionCatalog), sent, receive, answer: (value: unknown) => { answer = value; } };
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
