import { test } from "vitest";
import assert from "node:assert/strict";
import { GPU_RESERVE, gpuHasRoom, hardwareWarning, RAM_RESERVE, requiredMemory, translationDeviceMode } from "./modelHardwareWarning.ts";
import type { TranslationDevice, WarnedModel } from "./modelHardwareWarning.ts";
import type { HardwareDevice, HardwareState } from "./modelHardwareAdvice.ts";
import { unchecked } from "../test/hookHarness.ts";

const GiB = 1024 ** 3;
const ready = (devices: HardwareDevice[]): HardwareState => ({ phase: "ready", measured_at_ms: 1, devices });
const gpu = (total: number | null, extra: Partial<HardwareDevice> = {}): HardwareDevice => ({ name: "Vulkan0", description: "GPU", kind: "gpu", memory_total: total, memory_free: total, ...extra });
const cpu = (total: number | null = null): HardwareDevice => ({ name: "CPU", description: "CPU", kind: "cpu", memory_total: total, memory_free: total });
const model = (memory: number | null, extra: { cpu?: string; gpu?: string } = {}): WarnedModel => ({ profile: { memory_bytes: memory, cpu: "impractical", gpu: "recommended", ...extra } });

test("a model larger than the GPU's total memory is warned about", () => {
    const warning = hardwareWarning(model(20 * GiB), ready([cpu(), gpu(16 * GiB)]));
    assert.ok(warning);
    assert.equal(warning.reason, "low_memory");
    assert.equal(warning.required, 20 * GiB);
    assert.equal(warning.available, 16 * GiB);
});

test("a model that fits the total is not warned about, even when the free memory is low", () => {
    assert.equal(hardwareWarning(model(4 * GiB), ready([gpu(12 * GiB, { memory_free: GiB })])), null);
});

test("on a GPU the 25% allowance and VRChat's 4 GiB are added to the model's memory", () => {
    assert.deepEqual(GPU_RESERVE, { vrchat: 4 * GiB });
    // 3 GiB and the allowance is 3.75 GiB; with VRChat's 4 GiB it needs 7.75 GiB.
    assert.equal(hardwareWarning(model(3 * GiB), ready([gpu(8 * GiB)])), null);
    const warning = hardwareWarning(model(4 * GiB), ready([gpu(8 * GiB)]));
    assert.ok(warning);
    assert.equal(warning.reason, "low_memory");
    assert.equal(warning.reserve, 4 * GiB);
    assert.equal(warning.required, 4 * GiB);
    assert.equal(hardwareWarning(model(4 * GiB), ready([gpu(9 * GiB)])), null);
});

test("on auto the separate GPU with the most memory is compared and GPU memories are never added", () => {
    // The app starts auto and gpu on that GPU (preferred_gpu), not on the first one listed.
    const devices = [gpu(4 * GiB), gpu(12 * GiB, { name: "Vulkan1" })];
    for (const deviceMode of ["auto", "gpu"]) {
        const warning = hardwareWarning(model(12 * GiB), ready(devices), { deviceMode });
        assert.ok(warning);
        assert.equal(warning.device?.name, "Vulkan1");
        assert.equal(warning.available, 12 * GiB);
    }
});

test("on auto an integrated GPU is never compared", () => {
    const devices = [gpu(32 * GiB, { kind: "igpu" }), cpu(16 * GiB)];
    assert.equal(hardwareWarning(model(GiB), ready(devices))?.reason, "no_gpu");
});

test("a GPU named in the engine's settings is the one compared", () => {
    const devices = [gpu(4 * GiB), gpu(12 * GiB, { name: "Vulkan1" })];
    assert.equal(hardwareWarning(model(6 * GiB), ready(devices), { deviceMode: "Vulkan0" })?.reason, "low_memory");
    assert.equal(hardwareWarning(model(6 * GiB), ready(devices), { deviceMode: "Vulkan1" }), null);
    // A name the probe does not know is treated as auto.
    assert.equal(hardwareWarning(model(12 * GiB), ready(devices), { deviceMode: "Vulkan9" })?.device?.name, "Vulkan1");
});

