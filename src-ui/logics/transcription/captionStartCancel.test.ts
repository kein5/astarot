import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeRoutes } from "../test/bridgeHarness.ts";
import { loadRecordedRoutes } from "../test/routeRecorder.ts";
import { SAYS_REFUSAL } from "../errors/featureRefusal.ts";

// #1393: Mic input or Listening pressed while it waits for the bundled server it started stops the
// start, as text to speech's OFF does, and the switch settles off with no error shown.

test("the press sends the source's stop, which does not wait behind the start in the core's queue", async () => {
    const r = await loadRecordedRoutes();
    const realtime = r.domains["./transcription/useRealtimeASR"];
    assert.ok(realtime && typeof realtime.cancelCaptionStart === "function");
    for (const source of ["mic", "speaker"]) realtime.cancelCaptionStart(source);
    // The stop waits for its answer and says its own refusal on the page (#1328).
    assert.deepEqual(r.calls.filter(({ name }) => name === "ipcClient.requestCommand").map(({ args }) => args),
        [["/run/stop_realtime_asr", { source: "mic" }, SAYS_REFUSAL], ["/run/stop_realtime_asr", { source: "speaker" }, SAYS_REFUSAL]]);
});

test("a start a newer request made stale settles off with no notice and no fix to offer", async () => {
    const s = await loadBridgeRoutes();
    for (const [endpoint, code] of [["/set/enable/transcription_send", "TRANSCRIPTION_SEND_NOT_READY"],
        ["/set/enable/transcription_receive", "TRANSCRIPTION_RECEIVE_NOT_READY"]] as const) {
        s.receiveRoutes({ endpoint, status: 400, result: { error_code: code, data: false, details: { reason: "realtime_stale_start" } } });
    }
    assert.deepEqual(s.notices, []);
    assert.equal(s.recognitionFix().request, null);
    // Another refusal of the same switch is still said.
    s.receiveRoutes({ endpoint: "/set/enable/transcription_send", status: 400,
        result: { error_code: "TRANSCRIPTION_SEND_NOT_READY", data: false, details: { reason: "realtime_endpoint_required" } } });
    assert.equal(s.notices.length, 1);
});
