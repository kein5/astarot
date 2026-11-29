import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

// The switches the first-run setup leads to (#955): each stands out until it is turned on.
test("the setup leads to each switch once, until that switch is turned on", async () => {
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
    first.settle("translation");
    assert.deepEqual(runtime.render(useSetupLeads).leads, ["transcription_send"]);
    // Leading again replaces the leads before.
    first.lead(["transcription_receive"]);
    const again = runtime.render(useSetupLeads);
    assert.deepEqual(again.leads, ["transcription_receive"]);
    assert.equal(again.lead, first.lead);
    assert.equal(again.settle, first.settle);
});