test("an integrated GPU's shared memory does not stand in for the chosen GPU", () => {
    // The beta.5 PC: Vulkan0 an Iris Xe reporting 16 GiB of shared memory, Vulkan1 an 8 GiB RTX.
    const devices = [gpu(16 * GiB, { kind: "igpu" }), gpu(8 * GiB, { name: "Vulkan1" }), cpu(32 * GiB)];
    const warning = hardwareWarning(model(10 * GiB), ready(devices), { deviceMode: "Vulkan1" });
    assert.ok(warning);
    assert.equal(warning.device?.name, "Vulkan1");
    assert.equal(warning.available, 8 * GiB);
});

test("a model too slow on a CPU is warned about without a GPU or on the CPU setting", () => {
    assert.equal(hardwareWarning(model(GiB), ready([cpu()]))?.reason, "no_gpu");
    assert.equal(hardwareWarning(model(GiB, { cpu: "slow" }), ready([cpu()]))?.reason, "no_gpu");
    assert.equal(hardwareWarning(model(GiB), ready([cpu(), gpu(16 * GiB)]), { deviceMode: "cpu" })?.reason, "cpu_setting");
    // A model that runs on a CPU, or one not measured there, is not.
    assert.equal(hardwareWarning(model(null, { cpu: "practical", gpu: "not_needed" }), ready([cpu()])), null);
    assert.equal(hardwareWarning(model(GiB, { cpu: "unverified" }), ready([cpu()])), null);
});

test("on the CPU a model larger than the reported memory is warned about", () => {
    assert.equal(hardwareWarning(model(20 * GiB, { cpu: "unverified" }), ready([cpu(16 * GiB)]))?.reason, "low_memory");
});

test("on the CPU the RAM the OS and VRChat use is kept back", () => {
    assert.deepEqual(RAM_RESERVE, { os: 5 * GiB, vrchat: 8 * GiB });
    // 4 GiB and the 25% allowance is 5 GiB; with the 13 GiB kept back it needs 18 GiB of RAM.
    const warning = hardwareWarning(model(4 * GiB, { cpu: "unverified" }), ready([cpu(16 * GiB)]));
    assert.ok(warning);
    assert.equal(warning.reason, "low_memory");
    assert.equal(warning.reserve, 13 * GiB);
    assert.equal(warning.required, 4 * GiB);
    assert.equal(hardwareWarning(model(4 * GiB, { cpu: "unverified" }), ready([cpu(18 * GiB)])), null);
    // The GPU keeps back VRChat's share of its own memory, not the RAM's.
    assert.equal(hardwareWarning(model(4 * GiB), ready([gpu(8 * GiB)]))?.reserve, 4 * GiB);
});

test("an unknown PC or a model without figures is never warned about", () => {
    for (const phase of ["unknown", "probing", "failed", "closed"] as const)
        assert.equal(hardwareWarning(model(99 * GiB), { phase, devices: [] }), null);
    assert.equal(hardwareWarning(model(99 * GiB), null), null);
    assert.equal(hardwareWarning(model(99 * GiB), ready([gpu(null)])), null);
    // RVC: no profile, no memory figure.
    // On purpose: a guidance without a memory figure, as the catalog sends it for RVC.
    const rvc = unchecked<WarnedModel>({ profile: null, guidance: { tier: "voice", reference_memory_bytes: null, validation: { state: "passed" } } });
    assert.equal(hardwareWarning(rvc, ready([gpu(2 * GiB)])), null);
    assert.equal(hardwareWarning(rvc, ready([cpu()])), null);
});

