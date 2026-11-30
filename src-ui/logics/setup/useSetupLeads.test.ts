import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

// The switches the first-run setup leads to (#955): they stand out together until one of them is
// turned on, or a short while after "Done" (#1526).
test("the setup leads to each switch once, until one of them is turned on", async () => {
    const runtime = hooks();
    const { useSetupLeads } = await loadModule<typeof import("./useSetupLeads.ts")>(new URL("./useSetupLeads.ts", import.meta.url), runtime);
    const first = runtime.render(useSetupLeads);
    assert.deepEqual(first.leads, []);
    first.lead(["translation", "transcription_send", "translation"]);
    assert.deepEqual(runtime.render(useSetupLeads).leads, ["translation", "transcription_send"]);
    // A switch that is not led to leaves the leads as they are.
    const before = runtime.render(useSetupLeads).leads;
    first.settle("ocr");
    assert.equal(runtime.render(useSetupLeads).leads, before);
    // One of them turned on: none stands out any more.
    first.settle("translation");
    assert.deepEqual(runtime.render(useSetupLeads).leads, []);
    // Leading again replaces the leads before.
    first.lead(["transcription_receive"]);
    const again = runtime.render(useSetupLeads);
    assert.deepEqual(again.leads, ["transcription_receive"]);
    assert.equal(again.lead, first.lead);
    assert.equal(again.settle, first.settle);
    first.settle("transcription_receive");
});

test("the switches stop standing out a short while after Done, and a new lead starts the while again", async () => {
    vi.useFakeTimers();
    try {
        const runtime = hooks();
        const { useSetupLeads, LEAD_DURATION_MS } = await loadModule<typeof import("./useSetupLeads.ts")>(new URL("./useSetupLeads.ts", import.meta.url), runtime);
        const { lead } = runtime.render(useSetupLeads);
        assert.ok(LEAD_DURATION_MS >= 10_000 && LEAD_DURATION_MS <= 60_000, String(LEAD_DURATION_MS));
        lead(["tts"]);
        vi.advanceTimersByTime(LEAD_DURATION_MS - 1);
        assert.deepEqual(runtime.render(useSetupLeads).leads, ["tts"]);
        // Led again before the end: the while starts over.
        lead(["translation"]);
        vi.advanceTimersByTime(LEAD_DURATION_MS - 1);
        assert.deepEqual(runtime.render(useSetupLeads).leads, ["translation"]);
        vi.advanceTimersByTime(1);
        assert.deepEqual(runtime.render(useSetupLeads).leads, []);
    } finally {
        vi.useRealTimers();
    }
});
