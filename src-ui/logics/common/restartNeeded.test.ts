import assert from "node:assert/strict";
import { test } from "vitest";
import { restartReasons } from "./restartNeeded.ts";

// #1533: the changes that wait for ASTAROT to start again, from what the settings and the runtimes'
// setup hold.
test("a translation device set up in this run and a runtime fetched while in use wait for a restart", () => {
    assert.deepEqual(restartReasons({}), []);
    assert.deepEqual(restartReasons({ translationDevice: { device: "cuda", device_index: 0, device_name: "GPU" }, vcJobs: {} }), []);
    assert.deepEqual(restartReasons({ translationDevice: { device: "cuda", restart_required: true } }), ["translation_device"]);
    // Only true counts; the settings' empty value is not a device.
    for (const device of ["", null, { restart_required: "yes" }]) assert.deepEqual(restartReasons({ translationDevice: device }), [], JSON.stringify(device));
    assert.deepEqual(restartReasons({ vcJobs: { rvc: { phase: "ready" }, onnx_directml: { phase: "restart_required" } } }), ["vc_runtime"]);
    assert.deepEqual(restartReasons({ vcJobs: { rvc: undefined, other: { phase: "downloading" } } }), []);
    assert.deepEqual(restartReasons({ translationDevice: { restart_required: true }, vcJobs: { rvc: { phase: "restart_required" } } }),
        ["translation_device", "vc_runtime"]);
});