test("the larger of the catalog's figures is the model's memory", () => {
    assert.equal(requiredMemory({ profile: { memory_bytes: 2 }, guidance: { reference_memory_bytes: 3,
        validation: { state: "passed", sampled_peak_bytes: 4 } } }), 4);
    assert.equal(requiredMemory({ profile: { memory_bytes: 2 }, guidance: { reference_memory_bytes: 3,
        validation: { state: "pending", sampled_peak_bytes: 9 } } }), 3);
    assert.equal(requiredMemory({ profile: null, guidance: null }), null);
});

// The local translation (#597): NLLB-200 distilled 600M's guidance (native/ops guidance.rs).
const nllb = { target: "translation", profile: null, guidance: { tier: "translation", reference_memory_bytes: 1_490_300_928,
    validation: { state: "passed", scope: "translation_onnx_cpu", device: "Intel Core i7-1255U", sampled_peak_bytes: 1_490_300_928 } } };
// The PC of the measurements: an Iris Xe (shared memory), an 8 GiB RTX and 32 GiB of RAM.
const laptop = ready([gpu(16 * GiB, { kind: "igpu", description: "Intel(R) Iris(R) Xe Graphics" }),
    gpu(8 * GiB, { name: "Vulkan1", description: "NVIDIA GeForce RTX 3060 Ti" }), cpu(32 * GiB)]);
const translationWarning = (device: TranslationDevice, hardware: HardwareState) => {
    const deviceMode = translationDeviceMode(device, hardware);
    return deviceMode === null ? null : hardwareWarning(nllb, hardware, { deviceMode });
};

test("the local translation is compared with the RAM by default, not with a GPU", () => {
    // The saved CPU setting carries its name too.
    const savedCpu = { device: "cpu", device_index: 0, device_name: "CPU" };
    const devices: TranslationDevice[] = ["", null, undefined, savedCpu];
    for (const device of devices)
        assert.equal(translationDeviceMode(device, laptop), "cpu");
    // 1.39 GiB and the 25% allowance (about 1.73 GiB) with 13 GiB kept for the OS and VRChat:
    // about 14.73 GiB, more than an 8 GiB PC has and less than the 15.8 GiB a 16 GB PC shows.
    const warning = translationWarning({ device: "cpu", device_index: 0 }, ready([gpu(8 * GiB), cpu(GiB)]));
    assert.ok(warning);
    assert.equal(warning.reason, "low_memory");
    assert.equal(warning.device?.kind, "cpu");
    assert.equal(warning.required, 1_490_300_928);
    assert.equal(warning.available, GiB);
    assert.equal(warning.reserve, 13 * GiB);
    assert.equal(translationWarning("", ready([cpu(8 * GiB)]))?.reason, "low_memory");
    assert.equal(translationWarning("", ready([cpu(14.5 * GiB)]))?.reason, "low_memory");
    assert.equal(translationWarning("", ready([cpu(15 * GiB)])), null);
    assert.equal(translationWarning("", ready([cpu(15.8 * GiB)])), null);
    assert.equal(translationWarning("", laptop), null);
    // A GPU too small for it does not matter while the translation runs on the CPU.
    assert.equal(translationWarning("", ready([gpu(GiB), cpu(16 * GiB)])), null);
});

test("a translation set to a GPU is compared with that GPU's memory", () => {
    assert.equal(translationDeviceMode({ device: "cuda", device_index: 0 }, laptop), "Vulkan1");
    assert.equal(translationDeviceMode({ device: "tensorrt", device_index: 0 }, laptop), "Vulkan1");
    // DirectML counts every adapter: device 0 is the Iris Xe here, 1 the RTX.
    assert.equal(translationDeviceMode({ device: "directml", device_index: 0 }, laptop), "Vulkan0");
    assert.equal(translationDeviceMode({ device: "directml", device_index: 1 }, laptop), "Vulkan1");
    const small = ready([gpu(GiB, { description: "NVIDIA GeForce GT 1030" }), cpu(32 * GiB)]);
    const warning = translationWarning({ device: "cuda", device_index: 0 }, small);
    assert.ok(warning);
    assert.equal(warning.reason, "low_memory");
    assert.equal(warning.device?.kind, "gpu");
    assert.equal(translationWarning({ device: "cuda", device_index: 0 }, laptop), null);
});

