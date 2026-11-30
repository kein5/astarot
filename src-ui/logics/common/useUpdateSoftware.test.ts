import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

// The update button of the error screen and of the update page starts the one update every PC gets
// (#288): /run/update_software, with the version the page offers. The core still answers
// /run/update_cuda_software for the IPC contract, but the UI no longer asks for it.
test("updating sends /run/update_software with the version offered, or with none", async () => {
    const sent: unknown[][] = [];
    const { useUpdateSoftware } = await loadModule<typeof import("./useUpdateSoftware.ts")>(new URL("./useUpdateSoftware.ts", import.meta.url), hooks(), {
        "@useStdoutToPython": { useStdoutToPython: () => ({ asyncStdoutToPython: (...request: unknown[]) => sent.push(request) }) },
    });
    const { updateSoftware } = useUpdateSoftware();
    updateSoftware("0.8.0");
    updateSoftware();
    assert.deepEqual(sent, [["/run/update_software", "0.8.0"], ["/run/update_software", undefined]]);
});
