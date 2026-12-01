import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { buildComputeDeviceOptions, computeDeviceLabel, needsRestart } from "./computeDeviceOptions";

const t = (key: string, values?: Record<string, unknown>) => `${key}:${JSON.stringify(values ?? {})}`;
const cpu = { device: "cpu", device_index: 0, device_name: "cpu", compute_types: ["auto", "float32", "int8"] };
const cuda = { device: "cuda", device_index: 0, device_name: "NVIDIA GPU (CUDA)", compute_types: ["auto", "float32", "float16", "int4"] };
const later = { ...cuda, restart_required: true };

test("a GPU set up during the run says it is used after a restart", () => {
    // The list the backend sends, by index (transformToIndexedArray).
    const options = buildComputeDeviceOptions({ 0: cpu, 1: later }, { ...later }, t);
    assert.deepEqual(options.device_labels, {
        0: "CPU",
        1: `config_page.common.compute_device.after_restart:${JSON.stringify({ device: "NVIDIA GPU (CUDA)" })}`,
    });
    assert.equal(options.selected_device_id, 1);
    assert.deepEqual(Object.keys(options.compute_type_labels), ["auto", "int4", "float16", "float32"]);
    // Loaded at start, it is named as before.
    assert.deepEqual(buildComputeDeviceOptions({ 0: cpu, 1: cuda }, cuda, t).device_labels, { 0: "CPU", 1: "NVIDIA GPU (CUDA)" });
});

test("the label of the chosen device names the restart only when one is needed", () => {
    assert.equal(needsRestart(later), true);
    assert.equal(needsRestart(cuda), false);
    assert.equal(needsRestart(null), false);
    assert.equal(computeDeviceLabel(cpu, t), "CPU");
    assert.equal(computeDeviceLabel(cuda, t), "NVIDIA GPU (CUDA)");
    assert.match(computeDeviceLabel(later, t) ?? "", /^config_page\.common\.compute_device\.after_restart:/);
    assert.equal(computeDeviceLabel(undefined, t), undefined);
});

test("two devices of one name are numbered in their order, and a device without a name is not offered", () => {
    const second = { ...cuda, device_index: 1 };
    const nameless = { device: "cuda", device_index: 2, device_name: "" };
    const options = buildComputeDeviceOptions({ 0: cpu, 1: cuda, 2: second, 3: nameless }, second, t);
    assert.deepEqual(options.device_labels, { 0: "CPU", 1: "NVIDIA GPU (CUDA):0", 2: "NVIDIA GPU (CUDA):1" });
    assert.equal(options.selected_device_id, 2);
});

test("a precision the screen does not know is left out and logged, and a device that lists none offers none", () => {
    const logged: unknown[][] = [];
    vi.spyOn(console, "error").mockImplementation((...args: unknown[]) => { logged.push(args); });
    const odd = { ...cuda, compute_types: ["float32", "float8", "auto"] };
    assert.deepEqual(buildComputeDeviceOptions({ 0: odd }, odd, t).compute_type_labels, {
        auto: "config_page.common.compute_device.type_template_auto:{}",
        float32: `config_page.common.compute_device.type_template_low:${JSON.stringify({ type_name: "float32" })}`,
    });
    assert.deepEqual(logged, [["[sortComputeTypesArray] Unsupported compute types ignored:", ["float8"]]]);
    const bare = { device: "cuda", device_index: 0, device_name: "GPU" };
    const options = buildComputeDeviceOptions({ 0: bare }, bare, t);
    assert.deepEqual([options.selected_device_id, options.compute_type_labels], [0, {}]);
});