test("a translation GPU the probe cannot point at is not compared", () => {
    // No NVIDIA GPU for CUDA, an index past the list, OpenVINO (CPU or GPU), and no probe yet.
    const amd = ready([gpu(GiB, { description: "AMD Radeon RX 6400" }), cpu(GiB)]);
    assert.equal(translationDeviceMode({ device: "cuda", device_index: 0 }, amd), null);
    assert.equal(translationDeviceMode({ device: "migraphx", device_index: 0 }, amd), "Vulkan0");
    assert.equal(translationDeviceMode({ device: "directml", device_index: 3 }, laptop), null);
    assert.equal(translationDeviceMode({ device: "openvino", device_index: 0 }, laptop), null);
    assert.equal(translationDeviceMode({ device: "cuda", device_index: 0 }, { phase: "failed", devices: [] }), null);
    assert.equal(translationWarning({ device: "cuda", device_index: 0 }, amd), null);
});

test("a translation model without a measurement is never warned about", () => {
    // On purpose: a guidance without a memory figure, as the catalog sends it for a model not
    // measured yet.
    const m2m100 = unchecked<WarnedModel>({ target: "translation", profile: null, guidance: { tier: "unknown", reference_memory_bytes: null, validation: { state: "pending" } } });
    assert.equal(hardwareWarning(m2m100, ready([cpu(GiB / 4)]), { deviceMode: "cpu" }), null);
    // The probe failed (no speech.cpp to ask): an unknown PC is not shown as too weak.
    assert.equal(translationWarning("", { phase: "failed", devices: [], error_code: "hardware_unavailable" }), null);
});
// #517: a model is recommended for its size only where the GPU is known to hold it, with the models
// beside it: the same allowance and VRChat's share as the warning, once, and no guess.
test("the GPU has room only when it is known to hold every model with the allowance and VRChat's share", () => {
    const fits = (models: WarnedModel[], hardware: HardwareState | null, deviceMode?: string) => gpuHasRoom(models, hardware, { deviceMode });
    const room = 8 * GiB;
    // 4 GiB (the reserve) + 1.25 × each model; the figures are whole bytes.
    const half = Math.floor((room - GPU_RESERVE.vrchat) / 2.5), exact = 2 * half;
    assert.equal(fits([model(exact)], ready([cpu(), gpu(room)])), true);
    assert.equal(fits([model(exact + 1)], ready([cpu(), gpu(room)])), false);
    assert.equal(fits([model(half), model(half)], ready([cpu(), gpu(room)])), true, "two models beside each other");
    assert.equal(fits([model(half), model(half + 1)], ready([cpu(), gpu(room)])), false);
    // Not known: no probe, no separate GPU, an integrated one, the CPU chosen, a model without a figure.
    assert.equal(fits([model(GiB)], null), false);
    assert.equal(fits([model(GiB)], { phase: "probing", devices: [] }), false);
    assert.equal(fits([model(GiB)], ready([cpu(64 * GiB)])), false);
    assert.equal(fits([model(GiB)], ready([cpu(), gpu(32 * GiB, { kind: "igpu" })])), false);
    assert.equal(fits([model(GiB)], ready([cpu(), gpu(32 * GiB)]), "cpu"), false);
    assert.equal(fits([model(GiB)], ready([cpu(), gpu(null)])), false);
    assert.equal(fits([model(null)], ready([cpu(), gpu(32 * GiB)])), false);
    // A GPU named in the settings is the one compared.
    assert.equal(fits([model(GiB)], ready([cpu(), gpu(32 * GiB), gpu(4 * GiB, { name: "Vulkan1" })]), "Vulkan1"), false);
    assert.equal(fits([model(GiB)], ready([cpu(), gpu(4 * GiB), gpu(32 * GiB, { name: "Vulkan1" })]), "Vulkan1"), true);
});
