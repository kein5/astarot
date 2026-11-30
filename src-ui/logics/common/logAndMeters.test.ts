import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeStore } from "../test/bridgeHarness.ts";
import { loadModule } from "../test/hookHarness.ts";
import { keepRecentLogs } from "./messageLogLimit.ts";

// The log's system notices name a locale text only by a code of capitals, digits and "_" (#1326
// moved them out of the hook): anything else is shown as the sidecar's own text.
test("a notice names its words only by a code the locales have, and else says the sidecar's text", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const subject = await loadModule<typeof import("./useMessage.ts")>(new URL("./useMessage.ts", import.meta.url), runtime, {
        "@store": stores, "../transcription/useRealtimeASR": {}, "../transcription/realtimeCaptionState": {}, "./messageLogLimit": { keepRecentLogs },
        // Every key is said to exist, so only the code's form decides.
        i18next: { t: (key: string) => `t:${key}`, exists: () => true },
    });
    const { addSystemMessageLog_FromBackend } = runtime.render(subject.useMessage);
    for (const cause of ["lower_case", "xCODE", "CODEx", 5]) addSystemMessageLog_FromBackend({ cause, message: "sidecar text" });
    addSystemMessageLog_FromBackend({ cause: "lower", error_code: "RATE_LIMIT", message: "sidecar text" });
    assert.deepEqual(runtime.store.get(stores.Atom_MessageLogs).data.map(row => row.messages.original?.message),
        ["sidecar text", "sidecar text", "sidecar text", "sidecar text", "t:backend_errors.RATE_LIMIT"]);
});

test("the volume's hook starts and stops each check, and starting the speaker's empties its meter", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useVolume.ts")>(new URL("./useVolume.ts", import.meta.url), runtime, {
        "@store": stores, "@useStdoutToPython": { useStdoutToPython: () => ({ asyncStdoutToPython: (endpoint: string) => { sent.push(endpoint); } }) },
    });
    runtime.store.set(stores.Atom_SpeakerVolume, { state: "ok", data: 40 });
    const hook = runtime.render(subject.useVolume);
    hook.volumeCheckStart_Mic();
    hook.volumeCheckStop_Mic();
    hook.volumeCheckStart_Speaker();
    assert.equal(runtime.store.get(stores.Atom_SpeakerVolume).data, "0");
    hook.volumeCheckStop_Speaker();
    assert.deepEqual(sent, ["/set/enable/check_mic_threshold", "/set/disable/check_mic_threshold",
        "/set/enable/check_speaker_threshold", "/set/disable/check_speaker_threshold"]);
    assert.equal(runtime.store.get(stores.Atom_MicThresholdCheckStatus).state, "pending");
    assert.equal(runtime.store.get(stores.Atom_SpeakerThresholdCheckStatus).state, "pending");
});
